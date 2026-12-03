use super::*;
use crate::model::{Agent, AgentEvent, Kind};
use crate::observer::api::HostStatus;
use crate::observer::cli::label;
use crate::observer::server::serve;
use crate::store::EventStore;
use crate::usage::UsageStore;
use crate::terminal::sys::spawn_detached_with_handle;
use std::cell::Cell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn temp_root() -> (Temp, DataRoot) {
    let dir = std::env::temp_dir().join(format!("aether-launch-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let root = DataRoot::new(dir.clone()).unwrap();
    (Temp(dir), root)
}

/// Virtual time: `sleep` advances it, so deadlines are exact and tests take no real time.
#[derive(Default)]
struct FakeClock(Cell<Duration>);
impl Clock for FakeClock {
    fn elapsed(&self) -> Duration { self.0.get() }
    fn sleep(&self, d: Duration) { self.0.set(self.0.get() + d); }
}

const TIMING: Timing = Timing { deadline: Duration::from_secs(10), interval: Duration::from_millis(100) };

/// Reports `script` in order (the last entry repeats); `None` = still running.
struct FakeChild(Vec<Option<u32>>, usize);
impl Child for FakeChild {
    fn exit_code(&mut self) -> Option<u32> {
        let at = self.1.min(self.0.len() - 1);
        self.1 += 1;
        self.0[at]
    }
}

struct FakeSpawner<'a> {
    script: Vec<Option<u32>>,
    fail: bool,
    calls: Cell<u32>,
    root: Option<&'a DataRoot>,
    lock_free_while_spawning: Cell<Option<bool>>,
}
impl<'a> FakeSpawner<'a> {
    fn new(script: Vec<Option<u32>>) -> Self {
        Self { script, fail: false, calls: Cell::new(0), root: None, lock_free_while_spawning: Cell::new(None) }
    }
}
impl Spawner for FakeSpawner<'_> {
    fn spawn(&self, _root: &DataRoot) -> io::Result<Box<dyn Child>> {
        self.calls.set(self.calls.get() + 1);
        if let Some(root) = self.root {
            let free = matches!(Ownership::try_acquire(root), Ok(Some(_)));
            self.lock_free_while_spawning.set(Some(free));
        }
        if self.fail { return Err(io::Error::other("no")); }
        Ok(Box::new(FakeChild(self.script.clone(), 0)))
    }
}

/// A probe that turns true on its `n`-th call (1-based); `None` = never. Counts its calls.
fn probe_after(n: Option<u32>) -> (impl Fn() -> bool, std::rc::Rc<Cell<u32>>) {
    let calls = std::rc::Rc::new(Cell::new(0));
    let seen = calls.clone();
    (move || { seen.set(seen.get() + 1); n.is_some_and(|n| seen.get() >= n) }, calls)
}

#[test]
fn a_spawned_observer_that_answers_is_running() {
    let (_t, root) = temp_root();
    let (spawner, clock) = (FakeSpawner::new(vec![None]), FakeClock::default());
    let (probe, calls) = probe_after(Some(4));
    assert_eq!(launch(&root, &spawner, &probe, &clock, TIMING), Outcome::Running);
    assert_eq!((spawner.calls.get(), calls.get()), (1, 4));
    assert_eq!(clock.elapsed(), Duration::from_millis(300));
}

#[test]
fn a_failed_spawn_is_reported_and_the_probe_is_never_polled() {
    let (_t, root) = temp_root();
    let mut spawner = FakeSpawner::new(vec![None]);
    spawner.fail = true;
    let (probe, calls) = probe_after(Some(1));
    assert_eq!(launch(&root, &spawner, &probe, &FakeClock::default(), TIMING), Outcome::Failed(Reason::SpawnFailed));
    assert_eq!(calls.get(), 0);
}

#[test]
fn a_child_that_exits_early_is_reported_with_its_code() {
    let (_t, root) = temp_root();
    let spawner = FakeSpawner::new(vec![None, Some(1)]);
    let (probe, calls) = probe_after(None);
    let clock = FakeClock::default();
    assert_eq!(launch(&root, &spawner, &probe, &clock, TIMING), Outcome::Failed(Reason::ExitedEarly(1)));
    assert_eq!(calls.get(), 2);
    assert!(clock.elapsed() < TIMING.deadline);
}

#[test]
fn exit_code_zero_before_readiness_is_still_early() {
    let (_t, root) = temp_root();
    let spawner = FakeSpawner::new(vec![Some(0)]);
    let (probe, _) = probe_after(None);
    assert_eq!(launch(&root, &spawner, &probe, &FakeClock::default(), TIMING), Outcome::Failed(Reason::ExitedEarly(0)));
}

#[test]
fn losing_the_race_with_exit_3_then_a_live_pipe_is_already_running() {
    let (_t, root) = temp_root();
    // The winner, not this launch, started the observer, so the fixed word is AlreadyRunning.
    let spawner = FakeSpawner::new(vec![Some(3)]);
    let (probe, calls) = probe_after(Some(6));
    assert_eq!(launch(&root, &spawner, &probe, &FakeClock::default(), TIMING), Outcome::AlreadyRunning);
    assert_eq!(calls.get(), 6);
}

#[test]
fn losing_the_race_without_a_pipe_is_not_ready_within_the_deadline() {
    let (_t, root) = temp_root();
    let spawner = FakeSpawner::new(vec![Some(3)]);
    let (probe, _) = probe_after(None);
    let clock = FakeClock::default();
    assert_eq!(launch(&root, &spawner, &probe, &clock, TIMING), Outcome::Failed(Reason::NotReady));
    assert_eq!(clock.elapsed(), TIMING.deadline);
}

#[test]
fn a_child_that_never_answers_is_not_ready_at_the_deadline() {
    let (_t, root) = temp_root();
    let spawner = FakeSpawner::new(vec![None]);
    let (probe, _) = probe_after(None);
    let clock = FakeClock::default();
    assert_eq!(launch(&root, &spawner, &probe, &clock, TIMING), Outcome::Failed(Reason::NotReady));
    assert_eq!(clock.elapsed(), TIMING.deadline);
}

#[test]
fn a_held_lock_never_spawns_and_a_live_pipe_is_already_running() {
    let (_t, root) = temp_root();
    let _held = Ownership::try_acquire(&root).unwrap().unwrap();
    let spawner = FakeSpawner::new(vec![None]);
    let (probe, _) = probe_after(Some(3));
    assert_eq!(launch(&root, &spawner, &probe, &FakeClock::default(), TIMING), Outcome::AlreadyRunning);
    assert_eq!(spawner.calls.get(), 0);
}

#[test]
fn a_held_lock_without_a_pipe_is_not_ready_and_never_spawns() {
    let (_t, root) = temp_root();
    let _held = Ownership::try_acquire(&root).unwrap().unwrap();
    let spawner = FakeSpawner::new(vec![None]);
    let (probe, _) = probe_after(None);
    let clock = FakeClock::default();
    assert_eq!(launch(&root, &spawner, &probe, &clock, TIMING), Outcome::Failed(Reason::NotReady));
    assert_eq!((spawner.calls.get(), clock.elapsed()), (0, TIMING.deadline));
}

#[test]
fn the_launcher_does_not_hold_the_lock_while_the_child_starts() {
    let (_t, root) = temp_root();
    let mut spawner = FakeSpawner::new(vec![None]);
    spawner.root = Some(&root);
    let (probe, _) = probe_after(Some(1));
    assert_eq!(launch(&root, &spawner, &probe, &FakeClock::default(), TIMING), Outcome::Running);
    assert_eq!(spawner.lock_free_while_spawning.get(), Some(true));
}

#[test]
fn the_real_probe_sees_a_serving_observer_and_a_missing_one_is_false_quickly() {
    let (_t, root) = temp_root();
    let probe = pipe_probe(&root);
    let started = Instant::now();
    assert!(!probe());
    assert!(started.elapsed() < PROBE_TIMEOUT + Duration::from_millis(500));

    let (events, usage, stop) = (EventStore::new(8), UsageStore::new(), AtomicBool::new(false));
    events.push(AgentEvent::new(Agent::Claude, "s", 1, Kind::ToolStart));
    std::thread::scope(|s| {
        let server = s.spawn(|| serve(&label(&root), Duration::from_secs(3), &events, &usage, || HostStatus { capture_enabled: true }, &stop));
        let deadline = Instant::now() + Duration::from_secs(10);
        while !probe() {
            assert!(Instant::now() < deadline, "the probe never saw the server");
            std::thread::sleep(Duration::from_millis(20));
        }
        stop.store(true, Ordering::SeqCst);
        assert!(server.join().unwrap().is_ok());
    });
}

/// The real spawner runs the libtest binary here, which rejects `--observer` and exits
/// without ever reaching `run_observer`: the real copy + detached spawn + exit-code path,
/// with no capture possible.
#[test]
fn the_real_spawner_reports_a_child_that_exits_early() {
    let (_t, root) = temp_root();
    let (probe, _) = probe_after(None);
    let timing = Timing { deadline: Duration::from_secs(20), interval: Duration::from_millis(50) };
    match launch(&root, &ProcessSpawner, &probe, &SystemClock::new(), timing) {
        Outcome::Failed(Reason::ExitedEarly(code)) => assert!(code != 0 && code != 3, "{code}"),
        other => panic!("{other:?}"),
    }
    assert!(std::fs::read_dir(root.as_path().join("bin")).unwrap().count() >= 1);
}

// The next three tests were designed by the independent verifier.

#[test]
fn a_child_that_exits_before_it_is_reopened_still_reports_its_code() {
    let cmd = exit_with(7);
    let (_t, root) = temp_root();
    struct Late((PathBuf, Vec<OsString>));
    impl Spawner for Late {
        fn spawn(&self, r: &DataRoot) -> io::Result<Box<dyn Child>> {
            let (_pid, handle) = spawn_detached_with_handle(&self.0.0, &self.0.1.iter().map(OsString::as_os_str).collect::<Vec<_>>(), &[], r.as_path())?;
            std::thread::sleep(Duration::from_millis(800));
            Ok(Box::new(ProcessChild::new(handle)))
        }
    }
    let timing = Timing { deadline: Duration::from_secs(2), interval: Duration::from_millis(100) };
    assert_eq!(launch(&root, &Late(cmd), &|| false, &SystemClock::new(), timing), Outcome::Failed(Reason::ExitedEarly(7)));
}

#[test]
fn a_slow_copy_does_not_consume_the_readiness_budget() {
    let (_t, root) = temp_root();
    let clock = FakeClock::default();
    struct Slow<'a>(&'a FakeClock);
    impl Spawner for Slow<'_> {
        fn spawn(&self, _r: &DataRoot) -> io::Result<Box<dyn Child>> {
            self.0.sleep(Duration::from_secs(12));
            Ok(Box::new(FakeChild(vec![None], 0)))
        }
    }
    let (probe, _) = probe_after(Some(2));
    assert_eq!(launch(&root, &Slow(&clock), &probe, &clock, TIMING), Outcome::Running);
}

#[test]
fn concurrent_launchers_never_produce_two_owners() {
    use std::sync::{atomic::{AtomicU32, AtomicUsize}, Arc};
    struct Obs { now: AtomicUsize, max: AtomicUsize, up: AtomicBool, release: AtomicBool }
    struct Ch(Arc<AtomicU32>);
    impl Child for Ch { fn exit_code(&mut self) -> Option<u32> { let c = self.0.load(Ordering::SeqCst); (c != u32::MAX).then_some(c) } }
    struct Sp { path: PathBuf, obs: Arc<Obs>, threads: std::cell::RefCell<Vec<std::thread::JoinHandle<()>>> }
    impl Spawner for Sp {
        fn spawn(&self, _r: &DataRoot) -> io::Result<Box<dyn Child>> {
            let code = Arc::new(AtomicU32::new(u32::MAX));
            let (c2, obs, path) = (code.clone(), self.obs.clone(), self.path.clone());
            self.threads.borrow_mut().push(std::thread::spawn(move || {
                match Ownership::try_acquire(&DataRoot::new(path).unwrap()) {
                    Ok(Some(guard)) => {
                        let n = obs.now.fetch_add(1, Ordering::SeqCst) + 1;
                        obs.max.fetch_max(n, Ordering::SeqCst);
                        obs.up.store(true, Ordering::SeqCst);
                        while !obs.release.load(Ordering::SeqCst) { std::thread::sleep(Duration::from_millis(1)); }
                        obs.now.fetch_sub(1, Ordering::SeqCst);
                        drop(guard);
                    }
                    Ok(None) => c2.store(3, Ordering::SeqCst),
                    Err(_) => c2.store(1, Ordering::SeqCst),
                }
            }));
            Ok(Box::new(Ch(code)))
        }
    }
    let (t, _root) = temp_root();
    let dir = t.0.clone();
    for _ in 0..50 {
        let obs = Arc::new(Obs { now: AtomicUsize::new(0), max: AtomicUsize::new(0), up: AtomicBool::new(false), release: AtomicBool::new(false) });
        let go = Arc::new(AtomicBool::new(false));
        let joined: Vec<(Outcome, Vec<std::thread::JoinHandle<()>>)> = std::thread::scope(|s| {
            let hs: Vec<_> = (0..3).map(|_| {
                let (obs, go, dir) = (obs.clone(), go.clone(), dir.clone());
                s.spawn(move || {
                    let root = DataRoot::new(dir.clone()).unwrap();
                    let sp = Sp { path: dir, obs: obs.clone(), threads: Default::default() };
                    while !go.load(Ordering::SeqCst) { std::hint::spin_loop(); }
                    let timing = Timing { deadline: Duration::from_secs(3), interval: Duration::from_millis(2) };
                    (launch(&root, &sp, &|| obs.up.load(Ordering::SeqCst), &SystemClock::new(), timing), sp.threads.into_inner())
                })
            }).collect();
            go.store(true, Ordering::SeqCst);
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        std::thread::sleep(Duration::from_millis(20));
        assert!(obs.max.load(Ordering::SeqCst) <= 1);
        obs.release.store(true, Ordering::SeqCst);
        for (o, threads) in joined {
            assert!(matches!(o, Outcome::Running | Outcome::AlreadyRunning), "{o:?}");
            for h in threads { h.join().unwrap(); }
        }
    }
}

#[cfg(windows)] // STILL_ACTIVE is a Win32 exit code; a Unix status is 0..=255
#[test]
fn a_real_exit_code_of_259_is_not_mistaken_for_a_running_child() {
    let cmd = exit_with(259);
    let (_t, root) = temp_root();
    struct Exit259((PathBuf, Vec<OsString>));
    impl Spawner for Exit259 {
        fn spawn(&self, r: &DataRoot) -> io::Result<Box<dyn Child>> {
            let (_pid, handle) = spawn_detached_with_handle(&self.0.0, &self.0.1.iter().map(OsString::as_os_str).collect::<Vec<_>>(), &[], r.as_path())?;
            Ok(Box::new(ProcessChild::new(handle)))
        }
    }
    let timing = Timing { deadline: Duration::from_secs(5), interval: Duration::from_millis(50) };
    assert_eq!(launch(&root, &Exit259(cmd), &|| false, &SystemClock::new(), timing), Outcome::Failed(Reason::ExitedEarly(259)));
}

/// A command that exits at once with `code`: the program and its arguments.
fn exit_with(code: u32) -> (PathBuf, Vec<OsString>) {
    #[cfg(windows)]
    return (PathBuf::from(std::env::var("COMSPEC").unwrap()), vec!["/c".into(), "exit".into(), code.to_string().into()]);
    #[cfg(unix)]
    return (PathBuf::from("/bin/sh"), vec!["-c".into(), format!("exit {code}").into()]);
}

#[cfg(unix)]
mod unix {
    use super::*;

    /// Starts `/bin/sh -c <script>` the way the real spawner does and tracks it.
    struct Script { script: &'static str, pid: Cell<u32> }
    impl Spawner for Script {
        fn spawn(&self, r: &DataRoot) -> io::Result<Box<dyn Child>> {
            let args = [OsStr::new("-c"), OsStr::new(self.script)];
            let (pid, child) = spawn_detached_with_handle(std::path::Path::new("/bin/sh"), &args, &[], r.as_path())?;
            self.pid.set(pid);
            Ok(Box::new(ProcessChild::new(child)))
        }
    }

    fn state(pid: u32) -> Option<char> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        stat.rsplit(')').next()?.trim().chars().next()
    }

    #[test]
    fn a_real_exit_code_of_200_is_reported_not_taken_for_a_running_child() {
        let (_t, root) = temp_root();
        let spawner = Script { script: "exit 200", pid: Cell::new(0) };
        let timing = Timing { deadline: Duration::from_secs(5), interval: Duration::from_millis(20) };
        assert_eq!(launch(&root, &spawner, &|| false, &SystemClock::new(), timing), Outcome::Failed(Reason::ExitedEarly(200)));
    }

    #[test]
    fn a_child_ended_by_a_signal_reports_128_plus_the_signal() {
        let (_t, root) = temp_root();
        let spawner = Script { script: "kill -9 $$", pid: Cell::new(0) };
        let timing = Timing { deadline: Duration::from_secs(5), interval: Duration::from_millis(20) };
        assert_eq!(launch(&root, &spawner, &|| false, &SystemClock::new(), timing), Outcome::Failed(Reason::ExitedEarly(137)));
        assert_eq!(state(spawner.pid.get()), None, "an exit the launcher observed is reaped on the spot");
    }

    #[test]
    fn a_running_child_the_launcher_lets_go_of_is_reaped_when_it_exits_and_never_left_a_zombie() {
        let (_t, root) = temp_root();
        let spawner = Script { script: "sleep 0.4", pid: Cell::new(0) };
        let (probe, _) = probe_after(Some(1));
        assert_eq!(launch(&root, &spawner, &probe, &FakeClock::default(), TIMING), Outcome::Running);
        let pid = spawner.pid.get();
        assert!(matches!(state(pid), Some('S' | 'R' | 'D')), "the observer outlives the launcher call: {:?}", state(pid));
        let started = Instant::now();
        while state(pid).is_some() {
            assert!(started.elapsed() < Duration::from_secs(10), "the child was never reaped: {:?}", state(pid));
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A copy of `/bin/sh` that something still holds open for writing, as a child forked by another thread does for an
    /// instant after the copy was written: the kernel refuses to run it (`ETXTBSY`) until that descriptor is closed.
    #[test]
    fn a_copy_refused_as_text_file_busy_is_started_once_it_is_released_and_a_missing_one_is_not_retried() {
        let dir = std::env::temp_dir().join(format!("aether-launch-busy-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let _cleanup = Temp(dir.clone());
        let copy = dir.join("observer-copy");
        std::fs::copy("/bin/sh", &copy).unwrap();
        std::fs::set_permissions(&copy, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let held = std::fs::OpenOptions::new().append(true).open(&copy).unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        let args = [OsStr::new("-c"), OsStr::new("exit 7")];
        let started = Instant::now();
        let mut child = start_copy(&copy, &args, &[], &dir).expect("a momentarily busy copy is started once it is released");
        release.join().unwrap();
        assert!(started.elapsed() >= Duration::from_millis(250), "it cannot have started before the descriptor was closed");
        let begun = Instant::now();
        let code = loop {
            if let Some(code) = child.exit_code() { break code }
            assert!(begun.elapsed() < Duration::from_secs(10), "the started copy never exited");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(code, 7);

        let started = Instant::now();
        let missing = start_copy(&dir.join("absent"), &args, &[], &dir).err().expect("a missing program is an error");
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        assert!(started.elapsed() < Duration::from_millis(250), "a missing program is not retried");
    }
}
