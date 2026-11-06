//! The scheduler: the jobs run one at a time, a resumed session aborts and discards its job, and no lock is held while a
//! job runs. The clock is the `now_ms` argument; the pipeline and the store are fakes, `Verify` and `Config` are real.
use super::baseline_tests::FakeGit;
use super::config::Config;
use super::scheduler::*;
use super::worker::{Done, Job, Previous};
use super::*;
use crate::model::{Agent, Kind};
use crate::persistence::verify_config::VerifyConfig;
use crate::persistence::verify_receipts::{ReceiptInput, ReceiptPolicy, ReceiptSource};
use crate::persistence::Memory;
use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};

const T0: u64 = 10_000_000;
const PROJECT: &str = "C:/work/app";
const OTHER: &str = "C:/work/other";
const DISABLED: &str = "C:/work/disabled";
const COMMAND: &str = "cargo test -p app";
const LIMIT: Duration = Duration::from_secs(5);

// ---- helpers ---------------------------------------------------------------------------------------------------

fn config_of(projects: &[&str]) -> Arc<Config> {
    let config = Arc::new(Config::new());
    for p in projects {
        config.apply(&VerifyConfig { project: (*p).into(), command: COMMAND.into(), enabled: true, confirmed_ms: T0, updated_ms: T0 });
    }
    config
}

fn ev(session: &str, ts: u64, kind: Kind) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, session, ts, kind);
    e.project = Some(PROJECT.into());
    e
}

fn real_now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64
}

fn wait_for<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + LIMIT;
    loop {
        if let Some(v) = f() { return v; }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Joins a thread that must finish promptly; a lock held across a job would show up here as a timeout.
fn join_within<T>(handle: std::thread::JoinHandle<T>, what: &str) -> T {
    let deadline = Instant::now() + LIMIT;
    while !handle.is_finished() {
        assert!(Instant::now() < deadline, "{what} did not return in time");
        std::thread::sleep(Duration::from_millis(2));
    }
    handle.join().unwrap()
}

fn receipt(session: &str) -> ReceiptInput {
    ReceiptInput {
        session_id: session.into(),
        agent: "claude".into(),
        project: PROJECT.into(),
        head: None,
        fingerprint: "0123456789abcdef".into(),
        command: COMMAND.into(),
        verdict: "passed".into(),
        exit_code: Some(0),
        duration_ms: 10,
        test_count: Some(1),
        integrity: "tests_touched=0;inputs=0;outside=0;partial=false;changed=1".into(),
        excerpt: "ok".into(),
        source: ReceiptSource { kind: "verify_run".into(), reference: format!("run-{session}") },
    }
}

fn previous() -> Previous { Previous { head: Some("a".repeat(40)), fingerprint: "00ff".into(), command: COMMAND.into(), tests: None } }

type RunFn = Box<dyn Fn(&Job, Option<Baseline>, Option<Previous>, &AtomicBool) -> Done + Send + Sync>;

#[derive(Debug, Clone, PartialEq)]
struct Call {
    session: String,
    agent: Agent,
    project: String,
    command: String,
    force: bool,
    before: Option<Baseline>,
    previous: Option<Previous>,
}

struct FakePipeline {
    calls: Mutex<Vec<Call>>,
    run: RunFn,
}

impl Pipeline for FakePipeline {
    fn run(&self, job: &Job, before: Option<Baseline>, previous: Option<Previous>, stop: &AtomicBool) -> Done {
        lock(&self.calls).push(Call {
            session: job.session_id.clone(),
            agent: job.agent,
            project: job.project.clone(),
            command: job.command.clone(),
            force: job.force,
            before: before.clone(),
            previous: previous.clone(),
        });
        (self.run)(job, before, previous, stop)
    }
}

#[derive(Default)]
struct FakeStore {
    previous: Mutex<Option<Previous>>,
    asked: Mutex<Vec<String>>,
    inserted: Mutex<Vec<(ReceiptInput, u64)>>,
    fail: AtomicBool,
    /// Armed by a test: the next call panics, once.
    panic_previous: AtomicBool,
    panic_insert: AtomicBool,
}

impl Store for FakeStore {
    fn previous(&self, project: &str) -> Option<Previous> {
        if self.panic_previous.swap(false, Ordering::SeqCst) {
            panic!("the store blew up reading the previous receipt");
        }
        lock(&self.asked).push(project.to_string());
        lock(&self.previous).clone()
    }
    fn insert(&self, receipt: &ReceiptInput, now_ms: u64) -> Result<i64, String> {
        if self.panic_insert.swap(false, Ordering::SeqCst) {
            panic!("the store blew up inserting a receipt");
        }
        if self.fail.load(Ordering::SeqCst) {
            return Err("disco lleno".into());
        }
        let mut inserted = lock(&self.inserted);
        inserted.push((receipt.clone(), now_ms));
        Ok(100 + inserted.len() as i64)
    }
}

/// A real in-memory `Memory` behind the `Store`, as production has it.
struct MemoryStore(Arc<Memory>);

impl Store for MemoryStore {
    fn previous(&self, project: &str) -> Option<Previous> {
        let row = self.0.verify_receipt_last_for_project(project).ok().flatten()?;
        matches!(row.verdict.as_str(), "passed" | "failed").then(|| Previous { head: row.head, fingerprint: row.fingerprint, command: row.command, tests: row.test_count })
    }
    fn insert(&self, receipt: &ReceiptInput, now_ms: u64) -> Result<i64, String> {
        self.0.verify_receipt_insert(receipt, now_ms, ReceiptPolicy::default())
    }
}

/// Lets a test hold a job inside the pipeline and see how many are inside at once.
#[derive(Default)]
struct Blocker {
    release: AtomicBool,
    entered: AtomicBool,
    current: AtomicUsize,
    max: AtomicUsize,
    saw_stop: AtomicBool,
}

impl Blocker {
    fn released() -> Arc<Blocker> {
        let b = Arc::new(Blocker::default());
        b.release.store(true, Ordering::SeqCst);
        b
    }
}

/// Enters, waits until released or stopped (at most 10 s), then returns a receipt for the job's session.
fn blocking(b: Arc<Blocker>) -> RunFn {
    Box::new(move |job, _, _, stop| {
        let now = b.current.fetch_add(1, Ordering::SeqCst) + 1;
        b.max.fetch_max(now, Ordering::SeqCst);
        b.entered.store(true, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !b.release.load(Ordering::SeqCst) && !stop.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }
        b.saw_stop.store(stop.load(Ordering::SeqCst), Ordering::SeqCst);
        b.current.fetch_sub(1, Ordering::SeqCst);
        Done::Receipt(receipt(&job.session_id))
    })
}

fn passes() -> RunFn { Box::new(|job, _, _, _| Done::Receipt(receipt(&job.session_id))) }

fn skips() -> RunFn { Box::new(|_, _, _, _| Done::Skipped("nothing changed".into())) }

struct Rig {
    verify: Arc<Verify>,
    config: Arc<Config>,
    pipeline: Arc<FakePipeline>,
    store: Arc<FakeStore>,
    emitted: Arc<Mutex<Vec<(i64, ReceiptInput)>>>,
    /// Armed by a test: the next `OnReceipt` call panics, once, before it records anything.
    panic_on_receipt: Arc<AtomicBool>,
    sched: Arc<Scheduler>,
}

impl Drop for Rig {
    fn drop(&mut self) { self.sched.stop(); }
}

impl Rig {
    fn assemble(run: RunFn, config: Arc<Config>, enabled: Enabled, store: Arc<dyn Store>, fake: Arc<FakeStore>) -> Rig {
        let verify = Arc::new(Verify::new(enabled, Arc::new(FakeGit::with(b"? a.txt\0"))));
        let pipeline = Arc::new(FakePipeline { calls: Mutex::new(vec![]), run });
        let emitted = Arc::new(Mutex::new(Vec::new()));
        let sink = emitted.clone();
        let panic_on_receipt = Arc::new(AtomicBool::new(false));
        let armed = panic_on_receipt.clone();
        let on_receipt: OnReceipt = Arc::new(move |id, r| {
            if armed.swap(false, Ordering::SeqCst) {
                panic!("the callback blew up");
            }
            lock(&sink).push((id, r.clone()));
        });
        let sched = Scheduler::new(verify.clone(), config.clone(), pipeline.clone(), store, on_receipt);
        Rig { verify, config, pipeline, store: fake, emitted, panic_on_receipt, sched }
    }

    /// PROJECT and OTHER are enabled; the store is a fake.
    fn new(run: RunFn) -> Rig {
        let config = config_of(&[PROJECT, OTHER]);
        let fake = Arc::new(FakeStore::default());
        Rig::assemble(run, config.clone(), config.predicate(), fake.clone(), fake)
    }

    fn on_store(run: RunFn, store: Arc<dyn Store>) -> Rig {
        let config = config_of(&[PROJECT, OTHER]);
        Rig::assemble(run, config.clone(), config.predicate(), store, Arc::new(FakeStore::default()))
    }

    /// The root session ends a turn at `ts`; it is due `DEBOUNCE_MS` later.
    fn turn_end(&self, session: &str, ts: u64) { self.verify.on_event(&ev(session, ts, Kind::TurnEnd), ts); }

    /// A prompt, and the wait for the baseline that goes with it.
    fn prompt(&self, session: &str, ts: u64) -> Baseline {
        self.verify.on_event(&ev(session, ts, Kind::Prompt), ts);
        wait_for("the baseline", || self.verify.baseline(session))
    }

    fn calls(&self) -> Vec<Call> { lock(&self.pipeline.calls).clone() }
    fn sessions(&self) -> Vec<String> { self.calls().into_iter().map(|c| c.session).collect() }
    fn stored(&self) -> usize { lock(&self.store.inserted).len() }
    fn emitted(&self) -> usize { lock(&self.emitted).len() }

    /// A step on its own thread, for the tests that look at the scheduler while a job runs.
    fn step_in_thread(&self, now_ms: u64) -> std::thread::JoinHandle<usize> {
        let sched = self.sched.clone();
        std::thread::spawn(move || sched.step(now_ms))
    }
}

// ---- 1. nothing runs for a project that is not enabled ---------------------------------------------------------

#[test]
fn a_project_that_is_not_enabled_runs_nothing_and_never_reaches_the_pipeline() {
    let r = Rig::new(Box::new(|_, _, _, _| panic!("the pipeline must not be called")));
    let mut e = ev("s1", T0, Kind::TurnEnd);
    e.project = Some(DISABLED.into());
    r.verify.on_event(&e, T0);
    assert_eq!(r.sched.step(T0 + 10 * DEBOUNCE_MS), 0);
    assert!(r.calls().is_empty());
    assert_eq!((r.stored(), r.emitted()), (0, 0));
    assert_eq!(r.sched.running(), None);
}

#[test]
fn a_project_disabled_after_its_turn_ended_is_never_run() {
    let r = Rig::new(passes());
    r.turn_end("s1", T0);
    r.config.apply(&VerifyConfig { project: PROJECT.into(), command: COMMAND.into(), enabled: false, confirmed_ms: T0, updated_ms: T0 + 1 });
    assert_eq!(r.sched.step(T0 + DEBOUNCE_MS), 0);
    assert!(r.calls().is_empty());
    assert_eq!((r.stored(), r.emitted()), (0, 0));
}

#[test]
fn a_fire_without_a_confirmed_command_is_dropped_before_the_pipeline() {
    // The trigger's predicate says yes, but the config has no command for the project: the scheduler decides by the config.
    let config = config_of(&[]);
    let fake = Arc::new(FakeStore::default());
    let r = Rig::assemble(passes(), config, Arc::new(|_| true), fake.clone(), fake);
    r.turn_end("s1", T0);
    assert_eq!(r.sched.step(T0 + DEBOUNCE_MS), 0, "a dropped job is not a job that ran");
    assert!(r.calls().is_empty());
    assert_eq!((r.stored(), r.emitted()), (0, 0));
    assert!(lock(&r.store.asked).is_empty(), "no command, no work, not even the store is asked");
}

// ---- 2. an enabled project gets its job after the debounce -----------------------------------------------------

#[test]
fn a_turn_end_runs_after_the_debounce_with_the_command_the_baseline_and_the_previous_receipt() {
    let r = Rig::new(passes());
    *lock(&r.store.previous) = Some(previous());
    let baseline = r.prompt("s1", T0);
    r.turn_end("s1", T0 + 2_000);
    let due = T0 + 2_000 + DEBOUNCE_MS;
    assert_eq!(r.sched.step(due - 1), 0, "before the debounce nothing runs");
    assert!(r.calls().is_empty());
    assert_eq!(r.sched.step(due), 1);
    assert_eq!(
        r.calls(),
        vec![Call {
            session: "s1".into(),
            agent: Agent::Claude,
            project: PROJECT.into(),
            command: COMMAND.into(),
            force: false,
            before: Some(baseline),
            previous: Some(previous()),
        }]
    );
    assert_eq!(lock(&r.store.asked).as_slice(), &[PROJECT.to_string()], "the previous receipt is the project's");
    let inserted = lock(&r.store.inserted);
    assert_eq!(inserted.len(), 1);
    assert_eq!((inserted[0].0.session_id.as_str(), inserted[0].1), ("s1", due), "stored with the step's clock");
    let emitted = lock(&r.emitted);
    assert_eq!(emitted.len(), 1, "announced once");
    assert_eq!((emitted[0].0, emitted[0].1.session_id.as_str()), (101, "s1"), "with the id the store gave");
    drop((inserted, emitted));
    assert_eq!(r.sched.step(due + DEBOUNCE_MS), 0, "a fire runs once");
}

#[test]
fn without_a_previous_receipt_or_a_baseline_the_pipeline_gets_none() {
    let r = Rig::new(passes());
    r.turn_end("s1", T0);
    assert_eq!(r.sched.step(T0 + DEBOUNCE_MS), 1);
    let calls = r.calls();
    assert_eq!((calls[0].before.clone(), calls[0].previous.clone()), (None, None));
}

// ---- 3. never two at once --------------------------------------------------------------------------------------

#[test]
fn two_threads_stepping_never_run_two_jobs_and_the_second_returns_zero_at_once() {
    let b = Arc::new(Blocker::default());
    let r = Rig::new(blocking(b.clone()));
    r.turn_end("s1", T0);
    r.turn_end("s2", T0 + 1);
    let now = T0 + 1 + DEBOUNCE_MS;
    let first = r.step_in_thread(now);
    wait_for("the first job to start", || b.entered.load(Ordering::SeqCst).then_some(()));
    let second = r.step_in_thread(now);
    assert_eq!(join_within(second, "the second step"), 0, "someone is already stepping");
    assert_eq!(b.current.load(Ordering::SeqCst), 1);
    assert_eq!(r.sessions(), vec!["s1"], "the second step ran nothing");
    b.release.store(true, Ordering::SeqCst);
    assert_eq!(join_within(first, "the first step"), 2, "the first step drains the whole queue");
    assert_eq!(b.max.load(Ordering::SeqCst), 1);
    assert_eq!(r.sessions(), vec!["s1", "s2"]);
}

#[test]
fn queued_sessions_run_one_after_another_in_order_of_arrival() {
    let b = Blocker::released();
    let r = Rig::new(blocking(b.clone()));
    r.turn_end("s3", T0 + 20);
    r.turn_end("s1", T0);
    r.turn_end("s2", T0 + 10);
    assert_eq!(r.sched.step(T0 + 20 + DEBOUNCE_MS), 3);
    assert_eq!(r.sessions(), vec!["s1", "s2", "s3"], "oldest turn end first");
    assert_eq!(b.max.load(Ordering::SeqCst), 1);
    assert_eq!(r.stored(), 3);
}

#[test]
fn a_session_that_is_requested_and_fired_is_queued_once() {
    let r = Rig::new(passes());
    r.sched.request("s1", Agent::Claude, PROJECT, false).unwrap();
    r.sched.request("s1", Agent::Claude, PROJECT, false).unwrap();
    r.turn_end("s1", T0);
    assert_eq!(r.sched.step(T0 + DEBOUNCE_MS), 1);
    assert_eq!(r.sessions(), vec!["s1"]);
    assert_eq!(r.sched.step(T0 + 2 * DEBOUNCE_MS), 0, "nothing is left over");
}

// ---- 4. a resumed session aborts and discards ------------------------------------------------------------------

#[test]
fn a_root_session_that_resumes_aborts_its_running_job_and_the_receipt_is_discarded() {
    for kind in [Kind::Prompt, Kind::ToolStart, Kind::SubagentStart, Kind::PermissionRequest] {
        let b = Arc::new(Blocker::default());
        let r = Rig::new(blocking(b.clone()));
        r.turn_end("s1", T0);
        let step = r.step_in_thread(T0 + DEBOUNCE_MS);
        wait_for("the job to start", || b.entered.load(Ordering::SeqCst).then_some(()));
        assert!(!b.saw_stop.load(Ordering::SeqCst));
        r.sched.on_event(&ev("s1", T0 + DEBOUNCE_MS + 1, kind));
        join_within(step, "the aborted step");
        assert!(b.saw_stop.load(Ordering::SeqCst), "{kind:?}: the pipeline's stop flag was set");
        assert_eq!(r.stored(), 0, "{kind:?}: the receipt of an aborted job is not stored");
        assert_eq!(r.emitted(), 0, "{kind:?}: nor announced");
        assert_eq!(r.sched.running(), None, "{kind:?}");
    }
}

#[test]
fn trailing_events_of_the_finished_turn_do_not_abort_a_check() {
    let b = Arc::new(Blocker::default());
    let r = Rig::new(blocking(b.clone()));
    r.turn_end("s1", T0);
    let step = r.step_in_thread(T0 + DEBOUNCE_MS);
    wait_for("the job to start", || b.entered.load(Ordering::SeqCst).then_some(()));
    let later = T0 + DEBOUNCE_MS + 1;
    // Events that are not work of a new turn, even when they arrive after the turn end.
    for kind in [Kind::Message, Kind::ToolEnd, Kind::ModelCall, Kind::Observation, Kind::Error, Kind::SessionEnd] {
        r.sched.on_event(&ev("s1", later, kind));
    }
    // Work events stamped at or before the turn end belong to the verified turn itself.
    for kind in [Kind::Prompt, Kind::ToolStart, Kind::SubagentStart, Kind::PermissionRequest] {
        r.sched.on_event(&ev("s1", T0, kind));
        r.sched.on_event(&ev("s1", T0 - 1, kind));
    }
    assert_eq!(r.sched.running().as_deref(), Some("s1"));
    b.release.store(true, Ordering::SeqCst);
    assert_eq!(join_within(step, "the step"), 1);
    assert!(!b.saw_stop.load(Ordering::SeqCst), "none of those events aborts the job");
    assert_eq!((r.stored(), r.emitted()), (1, 1), "the receipt is stored and announced");
}

#[test]
fn a_manual_run_has_no_turn_end_so_any_later_work_event_aborts_it() {
    for kind in [Kind::Prompt, Kind::ToolStart, Kind::SubagentStart, Kind::PermissionRequest] {
        let b = Arc::new(Blocker::default());
        let r = Rig::new(blocking(b.clone()));
        r.sched.request("s1", Agent::Claude, PROJECT, false).unwrap();
        let step = r.step_in_thread(T0);
        wait_for("the job to start", || b.entered.load(Ordering::SeqCst).then_some(()));
        r.sched.on_event(&ev("s1", 1, kind));
        join_within(step, "the aborted step");
        assert!(b.saw_stop.load(Ordering::SeqCst), "{kind:?}: the pipeline's stop flag was set");
        assert_eq!((r.stored(), r.emitted()), (0, 0), "{kind:?}");
    }
}

#[test]
fn a_queued_job_is_dropped_only_by_work_after_its_turn_end() {
    let b = Arc::new(Blocker::default());
    let r = Rig::new(blocking(b.clone()));
    r.turn_end("s1", T0);
    r.turn_end("s2", T0 + 5);
    r.turn_end("s3", T0 + 6);
    let step = r.step_in_thread(T0 + 6 + DEBOUNCE_MS);
    wait_for("s1 to start", || b.entered.load(Ordering::SeqCst).then_some(()));
    let later = T0 + 6 + DEBOUNCE_MS;
    r.sched.on_event(&ev("s2", later, Kind::Message)); // not work: s2 keeps its job
    r.sched.on_event(&ev("s2", later, Kind::ToolEnd));
    r.sched.on_event(&ev("s2", T0 + 5, Kind::ToolStart)); // not after its turn end: s2 keeps its job
    r.sched.on_event(&ev("s3", T0 + 7, Kind::ToolStart)); // after its turn end: s3 loses its job
    b.release.store(true, Ordering::SeqCst);
    assert_eq!(join_within(step, "the step"), 2);
    assert_eq!(r.sessions(), vec!["s1", "s2"], "s3 never ran");
}

#[test]
fn a_resumed_session_loses_its_queued_job_and_the_others_keep_theirs() {
    let b = Arc::new(Blocker::default());
    let r = Rig::new(blocking(b.clone()));
    r.turn_end("s1", T0);
    r.turn_end("s2", T0 + 1);
    r.turn_end("s3", T0 + 2);
    let step = r.step_in_thread(T0 + 2 + DEBOUNCE_MS);
    wait_for("s1 to start", || b.entered.load(Ordering::SeqCst).then_some(()));
    r.sched.on_event(&ev("s2", T0 + 2 + DEBOUNCE_MS, Kind::Prompt)); // s2 is only queued
    b.release.store(true, Ordering::SeqCst);
    assert_eq!(join_within(step, "the step"), 2);
    assert_eq!(r.sessions(), vec!["s1", "s3"], "s2 never ran");
    assert_eq!(r.stored(), 2, "s1 and s3 were not resumed");
}

#[test]
fn sub_agents_turn_ends_and_other_sessions_do_not_abort_a_job() {
    let b = Arc::new(Blocker::default());
    let r = Rig::new(blocking(b.clone()));
    r.turn_end("s1", T0);
    let step = r.step_in_thread(T0 + DEBOUNCE_MS);
    wait_for("the job to start", || b.entered.load(Ordering::SeqCst).then_some(()));
    let later = T0 + DEBOUNCE_MS + 1;
    let mut child_of_s1 = ev("s1-child", later, Kind::Prompt);
    child_of_s1.parent_session_id = Some("s1".into());
    let mut tagged_s1 = ev("s1", later, Kind::ToolStart);
    tagged_s1.parent_session_id = Some("main".into());
    for e in [
        child_of_s1,
        tagged_s1,
        ev("s1", later, Kind::TurnEnd),
        ev("s2", later, Kind::Prompt),
        ev("s2", later, Kind::ToolStart),
    ] {
        r.sched.on_event(&e);
    }
    assert_eq!(r.sched.running().as_deref(), Some("s1"));
    b.release.store(true, Ordering::SeqCst);
    assert_eq!(join_within(step, "the step"), 1);
    assert!(!b.saw_stop.load(Ordering::SeqCst), "none of those events aborts the job");
    assert_eq!((r.stored(), r.emitted()), (1, 1));
}

// ---- 5. what a job can end in ----------------------------------------------------------------------------------

#[test]
fn a_skipped_job_counts_as_run_but_stores_and_announces_nothing() {
    let r = Rig::new(skips());
    r.turn_end("s1", T0);
    assert_eq!(r.sched.step(T0 + DEBOUNCE_MS), 1);
    assert_eq!(r.sessions(), vec!["s1"]);
    assert_eq!((r.stored(), r.emitted()), (0, 0));
}

#[test]
fn a_receipt_that_cannot_be_stored_is_not_announced_and_the_next_job_still_runs() {
    let r = Rig::new(passes());
    r.store.fail.store(true, Ordering::SeqCst);
    r.turn_end("s1", T0);
    r.turn_end("s2", T0 + 1);
    assert_eq!(r.sched.step(T0 + 1 + DEBOUNCE_MS), 2);
    assert_eq!(r.sessions(), vec!["s1", "s2"]);
    assert_eq!((r.stored(), r.emitted()), (0, 0));
    r.store.fail.store(false, Ordering::SeqCst);
    r.turn_end("s3", T0 + 2 * DEBOUNCE_MS);
    assert_eq!(r.sched.step(T0 + 3 * DEBOUNCE_MS), 1, "the scheduler is still working");
    assert_eq!((r.stored(), r.emitted()), (1, 1));
}

#[test]
fn a_panicking_pipeline_costs_that_job_only() {
    let r = Rig::new(Box::new(|job, _, _, _| {
        if job.session_id == "s1" { panic!("the pipeline blew up") }
        Done::Receipt(receipt(&job.session_id))
    }));
    r.turn_end("s1", T0);
    r.turn_end("s2", T0 + 1);
    assert_eq!(r.sched.step(T0 + 1 + DEBOUNCE_MS), 2, "the job that panicked ran, and the next one too");
    assert_eq!(r.sessions(), vec!["s1", "s2"]);
    assert_eq!(r.stored(), 1);
    assert_eq!(lock(&r.store.inserted)[0].0.session_id, "s2", "no receipt for the job that panicked");
    assert_eq!(r.emitted(), 1);
    assert_eq!(r.sched.running(), None);
    r.turn_end("s3", T0 + 2 * DEBOUNCE_MS);
    assert_eq!(r.sched.step(T0 + 3 * DEBOUNCE_MS), 1, "the scheduler keeps working after a panic");
}

// ---- 5b. a panic costs only its job ----------------------------------------------------------------------------

/// The one-shot panic switch of a collaborator: where the scheduler calls out to code that may panic.
fn arm<'a>(r: &'a Rig, which: &str) -> &'a AtomicBool {
    match which {
        "previous" => &r.store.panic_previous,
        "insert" => &r.store.panic_insert,
        _ => &r.panic_on_receipt,
    }
}

#[test]
fn a_panic_in_the_store_or_the_callback_costs_only_that_job() {
    for which in ["previous", "insert", "on_receipt"] {
        let r = Rig::new(passes());
        arm(&r, which).store(true, Ordering::SeqCst);
        r.turn_end("s1", T0);
        r.turn_end("s2", T0 + 1);
        assert_eq!(r.sched.step(T0 + 1 + DEBOUNCE_MS), 2, "{which}: the job that panicked and the next one both ran");
        assert_eq!(r.sched.running(), None, "{which}: nothing is left marked as running");
        let (stored, announced) = match which {
            "on_receipt" => (2, 1), // the receipt was stored before the callback panicked
            _ => (1, 1),
        };
        assert_eq!((r.stored(), r.emitted()), (stored, announced), "{which}");
        assert_eq!(lock(&r.store.inserted).last().unwrap().0.session_id, "s2", "{which}: the next job's receipt was stored");
        assert_eq!(lock(&r.emitted).last().unwrap().1.session_id, "s2", "{which}: and announced");
        r.turn_end("s3", T0 + 2 * DEBOUNCE_MS);
        assert_eq!(r.sched.step(T0 + 3 * DEBOUNCE_MS), 1, "{which}: the scheduler keeps working");
    }
}

#[test]
fn a_started_scheduler_thread_survives_a_panic_and_runs_a_later_job() {
    for which in ["previous", "insert", "on_receipt"] {
        let r = Rig::new(passes());
        r.sched.start(Duration::from_millis(10));
        arm(&r, which).store(true, Ordering::SeqCst);
        fire_now(&r, "s1");
        wait_for("the panic to happen", || (!arm(&r, which).load(Ordering::SeqCst)).then_some(()));
        wait_for("the failed job to end", || r.sched.running().is_none().then_some(()));
        fire_now(&r, "s2");
        wait_for("the later job's receipt", || lock(&r.emitted).iter().any(|(_, x)| x.session_id == "s2").then_some(()));
        assert_eq!(r.sched.running(), None, "{which}");
    }
}

// ---- 6. manual runs --------------------------------------------------------------------------------------------

#[test]
fn a_manual_run_for_a_project_that_is_not_enabled_is_refused_and_queues_nothing() {
    let r = Rig::new(passes());
    let first = r.sched.request("s1", Agent::Claude, DISABLED, true).unwrap_err();
    let second = r.sched.request("s2", Agent::Codex, "C:/elsewhere", false).unwrap_err();
    assert!(!first.trim().is_empty());
    assert_eq!(first, second, "a fixed text, whatever the project");
    assert_eq!(r.sched.step(T0), 0);
    assert!(r.calls().is_empty());
    assert_eq!((r.stored(), r.emitted()), (0, 0));
}

#[test]
fn a_manual_run_works_without_a_turn_end_and_carries_its_force_flag() {
    let r = Rig::new(passes());
    r.sched.request("s1", Agent::Codex, PROJECT, true).unwrap();
    r.sched.request("s2", Agent::Claude, OTHER, false).unwrap();
    assert_eq!(r.sched.step(T0), 2, "no debounce for a manual run");
    let calls = r.calls();
    assert_eq!(calls.len(), 2);
    let by = |s: &str| calls.iter().find(|c| c.session == s).unwrap().clone();
    assert_eq!((by("s1").force, by("s1").agent, by("s1").project.as_str(), by("s1").command.as_str()), (true, Agent::Codex, PROJECT, COMMAND));
    assert_eq!((by("s2").force, by("s2").agent, by("s2").project.as_str()), (false, Agent::Claude, OTHER));
    assert_eq!((r.stored(), r.emitted()), (2, 2));
}

#[test]
fn a_manual_run_replaces_the_queued_job_of_the_same_session() {
    let r = Rig::new(passes());
    r.sched.request("s1", Agent::Claude, PROJECT, false).unwrap();
    r.sched.request("s1", Agent::Claude, PROJECT, true).unwrap();
    assert_eq!(r.sched.step(T0), 1);
    let calls = r.calls();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].force, "the later request wins");
}

#[test]
fn the_job_of_a_turn_end_does_not_force() {
    let r = Rig::new(passes());
    r.turn_end("s1", T0);
    assert_eq!(r.sched.step(T0 + DEBOUNCE_MS), 1);
    assert!(!r.calls()[0].force);
}

// ---- 7. no lock is held while a job runs -----------------------------------------------------------------------

#[test]
fn nothing_is_locked_while_a_job_runs() {
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let b = Arc::new(Blocker::default());
    let r = Rig::on_store(blocking(b.clone()), Arc::new(MemoryStore(memory.clone())));
    r.turn_end("s1", T0);
    let step = r.step_in_thread(T0 + DEBOUNCE_MS);
    wait_for("the job to start", || b.entered.load(Ordering::SeqCst).then_some(()));
    let (sched, config, mem) = (r.sched.clone(), r.config.clone(), memory.clone());
    let probe = std::thread::spawn(move || {
        assert_eq!(sched.running().as_deref(), Some("s1"));
        sched.on_event(&ev("s2", T0 + DEBOUNCE_MS, Kind::Prompt));
        assert!(sched.request("s3", Agent::Claude, PROJECT, false).is_ok(), "a request is accepted while a job runs");
        assert!(sched.request("s4", Agent::Claude, DISABLED, false).is_err());
        assert_eq!(config.command_for(PROJECT).as_deref(), Some(COMMAND));
        assert_eq!(mem.verify_receipts_count().unwrap(), 0);
        assert_eq!(mem.verify_config_get(PROJECT).unwrap(), None);
    });
    join_within(probe, "the probe of the running scheduler");
    b.release.store(true, Ordering::SeqCst);
    assert_eq!(join_within(step, "the step"), 2, "the request made during the run is drained by the same step");
    assert_eq!(memory.verify_receipts_count().unwrap(), 2, "the real store received both receipts");
    assert_eq!(r.emitted(), 2);
}

// ---- 8. the queue is bounded -----------------------------------------------------------------------------------

#[test]
fn only_sixteen_jobs_are_queued_per_drain_and_the_extra_ones_are_dropped() {
    let r = Rig::new(skips());
    for i in 0..20u64 {
        r.turn_end(&format!("s{i:02}"), T0 + i);
    }
    assert_eq!(r.sched.step(T0 + 20 + DEBOUNCE_MS), MAX_QUEUED);
    assert_eq!(MAX_QUEUED, 16);
    let expected: Vec<String> = (0..16).map(|i| format!("s{i:02}")).collect();
    assert_eq!(r.sessions(), expected, "the oldest sixteen run");
    assert_eq!(r.sched.step(T0 + 30 + DEBOUNCE_MS), 0, "the extra ones were dropped, not kept for later");
}

// ---- 9. the thread --------------------------------------------------------------------------------------------

/// A turn end that is already due for the real clock.
fn fire_now(r: &Rig, session: &str) {
    let ts = real_now_ms() - DEBOUNCE_MS - 1;
    r.verify.on_event(&ev(session, ts, Kind::TurnEnd), ts);
}

#[test]
fn started_it_runs_what_is_due_by_itself_and_stopped_it_runs_nothing_more() {
    let r = Rig::new(passes());
    r.sched.start(Duration::from_millis(10));
    fire_now(&r, "s1");
    wait_for("the receipt", || (r.emitted() == 1).then_some(()));
    assert_eq!(r.sessions(), vec!["s1"]);
    let sched = r.sched.clone();
    join_within(std::thread::spawn(move || sched.stop()), "stop");
    fire_now(&r, "s2");
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(r.sessions(), vec!["s1"], "after stop nothing runs");
    assert_eq!(r.emitted(), 1);
    r.sched.stop(); // twice is fine
}

#[test]
fn stop_without_start_and_twice_is_safe() {
    let r = Rig::new(passes());
    r.sched.stop();
    r.sched.stop();
    r.turn_end("s1", T0);
    // `step` stays callable by hand; stopping only ends the thread and the running job.
    let _ = r.sched.step(T0 + DEBOUNCE_MS);
}

#[test]
fn stop_aborts_the_running_job_and_returns() {
    let b = Arc::new(Blocker::default());
    let r = Rig::new(blocking(b.clone()));
    r.sched.start(Duration::from_millis(10));
    fire_now(&r, "s1");
    wait_for("the job to start", || b.entered.load(Ordering::SeqCst).then_some(()));
    assert_eq!(r.sched.running().as_deref(), Some("s1"));
    let sched = r.sched.clone();
    join_within(std::thread::spawn(move || sched.stop()), "stop with a job running");
    assert!(b.saw_stop.load(Ordering::SeqCst), "the job's stop flag was set");
    assert_eq!(r.sched.running(), None);
}

// ---- 10. what is running ---------------------------------------------------------------------------------------

#[test]
fn running_is_the_session_being_verified_and_none_otherwise() {
    let b = Arc::new(Blocker::default());
    let r = Rig::new(blocking(b.clone()));
    assert_eq!(r.sched.running(), None, "idle");
    r.turn_end("s1", T0);
    let step = r.step_in_thread(T0 + DEBOUNCE_MS);
    wait_for("the job to start", || b.entered.load(Ordering::SeqCst).then_some(()));
    assert_eq!(r.sched.running().as_deref(), Some("s1"));
    b.release.store(true, Ordering::SeqCst);
    assert_eq!(join_within(step, "the step"), 1);
    assert_eq!(r.sched.running(), None, "finished");
}

// ---- Gaps found by mutation ------------------------------------------------------------------------------

#[test]
fn a_project_disabled_between_queueing_and_running_is_dropped_when_its_turn_comes() {
    let r = Rig::new(passes());
    r.sched.request("s1", Agent::Claude, PROJECT, false).unwrap();
    r.config.apply(&VerifyConfig { project: PROJECT.into(), command: COMMAND.into(), enabled: false, confirmed_ms: T0, updated_ms: T0 + 1 });
    assert_eq!(r.sched.step(T0), 0, "dropped, not counted");
    assert!(r.calls().is_empty());
    assert_eq!(r.sched.running(), None, "and nothing is left marked as running");
    assert_eq!((r.stored(), r.emitted()), (0, 0));
}

#[test]
fn events_marked_as_a_sub_agents_by_actor_do_not_abort_a_job() {
    let b = Arc::new(Blocker::default());
    let r = Rig::new(blocking(b.clone()));
    r.turn_end("s1", T0);
    let step = r.step_in_thread(T0 + DEBOUNCE_MS);
    wait_for("the job to start", || b.entered.load(Ordering::SeqCst).then_some(()));
    let later = T0 + DEBOUNCE_MS + 1;
    let mut by_name = ev("s1", later, Kind::ToolStart);
    by_name.actor = Some("Explore".into());
    let mut by_id = ev("s1", later, Kind::ToolStart);
    by_id.actor_id = Some("agent-x1".into());
    r.sched.on_event(&by_name);
    r.sched.on_event(&by_id);
    b.release.store(true, Ordering::SeqCst);
    assert_eq!(join_within(step, "the step"), 1);
    assert!(!b.saw_stop.load(Ordering::SeqCst), "a sub-agent working is the same turn, not a resumed session");
    assert_eq!((r.stored(), r.emitted()), (1, 1));
}

#[test]
fn a_stop_while_one_job_runs_does_not_start_the_next_queued_one() {
    let b = Arc::new(Blocker::default());
    let r = Rig::new(blocking(b.clone()));
    r.turn_end("s1", T0);
    r.turn_end("s2", T0 + 1);
    let step = r.step_in_thread(T0 + DEBOUNCE_MS + 1);
    wait_for("the first job to start", || b.entered.load(Ordering::SeqCst).then_some(()));
    let sched = r.sched.clone();
    join_within(std::thread::spawn(move || sched.stop()), "stop");
    join_within(step, "the step");
    assert_eq!(r.sessions(), vec!["s1".to_string()], "the second job never began");
    assert_eq!((r.stored(), r.emitted()), (0, 0), "and the first one was aborted, so nothing is recorded");
}

#[test]
fn stop_returns_only_after_the_running_job_has_ended() {
    let entered = Arc::new(AtomicBool::new(false));
    let finished = Arc::new(AtomicBool::new(false));
    let (e, f) = (entered.clone(), finished.clone());
    let slow: RunFn = Box::new(move |job, _, _, stop| {
        e.store(true, Ordering::SeqCst);
        while !stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(2));
        }
        std::thread::sleep(Duration::from_millis(300)); // winding down after the flag
        f.store(true, Ordering::SeqCst);
        Done::Receipt(receipt(&job.session_id))
    });
    let r = Rig::new(slow);
    r.sched.start(Duration::from_millis(10));
    fire_now(&r, "s1");
    wait_for("the job to start", || entered.load(Ordering::SeqCst).then_some(()));
    r.sched.stop();
    assert!(finished.load(Ordering::SeqCst), "stop waited for the job and the thread");
}

// ---- 11. the state of the jobs, for the screen -----------------------------------------------------------------

type States = Arc<Mutex<Vec<StateEvent>>>;

/// Sets a callback that records every state event, in the order they arrive.
fn record_states(r: &Rig) -> States {
    let states: States = Arc::new(Mutex::new(Vec::new()));
    let sink = states.clone();
    r.sched.set_on_state(Arc::new(move |e: &StateEvent| lock(&sink).push(e.clone())));
    states
}

fn state(session: &str, project: &str, phase: Phase) -> StateEvent { StateEvent { session_id: session.into(), project: project.into(), phase } }
fn started(session: &str) -> StateEvent { state(session, PROJECT, Phase::Started) }
fn finished(session: &str, finish: Finish) -> StateEvent { state(session, PROJECT, Phase::Finished(finish)) }

fn seen(states: &States) -> Vec<StateEvent> { lock(states).clone() }

#[test]
fn a_stored_receipt_gives_started_then_finished_with_the_id_the_store_gave() {
    let r = Rig::new(passes());
    let states = record_states(&r);
    r.turn_end("s1", T0);
    r.turn_end("s2", T0 + 1);
    assert_eq!(r.sched.step(T0 + 1 + DEBOUNCE_MS), 2);
    assert_eq!(
        seen(&states),
        vec![started("s1"), finished("s1", Finish::Receipt(101)), started("s2"), finished("s2", Finish::Receipt(102))],
        "per job Started then Finished, one job after the other, each with its own id"
    );
}

#[test]
fn started_is_emitted_while_the_job_is_running_and_before_the_pipeline_is_entered() {
    let entered = Arc::new(AtomicUsize::new(0));
    let counter = entered.clone();
    let r = Rig::new(Box::new(move |job, _, _, _| {
        counter.fetch_add(1, Ordering::SeqCst);
        Done::Receipt(receipt(&job.session_id))
    }));
    let probes: Arc<Mutex<Vec<(Phase, Option<(String, String)>, usize)>>> = Arc::new(Mutex::new(Vec::new()));
    let (sink, weak, count) = (probes.clone(), Arc::downgrade(&r.sched), entered.clone());
    r.sched.set_on_state(Arc::new(move |e: &StateEvent| {
        let running = weak.upgrade().and_then(|s| s.running_job());
        lock(&sink).push((e.phase.clone(), running, count.load(Ordering::SeqCst)));
    }));
    r.turn_end("s1", T0);
    assert_eq!(r.sched.step(T0 + DEBOUNCE_MS), 1);
    let running = Some(("s1".to_string(), PROJECT.to_string()));
    let probes = lock(&probes);
    assert_eq!(probes.len(), 2);
    assert_eq!(probes[0], (Phase::Started, running, 0), "Started: marked running, the pipeline not entered yet");
    assert_eq!(probes[1].2, 1, "Finished comes after the pipeline ran");
}

#[test]
fn finished_with_a_receipt_comes_after_the_receipt_was_stored_and_announced() {
    let r = Rig::new(passes());
    let at_finish: Arc<Mutex<Vec<(Phase, usize, usize)>>> = Arc::new(Mutex::new(Vec::new()));
    let (sink, store, emitted) = (at_finish.clone(), r.store.clone(), r.emitted.clone());
    r.sched.set_on_state(Arc::new(move |e: &StateEvent| {
        lock(&sink).push((e.phase.clone(), lock(&store.inserted).len(), lock(&emitted).len()));
    }));
    r.turn_end("s1", T0);
    assert_eq!(r.sched.step(T0 + DEBOUNCE_MS), 1);
    assert_eq!(*lock(&at_finish), vec![(Phase::Started, 0, 0), (Phase::Finished(Finish::Receipt(101)), 1, 1)]);
}

#[test]
fn a_skipped_job_finishes_as_skipped_and_stores_nothing() {
    let r = Rig::new(skips());
    let states = record_states(&r);
    r.turn_end("s1", T0);
    assert_eq!(r.sched.step(T0 + DEBOUNCE_MS), 1);
    assert_eq!(seen(&states), vec![started("s1"), finished("s1", Finish::Skipped)]);
    assert_eq!((r.stored(), r.emitted()), (0, 0));
}

#[test]
fn a_job_aborted_by_a_resumed_session_finishes_as_aborted_without_a_receipt() {
    let b = Arc::new(Blocker::default());
    let r = Rig::new(blocking(b.clone()));
    let states = record_states(&r);
    r.turn_end("s1", T0);
    let step = r.step_in_thread(T0 + DEBOUNCE_MS);
    wait_for("the job to start", || b.entered.load(Ordering::SeqCst).then_some(()));
    assert_eq!(seen(&states), vec![started("s1")], "Started was told before the pipeline finished");
    r.sched.on_event(&ev("s1", T0 + DEBOUNCE_MS + 1, Kind::Prompt));
    join_within(step, "the aborted step");
    assert_eq!(seen(&states), vec![started("s1"), finished("s1", Finish::Aborted)]);
    assert_eq!((r.stored(), r.emitted()), (0, 0));
}

#[test]
fn stop_finishes_the_running_job_as_aborted_and_a_job_that_never_began_says_nothing() {
    let b = Arc::new(Blocker::default());
    let r = Rig::new(blocking(b.clone()));
    let states = record_states(&r);
    r.turn_end("s1", T0);
    r.turn_end("s2", T0 + 1);
    let step = r.step_in_thread(T0 + DEBOUNCE_MS + 1);
    wait_for("the first job to start", || b.entered.load(Ordering::SeqCst).then_some(()));
    let sched = r.sched.clone();
    join_within(std::thread::spawn(move || sched.stop()), "stop");
    join_within(step, "the step");
    assert_eq!(seen(&states), vec![started("s1"), finished("s1", Finish::Aborted)], "nothing at all for s2");
    assert_eq!((r.stored(), r.emitted()), (0, 0));
}

#[test]
fn a_job_that_fails_finishes_as_failed_and_the_next_one_still_reports() {
    for which in ["pipeline", "previous", "insert", "insert_error"] {
        let run: RunFn = if which == "pipeline" {
            Box::new(|job, _, _, _| {
                if job.session_id == "s1" { panic!("the pipeline blew up") }
                Done::Receipt(receipt(&job.session_id))
            })
        } else {
            passes()
        };
        let r = Rig::new(run);
        let states = record_states(&r);
        match which {
            "previous" | "insert" => arm(&r, which).store(true, Ordering::SeqCst),
            "insert_error" => r.store.fail.store(true, Ordering::SeqCst),
            _ => {}
        }
        r.turn_end("s1", T0);
        assert_eq!(r.sched.step(T0 + DEBOUNCE_MS), 1, "{which}");
        r.store.fail.store(false, Ordering::SeqCst);
        r.turn_end("s2", T0 + 2 * DEBOUNCE_MS);
        assert_eq!(r.sched.step(T0 + 3 * DEBOUNCE_MS), 1, "{which}");
        assert_eq!(
            seen(&states),
            vec![started("s1"), finished("s1", Finish::Failed), started("s2"), finished("s2", Finish::Receipt(101))],
            "{which}: the failure is told once, and s2 got the first id because s1 stored nothing"
        );
    }
}

#[test]
fn a_job_dropped_because_its_project_was_disabled_says_nothing() {
    let r = Rig::new(passes());
    let states = record_states(&r);
    r.sched.request("s1", Agent::Claude, PROJECT, false).unwrap();
    r.config.apply(&VerifyConfig { project: PROJECT.into(), command: COMMAND.into(), enabled: false, confirmed_ms: T0, updated_ms: T0 + 1 });
    assert_eq!(r.sched.step(T0), 0);
    assert_eq!(seen(&states), vec![], "no Started and no Finished for a job that never ran");
    r.sched.request("s2", Agent::Claude, OTHER, false).unwrap();
    assert_eq!(r.sched.step(T0 + 1), 1);
    assert_eq!(
        seen(&states),
        vec![state("s2", OTHER, Phase::Started), state("s2", OTHER, Phase::Finished(Finish::Receipt(101)))],
        "the callback still works"
    );
}

#[test]
fn state_events_come_one_job_at_a_time_and_never_interleave() {
    let r = Rig::new(passes());
    let states: States = Arc::new(Mutex::new(Vec::new()));
    let (inside, widest) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (sink, i, w) = (states.clone(), inside.clone(), widest.clone());
    r.sched.set_on_state(Arc::new(move |e: &StateEvent| {
        let now = i.fetch_add(1, Ordering::SeqCst) + 1;
        w.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(5));
        lock(&sink).push(e.clone());
        i.fetch_sub(1, Ordering::SeqCst);
    }));
    for (n, s) in ["s1", "s2", "s3"].iter().enumerate() {
        r.turn_end(s, T0 + n as u64);
    }
    // Two threads race for the same drain: only one of them runs the jobs.
    let (a, b) = (r.step_in_thread(T0 + 2 + DEBOUNCE_MS), r.step_in_thread(T0 + 2 + DEBOUNCE_MS));
    let ran = join_within(a, "step a") + join_within(b, "step b");
    assert_eq!(ran, 3);
    assert_eq!(widest.load(Ordering::SeqCst), 1, "never two callbacks at once");
    assert_eq!(
        seen(&states),
        vec![
            started("s1"), finished("s1", Finish::Receipt(101)),
            started("s2"), finished("s2", Finish::Receipt(102)),
            started("s3"), finished("s3", Finish::Receipt(103)),
        ]
    );
}

type LockProbe = (Phase, Option<(String, String)>, Option<String>, Option<Result<(), String>>);

#[test]
fn the_state_callback_runs_with_no_scheduler_lock_held() {
    let r = Rig::new(passes());
    let probes: Arc<Mutex<Vec<LockProbe>>> = Arc::new(Mutex::new(Vec::new()));
    let (sink, weak) = (probes.clone(), Arc::downgrade(&r.sched));
    let once = AtomicBool::new(true);
    r.sched.set_on_state(Arc::new(move |e: &StateEvent| {
        let sched = weak.upgrade().unwrap();
        sched.on_event(&ev("s7", T0 + DEBOUNCE_MS, Kind::Prompt));
        let requested = once.swap(false, Ordering::SeqCst).then(|| sched.request("s9", Agent::Claude, PROJECT, false));
        lock(&sink).push((e.phase.clone(), sched.running_job(), sched.running(), requested));
    }));
    r.turn_end("s1", T0);
    let step = r.step_in_thread(T0 + DEBOUNCE_MS);
    assert_eq!(join_within(step, "a step whose callback calls back into the scheduler"), 2, "the request made from the callback was drained by the same step");
    let probes = lock(&probes);
    assert_eq!(probes.len(), 4, "s1 and s9, each Started and Finished");
    assert_eq!(probes[0], (Phase::Started, Some(("s1".into(), PROJECT.into())), Some("s1".into()), Some(Ok(()))));
    assert_eq!(probes[2].1, Some(("s9".into(), PROJECT.into())), "the second job is the one running when its Started is told");
}

#[test]
fn a_panicking_state_callback_costs_nothing() {
    for phase in ["started", "finished"] {
        let r = Rig::new(passes());
        let states: States = Arc::new(Mutex::new(Vec::new()));
        let (sink, armed) = (states.clone(), AtomicBool::new(true));
        let wanted_started = phase == "started";
        r.sched.set_on_state(Arc::new(move |e: &StateEvent| {
            lock(&sink).push(e.clone());
            if matches!(e.phase, Phase::Started) == wanted_started && armed.swap(false, Ordering::SeqCst) {
                panic!("the state callback blew up");
            }
        }));
        r.turn_end("s1", T0);
        r.turn_end("s2", T0 + 1);
        assert_eq!(r.sched.step(T0 + 1 + DEBOUNCE_MS), 2, "{phase}: both jobs ran");
        assert_eq!(r.sessions(), vec!["s1", "s2"], "{phase}");
        assert_eq!((r.stored(), r.emitted()), (2, 2), "{phase}: the receipts were stored and announced all the same");
        assert_eq!((r.sched.running(), r.sched.running_job()), (None, None), "{phase}");
        assert_eq!(
            seen(&states),
            vec![started("s1"), finished("s1", Finish::Receipt(101)), started("s2"), finished("s2", Finish::Receipt(102))],
            "{phase}: the callback is still told after it panicked"
        );
        r.turn_end("s3", T0 + 2 * DEBOUNCE_MS);
        assert_eq!(r.sched.step(T0 + 3 * DEBOUNCE_MS), 1, "{phase}: the scheduler keeps working");
        assert_eq!(seen(&states).len(), 6, "{phase}");
    }
}

#[test]
fn without_a_state_callback_a_job_runs_as_always() {
    let r = Rig::new(passes());
    assert_eq!(r.sched.running_job(), None, "idle");
    r.turn_end("s1", T0);
    assert_eq!(r.sched.step(T0 + DEBOUNCE_MS), 1);
    assert_eq!((r.stored(), r.emitted()), (1, 1));
    assert_eq!(r.sched.running_job(), None);
}

#[test]
fn running_job_is_the_session_and_the_project_being_verified_and_none_otherwise() {
    let b = Arc::new(Blocker::default());
    let r = Rig::new(blocking(b.clone()));
    assert_eq!(r.sched.running_job(), None, "idle");
    r.sched.request("s2", Agent::Codex, OTHER, false).unwrap();
    let step = r.step_in_thread(T0);
    wait_for("the job to start", || b.entered.load(Ordering::SeqCst).then_some(()));
    assert_eq!(r.sched.running_job(), Some(("s2".to_string(), OTHER.to_string())));
    assert_eq!(r.sched.running().as_deref(), Some("s2"), "the same job as `running`");
    b.release.store(true, Ordering::SeqCst);
    assert_eq!(join_within(step, "the step"), 1);
    assert_eq!(r.sched.running_job(), None, "finished");
}
