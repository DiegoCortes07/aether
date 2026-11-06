use super::baseline_tests::FakeGit;
use super::*;
use crate::model::{Agent, Kind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const T0: u64 = 10_000_000;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("agent-radar-verify-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn ev(agent: Agent, project: &Path, session: &str, ts: u64, kind: Kind) -> AgentEvent {
    let mut e = AgentEvent::new(agent, session, ts, kind);
    e.project = Some(project.to_string_lossy().into_owned());
    e
}

fn wait_for<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(v) = f() { return v; }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_project_that_is_not_enabled_costs_zero_git_calls_in_every_harness_flow() {
    let dir = scratch("off");
    let git = Arc::new(FakeGit::with(b"? a.txt\0"));
    let v = Verify::new(Arc::new(|_| false), git.clone());
    let flows = [Agent::Claude, Agent::Codex, Agent::Codex, Agent::Opencode, Agent::Agy, Agent::Deepseek, Agent::Claude];
    for (i, agent) in flows.into_iter().enumerate() {
        let session = format!("s{i}");
        let start = T0 + (i as u64) * 100_000;
        v.on_event(&ev(agent, &dir, &session, start, Kind::Prompt), start);
        v.on_event(&ev(agent, &dir, &session, start + 1_000, Kind::ToolStart), start + 1_000);
        v.on_event(&ev(agent, &dir, &session, start + 2_000, Kind::TurnEnd), start + 2_000);
    }
    assert!(v.due(T0 + 10_000_000).is_empty());
    assert_eq!(v.baseline("s0"), None);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(git.calls(), 0, "no enabled project, no git at all");
    v.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_enabled_project_gets_its_baseline_in_the_background_and_a_fire_after_the_debounce() {
    let dir = scratch("on");
    std::fs::write(dir.join("a.txt"), "12345").unwrap();
    let git = Arc::new(FakeGit::with(b"? a.txt\0"));
    let v = Verify::new(Arc::new(|_| true), git.clone());
    v.on_event(&ev(Agent::Claude, &dir, "s1", T0, Kind::Prompt), T0);
    let baseline = wait_for("the baseline", || v.baseline("s1"));
    assert_eq!(baseline.entries.len(), 1);
    assert_eq!((baseline.entries[0].path.as_str(), baseline.entries[0].size), ("a.txt", Some(5)));
    assert_eq!(git.calls(), 1);
    v.on_event(&ev(Agent::Claude, &dir, "s1", T0 + 2_000, Kind::TurnEnd), T0 + 2_000);
    assert!(v.due(T0 + 2_000 + DEBOUNCE_MS - 1).is_empty());
    let fires = v.due(T0 + 2_000 + DEBOUNCE_MS);
    assert_eq!(fires.len(), 1);
    assert_eq!((fires[0].session_id.as_str(), fires[0].agent), ("s1", Agent::Claude));
    assert_eq!(v.baseline("s1"), Some(baseline), "the baseline stays for the stage that compares");
    v.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_new_prompt_replaces_the_baseline_of_the_session() {
    let dir = scratch("replace");
    let git = Arc::new(FakeGit::with(b"? a.txt\0"));
    let v = Verify::new(Arc::new(|_| true), git.clone());
    v.on_event(&ev(Agent::Claude, &dir, "s1", T0, Kind::Prompt), T0);
    wait_for("first baseline", || v.baseline("s1"));
    *git.answer.lock().unwrap() = Ok(GitOutput { bytes: b"? b.txt\0? c.txt\0".to_vec(), truncated: false });
    v.on_event(&ev(Agent::Claude, &dir, "s1", T0 + 60_000, Kind::Prompt), T0 + 60_000);
    let second = wait_for("second baseline", || v.baseline("s1").filter(|b| b.entries.len() == 2));
    assert_eq!(second.entries[0].path, "b.txt");
    v.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn only_the_newest_baselines_are_kept() {
    let dir = scratch("cap");
    let git = Arc::new(FakeGit::with(b"? a.txt\0"));
    let v = Verify::new(Arc::new(|_| true), git.clone());
    for i in 0..(MAX_BASELINES + 5) {
        v.on_event(&ev(Agent::Claude, &dir, &format!("s{i}"), T0 + i as u64, Kind::Prompt), T0 + i as u64);
        wait_for("each baseline", || v.baseline(&format!("s{i}")));
    }
    assert_eq!(v.baseline("s0"), None, "the oldest went");
    assert_eq!(v.baseline("s4"), None);
    assert!(v.baseline("s5").is_some());
    assert!(v.baseline(&format!("s{}", MAX_BASELINES + 4)).is_some());
    v.stop();
    let _ = std::fs::remove_dir_all(dir);
}

struct Gate {
    open: AtomicBool,
    started: AtomicUsize,
}
impl GitReader for Gate {
    fn status(&self, _dir: &Path, _stop: &AtomicBool) -> Result<GitOutput, String> {
        self.started.fetch_add(1, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !self.open.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(GitOutput { bytes: b"? a.txt\0".to_vec(), truncated: false })
    }
}

#[test]
fn a_slow_git_never_blocks_the_event_path_and_a_burst_is_bounded() {
    let dir = scratch("slow");
    let gate = Arc::new(Gate { open: AtomicBool::new(false), started: AtomicUsize::new(0) });
    let v = Verify::new(Arc::new(|_| true), gate.clone());
    let started = Instant::now();
    let v = Arc::new(v);
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    {
        let (v, dir) = (v.clone(), dir.clone());
        std::thread::spawn(move || {
            for i in 0..100u64 {
                v.on_event(&ev(Agent::Claude, &dir, &format!("s{i}"), T0 + i, Kind::Prompt), T0 + i);
            }
            let _ = done_tx.send(());
        });
    }
    if done_rx.recv_timeout(Duration::from_secs(2)).is_err() {
        gate.open.store(true, Ordering::SeqCst); // let everything drain so the test process can end
        panic!("the event path waited for git: a burst of 100 events did not return in 2 s");
    }
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}: the sink must not wait for git", started.elapsed());
    wait_for("the worker to start", || (gate.started.load(Ordering::SeqCst) >= 1).then_some(()));
    gate.open.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(300));
    let total = gate.started.load(Ordering::SeqCst);
    assert!(total >= 1 && total <= QUEUE + 1, "{total} runs for a burst of 100: the queue holds {QUEUE}");
    v.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn stopping_joins_the_worker_and_later_events_start_nothing() {
    let dir = scratch("stop");
    let git = Arc::new(FakeGit::with(b"? a.txt\0"));
    let v = Verify::new(Arc::new(|_| true), git.clone());
    v.on_event(&ev(Agent::Claude, &dir, "s1", T0, Kind::Prompt), T0);
    wait_for("baseline", || v.baseline("s1"));
    v.stop();
    v.stop();
    let calls = git.calls();
    v.on_event(&ev(Agent::Claude, &dir, "s2", T0 + 1, Kind::Prompt), T0 + 1);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(git.calls(), calls, "no git after stop");
    assert_eq!(v.baseline("s2"), None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_panic_in_the_reader_does_not_take_the_worker_down() {
    struct Bomb(AtomicUsize);
    impl GitReader for Bomb {
        fn status(&self, _dir: &Path, _stop: &AtomicBool) -> Result<GitOutput, String> {
            if self.0.fetch_add(1, Ordering::SeqCst) == 0 { panic!("boom"); }
            Ok(GitOutput { bytes: b"? ok.txt\0".to_vec(), truncated: false })
        }
    }
    let dir = scratch("bomb");
    let v = Verify::new(Arc::new(|_| true), Arc::new(Bomb(AtomicUsize::new(0))));
    v.on_event(&ev(Agent::Claude, &dir, "s1", T0, Kind::Prompt), T0);
    std::thread::sleep(Duration::from_millis(100));
    v.on_event(&ev(Agent::Claude, &dir, "s2", T0 + 1, Kind::Prompt), T0 + 1);
    let b = wait_for("the second baseline", || v.baseline("s2"));
    assert_eq!(b.entries[0].path, "ok.txt");
    v.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn stopping_really_waits_for_a_baseline_in_progress_and_dropping_stops_too() {
    let dir = scratch("join");
    let gate = Arc::new(Gate { open: AtomicBool::new(false), started: AtomicUsize::new(0) });
    let v = Arc::new(Verify::new(Arc::new(|_| true), gate.clone()));
    v.on_event(&ev(Agent::Claude, &dir, "s1", T0, Kind::Prompt), T0);
    wait_for("the worker to be inside git", || (gate.started.load(Ordering::SeqCst) >= 1).then_some(()));
    let stopper = { let v = v.clone(); std::thread::spawn(move || v.stop()) };
    std::thread::sleep(Duration::from_millis(250));
    assert!(!stopper.is_finished(), "stop must wait for the worker, which is still inside git");
    gate.open.store(true, Ordering::SeqCst);
    stopper.join().unwrap();
    assert!(v.baseline("s1").is_some(), "the work in progress was finished, not abandoned");
    assert_eq!(Arc::strong_count(&gate), 1, "the worker let go of its reader");
    drop(v);

    let git = Arc::new(FakeGit::with(b"? a.txt\0"));
    let v = Verify::new(Arc::new(|_| true), git.clone());
    v.on_event(&ev(Agent::Claude, &dir, "s2", T0, Kind::Prompt), T0);
    wait_for("baseline", || v.baseline("s2"));
    drop(v);
    assert_eq!(Arc::strong_count(&git), 1, "dropping Verify joined the worker, which held a clone of the reader");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_panicking_enabled_predicate_costs_that_one_event_and_every_later_event_still_works() {
    let dir = scratch("poison");
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let enabled: Enabled = Arc::new(move |_| {
        if counter.fetch_add(1, Ordering::SeqCst) == 0 { panic!("the predicate blew up"); }
        true
    });
    let v = Verify::new(enabled, Arc::new(FakeGit::with(b"? a.txt\0")));
    let first = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| v.on_event(&ev(Agent::Claude, &dir, "s1", T0, Kind::Prompt), T0)));
    assert!(first.is_err(), "the panic itself is not hidden");
    // That panic poisoned the lock it ran under: the collector thread must not die of it on every later event.
    v.on_event(&ev(Agent::Claude, &dir, "s2", T0 + 1, Kind::Prompt), T0 + 1);
    wait_for("the baseline of the next session", || v.baseline("s2"));
    v.on_event(&ev(Agent::Claude, &dir, "s2", T0 + 2_000, Kind::TurnEnd), T0 + 2_000);
    assert_eq!(v.due(T0 + 2_000 + DEBOUNCE_MS).len(), 1);
    assert_eq!(v.baseline("s1"), None);
    v.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn stopping_abandons_the_requests_still_queued_instead_of_running_them_all() {
    let dir = scratch("drain");
    let gate = Arc::new(Gate { open: AtomicBool::new(false), started: AtomicUsize::new(0) });
    let v = Arc::new(Verify::new(Arc::new(|_| true), gate.clone()));
    for i in 0..5u64 {
        v.on_event(&ev(Agent::Claude, &dir, &format!("q{i}"), T0 + i, Kind::Prompt), T0 + i);
    }
    wait_for("the first capture to be inside git", || (gate.started.load(Ordering::SeqCst) >= 1).then_some(()));
    let stopper = { let v = v.clone(); std::thread::spawn(move || v.stop()) };
    std::thread::sleep(Duration::from_millis(200));
    gate.open.store(true, Ordering::SeqCst);
    stopper.join().unwrap();
    assert_eq!(gate.started.load(Ordering::SeqCst), 1, "only the capture in progress ran; the four queued ones were dropped");
    assert!(v.baseline("q1").is_none() && v.baseline("q4").is_none());
    let _ = std::fs::remove_dir_all(dir);
}
