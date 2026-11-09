use super::{decide, idle, merge_observer_claude_status, Startup, OBSERVED_ELSEWHERE};
use crate::observer::data_root::DataRoot;
use crate::observer::ownership::Ownership;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

// Generated fixtures stay in the ignored build tree, never real app-data roots.
fn unused_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(format!("observer-startup-{}", uuid::Uuid::new_v4()))
}

fn existing_root() -> DataRoot {
    let path = unused_root();
    fs::create_dir_all(&path).unwrap();
    DataRoot::new(path).unwrap()
}

#[test]
fn a_free_root_is_owned_and_a_foreign_holder_means_observed_elsewhere() {
    let free = existing_root();
    assert!(matches!(decide(&free).unwrap(), Startup::Own(_)));

    let held = existing_root();
    let _other = Ownership::try_acquire(&held).unwrap().unwrap();
    assert!(matches!(decide(&held).unwrap(), Startup::ObservedElsewhere));
}

#[test]
fn an_absent_root_is_created_then_owned() {
    let root = DataRoot::new(unused_root().join("nested")).unwrap();
    assert!(!root.as_path().exists());
    assert!(matches!(decide(&root).unwrap(), Startup::Own(_)));
    assert!(root.as_path().join("observer.lock").is_file());
}

#[test]
fn a_root_that_is_a_file_is_an_error_not_a_silent_choice() {
    let path = unused_root();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"not a directory").unwrap();
    let root = DataRoot::new(path.clone()).unwrap();
    assert!(decide(&root).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"not a directory");
}

#[test]
fn the_owned_guard_excludes_a_second_decision_until_it_is_dropped() {
    let root = existing_root();
    let Startup::Own(guard) = decide(&root).unwrap() else { panic!("free root must be owned") };
    assert!(matches!(decide(&root).unwrap(), Startup::ObservedElsewhere));
    assert!(matches!(decide(&root).unwrap(), Startup::ObservedElsewhere));
    drop(guard);
    assert!(matches!(decide(&root).unwrap(), Startup::Own(_)));
}

#[test]
fn the_fixed_status_text_is_spanish_and_stable() {
    assert_eq!(OBSERVED_ELSEWHERE, "observador activo en otro proceso");
}

#[test]
fn idle_producers_are_built_without_emitting_or_touching_roots() {
    let sink: crate::collector::Sink = Arc::new(|_| panic!("an idle producer must not emit"));
    let absent = unused_root();
    let _ = idle(sink, Arc::new(AtomicBool::new(true)), absent.clone(), vec![absent.clone()], vec![absent.clone()]);
    assert!(!absent.exists());
}

#[test]
fn backfill_is_refused_without_ownership_and_writes_nothing() {
    assert!(super::require_owner(true).is_ok());
    let err = super::require_owner(false).unwrap_err();
    assert_eq!((err.code.as_str(), err.message.as_str()), ("observed_elsewhere", OBSERVED_ELSEWHERE));
}

#[test]
#[ignore = "child fixture for the cross-process test"]
fn startup_child_fixture() {
    use std::io::{Read, Write};
    let root = DataRoot::new(PathBuf::from(std::env::var_os("AETHER_STARTUP_TEST_ROOT").unwrap())).unwrap();
    let Startup::Own(_guard) = decide(&root).unwrap() else { panic!("fixture must own") };
    println!("STARTUP_READY");
    std::io::stdout().flush().unwrap();
    let mut input = Vec::new();
    std::io::stdin().read_to_end(&mut input).unwrap();
    std::process::exit(0);
}

struct Kill(std::process::Child);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn another_process_holding_the_root_means_observed_elsewhere_until_it_dies() {
    use std::io::BufRead;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let root = existing_root();
    let mut child = Kill(Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "observer::startup::tests::startup_child_fixture", "--ignored", "--nocapture"])
        .env("AETHER_STARTUP_TEST_ROOT", root.as_path())
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap());
    let stdout = child.0.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
            if line.trim() == "STARTUP_READY" { let _ = tx.send(()); }
        }
    });
    rx.recv_timeout(Duration::from_secs(15)).expect("child did not take ownership");
    let during = decide(&root);
    child.0.kill().unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while child.0.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "child did not exit");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(matches!(during.unwrap(), Startup::ObservedElsewhere));
    assert!(matches!(decide(&root).unwrap(), Startup::Own(_)));
}

#[cfg(windows)]
mod mirror {
    use super::super::start_mirror;
    use crate::model::{Agent, AgentEvent, Kind};
    use crate::observer::api::HostStatus;
    use crate::observer::cli::label;
    use crate::observer::data_root::DataRoot;
    use crate::observer::mirror::{End, Report, Status};
    use crate::observer::server::serve;
    use crate::store::EventStore;
    use crate::usage::UsageStore;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// Unique root under the OS temp dir, removed on drop; never a real app-data root.
    struct Temp(std::path::PathBuf);
    impl Drop for Temp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

    fn event(ts: u64) -> AgentEvent { AgentEvent::new(Agent::Claude, "s", ts, Kind::ToolStart) }

    fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
        let started = Instant::now();
        while !ready() {
            assert!(started.elapsed() < Duration::from_secs(10), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn timestamps(store: &EventStore) -> Vec<u64> { store.snapshot().iter().map(|e| e.ts).collect() }

    #[test]
    fn mirrored_events_reach_the_local_store_and_the_slot_reports_honestly() {
        let temp = Temp(std::env::temp_dir().join(format!("aether-startup-mirror-{}", uuid::Uuid::new_v4())));
        std::fs::create_dir_all(&temp.0).unwrap();
        let root = DataRoot::new(temp.0.clone()).unwrap();
        let (remote, usage, stop) = (EventStore::new(64), UsageStore::new(), AtomicBool::new(false));
        let local = Arc::new(EventStore::new(64));
        let slot: Arc<Mutex<Option<Report>>> = Arc::default();
        let mirrored = crate::observer::event_sink(local.clone(), Arc::new(|_| {}));
        std::thread::scope(|s| {
            let server = s.spawn(|| serve(&label(&root), Duration::from_secs(3), &remote, &usage, || HostStatus { capture_enabled: true }, &stop));
            let client = start_mirror(&root, mirrored, local.clone(), slot.clone(), Arc::new(|| {}), Arc::new(|| {}));
            for ts in 1..=3 { remote.push(event(ts)); }
            wait_until("events", || timestamps(&local) == [1, 2, 3]);
            assert!(matches!(slot.lock().unwrap().unwrap().status, Status::Live { .. }));

            remote.clear();
            remote.push(event(10));
            wait_until("clear then refill", || timestamps(&local) == [10]);

            let started = Instant::now();
            stop.store(true, Ordering::SeqCst);
            assert!(server.join().unwrap().is_ok());
            wait_until("a non-live status", || {
                slot.lock().unwrap().is_some_and(|r| matches!(r.status, Status::ObserverUnavailable | Status::Disconnected))
            });
            client.join().unwrap();
            assert!(started.elapsed() < Duration::from_secs(10));
        });
        assert!(!matches!(slot.lock().unwrap().unwrap().status, Status::Live { .. }));
    }

    // The tests below were designed by the independent verifier of U14a-4b.

    /// A failed assertion must not leave `serve` running: `thread::scope` would wait for it forever.
    struct StopOnDrop<'a>(&'a AtomicBool);
    impl Drop for StopOnDrop<'_> { fn drop(&mut self) { self.0.store(true, Ordering::SeqCst); } }

    fn temp_root() -> (Temp, DataRoot) {
        let temp = Temp(std::env::temp_dir().join(format!("aether-startup-mirror-{}", uuid::Uuid::new_v4())));
        std::fs::create_dir_all(&temp.0).unwrap();
        let root = DataRoot::new(temp.0.clone()).unwrap();
        (temp, root)
    }

    fn last_report(slot: &Mutex<Option<Report>>) -> Option<Report> {
        *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    struct Screen;
    impl crate::notify::Surface for Screen {
        fn in_view(&self) -> bool { false }
        fn muted_until_ms(&self) -> u64 { 0 }
        fn show(&self, _: &crate::notify::Toast) -> Result<(), String> { Ok(()) }
        fn record(&self, _: &crate::notify::Toast, _: bool) {}
    }

    struct NoGit;
    impl crate::verify::git::GitReader for NoGit {
        fn status(&self, _: &std::path::Path, _: &AtomicBool) -> Result<crate::verify::git::GitOutput, String> {
            Err("synthetic reader: no project data".into())
        }
    }

    const KINDS: [Kind; 4] = [Kind::Prompt, Kind::ToolStart, Kind::TurnEnd, Kind::SessionEnd];

    #[test]
    fn client_mode_never_persists_mirrored_events_but_the_owner_sink_does() {
        use crate::observer::state::{Callbacks, State};
        let (_temp, root) = temp_root();
        let memory = Arc::new(crate::persistence::Memory::open_in_memory().unwrap());
        let local = Arc::new(EventStore::new(64));
        let ui = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let seen = ui.clone();
        let state = State::new(
            crate::observer::state::Inputs {
                store: local.clone(), memory: Some(memory.clone()),
                notifier: Arc::new(crate::notify::Notifier::new(Default::default(), Arc::new(Screen))),
                away: Arc::new(crate::away::AwayLog::new(0)),
            },
            Callbacks {
                event: Arc::new(move |event| seen.lock().unwrap().push(event)),
                alert: Arc::new(|_| {}), receipt: Arc::new(|_| {}), verification: Arc::new(|_| {}),
            },
            |_, _| {
                let config = Arc::new(crate::verify::config::Config::new());
                crate::verify::runtime::Started {
                    verify: Arc::new(crate::verify::Verify::new(config.predicate(), Arc::new(NoGit))),
                    config, scheduler: None,
                }
            },
        );
        let (remote, usage, stop) = (EventStore::new(64), UsageStore::new(), AtomicBool::new(false));
        let slot: Arc<Mutex<Option<Report>>> = Arc::default();
        std::thread::scope(|s| {
            let server = s.spawn(|| serve(&label(&root), Duration::from_secs(3), &remote, &usage, || HostStatus { capture_enabled: true }, &stop));
            let _guard = StopOnDrop(&stop);
            let client = start_mirror(&root, state.mirrored.clone(), local.clone(), slot.clone(), Arc::new(|| {}), Arc::new(|| {}));
            let now = crate::collector::now_ms();
            for (i, kind) in KINDS.iter().enumerate() {
                remote.push(AgentEvent::new(Agent::Claude, "mirrored-1", now + i as u64, kind.clone()));
            }
            wait_until("mirrored events", || ui.lock().unwrap().len() == 4 && local.snapshot().len() == 4);
            assert!(memory.session("mirrored-1").is_none(), "client mode must not persist mirrored events");
            stop.store(true, Ordering::SeqCst);
            assert!(server.join().unwrap().is_ok());
            client.join().unwrap();
        });
        for (i, kind) in KINDS.iter().enumerate() {
            (state.sink)(AgentEvent::new(Agent::Claude, "owned-1", crate::collector::now_ms() + i as u64, kind.clone()));
        }
        assert!(memory.session("owned-1").is_some(), "the owner sink persists");
        assert!(memory.session("mirrored-1").is_none());
    }

    #[test]
    fn the_usage_mirror_uses_the_roots_label_and_feeds_the_sink() {
        let temp = Temp(std::env::temp_dir().join(format!("aether-startup-usage-{}", uuid::Uuid::new_v4())));
        std::fs::create_dir_all(&temp.0).unwrap();
        let root = DataRoot::new(temp.0.clone()).unwrap();
        let (remote, usage, stop) = (EventStore::new(8), UsageStore::new(), AtomicBool::new(false));
        usage.set(crate::usage::PlanUsage { agent: Agent::Claude, plan: None, windows: vec![], updated_ms: 7, source: "test".into() });
        let local = Arc::new(UsageStore::new());
        let fed: Arc<Mutex<Vec<u64>>> = Arc::default();
        let sink: crate::usage::UsageSink = { let (local, fed) = (local.clone(), fed.clone()); Arc::new(move |u| { fed.lock().unwrap().push(u.updated_ms); local.set(u); }) };
        std::thread::scope(|s| {
            let server = s.spawn(|| serve(&label(&root), Duration::from_secs(3), &remote, &usage, || HostStatus { capture_enabled: true }, &stop));
            let _guard = StopOnDrop(&stop);
            // The first usage query is immediate and the next is 10 s away: start it only once the server listens.
            let slot: Arc<Mutex<Option<Report>>> = Arc::default();
            let gate = start_mirror(&root, crate::observer::event_sink(Arc::new(EventStore::new(8)), Arc::new(|_| {})), Arc::new(EventStore::new(8)), slot.clone(), Arc::new(|| {}), Arc::new(|| {}));
            wait_until("the server to answer", || slot.lock().unwrap().is_some_and(|r| matches!(r.status, Status::Live { .. })));
            let mirror = super::super::start_usage_mirror(&root, sink, local.clone(), Arc::new(|_| {}), Arc::new(|_| {}));
            wait_until("the first usage feed", || *fed.lock().unwrap() == [7]);
            stop.store(true, Ordering::SeqCst);
            assert!(server.join().unwrap().is_ok());
            gate.join().unwrap();
            mirror.join().unwrap();
        });
        assert_eq!(local.all().len(), 1);
    }

    #[test]
    fn a_reset_runs_after_the_store_is_empty_and_before_the_redelivered_events() {
        let (_temp, root) = temp_root();
        let (remote, usage, stop) = (EventStore::new(64), UsageStore::new(), AtomicBool::new(false));
        let local = Arc::new(EventStore::new(64));
        let order: Arc<Mutex<Vec<String>>> = Arc::default();
        let slot: Arc<Mutex<Option<Report>>> = Arc::default();
        let mirrored = { let order = order.clone(); crate::observer::event_sink(local.clone(), Arc::new(move |e| order.lock().unwrap().push(format!("event {}", e.ts)))) };
        let on_reset: Arc<dyn Fn() + Send + Sync> = { let (order, local) = (order.clone(), local.clone()); Arc::new(move || order.lock().unwrap().push(format!("reset with {} stored", local.snapshot().len()))) };
        std::thread::scope(|s| {
            let server = s.spawn(|| serve(&label(&root), Duration::from_secs(3), &remote, &usage, || HostStatus { capture_enabled: true }, &stop));
            let _guard = StopOnDrop(&stop);
            let client = start_mirror(&root, mirrored, local.clone(), slot.clone(), on_reset, Arc::new(|| {}));
            for ts in 1..=3 { remote.push(event(ts)); }
            wait_until("the first events", || timestamps(&local) == [1, 2, 3]);
            remote.clear();
            remote.push(event(10));
            wait_until("clear then refill", || timestamps(&local) == [10]);
            stop.store(true, Ordering::SeqCst);
            assert!(server.join().unwrap().is_ok());
            client.join().unwrap();
        });
        assert_eq!(*order.lock().unwrap(), ["event 1", "event 2", "event 3", "reset with 0 stored", "event 10"]);
    }

    #[test]
    fn no_reset_is_signalled_while_the_observer_keeps_its_epoch() {
        let (_temp, root) = temp_root();
        let (remote, usage, stop) = (EventStore::new(64), UsageStore::new(), AtomicBool::new(false));
        let local = Arc::new(EventStore::new(64));
        let (resets, slot): (Arc<Mutex<u32>>, Arc<Mutex<Option<Report>>>) = Default::default();
        let on_reset: Arc<dyn Fn() + Send + Sync> = { let resets = resets.clone(); Arc::new(move || *resets.lock().unwrap() += 1) };
        std::thread::scope(|s| {
            let server = s.spawn(|| serve(&label(&root), Duration::from_secs(3), &remote, &usage, || HostStatus { capture_enabled: true }, &stop));
            let _guard = StopOnDrop(&stop);
            let client = start_mirror(&root, crate::observer::event_sink(local.clone(), Arc::new(|_| {})), local.clone(), slot.clone(), on_reset, Arc::new(|| {}));
            for ts in 1..=3 { remote.push(event(ts)); }
            wait_until("events", || timestamps(&local) == [1, 2, 3]);
            stop.store(true, Ordering::SeqCst);
            assert!(server.join().unwrap().is_ok());
            client.join().unwrap();
        });
        assert_eq!(*resets.lock().unwrap(), 0);
    }

    #[test]
    fn the_report_hook_runs_after_the_slot_holds_that_report() {
        let (_temp, root) = temp_root();
        let slot: Arc<Mutex<Option<Report>>> = Arc::default();
        let seen: Arc<Mutex<Vec<bool>>> = Arc::default();
        let on_report: Arc<dyn Fn() + Send + Sync> = { let (slot, seen) = (slot.clone(), seen.clone()); Arc::new(move || seen.lock().unwrap().push(last_report(&slot).is_some())) };
        let client = start_mirror(&root, Arc::new(|_| {}), Arc::new(EventStore::new(8)), slot.clone(), Arc::new(|| {}), on_report);
        wait_until("a hook call", || !seen.lock().unwrap().is_empty());
        client.join().unwrap();
        assert!(seen.lock().unwrap().iter().all(|had_report| *had_report));
    }

    /// Designed by the independent verifier. Real `serve` over `cap` events seeded with `seed`; counts the
    /// `on_reset` calls while `then` runs against the observer's store, and returns them with the last
    /// report and the local timestamps.
    fn count_resets_on_events(seed: &[u64], then: impl FnOnce(&EventStore), cap: usize) -> (u32, Report, Vec<u64>) {
        let (_temp, root) = temp_root();
        let (remote, usage, stop) = (EventStore::new(cap), UsageStore::new(), AtomicBool::new(false));
        for ts in seed { remote.push(event(*ts)); }
        let local = Arc::new(EventStore::new(64));
        let (resets, slot): (Arc<Mutex<u32>>, Arc<Mutex<Option<Report>>>) = Default::default();
        let on_reset: Arc<dyn Fn() + Send + Sync> = { let resets = resets.clone(); Arc::new(move || *resets.lock().unwrap() += 1) };
        std::thread::scope(|s| {
            let server = s.spawn(|| serve(&label(&root), Duration::from_secs(3), &remote, &usage, || HostStatus { capture_enabled: true }, &stop));
            let _guard = StopOnDrop(&stop);
            let client = start_mirror(&root, crate::observer::event_sink(local.clone(), Arc::new(|_| {})), local.clone(), slot.clone(), on_reset, Arc::new(|| {}));
            wait_until("a live report", || last_report(&slot).is_some_and(|r| matches!(r.status, Status::Live { .. } | Status::Gap { .. })));
            then(&remote);
            std::thread::sleep(Duration::from_millis(2500)); // bounded settle: a few 1 s polls
            stop.store(true, Ordering::SeqCst);
            assert!(server.join().unwrap().is_ok());
            client.join().unwrap();
        });
        let report = last_report(&slot).unwrap();
        let count = *resets.lock().unwrap();
        (count, report, timestamps(&local))
    }

    #[test]
    fn no_reset_for_an_empty_first_poll_or_ordinary_pages() {
        let (resets, report, _) = count_resets_on_events(&[], |_| {}, 64);
        assert_eq!((resets, report.counters.epoch_resets), (0, 0));
        let (resets, report, local) = count_resets_on_events(&[1, 2], |remote| remote.push(event(3)), 64);
        assert_eq!((resets, report.counters.epoch_resets, local), (0, 0, vec![1, 2, 3]));
    }

    #[test]
    fn retention_loss_is_a_gap_not_a_reset() {
        let (resets, report, _) = count_resets_on_events(&[1], |remote| for ts in 2..=12 { remote.push(event(ts)); }, 4);
        assert_eq!(resets, 0);
        assert!(report.counters.retention_losses >= 1, "{:?}", report.counters);
        assert_eq!(report.counters.epoch_resets, 0);
    }

    #[test]
    fn each_observer_clear_signals_exactly_one_reset_and_redelivers() {
        let (resets, report, local) = count_resets_on_events(&[1, 2, 3], |remote| { remote.clear(); remote.push(event(5)); }, 64);
        assert_eq!((resets, report.counters.epoch_resets, local), (1, 1, vec![5]));
    }

    #[test]
    fn label_depends_on_the_exact_root_spelling() {
        let (_temp, root) = temp_root();
        let base = root.as_path().to_str().unwrap().to_owned();
        let lbl = |s: &str| label(&DataRoot::new(std::path::PathBuf::from(s)).unwrap());
        let mut lower_drive = base.clone();
        lower_drive.replace_range(0..1, &base[0..1].to_lowercase());
        let variants = [
            format!("{base}\\"),
            base.replace(std::path::MAIN_SEPARATOR, "/"),
            lower_drive,
            format!("{base}\\sub\\.."),
            base.to_uppercase(),
        ];
        let expected = lbl(&base);
        assert_eq!(lbl(&base.clone()), expected, "identical spelling, same label");
        for (i, variant) in variants.iter().enumerate() {
            assert_ne!(lbl(variant), expected, "variant {i} ({variant}) must not share the label");
        }
    }

    #[test]
    fn dropping_the_client_without_join_still_ends_the_thread() {
        let (_temp, root) = temp_root();
        let local = Arc::new(EventStore::new(8));
        let slot: Arc<Mutex<Option<Report>>> = Arc::default();
        let client = start_mirror(&root, Arc::new(|_| {}), local, slot.clone(), Arc::new(|| {}), Arc::new(|| {}));
        wait_until("a first report", || last_report(&slot).is_some());
        drop(client);
        wait_until("the final report", || last_report(&slot).is_some_and(|r| r.ended == Some(End::Stopped)));
    }

    #[test]
    fn stop_and_join_with_no_observer_is_bounded() {
        let (_temp, root) = temp_root();
        let slot: Arc<Mutex<Option<Report>>> = Arc::default();
        let client = start_mirror(&root, Arc::new(|_| {}), Arc::new(EventStore::new(8)), slot.clone(), Arc::new(|| {}), Arc::new(|| {}));
        wait_until("a first report", || last_report(&slot).is_some());
        let started = Instant::now();
        client.stop();
        client.join().unwrap();
        assert!(started.elapsed() < Duration::from_millis(3 * 500 + 50 + 500), "{:?}", started.elapsed());
        let report = last_report(&slot).unwrap();
        assert_eq!(report.ended, Some(End::Stopped));
        assert_eq!(report.status, Status::ObserverUnavailable);
    }

    #[test]
    fn a_poisoned_report_slot_does_not_end_the_mirror() {
        let (_temp, root) = temp_root();
        let (remote, usage, stop) = (EventStore::new(64), UsageStore::new(), AtomicBool::new(false));
        let local = Arc::new(EventStore::new(64));
        let slot: Arc<Mutex<Option<Report>>> = Arc::default();
        let poisoner = slot.clone();
        assert!(std::thread::spawn(move || { let _held = poisoner.lock().unwrap(); panic!("poison the slot"); }).join().is_err());
        assert!(slot.is_poisoned());
        std::thread::scope(|s| {
            let server = s.spawn(|| serve(&label(&root), Duration::from_secs(3), &remote, &usage, || HostStatus { capture_enabled: true }, &stop));
            let _guard = StopOnDrop(&stop);
            let client = start_mirror(&root, crate::observer::event_sink(local.clone(), Arc::new(|_| {})), local.clone(), slot.clone(), Arc::new(|| {}), Arc::new(|| {}));
            remote.push(event(1));
            wait_until("an event after poisoning", || timestamps(&local) == [1]);
            remote.push(event(2));
            wait_until("the slot to keep updating", || last_report(&slot).is_some_and(|r| r.counters.events_applied == 2 && r.ended.is_none()));
            assert!(!client.is_finished());
            stop.store(true, Ordering::SeqCst);
            assert!(server.join().unwrap().is_ok());
            assert!(client.join().is_ok());
        });
    }
}

mod claude_status_merge {
    use super::merge_observer_claude_status as merge;
    use crate::usage::{ClaudeUsageState, ClaudeUsageStatus, OauthState, OauthStatus};

    fn oauth(state: OauthState) -> OauthStatus { OauthStatus { state, retry_in_mins: Some(4) } }

    #[test]
    fn the_observers_statusline_half_replaces_state_and_time_and_keeps_the_local_oauth() {
        let local = ClaudeUsageStatus::default().with_oauth(oauth(OauthState::RateLimited), 10);
        let observed = ClaudeUsageStatus::received(true, 50);
        let merged = merge(&local, observed);
        assert_eq!((merged.state, merged.last_received_ms, merged.oauth), (ClaudeUsageState::Available, Some(50), Some(oauth(OauthState::RateLimited))));
    }

    #[test]
    fn the_observers_own_oauth_is_ignored() {
        let local = ClaudeUsageStatus::received(false, 5);
        let observed = ClaudeUsageStatus::received(true, 9).with_oauth(oauth(OauthState::Unauthorized), 9);
        assert_eq!(merge(&local, observed).oauth, None, "local had none; the observer's is not adopted");
    }

    #[test]
    fn a_later_local_oauth_poll_keeps_the_merged_statusline_half() {
        let merged = merge(&ClaudeUsageStatus::default(), ClaudeUsageStatus::received(false, 7));
        let after_poll = merged.with_oauth(oauth(OauthState::Network), 99);
        assert_eq!((after_poll.state, after_poll.last_received_ms, after_poll.oauth), (ClaudeUsageState::ConnectedWithoutLimits, Some(7), Some(oauth(OauthState::Network))));
    }
}

mod claude_status_merge_guard {
    use super::merge_observer_claude_status as merge;
    use crate::usage::{ClaudeUsageState, ClaudeUsageStatus, OauthState, OauthStatus};

    fn ok() -> OauthStatus { OauthStatus { state: OauthState::Ok, retry_in_mins: None } }

    // Designed by the independent verifier.
    #[test]
    fn an_older_observer_report_never_overwrites_a_newer_local_oauth_success() {
        let local = ClaudeUsageStatus::default().with_oauth(ok(), 105);
        let merged = merge(&local, ClaudeUsageStatus::received(false, 100));
        assert_eq!((merged.state, merged.last_received_ms, merged.oauth), (ClaudeUsageState::Available, Some(105), Some(ok())));
    }

    #[test]
    fn equal_newer_and_missing_times_apply_the_observers_half() {
        let local = ClaudeUsageStatus::received(true, 100);
        assert_eq!(merge(&local, ClaudeUsageStatus::received(false, 100)).state, ClaudeUsageState::ConnectedWithoutLimits);
        assert_eq!(merge(&local, ClaudeUsageStatus::received(false, 101)).last_received_ms, Some(101));
        let never = ClaudeUsageStatus::default();
        assert_eq!(merge(&never, ClaudeUsageStatus::default()).state, ClaudeUsageState::WaitingForStatusline, "both None applies");
        assert_eq!(merge(&never, ClaudeUsageStatus::received(true, 1)).last_received_ms, Some(1), "None is oldest");
        assert_eq!(merge(&local, ClaudeUsageStatus::default()).last_received_ms, Some(100), "observer None is older than a local time");
    }
}
