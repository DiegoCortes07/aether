use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::{Path, PathBuf}, process::{Command, Output}};

const HELP: &str = "agent-radar-history: historial local de solo lectura\n\nUso:\n  agent-radar-history --help\n  agent-radar-history list --root <DIRECTORIO_ABSOLUTO> --source <pi|claude|codex|agy> [--limit <1..50>] [--cursor <JSON>]\n  agent-radar-history read --root <DIRECTORIO_ABSOLUTO> --source <pi|claude|codex|agy> --session <ID> [--actor <ID>] [--page-chars <1..16384>] [--cursor <JSON> | --tail]\n\nSin rutas implícitas, base de datos, red ni escrituras. Cursores opacos; actor solo para Claude.\n--tail solo para read de Pi, sin cursor; devuelve skippedChars. Sin búsqueda por proyecto ni global.\nSalida JSON: estado, fuente, advertencias y página; errores JSON en stderr (código 2).\n";

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("history-cli-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn write(&self, rel: &str, text: &str) {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fn run(&self, source: &str, command: &str, extra: &[&str]) -> Output {
        let mut args = vec![command, "--root", self.0.to_str().unwrap(), "--source", source];
        args.extend(extra);
        run(&args)
    }
    fn snapshot(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        fn visit(p: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for e in fs::read_dir(p).unwrap() {
                let e = e.unwrap();
                if e.file_type().unwrap().is_dir() { visit(&e.path(), out); }
                else { out.insert(e.path(), fs::read(e.path()).unwrap()); }
            }
        }
        let mut out = BTreeMap::new();
        visit(&self.0, &mut out);
        out
    }
}
impl Drop for Fixture {
    fn drop(&mut self) { fs::remove_dir_all(&self.0).unwrap(); }
}
fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agent-radar-history")).args(args).output().unwrap()
}
fn ok(output: Output) -> Value {
    assert_eq!(output.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(output.stderr, b"");
    let text = String::from_utf8(output.stdout).unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(text, format!("{value}\n"));
    value
}
fn rejected(output: Output, message: &str) {
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout, b"");
    assert_eq!(output.stderr, format!("{}\n", json!({"state":"unavailable","error":message})).as_bytes());
}
fn pi(id: &str, text: &str) -> String {
    format!("{}\n{}\n", json!({"type":"session","id":id}), json!({"type":"message","message":{"role":"user","content":text,"api_key":"synthetic-secret"}}))
}

#[test]
fn exact_help_and_strict_arguments_leave_fixtures_unchanged() {
    let f = Fixture::new();
    f.write("a.jsonl", &pi("a", "unchanged"));
    let before = f.snapshot();
    let help = run(&["--help"]);
    assert_eq!(help.status.code(), Some(0));
    assert_eq!(help.stdout, HELP.as_bytes());
    assert_eq!(help.stderr, b"");
    for args in [vec![], vec!["--help", "extra"], vec!["delete"], vec!["list"],
        vec!["list", "--root"], vec!["list", "--wat", "x"],
        vec!["list", "--source=pi"], vec!["list", "extra"]] {
        rejected(run(&args), "invalid arguments; use --help");
    }
    for extra in [vec!["--limit", "0"], vec!["--limit", "51"], vec!["--limit", "-1"],
        vec!["--limit", "1.0"], vec!["--source", "pi"], vec!["--session", "a"],
        vec!["--cursor", "{"], vec!["--cursor", "null"]] {
        rejected(f.run("pi", "list", &extra), "invalid arguments; use --help");
    }
    rejected(f.run("opencode", "list", &[]), "unsupported source");
    for extra in [vec![], vec!["--session", "../a"], vec!["--session", "a", "--actor", "x"],
        vec!["--session", "a", "--page-chars", "0"], vec!["--session", "a", "--page-chars", "16385"],
        vec!["--session", "a", "--limit", "1"]] {
        rejected(f.run("pi", "read", &extra), "invalid arguments; use --help");
    }
    assert_eq!(f.snapshot(), before);
}

#[test]
fn explicit_local_roots_empty_and_unavailable_are_distinct() {
    let f = Fixture::new();
    f.write("file", "unchanged");
    let before = f.snapshot();
    let volume = f.0.ancestors().last().unwrap().to_path_buf();
    for path in [f.0.join("missing"), f.0.join("file"), f.0.join("..").join(f.0.file_name().unwrap()),
        PathBuf::from("relative"), PathBuf::from("//server/share"), volume.clone(), volume.join(".")] {
        rejected(run(&["list", "--root", path.to_str().unwrap(), "--source", "pi"]), "root must be an existing absolute local directory without links or parent traversal");
    }
    for source in ["pi", "claude", "codex", "agy"] {
        let value = ok(f.run(source, "list", &[]));
        assert_eq!(value["source"], source);
        assert_eq!(value["state"], "empty");
        assert_eq!(value["sessions"], json!([]));
        assert!(value["next"].is_null());
        assert!(value["warnings"].is_array());
    }
    assert_eq!(f.snapshot(), before);
}

#[test]
fn all_sources_use_real_store_layouts_and_preserve_warnings() {
    let id = "11111111-1111-4111-8111-111111111111";
    for source in ["pi", "claude", "codex", "agy"] {
        let f = Fixture::new();
        let path = match source {
            "pi" => "project/a.jsonl".to_owned(),
            "claude" => format!("project/{id}.jsonl"),
            "codex" => format!("2026/01/01/rollout-2026-01-01T00-00-00-{id}.jsonl"),
            _ => format!("{id}/.system_generated/logs/transcript.jsonl"),
        };
        let text = if source == "pi" { pi(id, "hola é🦀") }
            else { format!("{}\n", json!({"type":"user","message":{"role":"user","content":"hola é🦀"},"api_key":"synthetic-secret"})) };
        f.write(&path, &(text + "{incomplete"));
        let before = f.snapshot();
        let list = ok(f.run(source, "list", &[]));
        assert_eq!(list["state"], "available");
        assert_eq!(list["sessions"][0]["id"], id);
        assert_eq!(list["sessions"][0]["source"], source);
        let page = ok(f.run(source, "read", &["--session", id]));
        assert_eq!(page["source"], source);
        assert_eq!(page["sessionId"], id);
        assert!(page["content"].as_str().unwrap().contains("hola é🦀"));
        assert!(!page.to_string().contains("synthetic-secret"));
        assert!(page["eof"].as_bool().unwrap());
        assert!(page["warnings"].as_array().unwrap().iter().any(|v| v.as_str().unwrap().contains("incomplete")));
        rejected(f.run(source, "read", &["--session", "missing"]), "session not found");
        assert_eq!(f.snapshot(), before);
    }
}

#[test]
fn bounded_pages_roundtrip_cursors_and_reject_stale_or_foreign_cursors() {
    for source in ["pi", "agy"] {
        let f = Fixture::new();
        let path = if source == "pi" { "a.jsonl" } else { "a/.system_generated/logs/transcript.jsonl" };
        f.write(path, &pi("a", "é🦀 hello"));
        let full = ok(f.run(source, "read", &["--session", "a"]));
        let mut text = String::new();
        let mut cursor = None;
        for _ in 0..500 {
            let mut extra = vec!["--session", "a", "--page-chars", "7"];
            if let Some(c) = cursor.as_deref() { extra.extend(["--cursor", c]); }
            let page = ok(f.run(source, "read", &extra));
            assert!(page["content"].as_str().unwrap().chars().count() <= 7);
            text.push_str(page["content"].as_str().unwrap());
            if page["eof"] == true { break; }
            cursor = Some(page["next"].to_string());
        }
        assert_eq!(text, full["content"].as_str().unwrap());
        let first = ok(f.run(source, "read", &["--session", "a", "--page-chars", "16"]));
        let c = first["next"].to_string();
        let before = f.snapshot();
        let foreign = f.run(source, "read", &["--session", "b", "--cursor", &c]);
        rejected(foreign, "invalid read cursor");
        assert_eq!(f.snapshot(), before);
        f.write(path, &pi("a", "changed"));
        // Pi omits its header; AGY retains it. Change each stream's first-page prefix.
        let changed = fs::read_to_string(f.0.join(path)).unwrap();
        let changed = if source == "pi" { changed.replace("message", "custom") }
            else { changed.replace("\"id\":\"a\"", "\"id\":\"z\"") };
        f.write(path, &changed);
        let before = f.snapshot();
        rejected(f.run(source, "read", &["--session", "a", "--cursor", &c]), "invalid or stale cursor");
        assert_eq!(f.snapshot(), before);
    }
}

#[test]
fn list_boundaries_and_claude_actor_are_preserved() {
    let f = Fixture::new();
    for i in 0..51 { f.write(&format!("{i}.jsonl"), &pi(&format!("s-{i}"), "x")); }
    let first = ok(f.run("pi", "list", &[]));
    assert_eq!(first["sessions"].as_array().unwrap().len(), 50);
    let next = first["next"].to_string();
    let last = ok(f.run("pi", "list", &["--cursor", &next]));
    assert_eq!(last["sessions"].as_array().unwrap().len(), 1);
    assert!(last["next"].is_null());
    let before = f.snapshot();
    rejected(f.run("pi", "list", &["--cursor", r#"{"source":"agy","kind":"list","skip":0}"#]), "invalid list cursor");
    assert_eq!(f.snapshot(), before);
    let f = Fixture::new();
    f.write("project/session/subagents/agent-child.jsonl", "{\"type\":\"user\",\"message\":{\"content\":\"child only\"}}\n");
    let list = ok(f.run("claude", "list", &["--limit", "1"]));
    assert_eq!(list["sessions"][0]["actorId"], "child");
    let read = ok(f.run("claude", "read", &["--session", "session", "--actor", "child"]));
    assert_eq!(read["actorId"], "child");
    assert!(read["content"].as_str().unwrap().contains("child only"));
}

#[test]
fn pi_tail_returns_bounded_recent_records_and_preserves_forward_reads() {
    let f = Fixture::new();
    let first = pi("a", &"old activity ".repeat(80));
    let last = pi("unused-header", "recent é🦀").lines().nth(1).unwrap().to_owned() + "\n";
    f.write("a.jsonl", &(first + &last + "{incomplete"));
    let before = f.snapshot();
    let full = ok(f.run("pi", "read", &["--session", "a", "--page-chars", "16384"]));
    let records: Vec<_> = full["content"].as_str().unwrap().split_inclusive('\n').collect();
    assert_eq!(records.len(), 2);
    let size = (records[1].chars().count() + 5).to_string();
    let tail = ok(f.run("pi", "read", &["--tail", "--session", "a", "--page-chars", &size]));
    assert_eq!(tail, json!({
        "source":"pi", "sessionId":"a", "state":"available", "content":records[1],
        "next":null, "eof":true, "warnings":full["warnings"],
        "skippedChars":records[0].chars().count()
    }));
    assert!(!tail.to_string().contains("synthetic-secret"));
    assert!(tail["warnings"].as_array().unwrap().iter().any(|v| v.as_str().unwrap().contains("incomplete")));
    assert!(full.get("skippedChars").is_none());
    assert_eq!(ok(f.run("pi", "read", &["--session", "a", "--page-chars", "16384"])), full);
    let forward = ok(f.run("pi", "read", &["--session", "a", "--page-chars", &size]));
    assert!(forward["content"].as_str().unwrap().contains("old activity"));
    assert_eq!(forward["eof"], false);
    assert!(forward["next"].is_object());
    assert!(forward.get("skippedChars").is_none());
    assert_eq!(f.snapshot(), before);
}

#[test]
fn pi_tail_handles_short_empty_and_oversized_unicode_records() {
    let f = Fixture::new();
    for (id, contents) in [("short", pi("short", "é🦀")),
        ("long", pi("long", &"é🦀".repeat(9000))),
        ("empty", format!("{}\n", json!({"type":"session","id":"empty"})))] {
        f.write(&format!("{id}.jsonl"), &contents);
    }
    let before = f.snapshot();
    let forward = ok(f.run("pi", "read", &["--session", "short"]));
    let mut expected = forward.clone();
    expected["skippedChars"] = json!(0);
    assert_eq!(ok(f.run("pi", "read", &["--session", "short", "--tail"])), expected);
    for size in [1, 4096, 16384] {
        let page = ok(f.run("pi", "read", &["--session", "long", "--tail", "--page-chars", &size.to_string()]));
        let content = page["content"].as_str().unwrap();
        assert_eq!(content.chars().count(), size);
        assert!(content.ends_with("\n"));
        assert_eq!(page["source"], "pi");
        assert_eq!(page["sessionId"], "long");
        assert_eq!(page["state"], "available");
        assert_eq!(page["next"], Value::Null);
        assert_eq!(page["eof"], true);
        assert!(page["skippedChars"].as_u64().unwrap() > 0);
        assert_eq!(page["warnings"], forward["warnings"]);
    }
    let mut empty = ok(f.run("pi", "read", &["--session", "empty"]));
    empty["skippedChars"] = json!(0);
    assert_eq!(ok(f.run("pi", "read", &["--session", "empty", "--tail"])), empty);
    assert_eq!(f.snapshot(), before);
}

#[test]
fn tail_rejects_conflicts_unsupported_sources_and_malformed_flags_without_writes() {
    let f = Fixture::new();
    f.write("a.jsonl", &pi("a", "unchanged"));
    let before = f.snapshot();
    for source in ["claude", "codex", "agy"] {
        rejected(f.run(source, "read", &["--session", "a", "--tail"]), "invalid arguments; use --help");
    }
    for args in [vec!["--session", "a", "--tail", "--cursor", "{}"],
        vec!["--session", "a", "--cursor", "{}", "--tail"],
        vec!["--session", "a", "--tail", "--tail"],
        vec!["--session", "a", "--tail", "true"], vec!["--session", "a", "--tail=true"],
        vec!["--session", "a", "--tail", "--page-chars", "0"],
        vec!["--session", "a", "--tail", "--page-chars", "16385"], vec!["--tail"]] {
        rejected(f.run("pi", "read", &args), "invalid arguments; use --help");
    }
    rejected(f.run("pi", "list", &["--tail"]), "invalid arguments; use --help");
    rejected(f.run("pi", "read", &["--session", "missing", "--tail"]), "session not found");
    assert_eq!(f.snapshot(), before);
}

#[cfg(unix)]
#[test]
fn linked_roots_and_entries_never_escape_the_explicit_root() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let outside = Fixture::new();
    outside.write("private.jsonl", &pi("outside", "not exposed"));
    symlink(&outside.0, f.0.join("link")).unwrap();
    rejected(run(&["list", "--root", f.0.join("link").to_str().unwrap(), "--source", "pi"]), "root must be an existing absolute local directory without links or parent traversal");
    let value = ok(f.run("pi", "list", &[]));
    assert_eq!(value["state"], "empty");
    assert_eq!(fs::read_to_string(outside.0.join("private.jsonl")).unwrap(), pi("outside", "not exposed"));
}
