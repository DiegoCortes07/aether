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

fn previous_of(head: &str, fingerprint: &str) -> Previous { Previous { head: Some(head.into()), fingerprint: fingerprint.into() } }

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

#[test]
fn the_default_base_reads_local_app_data() {
    assert_eq!(default_base(), base_from(std::env::var_os("LOCALAPPDATA")));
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
    let previous = Previous { head: first.head.clone(), fingerprint: first.fingerprint.clone() };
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
