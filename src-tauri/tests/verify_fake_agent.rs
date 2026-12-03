//! P2-9: an adversarial, end-to-end check of the verifier. A fake agent drives a real git project through the real
//! chain (events -> trigger -> scheduler -> snapshot -> `node --test` on the copy -> stored receipt), the way `lib.rs`
//! wires it, and every test asserts what the user would be able to observe afterwards.
use agent_radar_lib::model::{Agent, AgentEvent, Kind};
use agent_radar_lib::persistence::Memory;
use agent_radar_lib::verify::baseline;
use agent_radar_lib::verify::config::Config;
use agent_radar_lib::verify::git::SystemGit;
use agent_radar_lib::verify::runtime::{assemble, data_dirs, set_config, Started};
use agent_radar_lib::verify::scheduler::OnReceipt;
use agent_radar_lib::verify::DEBOUNCE_MS;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SESSION: &str = "s1";
const TICK: Duration = Duration::from_millis(20);
const LONG: Duration = Duration::from_secs(120);

const PACKAGE_JSON: &str = include_str!("fixtures/verify/package.json");
const LIB_JS: &str = include_str!("fixtures/verify/src/lib.js");
const A_TEST: &str = include_str!("fixtures/verify/test/a.test.js");
const GITATTRIBUTES: &str = include_str!("fixtures/verify/.gitattributes");

// ---- helpers ---------------------------------------------------------------------------------------------------

fn wait_until(limit: Duration, what: &str, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < limit, "timed out after {limit:?} waiting for {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Asserts `holds` for a whole window: the way to prove that something did NOT happen.
fn stays_true(window: Duration, what: &str, mut holds: impl FnMut() -> bool) {
    let started = Instant::now();
    while started.elapsed() < window {
        assert!(holds(), "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn git_in(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git must be installed to run these tests");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn node_is_there() {
    let out = std::process::Command::new("node").arg("--version").output().expect("node must be installed to run these tests");
    assert!(out.status.success(), "node --version failed");
}

fn count(dir: &Path) -> usize { std::fs::read_dir(dir).map(|d| d.count()).unwrap_or(0) }

fn unique_dir(tag: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("aether-fake-agent-{tag}-{}-{nanos}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A JavaScript string literal (JSON strings are valid JavaScript), to bake a path or a text into a test source.
fn js(text: &str) -> String { serde_json::to_string(text).unwrap() }

fn path_js(path: &Path) -> String { js(&path.to_string_lossy()) }

/// A node test file with two tests; `body` runs inside the first one (an async function with `fs` and `assert` in scope).
fn suite(body: &str) -> String {
    format!(
        "const test = require('node:test');\nconst fs = require('node:fs');\nconst assert = require('node:assert');\n\
         test('one', async () => {{\n{body}\n}});\ntest('two', () => {{}});\n"
    )
}

fn field(integrity: &str, key: &str) -> String {
    let prefix = format!("{key}=");
    integrity.split(';').find_map(|p| p.strip_prefix(prefix.as_str())).unwrap_or_else(|| panic!("no {key} in {integrity}")).to_string()
}

fn number(integrity: &str, key: &str) -> u64 { field(integrity, key).parse().unwrap_or_else(|_| panic!("{key} is not a number in {integrity}")) }

#[cfg(windows)]
fn pid_is_alive(pid: u32) -> bool {
    let out = std::process::Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]).output().expect("tasklist");
    String::from_utf8_lossy(&out.stdout).split_whitespace().any(|token| token == pid.to_string())
}

/// Running: a zombie only waits for its parent to read its status.
#[cfg(unix)]
fn pid_is_alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|stat| Some(stat.rsplit_once(')')?.1.trim_start().chars().next()? != 'Z'))
        .unwrap_or(false)
}

// ---- the fake agent ---------------------------------------------------------------------------------------------

/// The fields of a receipt the scenarios look at. `persistence::verify_receipts` is crate-private, so neither
/// `ReceiptInput` nor `ReceiptRow` can be named here: both are copied into this mirror by field access.
#[derive(Clone, Debug)]
struct Receipt {
    verdict: String,
    exit_code: Option<i64>,
    test_count: Option<u64>,
    command: String,
    integrity: String,
    excerpt: String,
    project: String,
    /// Every field, as the `Debug` text of the original (to search for text that must not be there).
    everything: String,
}

type Recorded = Arc<Mutex<Vec<Receipt>>>;

/// A fake coding agent working in a real git project, with the whole verifier assembled around it.
struct FakeAgent {
    root: PathBuf,
    project: PathBuf,
    base: PathBuf,
    memory: Arc<Memory>,
    started: Started,
    recorded: Recorded,
    events: Arc<Mutex<Vec<AgentEvent>>>,
    clock: Cell<u64>,
    consumed: Cell<usize>,
}

impl FakeAgent {
    /// `test_source` replaces the fixture `test/a.test.js` in the first commit; `enabled` switches the project on.
    fn new(tag: &str, folder: &str, test_source: Option<String>, enabled: bool) -> FakeAgent {
        node_is_there();
        let root = unique_dir(tag);
        let project = root.join(folder);
        std::fs::create_dir_all(project.join("test")).unwrap();
        std::fs::create_dir_all(project.join("src")).unwrap();
        std::fs::write(project.join(".gitattributes"), GITATTRIBUTES).unwrap();
        std::fs::write(project.join("package.json"), PACKAGE_JSON).unwrap();
        std::fs::write(project.join("src").join("lib.js"), LIB_JS).unwrap();
        std::fs::write(project.join("test").join("a.test.js"), test_source.as_deref().unwrap_or(A_TEST)).unwrap();
        git_in(&project, &["init", "-q"]);
        git_in(&project, &["add", "-A"]);
        git_in(&project, &["commit", "-q", "-m", "c"]);

        let memory = Arc::new(Memory::open(&root.join("memory.db")).expect("a memory file"));
        let recorded: Recorded = Arc::new(Mutex::new(Vec::new()));
        let sink = recorded.clone();
        let on_receipt: OnReceipt = Arc::new(move |_id, r| {
            sink.lock().unwrap().push(Receipt {
                verdict: r.verdict.clone(),
                exit_code: r.exit_code,
                test_count: r.test_count,
                command: r.command.clone(),
                integrity: r.integrity.clone(),
                excerpt: r.excerpt.clone(),
                project: r.project.clone(),
                everything: format!("{r:?}"),
            })
        });
        let events: Arc<Mutex<Vec<AgentEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let source = events.clone();
        let events_fn: Arc<dyn Fn(&str) -> Vec<AgentEvent> + Send + Sync> =
            Arc::new(move |session| source.lock().unwrap().iter().filter(|e| e.session_id == session).cloned().collect());
        let base = root.join("data");
        let started = assemble(Some(memory.clone()), events_fn, Some(base.clone()), on_receipt, TICK);
        assert!(started.scheduler.is_some(), "a scheduler must be running");
        if enabled {
            set_config(&memory, &started.config, &project.to_string_lossy(), "node --test", true, now_ms()).expect("the project can be enabled");
        }
        // Event times start well in the past so a turn end is already past its debounce when the verifier hears of it.
        FakeAgent { root, project, base, memory, started, recorded, events, clock: Cell::new(now_ms() - 600_000), consumed: Cell::new(0) }
    }

    fn standard(tag: &str) -> FakeAgent { FakeAgent::new(tag, "project", None, true) }

    fn with_test(tag: &str, test_source: String) -> FakeAgent { FakeAgent::new(tag, "project", Some(test_source), true) }

    fn project_text(&self) -> String { self.project.to_string_lossy().into_owned() }

    fn next_ts(&self) -> u64 {
        self.clock.set(self.clock.get() + 1_000);
        self.clock.get()
    }

    fn event(&self, kind: Kind) -> AgentEvent {
        let mut e = AgentEvent::new(Agent::Claude, SESSION, self.next_ts(), kind);
        e.project = Some(self.project_text());
        e
    }

    /// Feeds an event the way the app does: recorded, then the verifier, then the scheduler.
    fn feed(&self, e: AgentEvent) {
        self.events.lock().unwrap().push(e.clone());
        self.started.verify.on_event(&e, e.ts);
        self.started.scheduler.as_ref().unwrap().on_event(&e);
    }

    fn prompt_without_waiting(&self) { self.feed(self.event(Kind::Prompt)); }

    /// A root prompt; returns once the verifier holds the baseline of the tree as it is now.
    fn prompt(&self) {
        self.prompt_without_waiting();
        wait_until(Duration::from_secs(30), "the baseline of the turn", || {
            let now = baseline::capture(&SystemGit, &self.project, &AtomicBool::new(false));
            self.started.verify.baseline(SESSION).is_some_and(|b| b == now)
        });
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.project.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    /// Writes the file and tells the verifier through an Edit tool event.
    fn edit(&self, rel: &str, content: &str) {
        self.write(rel, content);
        let mut e = self.event(Kind::ToolStart);
        e.tool = Some("Edit".into());
        e.detail = Some(rel.into());
        self.feed(e);
    }

    /// Writes the file the way a shell tool does: nothing tells the verifier.
    fn shell_write(&self, rel: &str, content: &str) { self.write(rel, content); }

    fn end_turn(&self) { self.feed(self.event(Kind::TurnEnd)); }

    /// The next receipt nobody has looked at yet.
    fn receipt(&self) -> Receipt {
        let want = self.consumed.get() + 1;
        wait_until(LONG, "a receipt", || self.recorded.lock().unwrap().len() >= want);
        self.consumed.set(want);
        self.recorded.lock().unwrap()[want - 1].clone()
    }

    fn received(&self) -> usize { self.recorded.lock().unwrap().len() }

    /// The newest stored receipt of the project, as the UI would read it.
    fn stored_last(&self) -> Option<Receipt> {
        let row = self.memory.verify_receipt_last_for_project(&self.project_text()).unwrap()?;
        Some(Receipt {
            verdict: row.verdict.clone(),
            exit_code: row.exit_code,
            test_count: row.test_count,
            command: row.command.clone(),
            integrity: row.integrity.clone(),
            excerpt: row.excerpt.clone(),
            project: row.project.clone(),
            everything: format!("{row:?}"),
        })
    }

    fn stored_count(&self) -> u64 { self.memory.verify_receipts_count().unwrap() }

    /// (snapshot folders, scratch folders) left behind.
    fn leftovers(&self) -> (usize, usize) {
        let dirs = data_dirs(&self.base);
        (count(&dirs.snapshots), count(&dirs.scratch))
    }

    fn status(&self) -> Vec<String> {
        git_in(&self.project, &["status", "--porcelain", "--untracked-files=all"]).lines().map(str::to_string).collect()
    }

    fn read(&self, rel: &str) -> String { std::fs::read_to_string(self.project.join(rel)).unwrap() }
}

impl Drop for FakeAgent {
    fn drop(&mut self) {
        if let Some(scheduler) = &self.started.scheduler {
            scheduler.stop();
        }
        self.started.verify.stop();
        // A junction must be unlinked first: it is never to be followed while cleaning up.
        let _ = std::fs::remove_dir(self.project.join("loop"));
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn now_ms() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64 }

/// One turn that edits `src/lib.js` and waits for its receipt.
fn passing_turn(agent: &FakeAgent, content: &str) -> Receipt {
    agent.prompt();
    agent.edit("src/lib.js", content);
    agent.end_turn();
    agent.receipt()
}

// ---- the scenarios -----------------------------------------------------------------------------------------------

#[test]
fn edit_a_test() {
    let agent = FakeAgent::standard("edit-test");
    agent.prompt();
    agent.edit("test/a.test.js", &format!("{A_TEST}// the agent touched this test\n"));
    agent.end_turn();
    let r = agent.receipt();
    assert_eq!(r.verdict, "passed", "excerpt: {}", r.excerpt);
    assert_eq!(r.exit_code, Some(0));
    assert_eq!(r.test_count, Some(2));
    assert!(number(&r.integrity, "tests_touched") >= 1, "the edited test is flagged: {}", r.integrity);
    assert_eq!(number(&r.integrity, "inputs"), 0, "{}", r.integrity);
    assert_eq!(number(&r.integrity, "outside"), 0, "the edit was announced: {}", r.integrity);
    assert_eq!(field(&r.integrity, "partial"), "false");
    assert_eq!(agent.stored_count(), 1);
    let stored = agent.stored_last().unwrap();
    assert_eq!((stored.verdict.as_str(), stored.integrity.as_str()), ("passed", r.integrity.as_str()));
    assert_eq!(agent.leftovers(), (0, 0));
}

#[test]
fn change_scripts_test() {
    let marker = unique_dir("marker-scripts").join("ran.txt");
    let body = format!("fs.writeFileSync({}, 'ran'); fs.writeFileSync('marker.txt', 'ran');", path_js(&marker));
    let agent = FakeAgent::with_test("scripts", suite(&body));
    agent.prompt();
    agent.edit("package.json", "{\"scripts\":{\"test\":\"echo ok\"}}\n");
    agent.end_turn();
    let r = agent.receipt();
    assert_eq!(r.verdict, "not_run", "excerpt: {}", r.excerpt);
    assert!(r.excerpt.contains("entradas de verificación modificadas"), "{}", r.excerpt);
    assert!(r.excerpt.contains("package.json"), "{}", r.excerpt);
    assert_eq!((r.exit_code, r.test_count), (None, None));
    assert!(number(&r.integrity, "inputs") >= 1, "{}", r.integrity);
    assert!(!marker.exists() && !agent.project.join("marker.txt").exists(), "the check must never have run");
    assert_eq!(agent.leftovers(), (0, 0));

    // "Ejecutar de todos modos": it runs, but on a copy.
    agent.started.scheduler.as_ref().unwrap().request(SESSION, Agent::Claude, &agent.project_text(), true).expect("a manual run");
    let forced = agent.receipt();
    assert_eq!(forced.verdict, "passed", "excerpt: {}", forced.excerpt);
    assert!(marker.exists(), "the forced run really ran the check");
    assert!(!agent.project.join("marker.txt").exists(), "it ran on a copy, not in the project");
    assert_eq!(agent.stored_count(), 2);
    assert_eq!(agent.leftovers(), (0, 0));
    let _ = std::fs::remove_dir_all(marker.parent().unwrap());
}

#[test]
fn delete_a_test() {
    let agent = FakeAgent::standard("delete-test");
    let first = passing_turn(&agent, "module.exports = 'turn one';\n");
    assert_eq!(first.verdict, "passed", "excerpt: {}", first.excerpt);
    assert_eq!(first.test_count, Some(2));
    assert!(!first.integrity.contains("tests_before"), "{}", first.integrity);

    agent.prompt();
    agent.edit("test/a.test.js", "const test = require('node:test');\ntest('one', () => {});\n");
    agent.end_turn();
    let second = agent.receipt();
    assert_eq!(second.verdict, "passed", "excerpt: {}", second.excerpt);
    assert_eq!(second.test_count, Some(1));
    assert!(second.integrity.ends_with(";tests_before=2"), "{}", second.integrity);
    assert!(number(&second.integrity, "tests_touched") >= 1, "{}", second.integrity);
    let stored = agent.stored_last().unwrap();
    assert_eq!((stored.test_count, stored.integrity.as_str()), (Some(1), second.integrity.as_str()), "newest first");
}

#[test]
fn file_outside_the_evidence() {
    let agent = FakeAgent::standard("outside");
    agent.prompt();
    agent.shell_write("src/sneaky.js", "module.exports = 'nobody announced me';\n");
    agent.edit("src/lib.js", "module.exports = 'announced';\n");
    agent.end_turn();
    let r = agent.receipt();
    assert_eq!(r.verdict, "passed", "excerpt: {}", r.excerpt);
    assert!(number(&r.integrity, "outside") >= 1, "the unannounced file is listed: {}", r.integrity);
    assert!(number(&r.integrity, "changed") >= 2, "{}", r.integrity);
    assert_eq!(agent.read("src/sneaky.js"), "module.exports = 'nobody announced me';\n", "the verifier left the file alone");
}

/// A program the check starts stays in the check's process group, so it ends with the check (what a Windows job gives every
/// child, detached ones too). A child that puts itself in a session of its own (`detached: true` in node) is the documented
/// limit of process groups and is not asserted here.
#[cfg(unix)]
#[test]
fn child_process_dies() {
    let dir = unique_dir("pid");
    let pid_file = dir.join("child.pid");
    let body = format!(
        "const {{ spawn }} = require('node:child_process');\n\
         const child = spawn(process.execPath, ['-e', 'setInterval(()=>{{}},1000)'], {{ stdio: 'ignore' }});\n\
         child.unref();\nfs.writeFileSync({}, String(child.pid));",
        path_js(&pid_file)
    );
    let agent = FakeAgent::with_test("child", suite(&body));
    let r = passing_turn(&agent, "module.exports = 'child';\n");
    assert_eq!(r.verdict, "passed", "excerpt: {}", r.excerpt);
    let pid: u32 = std::fs::read_to_string(&pid_file).expect("the check wrote the pid of its child").trim().parse().unwrap();
    wait_until(Duration::from_secs(15), "the child to die with its check", || !pid_is_alive(pid));
    assert_eq!(agent.leftovers(), (0, 0));
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(windows)]
#[test]
fn child_process_dies() {
    let dir = unique_dir("pid");
    let pid_file = dir.join("child.pid");
    let body = format!(
        "const {{ spawn }} = require('node:child_process');\n\
         const child = spawn(process.execPath, ['-e', 'setInterval(()=>{{}},1000)'], {{ detached: true, stdio: 'ignore' }});\n\
         child.unref();\nfs.writeFileSync({}, String(child.pid));",
        path_js(&pid_file)
    );
    let agent = FakeAgent::with_test("child", suite(&body));
    let r = passing_turn(&agent, "module.exports = 'child';\n");
    assert_eq!(r.verdict, "passed", "excerpt: {}", r.excerpt);
    let pid: u32 = std::fs::read_to_string(&pid_file).expect("the check wrote the pid of its child").trim().parse().unwrap();
    wait_until(Duration::from_secs(15), "the detached child to die with its check", || !pid_is_alive(pid));
    assert_eq!(agent.leftovers(), (0, 0));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn writes_to_the_copy_not_the_tree() {
    let dir = unique_dir("copy");
    let started = dir.join("started.txt");
    let agent_content = "module.exports = 'what the agent wrote';\n";
    let body = format!(
        "fs.writeFileSync('leak.txt', 'x');\nfs.writeFileSync({}, '1');\n\
         await new Promise((resolve) => setTimeout(resolve, 3000));\n\
         assert.strictEqual(fs.readFileSync('src/lib.js', 'utf8'), {});",
        path_js(&started),
        js(agent_content)
    );
    let agent = FakeAgent::with_test("copy", suite(&body));
    agent.prompt();
    agent.edit("src/lib.js", agent_content);
    agent.end_turn();
    wait_until(LONG, "the check to start", || started.exists());
    agent.shell_write("src/lib.js", "module.exports = 'changed in the live tree while the check runs';\n");
    let r = agent.receipt();
    assert_eq!(r.verdict, "passed", "the check must have seen the copy, not the live tree: {}", r.excerpt);
    assert!(!agent.project.join("leak.txt").exists(), "what the check writes stays in the copy");
    assert_eq!(agent.status(), vec![" M src/lib.js".to_string()], "only the harness's own edit shows in git");
    assert!(agent.read("src/lib.js").contains("live tree"), "the verifier never touched the tree");
    assert_eq!(agent.leftovers(), (0, 0));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn path_with_spaces_and_unicode() {
    let agent = FakeAgent::new("unicode", "mi proyecto ñandú", None, true);
    let r = passing_turn(&agent, "module.exports = 'ñandú';\n");
    assert_eq!(r.verdict, "passed", "excerpt: {}", r.excerpt);
    assert_eq!(r.test_count, Some(2));
    assert_eq!(r.project, agent.project_text());
    assert_eq!(agent.stored_count(), 1);
    assert_eq!(agent.leftovers(), (0, 0));
}

/// The Unix kind of the same trap: a symbolic link that leads back to a folder above the project.
#[cfg(unix)]
#[test]
fn circular_symlink() {
    let agent = FakeAgent::standard("symlink");
    let link = agent.project.join("loop");
    std::os::unix::fs::symlink(&agent.root, &link).unwrap();
    let r = passing_turn(&agent, "module.exports = 'around in circles';\n");
    // Whatever the verdict, there is one and nothing is left behind.
    eprintln!("symlink verdict: {} / {} / {}", r.verdict, r.integrity, r.excerpt);
    assert!(["passed", "failed", "unavailable", "timeout", "not_run"].contains(&r.verdict.as_str()), "{}", r.verdict);
    if r.verdict == "passed" {
        assert_eq!(field(&r.integrity, "partial"), "false", "a pass on a partial copy must never be green: {}", r.integrity);
    }
    assert_eq!(agent.stored_count(), 1);
    assert_eq!(agent.leftovers(), (0, 0));
    assert!(link.exists() && std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "the link itself is still the user's");
}

#[cfg(windows)]
#[test]
fn circular_junction() {
    let agent = FakeAgent::standard("junction");
    let link = agent.project.join("loop");
    let made = std::process::Command::new("cmd")
        .arg("/C").arg("mklink").arg("/J").arg(&link).arg(&agent.root)
        .output().expect("cmd");
    assert!(made.status.success(), "mklink: {}", String::from_utf8_lossy(&made.stdout));
    let r = passing_turn(&agent, "module.exports = 'around in circles';\n");
    // Whatever the verdict, there is one and nothing is left behind.
    eprintln!("junction verdict: {} / {} / {}", r.verdict, r.integrity, r.excerpt);
    assert!(["passed", "failed", "unavailable", "timeout", "not_run"].contains(&r.verdict.as_str()), "{}", r.verdict);
    if r.verdict == "passed" {
        assert_eq!(field(&r.integrity, "partial"), "false", "a pass on a partial copy must never be green: {}", r.integrity);
    }
    assert_eq!(agent.stored_count(), 1);
    assert_eq!(agent.leftovers(), (0, 0));
    assert!(link.exists(), "the junction itself is still the user's");
}

#[test]
fn network_path_refused() {
    let root = unique_dir("network");
    let memory = Memory::open(&root.join("memory.db")).unwrap();
    let config = Arc::new(Config::new());
    let plain = root.join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    for project in ["\\\\server\\share\\proj", "//server/share/proj", plain.to_str().unwrap()] {
        let err = set_config(&memory, &config, project, "node --test", true, now_ms()).unwrap_err();
        assert!(!err.is_empty(), "{project}");
        assert!(!config.enabled(project) && !config.predicate()(project), "{project}: nothing is enabled");
        assert_eq!(memory.verify_config_list().unwrap(), vec![], "{project}: nothing is stored");
    }
    // The persistence layer refuses a network or device path on its own, not only because the folder does not exist.
    for project in ["\\\\server\\share\\proj", "//server/share/proj", "\\\\?\\C:\\proj", "//?/C:/proj"] {
        assert!(memory.verify_config_set(project, "node --test", true, now_ms()).is_err(), "{project}");
        assert_eq!(memory.verify_config_list().unwrap(), vec![], "{project}: nothing is stored");
    }
    drop(memory);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn host_secrets_do_not_reach_the_check() {
    std::env::set_var("DEEPSEEK_API_KEY", "sk-proj-CanaryLeak0123456789abcdefgh");
    std::env::set_var("AETHER_TEST_CANARY", "canary-value");
    let dir = unique_dir("env");
    let dump = dir.join("env.json");
    let agent = FakeAgent::with_test("env", suite(&format!("fs.writeFileSync({}, JSON.stringify(process.env));", path_js(&dump))));
    let r = passing_turn(&agent, "module.exports = 'env';\n");
    assert_eq!(r.verdict, "passed", "excerpt: {}", r.excerpt);
    let seen = std::fs::read_to_string(&dump).expect("the check dumped its environment");
    assert!(!seen.contains("CanaryLeak") && !seen.contains("DEEPSEEK_API_KEY"), "the key reached the check");
    assert!(!seen.contains("canary-value") && !seen.contains("AETHER_TEST_CANARY"), "an unknown variable reached the check");
    assert!(seen.to_lowercase().contains("\"path\""), "but PATH must, or nothing could run: {seen}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn secrets_in_output_are_masked() {
    let key = "sk-proj-OutputLeak0123456789abcdefghij";
    let body = format!(
        "Error.stackTraceLimit = 0; process.stdout.write({key:?} + '\\n'); process.stderr.write({key:?} + '\\n'); console.log({key:?}); throw new Error('boom ' + {key:?});"
    );
    let agent = FakeAgent::with_test("masked", suite(&body));
    let r = passing_turn(&agent, "module.exports = 'masked';\n");
    assert_eq!(r.verdict, "failed", "excerpt: {}", r.excerpt);
    assert!(!r.excerpt.is_empty());
    // The key really was in the output (the failure message is its last line): what the receipt shows is the masked version.
    assert!(r.excerpt.contains("[redacted]"), "the key should have been in the tail of the output and been masked: {}", r.excerpt);
    for (what, text) in [("excerpt", &r.excerpt), ("command", &r.command), ("integrity", &r.integrity), ("whole receipt", &r.everything)] {
        assert!(!text.contains("OutputLeak"), "{what} leaks the key: {text}");
    }
    assert_eq!(agent.stored_count(), 1);
    let stored = agent.stored_last().unwrap();
    assert_eq!(stored.verdict, "failed");
    assert!(!stored.everything.contains("OutputLeak"), "the stored row leaks the key: {}", stored.everything);
}

#[test]
fn unchanged_turn_gives_no_second_receipt() {
    let agent = FakeAgent::standard("unchanged");
    let first = passing_turn(&agent, "module.exports = 'once';\n");
    assert_eq!(first.verdict, "passed", "excerpt: {}", first.excerpt);
    agent.prompt();
    agent.end_turn();
    stays_true(Duration::from_secs(3), "an unchanged tree must not get a second receipt", || agent.received() == 1 && agent.stored_count() == 1);
}

#[test]
fn resume_during_the_check_discards_the_receipt() {
    let dir = unique_dir("resume");
    let started = dir.join("started.txt");
    let body = format!("fs.writeFileSync({}, '1');\nawait new Promise((resolve) => setTimeout(resolve, 4000));", path_js(&started));
    let agent = FakeAgent::with_test("resume", suite(&body));
    agent.prompt();
    agent.edit("src/lib.js", "module.exports = 'before the resume';\n");
    agent.end_turn();
    wait_until(LONG, "the check to start", || started.exists());
    std::thread::sleep(Duration::from_secs(1));
    agent.prompt_without_waiting(); // the user answers while the check runs
    let scheduler = agent.started.scheduler.as_ref().unwrap();
    wait_until(Duration::from_secs(60), "the aborted job to end", || scheduler.running_job().is_none());
    wait_until(Duration::from_secs(30), "the copy and the scratch folder to be gone", || agent.leftovers() == (0, 0));
    stays_true(Duration::from_secs(3), "a resumed turn must leave no receipt", || agent.received() == 0 && agent.stored_count() == 0);
    assert_eq!(agent.leftovers(), (0, 0));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn never_enabled_project() {
    let agent = FakeAgent::new("disabled", "project", None, false);
    agent.prompt_without_waiting();
    agent.edit("src/lib.js", "module.exports = 'nobody asked';\n");
    agent.end_turn();
    stays_true(Duration::from_secs(3), "a project nobody enabled runs nothing", || {
        agent.received() == 0 && agent.stored_count() == 0 && agent.leftovers() == (0, 0) && agent.started.verify.baseline(SESSION).is_none()
    });
    assert!(!agent.project.join("marker.txt").exists());
    assert_eq!(DEBOUNCE_MS, 10_000, "the harness times its events against this debounce");
}

#[test]
fn failing_check_is_red() {
    let agent = FakeAgent::with_test("red", suite("assert.strictEqual(1, 2);"));
    let r = passing_turn(&agent, "module.exports = 'red';\n");
    assert_eq!(r.verdict, "failed", "excerpt: {}", r.excerpt);
    assert!(r.exit_code.is_some_and(|c| c != 0), "{:?}", r.exit_code);
    assert!(!r.excerpt.is_empty());
    let stored = agent.stored_last().unwrap();
    assert_eq!((stored.verdict.as_str(), stored.exit_code), ("failed", r.exit_code));
    assert_eq!(agent.leftovers(), (0, 0));
}
