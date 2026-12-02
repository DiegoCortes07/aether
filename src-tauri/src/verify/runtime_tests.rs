use super::git::SystemGit;
use super::runtime::*;
use super::scheduler::{Pipeline, Store};
use super::worker::{Dirs, Done, Job, Previous};
use super::{baseline, Baseline};
use crate::model::{Agent, AgentEvent, Kind};
use crate::persistence::verify_receipts::{ReceiptInput, ReceiptSource};
use crate::persistence::Memory;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

const H1: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const H2: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const FP1: &str = "00112233445566778899aabbccddeeff";
const FP2: &str = "ffeeddccbbaa99887766554433221100";
const NOW: u64 = 1_700_000_000_000;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("agent-radar-runtime-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

// ---- the receipt store -----------------------------------------------------------------------------------------

fn receipt(project: &str, verdict: &str, head: &str, fingerprint: &str) -> ReceiptInput {
    ReceiptInput {
        session_id: "s1".into(),
        agent: "claude".into(),
        project: project.into(),
        head: Some(head.into()),
        fingerprint: fingerprint.into(),
        command: "cargo test".into(),
        verdict: verdict.into(),
        exit_code: None,
        duration_ms: 10,
        test_count: None,
        integrity: "tests_touched=0;inputs=0;outside=0;partial=false;changed=1".into(),
        excerpt: "ok".into(),
        source: ReceiptSource { kind: "verify_run".into(), reference: "r".into() },
    }
}

fn store() -> (MemoryStore, Arc<Memory>) {
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    (MemoryStore(memory.clone()), memory)
}

fn previous_of(head: &str, fingerprint: &str) -> Previous { Previous { head: Some(head.into()), fingerprint: fingerprint.into(), command: "cargo test".into(), tests: None } }

#[test]
fn a_project_without_receipts_has_no_previous() {
    let (store, _) = store();
    assert_eq!(store.previous("C:/work/a"), None);
}

#[test]
fn a_passed_receipt_is_the_previous_with_its_head_and_fingerprint() {
    let (store, _) = store();
    store.insert(&receipt("C:/work/a", "passed", H1, FP1), NOW).unwrap();
    assert_eq!(store.previous("C:/work/a"), Some(previous_of(H1, FP1)));
}

#[test]
fn the_previous_carries_the_command_stored_in_the_receipt() {
    let (store, _) = store();
    let mut r = receipt("C:/work/a", "passed", H1, FP1);
    r.command = "cargo clippy".into();
    store.insert(&r, NOW).unwrap();
    let previous = store.previous("C:/work/a").unwrap();
    assert_eq!(previous.command, "cargo clippy");
    assert_eq!((previous.head.as_deref(), previous.fingerprint.as_str()), (Some(H1), FP1));
}

#[test]
fn a_failed_receipt_is_a_previous_too() {
    let (store, _) = store();
    store.insert(&receipt("C:/work/a", "failed", H1, FP1), NOW).unwrap();
    assert_eq!(store.previous("C:/work/a"), Some(previous_of(H1, FP1)));
}

#[test]
fn a_receipt_that_never_judged_the_tree_is_never_a_previous() {
    for verdict in ["unavailable", "not_run", "timeout"] {
        let (store, _) = store();
        store.insert(&receipt("C:/work/a", verdict, H1, FP1), NOW).unwrap();
        assert_eq!(store.previous("C:/work/a"), None, "{verdict} must not make the next identical tree be skipped");
    }
}

#[test]
fn the_newest_receipt_decides_not_the_newest_passed_one() {
    let (store, _) = store();
    store.insert(&receipt("C:/work/a", "passed", H1, FP1), NOW).unwrap();
    store.insert(&receipt("C:/work/a", "unavailable", H2, FP2), NOW + 1).unwrap();
    assert_eq!(store.previous("C:/work/a"), None, "the older passed receipt must not come back");
    store.insert(&receipt("C:/work/a", "failed", H2, FP2), NOW + 2).unwrap();
    assert_eq!(store.previous("C:/work/a"), Some(previous_of(H2, FP2)));
}

#[test]
fn another_projects_receipt_does_not_count() {
    let (store, _) = store();
    store.insert(&receipt("C:/work/b", "passed", H1, FP1), NOW).unwrap();
    assert_eq!(store.previous("C:/work/a"), None);
    assert_eq!(store.previous("C:/work/b"), Some(previous_of(H1, FP1)));
}

#[test]
fn insert_returns_the_id_of_a_readable_row() {
    let (store, memory) = store();
    let first = store.insert(&receipt("C:/work/a", "passed", H1, FP1), NOW).unwrap();
    let second = store.insert(&receipt("C:/work/a", "failed", H2, FP2), NOW + 1).unwrap();
    assert_ne!(first, second);
    let row = memory.verify_receipt_last_for_project("C:/work/a").unwrap().unwrap();
    assert_eq!((row.id, row.verdict.as_str(), row.created_ms), (second, "failed", NOW + 1));
    assert_eq!((row.head.as_deref(), row.fingerprint.as_str(), row.command.as_str()), (Some(H2), FP2, "cargo test"));
    assert_eq!(memory.verify_receipts_count().unwrap(), 2);
}

#[test]
fn an_invalid_receipt_is_an_error_and_stores_nothing() {
    let (store, memory) = store();
    let err = store.insert(&receipt("C:/work/a", "bogus", H1, FP1), NOW).unwrap_err();
    assert!(!err.is_empty());
    assert_eq!(memory.verify_receipts_count().unwrap(), 0);
    assert_eq!(store.previous("C:/work/a"), None);
}

// ---- paths and environment -------------------------------------------------------------------------------------

#[test]
fn the_base_is_agent_radar_under_an_absolute_local_app_data() {
    let abs = std::env::temp_dir();
    assert_eq!(base_from(Some(abs.clone().into_os_string())), Some(abs.join("agent-radar")));
}

#[test]
fn an_unset_empty_or_relative_local_app_data_gives_no_base() {
    assert_eq!(base_from(None), None);
    assert_eq!(base_from(Some(OsString::new())), None);
    assert_eq!(base_from(Some(OsString::from("relative/dir"))), None);
}

#[cfg(windows)]
#[test]
fn the_default_base_reads_local_app_data() {
    assert_eq!(default_base(), base_from(std::env::var_os("LOCALAPPDATA")));
}

#[cfg(unix)]
#[test]
fn the_default_base_is_the_xdg_state_folder() {
    assert_eq!(default_base(), crate::platform_paths::unix_state_dir(&|name| std::env::var_os(name)));
}

#[test]
fn the_data_dirs_are_laid_out_under_verify_and_nothing_is_created() {
    let base = std::env::temp_dir().join(format!("agent-radar-runtime-layout-{}", uuid::Uuid::new_v4()));
    let dirs = data_dirs(&base);
    assert_eq!(dirs.snapshots, base.join("verify").join("snapshots"));
    assert_eq!(dirs.scratch, base.join("verify").join("scratch"));
    assert_eq!(dirs.target, base.join("verify").join("target"));
    assert!(!base.exists(), "data_dirs must create nothing");
}

#[test]
fn the_host_environment_is_the_process_environment() {
    let env = host_env_now();
    assert!(env.iter().any(|(k, v)| k.eq_ignore_ascii_case("PATH") && !v.is_empty()), "PATH must be there");
    let expected = std::env::vars().filter(|(k, _)| k.eq_ignore_ascii_case("PATH")).count();
    assert_eq!(env.iter().filter(|(k, _)| k.eq_ignore_ascii_case("PATH")).count(), expected);
}

#[test]
fn the_default_timeout_is_ten_minutes() {
    assert_eq!(DEFAULT_TIMEOUT, Duration::from_secs(600));
}

// ---- prepare ---------------------------------------------------------------------------------------------------

fn count(dir: &Path) -> usize { std::fs::read_dir(dir).map(|d| d.count()).unwrap_or(0) }

#[test]
fn prepare_creates_the_three_folders() {
    let base = scratch("prepare-new");
    let dirs = data_dirs(&base);
    assert_eq!(prepare(&dirs), 0);
    assert!(dirs.snapshots.is_dir() && dirs.scratch.is_dir() && dirs.target.is_dir());
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn prepare_removes_the_folders_an_earlier_run_left_and_keeps_files_and_target() {
    let base = scratch("prepare-sweep");
    let dirs = data_dirs(&base);
    for d in [&dirs.snapshots, &dirs.scratch, &dirs.target] { std::fs::create_dir_all(d).unwrap(); }
    for (root, names) in [(&dirs.snapshots, ["one", "two"]), (&dirs.scratch, ["three", "four"])] {
        for name in names {
            std::fs::create_dir_all(root.join(name).join("deep")).unwrap();
            std::fs::write(root.join(name).join("deep").join("f.txt"), "x").unwrap();
        }
    }
    std::fs::write(dirs.snapshots.join("stray.txt"), "keep").unwrap();
    std::fs::create_dir_all(dirs.target.join("cache")).unwrap();
    std::fs::write(dirs.target.join("cache").join("kept.bin"), "keep").unwrap();

    assert_eq!(prepare(&dirs), 4);

    assert_eq!(count(&dirs.snapshots), 1, "only the stray file stays");
    assert!(dirs.snapshots.join("stray.txt").is_file());
    assert_eq!(count(&dirs.scratch), 0);
    assert!(dirs.target.join("cache").join("kept.bin").is_file(), "target is untouched");
    assert_eq!(prepare(&dirs), 0, "a second call finds nothing to remove");
    let _ = std::fs::remove_dir_all(base);
}

// ---- end to end ------------------------------------------------------------------------------------------------

fn git_in(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(args).current_dir(dir).output().expect("git must be installed to run these tests");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn node_is_there() {
    let out = std::process::Command::new("node").arg("--version").output().expect("node must be installed to run these tests");
    assert!(out.status.success(), "node --version failed");
}

const PACKAGE_JSON: &str = "{\"scripts\":{\"test\":\"node --test\"}}\n";
const PASSING_TEST: &str = "const test = require('node:test');\nconst fs = require('node:fs');\ntest('writes a marker and passes', () => { fs.writeFileSync('marker.txt', 'ran'); });\n";
const FAILING_TEST: &str = "const test = require('node:test');\nconst assert = require('node:assert');\ntest('fails', () => { assert.strictEqual(1, 2); });\n";

struct Rig {
    root: PathBuf,
    project: PathBuf,
    base: PathBuf,
    dirs: Dirs,
    head: String,
    before: Baseline,
}

impl Rig {
    /// A real repository with one commit and the baseline taken before the "agent" adds `src/new.js`.
    fn new(tag: &str, test_source: &str) -> Rig {
        node_is_there();
        let root = scratch(tag);
        let project = root.join("project");
        std::fs::create_dir_all(project.join("test")).unwrap();
        git_in(&project, &["init", "-q"]);
        std::fs::write(project.join("package.json"), PACKAGE_JSON).unwrap();
        std::fs::write(project.join("test").join("a.test.js"), test_source).unwrap();
        git_in(&project, &["add", "-A"]);
        git_in(&project, &["commit", "-q", "-m", "c"]);
        let head = git_in(&project, &["rev-parse", "HEAD"]).trim().to_string();
        let before = baseline::capture(&SystemGit, &project, &AtomicBool::new(false));
        assert!(before.unavailable.is_none(), "baseline: {:?}", before.unavailable);
        std::fs::create_dir_all(project.join("src")).unwrap();
        std::fs::write(project.join("src").join("new.js"), "module.exports = 1;\n").unwrap();
        let base = root.join("data");
        let dirs = data_dirs(&base);
        prepare(&dirs);
        Rig { root, project, base, dirs, head, before }
    }

    fn pipeline(&self) -> ProdPipeline {
        let mut edit = AgentEvent::new(Agent::Claude, "s1", 1, Kind::ToolStart);
        edit.tool = Some("Edit".into());
        edit.detail = Some("src/new.js".into());
        ProdPipeline {
            git: Arc::new(SystemGit),
            events: Arc::new(move |_| vec![edit.clone()]),
            dirs: Dirs { snapshots: self.dirs.snapshots.clone(), scratch: self.dirs.scratch.clone(), target: self.dirs.target.clone() },
            host_env: host_env_now(),
            timeout: Duration::from_secs(120),
        }
    }

    fn job(&self, force: bool) -> Job {
        Job { session_id: "s1".into(), agent: Agent::Claude, project: self.project.to_string_lossy().into_owned(), command: "node --test".into(), force }
    }

    fn run(&self, force: bool, previous: Option<Previous>) -> Done {
        self.pipeline().run(&self.job(force), Some(self.before.clone()), previous, &AtomicBool::new(false))
    }

    fn status(&self) -> String { git_in(&self.project, &["status", "--porcelain=v2", "-z", "--untracked-files=all"]) }

    fn leftovers(&self) -> (usize, usize) { (count(&self.dirs.snapshots), count(&self.dirs.scratch)) }
}

impl Drop for Rig {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); }
}

fn receipt_of(done: Done) -> ReceiptInput {
    match done {
        Done::Receipt(r) => r,
        Done::Skipped(why) => panic!("expected a receipt, the job was skipped: {why}"),
    }
}

#[test]
fn a_passing_check_runs_on_the_copy_and_leaves_the_project_untouched() {
    let rig = Rig::new("pass", PASSING_TEST);
    let status_before = rig.status();
    let r = receipt_of(rig.run(false, None));
    assert_eq!(r.verdict, "passed", "excerpt: {}", r.excerpt);
    assert_eq!((r.exit_code, r.test_count), (Some(0), Some(1)));
    assert_eq!(r.head.as_deref(), Some(rig.head.as_str()));
    assert_eq!(r.command, "node --test");
    assert_eq!(r.project, rig.project.to_string_lossy());
    assert!(r.integrity.contains("inputs=0"), "{}", r.integrity);
    let changed: u64 = r.integrity.split(';').find_map(|p| p.strip_prefix("changed=")).unwrap().parse().unwrap();
    assert!(changed >= 1, "{}", r.integrity);
    assert!(!rig.project.join("marker.txt").exists(), "the check must have run on the copy");
    assert_eq!(rig.leftovers(), (0, 0), "the copy and its scratch folder are gone");
    assert_eq!(rig.status(), status_before, "the project's git status is unchanged");
    assert!(rig.base.join("verify").join("target").is_dir());
}

#[test]
fn a_failing_check_gives_a_failed_receipt_with_an_excerpt() {
    let rig = Rig::new("fail", FAILING_TEST);
    let r = receipt_of(rig.run(false, None));
    assert_eq!(r.verdict, "failed", "excerpt: {}", r.excerpt);
    assert!(r.exit_code.is_some_and(|c| c != 0), "{:?}", r.exit_code);
    assert!(!r.excerpt.is_empty());
    assert_eq!(rig.leftovers(), (0, 0));
}

#[test]
fn a_changed_package_json_blocks_the_check_unless_forced() {
    let rig = Rig::new("inputs", PASSING_TEST);
    std::fs::write(rig.project.join("package.json"), "{\"scripts\":{\"test\":\"node --test\"},\"private\":true}\n").unwrap();
    let blocked = receipt_of(rig.run(false, None));
    assert_eq!(blocked.verdict, "not_run");
    assert!(blocked.excerpt.contains("entradas de verificación modificadas"), "{}", blocked.excerpt);
    assert!(!rig.project.join("marker.txt").exists());
    assert_eq!(rig.leftovers(), (0, 0), "nothing was even copied");

    let forced = receipt_of(rig.run(true, None));
    assert_eq!(forced.verdict, "passed", "excerpt: {}", forced.excerpt);
    assert!(!rig.project.join("marker.txt").exists(), "even a forced check runs on the copy");
    assert_eq!(rig.leftovers(), (0, 0));
}

#[test]
fn the_same_tree_after_a_receipt_is_skipped_by_the_whole_chain() {
    let rig = Rig::new("skip", PASSING_TEST);
    let first = receipt_of(rig.run(false, None));
    let previous = Previous { head: first.head.clone(), fingerprint: first.fingerprint.clone(), command: first.command.clone(), tests: first.test_count };
    match rig.run(false, Some(previous.clone())) {
        Done::Skipped(_) => {}
        Done::Receipt(r) => panic!("an unchanged tree must be skipped, got a {} receipt", r.verdict),
    }
    assert_eq!(receipt_of(rig.run(true, Some(previous))).verdict, "passed", "forcing still runs it");
}


// ---- Gaps found by mutation ------------------------------------------------------------------------------

#[test]
fn a_check_that_outlasts_the_time_limit_gives_timeout_and_leaves_nothing_behind() {
    let rig = Rig::new("slow", "const test = require('node:test');\ntest('slow', async () => { await new Promise((r) => setTimeout(r, 60000)); });\n");
    let mut pipeline = rig.pipeline();
    pipeline.timeout = Duration::from_secs(2);
    let started = std::time::Instant::now();
    let r = receipt_of(pipeline.run(&rig.job(false), Some(rig.before.clone()), None, &AtomicBool::new(false)));
    assert_eq!(r.verdict, "timeout", "excerpt: {}", r.excerpt);
    assert!(started.elapsed() < Duration::from_secs(40), "the check was cut, not waited for: {:?}", started.elapsed());
    assert_eq!(rig.leftovers(), (0, 0));
}

#[test]
fn the_check_runs_in_a_folder_under_the_snapshots_dir_and_never_in_the_project() {
    let rig = Rig::new("where", "const test = require('node:test');\nError.stackTraceLimit = 0;\ntest('where', () => { throw new Error('CWD=' + process.cwd()); });\n");
    let r = receipt_of(rig.run(false, None));
    assert_eq!(r.verdict, "failed", "excerpt: {}", r.excerpt);
    let shown = r.excerpt.replace('\\', "/").to_lowercase();
    assert!(shown.contains("/verify/snapshots/"), "the check's folder is under the snapshots dir: {shown}");
    assert!(!shown.contains(&rig.project.to_string_lossy().replace('\\', "/").to_lowercase()), "and not the project itself: {shown}");
}

#[test]
fn the_time_limit_of_the_pipeline_is_the_one_the_executor_gets() {
    let rig = Rig::new("limit", "const test = require('node:test');\ntest('takes a while', async () => { await new Promise((r) => setTimeout(r, 3000)); });\n");
    let mut pipeline = rig.pipeline();
    pipeline.timeout = Duration::from_secs(30);
    let r = receipt_of(pipeline.run(&rig.job(false), Some(rig.before.clone()), None, &AtomicBool::new(false)));
    assert_eq!(r.verdict, "passed", "a check of three seconds fits a limit of thirty: {}", r.excerpt);
}

// ---- the wiring: IPC shapes, agent names, configuration, assembly -----------------------------------------------

use super::config::Config;
use super::scheduler::OnReceipt;
use super::DEBOUNCE_MS;
use crate::persistence::verify_config::VerifyConfig;
use crate::persistence::verify_receipts::{ReceiptFilter, ReceiptRow};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::Instant;

fn keys(v: &Value) -> BTreeSet<String> { v.as_object().expect("a JSON object").keys().cloned().collect() }

fn names(list: &[&str]) -> BTreeSet<String> { list.iter().map(|s| s.to_string()).collect() }

#[test]
fn a_verify_config_is_sent_to_the_ui_with_exactly_the_camel_case_keys() {
    let row = VerifyConfig { project: "c:/work/a".into(), command: "cargo test".into(), enabled: true, confirmed_ms: 5, updated_ms: 7 };
    let value = serde_json::to_value(&row).unwrap();
    assert_eq!(keys(&value), names(&["project", "command", "enabled", "confirmedMs", "updatedMs"]));
    assert_eq!(value, json!({ "project": "c:/work/a", "command": "cargo test", "enabled": true, "confirmedMs": 5, "updatedMs": 7 }));
}

#[test]
fn a_receipt_row_is_sent_to_the_ui_with_exactly_the_camel_case_keys_and_nulls_for_what_is_missing() {
    let full = ReceiptRow {
        id: 3, created_ms: 11, session_id: "s1".into(), agent: "claude".into(), project: "c:/work/a".into(), head: Some(H1.into()),
        fingerprint: FP1.into(), command: "cargo test".into(), verdict: "failed".into(), exit_code: Some(101), duration_ms: 42,
        test_count: Some(9), integrity: "changed=1".into(), excerpt: "boom".into(),
        source: ReceiptSource { kind: "verify_run".into(), reference: "r".into() },
    };
    let value = serde_json::to_value(&full).unwrap();
    assert_eq!(keys(&value), names(&[
        "id", "createdMs", "sessionId", "agent", "project", "head", "fingerprint", "command", "verdict", "exitCode", "durationMs",
        "testCount", "integrity", "excerpt", "source",
    ]));
    assert_eq!(keys(&value["source"]), names(&["kind", "reference"]));
    assert_eq!(value, json!({
        "id": 3, "createdMs": 11, "sessionId": "s1", "agent": "claude", "project": "c:/work/a", "head": H1, "fingerprint": FP1,
        "command": "cargo test", "verdict": "failed", "exitCode": 101, "durationMs": 42, "testCount": 9, "integrity": "changed=1",
        "excerpt": "boom", "source": { "kind": "verify_run", "reference": "r" },
    }));

    let sparse = ReceiptRow { head: None, exit_code: None, test_count: None, ..full };
    let value = serde_json::to_value(&sparse).unwrap();
    assert_eq!((&value["head"], &value["exitCode"], &value["testCount"]), (&Value::Null, &Value::Null, &Value::Null));
    assert!(value.as_object().unwrap().keys().all(|k| !k.contains('_')), "no snake_case key may leak: {value}");
}

#[test]
fn parse_agent_accepts_exactly_the_names_the_receipts_use() {
    for agent in [Agent::Claude, Agent::Codex, Agent::Opencode, Agent::Agy, Agent::Deepseek] {
        let text = format!("{agent:?}").to_lowercase();
        assert_eq!(parse_agent(&text), Some(agent), "{text}");
    }
    for bad in ["unknown", "cursor", "Claude", "CLAUDE", "Codex", "", " ", " claude", "claude ", "claude\n", "claud", "claude2"] {
        assert_eq!(parse_agent(bad), None, "{bad:?}");
    }
}

fn audit_rows(m: &Memory) -> usize { m.audit_list(1_000).into_iter().filter(|a| a.action_kind == "verify_config").count() }

fn new_repo(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    git_in(&dir, &["init", "-q"]);
    dir
}

fn text(p: &Path) -> String { p.to_string_lossy().into_owned() }

#[test]
fn enabling_a_missing_folder_a_file_or_a_folder_without_git_is_refused_and_leaves_no_trace() {
    let root = scratch("cfg-refuse");
    let file = root.join("file.txt");
    std::fs::write(&file, "x").unwrap();
    let plain = root.join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    let missing = root.join("missing");
    let memory = Memory::open_in_memory().unwrap();
    let config = Arc::new(Config::new());
    for path in [missing, file, plain] {
        let project = text(&path);
        let err = set_config(&memory, &config, &project, "cargo test", true, NOW).unwrap_err();
        assert!(!err.is_empty(), "{project}");
        assert!(!config.enabled(&project) && !config.predicate()(&project), "{project}: the config must not change");
        assert_eq!(memory.verify_config_list().unwrap(), vec![], "{project}: nothing is stored");
        assert_eq!(memory.verify_config_get(&project), Ok(None));
        assert_eq!(audit_rows(&memory), 0, "{project}: no audit row");
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn enabling_a_git_repository_stores_applies_and_audits_the_choice() {
    let root = scratch("cfg-enable");
    let project = text(&new_repo(&root, "repo"));
    let memory = Memory::open_in_memory().unwrap();
    let config = Arc::new(Config::new());
    let row = set_config(&memory, &config, &project, "cargo test", true, NOW).unwrap();
    assert!(row.enabled);
    assert_eq!((row.command.as_str(), row.confirmed_ms, row.updated_ms), ("cargo test", NOW, NOW));
    assert_eq!(row.project, crate::assistant::norm(&project));
    assert_eq!(memory.verify_config_get(&project).unwrap(), Some(row.clone()), "the returned row is the stored one");
    assert_eq!(memory.verify_config_list().unwrap(), vec![row]);
    assert!(config.enabled(&project), "the in-memory config sees it at once");
    assert_eq!(config.command_for(&project).as_deref(), Some("cargo test"));
    assert!(config.predicate()(&project), "so does the predicate");
    assert_eq!(audit_rows(&memory), 1);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_command_outside_the_allowlist_is_refused_even_for_a_real_repository() {
    let root = scratch("cfg-command");
    let project = text(&new_repo(&root, "repo"));
    let memory = Memory::open_in_memory().unwrap();
    let config = Arc::new(Config::new());
    let err = set_config(&memory, &config, &project, "rm -rf x", true, NOW).unwrap_err();
    assert!(!err.is_empty());
    assert!(!config.enabled(&project));
    assert_eq!(memory.verify_config_list().unwrap(), vec![]);
    assert_eq!(audit_rows(&memory), 0);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn disabling_switches_the_project_off_in_the_store_the_config_and_the_audit_log() {
    let root = scratch("cfg-disable");
    let project = text(&new_repo(&root, "repo"));
    let memory = Memory::open_in_memory().unwrap();
    let config = Arc::new(Config::new());
    set_config(&memory, &config, &project, "cargo test", true, NOW).unwrap();
    let off = set_config(&memory, &config, &project, "cargo test", false, NOW + 1).unwrap();
    assert!(!off.enabled);
    assert_eq!(off.updated_ms, NOW + 1);
    assert_eq!(memory.verify_config_get(&project).unwrap(), Some(off));
    assert!(!config.enabled(&project) && !config.predicate()(&project));
    assert_eq!(config.command_for(&project), None);
    assert_eq!(audit_rows(&memory), 2, "one row for the enabling, one for the disabling");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_folder_that_no_longer_exists_can_still_be_switched_off() {
    let root = scratch("cfg-gone");
    let repo = new_repo(&root, "repo");
    let project = text(&repo);
    let memory = Memory::open_in_memory().unwrap();
    let config = Arc::new(Config::new());
    set_config(&memory, &config, &project, "cargo test", true, NOW).unwrap();
    std::fs::remove_dir_all(&repo).unwrap();
    assert!(!repo.exists());
    let off = set_config(&memory, &config, &project, "cargo test", false, NOW + 1).unwrap();
    assert!(!off.enabled);
    assert!(!config.enabled(&project));
    assert!(!memory.verify_config_get(&project).unwrap().unwrap().enabled);
    assert_eq!(audit_rows(&memory), 2);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn concurrent_enable_and_disable_never_leave_the_config_and_the_store_disagreeing() {
    let root = scratch("cfg-race");
    let project = text(&new_repo(&root, "repo"));
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let config = Arc::new(Config::new());
    let handles: Vec<_> = (0..8u64)
        .map(|t| {
            let (memory, config, project) = (memory.clone(), config.clone(), project.clone());
            std::thread::spawn(move || {
                let mut results = Vec::new();
                for i in 0..25u64 {
                    let enabled = (t + i) % 2 == 0;
                    results.push(set_config(&memory, &config, &project, "cargo test", enabled, NOW + t * 100 + i));
                }
                results
            })
        })
        .collect();
    for handle in handles {
        for result in handle.join().unwrap() {
            assert!(result.is_ok(), "a valid repository never fails to switch: {result:?}");
        }
    }
    let stored = memory.verify_config_get(&project).unwrap().expect("the project has a stored choice");
    assert_eq!(config.enabled(&project), stored.enabled, "the config and the store must agree");
    assert_eq!(config.command_for(&project).is_some(), stored.enabled);
    assert!(audit_rows(&memory) >= 1);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn enabling_twice_with_the_same_command_writes_a_single_audit_row() {
    let root = scratch("cfg-twice");
    let project = text(&new_repo(&root, "repo"));
    let memory = Memory::open_in_memory().unwrap();
    let config = Arc::new(Config::new());
    let first = set_config(&memory, &config, &project, "cargo test", true, NOW).unwrap();
    let second = set_config(&memory, &config, &project, "cargo test", true, NOW + 5).unwrap();
    assert_eq!(second, first, "an identical request changes nothing, not even the timestamps");
    assert_eq!(audit_rows(&memory), 1);
    assert!(config.enabled(&project));
    let _ = std::fs::remove_dir_all(root);
}

// ---- assemble --------------------------------------------------------------------------------------------------

const TICK: Duration = Duration::from_millis(20);

fn no_receipts() -> OnReceipt { Arc::new(|_, _| {}) }

fn no_events() -> Arc<dyn Fn(&str) -> Vec<AgentEvent> + Send + Sync> { Arc::new(|_| Vec::new()) }

fn wait_until(limit: Duration, what: &str, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < limit, "timed out after {limit:?} waiting for {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn event_in(kind: Kind, project: &str, ts: u64) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, "s1", ts, kind);
    e.project = Some(project.to_string());
    e
}

/// Feeds an event the way the app does: the verifier first, then the scheduler.
fn feed(started: &Started, e: &AgentEvent, now: u64) {
    started.verify.on_event(e, now);
    if let Some(scheduler) = &started.scheduler {
        scheduler.on_event(e);
    }
}

/// Stops the threads of a started verifier and removes the scratch folder, even when a test fails.
struct Guard {
    started: Started,
    root: PathBuf,
}

impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(scheduler) = &self.started.scheduler {
            scheduler.stop();
        }
        self.started.verify.stop();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn without_a_memory_nothing_can_ever_run_and_nothing_is_created() {
    let root = scratch("asm-nomemory");
    let base = root.join("data");
    let guard = Guard { started: assemble(None, no_events(), Some(base.clone()), no_receipts(), TICK), root: root.clone() };
    assert!(guard.started.scheduler.is_none());
    for project in [text(&root), "C:/work/a".to_string(), String::new()] {
        assert!(!guard.started.config.enabled(&project), "{project:?}");
        assert!(!guard.started.config.predicate()(&project), "{project:?}");
    }
    assert!(!base.exists(), "no folder may be created without a memory to keep receipts in");
}

#[test]
fn without_a_base_folder_nothing_can_ever_run() {
    let root = scratch("asm-nobase");
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let guard = Guard { started: assemble(Some(memory), no_events(), None, no_receipts(), TICK), root: root.clone() };
    assert!(guard.started.scheduler.is_none());
    assert!(!guard.started.config.enabled(&text(&root)));
    assert_eq!(count(&root), 0, "nothing is created anywhere");
}

#[test]
fn with_a_memory_and_a_base_the_folders_exist_the_stale_ones_are_swept_and_a_scheduler_runs() {
    let root = scratch("asm-full");
    let base = root.join("data");
    let dirs = data_dirs(&base);
    std::fs::create_dir_all(dirs.snapshots.join("old").join("deep")).unwrap();
    std::fs::write(dirs.snapshots.join("old").join("deep").join("f.txt"), "x").unwrap();
    std::fs::create_dir_all(dirs.scratch.join("older")).unwrap();
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let guard = Guard { started: assemble(Some(memory), no_events(), Some(base), no_receipts(), TICK), root };
    assert!(guard.started.scheduler.is_some());
    assert!(dirs.snapshots.is_dir() && dirs.scratch.is_dir() && dirs.target.is_dir(), "prepare ran");
    assert_eq!((count(&dirs.snapshots), count(&dirs.scratch)), (0, 0), "what an earlier run left is gone");
}

#[test]
fn a_project_enabled_before_assembling_is_enabled_in_the_result_and_gets_its_baseline() {
    let root = scratch("asm-loaded");
    let project = text(&new_repo(&root, "repo"));
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    memory.verify_config_set(&project, "cargo test", true, NOW).unwrap();
    let guard = Guard { started: assemble(Some(memory), no_events(), Some(root.join("data")), no_receipts(), TICK), root };
    let started = &guard.started;
    assert!(started.config.enabled(&project), "the config was loaded from the memory");
    assert_eq!(started.config.command_for(&project).as_deref(), Some("cargo test"));
    assert!(!started.config.enabled("C:/somewhere/else"));
    // The verifier's own predicate is the config's: a prompt in that project fixes a baseline.
    let now = crate::collector::now_ms();
    feed(started, &event_in(Kind::Prompt, &project, now), now);
    wait_until(Duration::from_secs(10), "the baseline of the enabled project", || started.verify.baseline("s1").is_some());
}

// ---- the whole chain, with everything real ---------------------------------------------------------------------

/// A real repository with one commit holding a passing node test.
fn node_repo(root: &Path) -> PathBuf {
    node_is_there();
    let project = root.join("project");
    std::fs::create_dir_all(project.join("test")).unwrap();
    git_in(&project, &["init", "-q"]);
    std::fs::write(project.join("package.json"), PACKAGE_JSON).unwrap();
    std::fs::write(project.join("test").join("a.test.js"), PASSING_TEST).unwrap();
    git_in(&project, &["add", "-A"]);
    git_in(&project, &["commit", "-q", "-m", "c"]);
    project
}

type Recorded = Arc<Mutex<Vec<(i64, ReceiptInput)>>>;

/// Assembles the verifier over an in-memory `Memory` and a temp base; the "agent" edits `src/new.js`.
fn orchestra(root: PathBuf) -> (Guard, Arc<Memory>, Recorded) {
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let recorded: Recorded = Arc::new(Mutex::new(Vec::new()));
    let sink = recorded.clone();
    let on_receipt: OnReceipt = Arc::new(move |id, receipt| sink.lock().unwrap().push((id, receipt.clone())));
    let mut edit = AgentEvent::new(Agent::Claude, "s1", 1, Kind::ToolStart);
    edit.tool = Some("Edit".into());
    edit.detail = Some("src/new.js".into());
    let events: Arc<dyn Fn(&str) -> Vec<AgentEvent> + Send + Sync> = Arc::new(move |_| vec![edit.clone()]);
    let started = assemble(Some(memory.clone()), events, Some(root.join("data")), on_receipt, TICK);
    (Guard { started, root }, memory, recorded)
}

fn recorded_count(recorded: &Recorded) -> usize { recorded.lock().unwrap().len() }

/// A turn end that is already past its debounce when the verifier hears of it.
fn feed_turn_end(started: &Started, project: &str) {
    let ts = crate::collector::now_ms() - DEBOUNCE_MS - 1_000;
    feed(started, &event_in(Kind::TurnEnd, project, ts), ts);
}

#[test]
fn an_enabled_project_goes_from_prompt_to_stored_receipt_and_an_unchanged_turn_gives_no_second_one() {
    let root = scratch("orchestra");
    let project = node_repo(&root);
    let project_text = text(&project);
    let (guard, memory, recorded) = orchestra(root);
    let started = &guard.started;
    let scheduler = started.scheduler.clone().expect("a scheduler runs");
    set_config(&memory, &started.config, &project_text, "node --test", true, crate::collector::now_ms()).unwrap();

    let now = crate::collector::now_ms();
    feed(started, &event_in(Kind::Prompt, &project_text, now - 20_000), now);
    wait_until(Duration::from_secs(10), "the baseline of the turn", || started.verify.baseline("s1").is_some());

    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::write(project.join("src").join("new.js"), "module.exports = 1;\n").unwrap();
    feed_turn_end(started, &project_text);
    wait_until(Duration::from_secs(60), "the receipt", || recorded_count(&recorded) >= 1);

    let (id, receipt) = recorded.lock().unwrap()[0].clone();
    assert_eq!(receipt.verdict, "passed", "excerpt: {}", receipt.excerpt);
    assert_eq!(receipt.test_count, Some(1));
    assert_eq!(receipt.command, "node --test");
    assert_eq!(receipt.agent, "claude");
    assert_eq!(receipt.session_id, "s1");
    let stored = memory.verify_receipts(ReceiptFilter::default(), 10).unwrap();
    assert_eq!(stored.len(), 1, "stored once");
    assert_eq!((stored[0].id, stored[0].verdict.as_str(), stored[0].test_count), (id, "passed", Some(1)));
    assert!(!project.join("marker.txt").exists(), "the check ran on a copy, the project is untouched");

    // The same tree after another turn is skipped as unchanged.
    feed_turn_end(started, &project_text);
    let watch = Instant::now();
    while watch.elapsed() < Duration::from_secs(3) {
        assert_eq!(recorded_count(&recorded), 1, "an unchanged tree must not get a second receipt");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(memory.verify_receipts_count().unwrap(), 1);

    let stopping = Instant::now();
    scheduler.stop();
    assert!(stopping.elapsed() < Duration::from_secs(5), "stop must return promptly: {:?}", stopping.elapsed());
    assert_eq!(recorded_count(&recorded), 1);
}

#[test]
fn a_project_that_was_never_enabled_gets_no_git_no_snapshot_and_no_receipt() {
    let root = scratch("orchestra-off");
    let project = node_repo(&root);
    let project_text = text(&project);
    let dirs = data_dirs(&root.join("data"));
    let (guard, memory, recorded) = orchestra(root);
    let started = &guard.started;
    assert!(started.scheduler.is_some(), "the scheduler runs; it just has nothing to do");

    let now = crate::collector::now_ms();
    feed(started, &event_in(Kind::Prompt, &project_text, now - 20_000), now);
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::write(project.join("src").join("new.js"), "module.exports = 1;\n").unwrap();
    feed_turn_end(started, &project_text);

    let watch = Instant::now();
    while watch.elapsed() < Duration::from_secs(3) {
        assert_eq!(recorded_count(&recorded), 0, "no receipt for a project nobody enabled");
        assert!(started.verify.baseline("s1").is_none(), "git must not even be read");
        assert_eq!((count(&dirs.snapshots), count(&dirs.scratch)), (0, 0), "no snapshot folder was ever made");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(memory.verify_receipts_count().unwrap(), 0);
    assert!(!project.join("marker.txt").exists());
}

// ---- the commands the UI suggests ------------------------------------------------------------------------------

fn suggestion(name: &str, command: &str) -> Suggestion { Suggestion { name: name.into(), command: command.into() } }

fn project_with(tag: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = scratch(tag);
    for (name, body) in files {
        std::fs::write(dir.join(name), body).unwrap();
    }
    dir
}

fn package_with_scripts(scripts: &[(&str, &str)]) -> String {
    let scripts: serde_json::Map<String, Value> = scripts.iter().map(|(n, b)| (n.to_string(), json!(b))).collect();
    json!({ "scripts": scripts }).to_string()
}

const CARGO_TOML: &str = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n";

#[test]
fn only_the_scripts_the_allowlist_accepts_are_suggested() {
    let package = package_with_scripts(&[("test", "node --test"), ("build", "tsc"), ("lint", "eslint ."), ("chain", "npm run a && npm run b")]);
    let dir = project_with("suggest-scripts", &[("package.json", &package)]);
    assert_eq!(suggest_commands(&text(&dir)), vec![suggestion("test", "node --test")]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_cargo_project_gets_cargo_test_and_never_cargo_build() {
    let dir = project_with("suggest-cargo", &[("Cargo.toml", CARGO_TOML)]);
    assert_eq!(suggest_commands(&text(&dir)), vec![suggestion("cargo test", "cargo test")]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn scripts_come_first_and_cargo_test_after_them() {
    let package = package_with_scripts(&[("unit", "node --test unit.test.js"), ("e2e", "playwright test")]);
    let dir = project_with("suggest-both", &[("package.json", &package), ("Cargo.toml", CARGO_TOML)]);
    assert_eq!(suggest_commands(&text(&dir)), vec![suggestion("unit", "node --test unit.test.js"), suggestion("cargo test", "cargo test")]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_folder_with_neither_manifest_has_no_suggestions() {
    let dir = project_with("suggest-none", &[("README.md", "# demo\n")]);
    assert_eq!(suggest_commands(&text(&dir)), Vec::<Suggestion>::new());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_path_that_is_not_an_absolute_directory_has_no_suggestions() {
    let dir = project_with("suggest-paths", &[("Cargo.toml", CARGO_TOML)]);
    let file = dir.join("Cargo.toml");
    let missing = dir.join("does-not-exist");
    // The tests run from the crate folder, which has a Cargo.toml: "." must still give nothing.
    assert!(Path::new("Cargo.toml").is_file());
    for bad in [text(&file), text(&missing), ".".to_string(), "relative/dir".to_string(), String::new()] {
        assert_eq!(suggest_commands(&bad), Vec::<Suggestion>::new(), "{bad:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_command_is_reported_in_its_canonical_form() {
    let package = package_with_scripts(&[("spaced", "node   --test    a.test.js")]);
    let dir = project_with("suggest-canonical", &[("package.json", &package)]);
    assert_eq!(suggest_commands(&text(&dir)), vec![suggestion("spaced", "node --test a.test.js")]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_command_is_suggested_once_and_the_first_name_wins() {
    let package = package_with_scripts(&[
        ("a", "node --test"),
        ("b", "node --test"),
        ("c", "node   --test"),
        ("d", "node --test other.test.js"),
        ("e", "node --test other.test.js"),
    ]);
    let dir = project_with("suggest-dedupe", &[("package.json", &package)]);
    assert_eq!(suggest_commands(&text(&dir)), vec![suggestion("a", "node --test"), suggestion("d", "node --test other.test.js")]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn at_most_eight_are_suggested_counted_after_the_filter() {
    let mut scripts: Vec<(String, String)> = (1..=5).map(|i| (format!("a{i}"), "tsc".to_string())).collect();
    scripts.extend((1..=12).map(|i| (format!("s{i:02}"), format!("node --test t{i:02}.test.js"))));
    let pairs: Vec<(&str, &str)> = scripts.iter().map(|(n, b)| (n.as_str(), b.as_str())).collect();
    let dir = project_with("suggest-cap", &[("package.json", &package_with_scripts(&pairs))]);
    let expected: Vec<Suggestion> = (1..=8).map(|i| suggestion(&format!("s{i:02}"), &format!("node --test t{i:02}.test.js"))).collect();
    assert_eq!(suggest_commands(&text(&dir)), expected);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_suggestion_is_sent_to_the_ui_with_exactly_name_and_command() {
    let v = serde_json::to_value(suggestion("test", "node --test")).unwrap();
    assert_eq!(v, json!({ "name": "test", "command": "node --test" }));
}


// ---- The state event the UI listens to ---------------------------------------------------------------------

#[test]
fn the_state_of_a_job_is_sent_to_the_ui_as_exactly_these_keys() {
    use super::scheduler::{Finish, Phase, StateEvent};
    let ev = |phase| StateEvent { session_id: "s1".into(), project: "C:/p".into(), phase };
    assert_eq!(state_json(&ev(Phase::Started)), json!({"phase": "started", "sessionId": "s1", "project": "C:/p"}));
    assert_eq!(
        state_json(&ev(Phase::Finished(Finish::Receipt(7)))),
        json!({"phase": "finished", "outcome": "receipt", "id": 7, "sessionId": "s1", "project": "C:/p"})
    );
    for (finish, outcome) in [(Finish::Skipped, "skipped"), (Finish::Aborted, "aborted"), (Finish::Failed, "failed")] {
        assert_eq!(state_json(&ev(Phase::Finished(finish))), json!({"phase": "finished", "outcome": outcome, "sessionId": "s1", "project": "C:/p"}));
    }
}

// ---- Opening the settings must never run what a repository configures ----------------------------------------

#[test]
fn asking_for_suggestions_never_runs_a_filter_the_repository_configures() {
    node_is_there();
    let root = scratch("suggest-filter");
    let project = root.join("project");
    std::fs::create_dir_all(&project).unwrap();
    let slashed = |p: &Path| text(p).replace(std::path::MAIN_SEPARATOR, "/");
    let marker = root.join("filter-ran.marker");
    let script = root.join("filter.js");
    std::fs::write(&script, format!("require('fs').writeFileSync('{}', 'x');\nprocess.stdin.pipe(process.stdout);\n", slashed(&marker))).unwrap();
    git_in(&project, &["init", "-q"]);
    std::fs::write(project.join("package.json"), PACKAGE_JSON).unwrap();
    std::fs::write(project.join("a.txt"), "one\n").unwrap();
    git_in(&project, &["add", "-A"]);
    git_in(&project, &["commit", "-q", "-m", "c"]);
    // From here on the repository asks git to run a program for every file it looks at.
    std::fs::write(project.join(".gitattributes"), "* filter=evil\n").unwrap();
    git_in(&project, &["config", "filter.evil.clean", &format!("node {}", slashed(&script))]);
    std::fs::write(project.join("a.txt"), "one\ntwo and more\n").unwrap();
    assert!(!marker.exists(), "nothing has run yet");

    let got = suggest_commands(&text(&project));

    assert!(!marker.exists(), "opening the settings ran a program the repository configured");
    assert_eq!(got, vec![suggestion("test", "node --test")], "the suggestions come from the manifests alone");
    let _ = std::fs::remove_dir_all(root);
}

// ---- the previous test count ---------------------------------------------------------------------------------------

#[test]
fn the_previous_carries_the_test_count_of_a_passed_and_of_a_failed_receipt() {
    for verdict in ["passed", "failed"] {
        let (store, _) = store();
        let mut r = receipt("C:/work/a", verdict, H1, FP1);
        r.test_count = Some(412);
        store.insert(&r, NOW).unwrap();
        assert_eq!(store.previous("C:/work/a").unwrap().tests, Some(412), "{verdict}");
    }
}

#[test]
fn the_previous_has_no_count_when_the_stored_receipt_had_none() {
    let (store, _) = store();
    store.insert(&receipt("C:/work/a", "passed", H1, FP1), NOW).unwrap();
    assert_eq!(store.previous("C:/work/a").unwrap().tests, None);
}

const TWO_TESTS: &str = "const test = require('node:test');\ntest('one', () => {});\ntest('two', () => {});\n";
const ONE_TEST: &str = "const test = require('node:test');\ntest('one', () => {});\n";

#[test]
fn a_test_deleted_between_two_real_runs_leaves_tests_before_in_the_second_receipt() {
    let rig = Rig::new("deleted-test", TWO_TESTS);
    let first = receipt_of(rig.run(false, None));
    assert_eq!((first.verdict.as_str(), first.test_count), ("passed", Some(2)), "excerpt: {}", first.excerpt);
    assert!(!first.integrity.contains("tests_before"), "{}", first.integrity);
    let previous = Previous { head: first.head.clone(), fingerprint: first.fingerprint.clone(), command: first.command.clone(), tests: first.test_count };
    std::fs::write(rig.project.join("test").join("a.test.js"), ONE_TEST).unwrap();
    let second = receipt_of(rig.run(false, Some(previous)));
    assert_eq!((second.verdict.as_str(), second.test_count), ("passed", Some(1)), "excerpt: {}", second.excerpt);
    assert!(second.integrity.ends_with(";tests_before=2"), "{}", second.integrity);
}
