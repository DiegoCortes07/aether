//! Explicit-root adapter only: no application startup or default profile discovery.
use agent_radar_lib::{native_transcript::{NativeSource, NativeTranscriptStore}, pi_transcript::{self, TranscriptStore}};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::{Component, Path, PathBuf}};

pub const HELP: &str = "agent-radar-history: historial local de solo lectura\n\nUso:\n  agent-radar-history --help\n  agent-radar-history list --root <DIRECTORIO_ABSOLUTO> --source <pi|claude|codex|agy> [--limit <1..50>] [--cursor <JSON>]\n  agent-radar-history read --root <DIRECTORIO_ABSOLUTO> --source <pi|claude|codex|agy> --session <ID> [--actor <ID>] [--page-chars <1..16384>] [--cursor <JSON> | --tail]\n\nSin rutas implícitas, base de datos, red ni escrituras. Cursores opacos; actor solo para Claude.\n--tail solo para read de Pi, sin cursor; devuelve skippedChars. Sin búsqueda por proyecto ni global.\nSalida JSON: estado, fuente, advertencias y página; errores JSON en stderr (código 2).\n";
const ARGUMENTS: &str = "invalid arguments; use --help";
const ROOT: &str = "root must be an existing absolute local directory without links or parent traversal";
const FILTER: &str = "filtered retained text: best-effort secret filter; not a guarantee that all secrets are removed";

struct Request {
    read: bool,
    tail: bool,
    root: PathBuf,
    source: String,
    session: Option<String>,
    actor: Option<String>,
    cursor: Option<Value>,
    size: usize,
}
fn number(value: Option<&String>, default: usize, max: usize) -> Result<usize, String> {
    let Some(value) = value else { return Ok(default) };
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) { return Err(ARGUMENTS.into()); }
    value.parse::<usize>().ok().filter(|n| (1..=max).contains(n)).ok_or_else(|| ARGUMENTS.into())
}
fn parse(args: Vec<String>) -> Result<Request, String> {
    if args.iter().map(String::len).sum::<usize>() > 32768 { return Err(ARGUMENTS.into()); }
    let read = match args.first().map(String::as_str) {
        Some("read") => true, Some("list") => false, _ => return Err(ARGUMENTS.into()),
    };
    let mut flags = BTreeMap::new();
    let mut tail = false;
    let mut remaining = args[1..].iter();
    while let Some(key) = remaining.next() {
        if key == "--tail" {
            if !read || tail { return Err(ARGUMENTS.into()); }
            tail = true;
            continue;
        }
        let key = key.as_str();
        let allowed = matches!(key, "--root" | "--source" | "--cursor")
            || if read { matches!(key, "--session" | "--actor" | "--page-chars") } else { key == "--limit" };
        if !allowed { return Err(ARGUMENTS.into()); }
        let value = remaining.next().ok_or(ARGUMENTS)?;
        if value.is_empty() || value.starts_with("--") || flags.insert(key, value.clone()).is_some() {
            return Err(ARGUMENTS.into());
        }
    }
    let root = flags.get("--root").filter(|v| v.len() <= 4096).ok_or(ARGUMENTS)?;
    let source = flags.get("--source").ok_or(ARGUMENTS)?;
    if !matches!(source.as_str(), "pi" | "claude" | "codex" | "agy") { return Err("unsupported source".into()); }
    if tail && (source != "pi" || flags.contains_key("--cursor")) { return Err(ARGUMENTS.into()); }
    let session = flags.get("--session").cloned();
    let actor = flags.get("--actor").cloned();
    if read && !session.as_deref().is_some_and(pi_transcript::safe_id)
        || actor.as_deref().is_some_and(|id| source != "claude" || !pi_transcript::safe_id(id)) {
        return Err(ARGUMENTS.into());
    }
    let cursor = flags.get("--cursor").map(|text| {
        if text.len() > 4096 { return Err(ARGUMENTS.to_owned()); }
        let value: Value = serde_json::from_str(text).map_err(|_| ARGUMENTS)?;
        if !value.is_object() { return Err(ARGUMENTS.into()); }
        Ok(value)
    }).transpose()?;
    let size = if read { number(flags.get("--page-chars"), 4096, 16384)? }
        else { number(flags.get("--limit"), 50, 50)? };
    Ok(Request { read, tail, root: root.into(), source: source.clone(), session, actor, cursor, size })
}
fn local_root(path: &Path) -> Result<(), String> {
    // Checking ancestors also rejects a plain directory reached through a linked parent.
    if !path.is_absolute() || !path.components().any(|c| matches!(c, Component::Normal(_)))
        || pi_transcript::network(path)
        || path.components().any(|c| matches!(c, Component::ParentDir))
        || !path.ancestors().all(pi_transcript::regular) || !path.is_dir()
        || !path.canonicalize().is_ok_and(|p| !pi_transcript::network(&p)) {
        return Err(ROOT.into());
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListCursor { source: String, kind: String, skip: usize }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PiReadCursor { source: String, kind: String, #[serde(rename = "sessionId")] session_id: String, cursor: PiCursor }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PiCursor { offset: usize, prefix_hash: String }

fn pi(request: &Request) -> Result<Value, String> {
    let store = TranscriptStore::new(vec![request.root.clone()]);
    if !request.read {
        let skip = match request.cursor.clone() {
            None => 0,
            Some(v) => {
                let c: ListCursor = serde_json::from_value(v).map_err(|_| "invalid list cursor")?;
                if c.source != "pi" || c.kind != "list" { return Err("invalid list cursor".into()); }
                c.skip
            }
        };
        let mut sessions = store.list()?;
        sessions.sort_by(|a, b| b.updated_ms.cmp(&a.updated_ms).then_with(|| a.id.cmp(&b.id)));
        if skip > sessions.len() { return Err("invalid list cursor".into()); }
        let end = skip.saturating_add(request.size).min(sessions.len());
        // Deliberately omit unbounded labels and filesystem paths from listing output.
        let rows: Vec<_> = sessions[skip..end].iter().map(|s| json!({
            "source":"pi", "id":s.id, "updatedMs":s.updated_ms, "parentSessionId":s.parent_session_id
        })).collect();
        return Ok(json!({"source":"pi", "state":if sessions.is_empty() { "empty" } else { "available" },
            "sessions":rows, "next":if end < sessions.len() { json!({"source":"pi","kind":"list","skip":end}) } else { Value::Null },
            "warnings":[FILTER]}));
    }
    let id = request.session.as_deref().ok_or(ARGUMENTS)?;
    let cursor = request.cursor.clone().map(|v| {
        let c: PiReadCursor = serde_json::from_value(v).map_err(|_| "invalid read cursor")?;
        if c.source != "pi" || c.kind != "read" || c.session_id != id { return Err("invalid read cursor"); }
        let prefix_hash = c.cursor.prefix_hash.parse().map_err(|_| "invalid read cursor")?;
        Ok(pi_transcript::Cursor { offset: c.cursor.offset, prefix_hash })
    }).transpose()?;
    let result = if request.tail { store.read_tail(id, request.size) }
        else { store.read(id, cursor, request.size) };
    let page = match result {
        Ok(page) => page,
        Err(e) if e == pi_transcript::READ_LIMIT_ERROR => return Ok(json!({"source":"pi","sessionId":id,
            "state":"limited","content":"","next":null,"eof":false,"warnings":[e]})),
        Err(e) => return Err(e),
    };
    let mut warnings = page.warnings;
    warnings.push(FILTER.into());
    let next = page.next.map(|c| json!({"source":"pi","kind":"read","sessionId":id,"cursor":c}));
    let mut output = json!({"source":"pi","sessionId":id,"state":if page.content.is_empty() { "empty" } else { "available" },
        "content":page.content,"next":next,"eof":page.eof,"warnings":warnings});
    if let Some(skipped) = page.skipped_chars { output["skippedChars"] = json!(skipped); }
    Ok(output)
}

pub fn execute(args: Vec<String>) -> Result<String, String> {
    if args == ["--help"] { return Ok(HELP.into()); }
    let request = parse(args)?;
    local_root(&request.root)?;
    let value = if request.source == "pi" { pi(&request)? } else {
        let source = match request.source.as_str() {
            "claude" => NativeSource::Claude, "codex" => NativeSource::Codex, "agy" => NativeSource::Agy,
            _ => return Err("unsupported source".into()),
        };
        let store = NativeTranscriptStore::new(vec![(source, request.root.clone())]);
        if request.read {
            store.read(&request.source, request.session.as_deref().ok_or(ARGUMENTS)?, request.actor.as_deref(), request.cursor, request.size)?
        } else { store.list(&request.source, request.cursor, request.size)? }
    };
    Ok(format!("{value}\n"))
}
