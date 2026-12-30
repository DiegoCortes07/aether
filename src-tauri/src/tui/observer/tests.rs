use super::*;
use crate::model::{Agent, AgentEvent, Kind};
use crate::observer::api::{HostFacts, HostStatus};
use crate::observer::cli::label;
use crate::observer::mirror::{query, Query, Status};
use crate::observer::ownership::Ownership;
use crate::observer::server::serve;
use crate::observer::startup::{LaunchFailure, LaunchResult};
use crate::store::EventStore;
use crate::usage::{ClaudeUsageState, ClaudeUsageStatus, PlanUsage, UsageStore};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

// ---------- HUD words: the fixed table of the observer badge ----------

fn text(view: Value) -> String {
    badge(&view, 1_000_000).unwrap().text
}

fn client(mirror: Value) -> Value {
    json!({ "mode": "client", "mirror": mirror, "usageMergeRunning": true, "observer": null, "launch": null })
}

#[test]
fn each_mirror_status_has_its_exact_spanish_word() {
    // One word per mirror status.
    for (status, word) in [
        ("live", "Observador conectado"),
        ("gap", "Historial incompleto"),
        ("busy", "Observador ocupado"),
        ("unavailable", "Sin observador"),
        ("rejected", "Conexión rechazada"),
        ("disconnected", "Conexión perdida"),
        ("observerError", "Error del observador"),
        ("notConnected", "Conectando…"),
    ] {
        assert_eq!(text(client(json!({ "status": status, "lastOkAtMs": null }))), word, "{status}");
    }
}

#[test]
fn a_missing_mirror_reads_as_connecting_and_unknown_words_are_never_echoed() {
    assert_eq!(text(json!({ "mode": "client", "mirror": null, "launch": null })), "Conectando…"); // the default
    for status in ["totally-new", "", "__proto__", "toString"] {
        assert_eq!(text(client(json!({ "status": status }))), "Estado desconocido", "{status}");
    }
    assert_eq!(text(client(json!({ "status": 7 }))), "Estado desconocido");
    assert_eq!(text(json!({ "mode": "weird" })), "Estado desconocido"); // an unknown mode
    assert_eq!(text(json!({ "mode": null })), "Estado desconocido");
}

#[test]
fn an_ended_mirror_says_so_and_beats_every_status() {
    // An ended reason wins over the status.
    assert_eq!(text(client(json!({ "status": "live", "endedReason": "stopped" }))), "Observación detenida");
    assert_eq!(text(client(json!({ "status": "live", "endedReason": "panicked" }))), "Observación caída");
    assert_eq!(text(client(json!({ "status": "live", "endedReason": "new" }))), "Estado desconocido");
}

#[test]
fn a_live_or_gap_link_older_than_15_seconds_is_unconfirmed() {
    // STALE_MS = 15000, compared with `>`
    let now = 1_000_000;
    for (age, live_word) in [(0, "Observador conectado"), (15_000, "Observador conectado"), (15_001, "Sin confirmar")] {
        let view = client(json!({ "status": "live", "lastOkAtMs": now - age }));
        assert_eq!(badge(&view, now).unwrap().text, live_word, "age {age}");
    }
    assert_eq!(badge(&client(json!({ "status": "gap", "lastOkAtMs": now - 20_000 })), now).unwrap().text, "Sin confirmar");
    // Only live/gap can be stale; a failed link keeps its own word.
    assert_eq!(badge(&client(json!({ "status": "unavailable", "lastOkAtMs": now - 60_000 })), now).unwrap().text, "Sin observador");
    // A clock behind the observation never goes negative.
    assert_eq!(badge(&client(json!({ "status": "live", "lastOkAtMs": now + 5 })), now).unwrap().text, "Observador conectado");
}

#[test]
fn the_detail_lines_keep_the_fixed_copy_and_only_known_causes() {
    let view = json!({
        "mode": "client",
        "mirror": { "status": "gap", "gapCause": "epochMismatch", "lastOkAtMs": 990_000u64, "omitted": 3, "retentionLosses": 2, "epochResets": 1 },
        "usageMergeRunning": false,
        "observer": { "captureEnabled": true, "writeFailures": 4 },
        "launch": { "outcome": "launched", "reason": null },
    });
    let b = badge(&view, 1_000_000).unwrap();
    assert_eq!(b.text, "Historial incompleto");
    assert!(b.warn);
    assert_eq!(
        b.lines,
        [
            "Este proceso refleja al observador de otra instancia.",
            "Observador iniciado por esta ventana",
            "Causa del hueco: el observador se reinició",
            "Última observación hace 10 s",
            "Eventos omitidos: 3",
            "Pérdidas de historial: 2",
            "Reinicios del observador: 1",
            "Fallos de escritura del observador: 4",
            "Uso del observador sin actualizar",
            "Datos del observador posiblemente desactualizados", // a gap is not a live link
        ]
    );
    for (cause, word) in [("retentionLoss", "pérdida de retención"), ("futureCursor", "cursor adelantado")] {
        let lines = badge(&client(json!({ "status": "gap", "gapCause": cause })), 0).unwrap().lines;
        assert!(lines.contains(&format!("Causa del hueco: {word}")), "{lines:?}");
    }
    let lines = badge(&client(json!({ "status": "gap", "gapCause": "secret path" })), 0).unwrap().lines;
    assert!(lines.iter().all(|l| !l.contains("secret")), "{lines:?}");
    let joined = badge(&json!({ "mode": "client", "mirror": null, "launch": { "outcome": "joined" } }), 0).unwrap().lines;
    assert!(joined.contains(&"Observador ya en ejecución".to_string()));
}

#[test]
fn observer_facts_are_flagged_as_possibly_stale_unless_the_link_is_live_and_recent() {
    let facts = json!({ "captureEnabled": true, "writeFailures": null });
    let mut view = client(json!({ "status": "live", "lastOkAtMs": 999_000u64 }));
    view["observer"] = facts.clone();
    let stale_note = "Datos del observador posiblemente desactualizados".to_string();
    assert!(!badge(&view, 1_000_000).unwrap().lines.contains(&stale_note));
    let mut down = client(json!({ "status": "unavailable", "lastOkAtMs": 999_000u64 }));
    down["observer"] = facts;
    assert!(badge(&down, 1_000_000).unwrap().lines.contains(&stale_note));
}

#[test]
fn owner_unguarded_and_fallback_words_are_fixed() {
    // The owner, unguarded and fallback words.
    let fallback = |reason: &str| json!({ "mode": "owner", "launch": { "outcome": "fallback", "reason": reason } });
    for (reason, why) in [
        ("spawnFailed", "no se pudo lanzar el proceso"),
        ("exitedEarly", "el observador terminó al iniciar"),
        ("notReady", "el observador no respondió a tiempo"),
        ("unheard-of", "desconocido"),
    ] {
        let b = badge(&fallback(reason), 0).unwrap();
        assert_eq!(b.text, "Captura local (sin observador)");
        assert!(b.warn);
        assert_eq!(b.lines.last().unwrap(), &format!("Motivo: {why}"));
    }
    let disabled = badge(&json!({ "mode": "owner", "launch": { "outcome": "disabled" } }), 0).unwrap();
    assert_eq!((disabled.text.as_str(), disabled.warn), ("Captura local", false));
    assert!(badge(&json!({ "mode": "owner", "launch": null }), 0).is_none());
    assert_eq!(badge(&json!({ "mode": "unguarded" }), 0).unwrap().text, "Captura sin propietario");
    assert!(badge(&json!(null), 0).is_none());
    assert!(badge(&json!("client"), 0).is_none());
}

#[test]
fn a_client_fallback_not_ready_adds_the_not_ready_note() {
    let view = json!({ "mode": "client", "mirror": { "status": "unavailable" }, "launch": { "outcome": "fallback", "reason": "notReady" } });
    assert!(badge(&view, 0).unwrap().lines.contains(&"El observador no respondió al iniciar.".to_string()));
}

#[test]
fn the_hud_line_is_the_word_plus_the_launch_reason_only_after_a_failed_launch() {
    let ok = client(json!({ "status": "live" }));
    assert_eq!(hud_text(&ok, 0), "Observador conectado");
    let mut failed = client(json!({ "status": "unavailable" }));
    failed["launch"] = json!({ "outcome": "fallback", "reason": "spawnFailed" });
    assert_eq!(hud_text(&failed, 0), "Sin observador · Motivo: no se pudo lanzar el proceso");
    failed["launch"] = json!({ "outcome": "fallback", "reason": "who-knows" });
    assert_eq!(hud_text(&failed, 0), "Sin observador · Motivo: desconocido");
    // A view with nothing to show (the quiet owner) is not silently blank.
    assert_eq!(hud_text(&json!({ "mode": "owner", "launch": null }), 0), "Estado desconocido");
}

// ---------- launch wait ----------

#[test]
fn a_launch_that_takes_longer_than_the_threshold_prints_the_notice_once() {
    let shown = AtomicUsize::new(0);
    let out = with_wait_notice(Duration::from_millis(40), || { shown.fetch_add(1, Ordering::SeqCst); }, || {
        std::thread::sleep(Duration::from_millis(400));
        7
    });
    assert_eq!((out, shown.load(Ordering::SeqCst)), (7, 1));
}

#[test]
fn a_quick_launch_prints_nothing() {
    let shown = AtomicUsize::new(0);
    let started = Instant::now();
    let out = with_wait_notice(Duration::from_secs(5), || { shown.fetch_add(1, Ordering::SeqCst); }, || "done");
    assert_eq!(out, "done");
    assert_eq!(shown.load(Ordering::SeqCst), 0);
    assert!(started.elapsed() < Duration::from_secs(2), "the notice thread must not hold the caller until the threshold");
}

#[test]
fn the_notice_is_the_fixed_spanish_line_after_500_ms() {
    assert_eq!(WAIT_NOTICE, "aether-tui: esperando al observador…");
    assert_eq!(WAIT_NOTICE_AFTER, Duration::from_millis(500));
}

// ---------- session ----------

struct Temp(std::path::PathBuf);
impl Drop for Temp {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn temp_root() -> (Temp, DataRoot) {
    let temp = Temp(std::env::temp_dir().join(format!("aether-tui-session-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir_all(&temp.0).unwrap();
    let root = DataRoot::new(temp.0.clone()).unwrap();
    (temp, root)
}

fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(started.elapsed() < Duration::from_secs(10), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A failed assertion must not leave `serve` running: `thread::scope` would wait for it forever.
struct StopOnDrop<'a>(&'a AtomicBool);
impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) { self.0.store(true, Ordering::SeqCst); }
}

fn event(ts: u64) -> AgentEvent { AgentEvent::new(Agent::Claude, "s", ts, Kind::ToolStart) }

fn timestamps(session: &Session) -> Vec<u64> { session.snapshot().events.iter().map(|e| e.ts).collect() }

fn view_json(session: &Session) -> Value { serde_json::to_value(session.status()).unwrap() }

#[test]
fn a_launched_observer_is_mirrored_into_local_stores_only() {
    let (_temp, root) = temp_root();
    let (remote, usage, stop) = (EventStore::new(64), UsageStore::new(), AtomicBool::new(false));
    usage.set(PlanUsage { agent: Agent::Claude, plan: None, windows: vec![], updated_ms: 7, source: "test".into() });
    let claude = ClaudeUsageStatus { state: ClaudeUsageState::Available, last_received_ms: Some(5), oauth: None };
    std::thread::scope(|s| {
        let server = s.spawn(|| serve(&label(&root), Duration::from_secs(3), &remote, &usage, || HostFacts { status: HostStatus { capture_enabled: true }, claude: Some(claude.clone()), write_failures: Some(2), feed: None, away: None, agy: None }, &stop));
        let _guard = StopOnDrop(&stop);
        // The first usage query is immediate and the next is 10 s away: start the session only once the server listens.
        let slot: std::sync::Arc<std::sync::Mutex<Option<crate::observer::mirror::Report>>> = Default::default();
        let gate = crate::observer::startup::start_mirror(
            &root, crate::observer::event_sink(Arc::new(EventStore::new(8)), Arc::new(|_| {})), Arc::new(EventStore::new(8)), slot.clone(), Arc::new(|| {}), Arc::new(|| {}),
        );
        wait_until("the server to answer", || slot.lock().unwrap().is_some_and(|r| matches!(r.status, Status::Live { .. })));
        gate.join().unwrap();
        let mut session = start(&root, |_| LaunchResult::Running);
        for ts in 1..=3 { remote.push(event(ts)); }
        wait_until("events", || timestamps(&session) == [1, 2, 3]);
        wait_until("usage, claude status and facts", || {
            let snap = session.snapshot();
            snap.usage.len() == 1 && snap.claude == claude && !view_json(&session)["observer"].is_null()
        });
        let view = view_json(&session);
        assert_eq!(view["mode"], "client");
        assert_eq!(view["launch"], json!({ "outcome": "launched", "reason": null }));
        assert_eq!(view["mirror"]["status"], "live");
        assert_eq!(view["usageMergeRunning"], true);
        assert_eq!(view["observer"], json!({ "captureEnabled": true, "writeFailures": 2 }));
        assert!(matches!(session.snapshot().report.unwrap().status, Status::Live { .. }));
        assert_eq!(session.hud().word, "Observador conectado");
        assert_eq!(session.hud().segments[0], "Claude sin lectura (Esperando a Claude…)", "the observer sent Claude status Available without windows");
        // The observer cleared its list: the local store follows (clear → store.clear()).
        remote.clear();
        remote.push(event(10));
        wait_until("clear then refill", || timestamps(&session) == [10]);

        // Stop is bounded and afterwards nothing writes into the stores.
        let started = Instant::now();
        assert!(session.stop(), "both workers ended cleanly");
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
        let (events, report) = (timestamps(&session), session.snapshot().report);
        remote.push(event(11));
        std::thread::sleep(Duration::from_millis(1300)); // longer than the 1 s poll interval
        assert_eq!(timestamps(&session), events);
        assert_eq!(session.snapshot().report, report);
        assert!(session.stop(), "stopping twice is harmless");
        stop.store(true, Ordering::SeqCst);
        assert!(server.join().unwrap().is_ok());
    });
    // No Memory anywhere: the TUI never opens the database and never writes the root.
    assert!(!root.memory_path().exists());
    assert!(!root.as_path().join("observer.lock").exists());
}

#[test]
fn a_joined_observer_reports_joined() {
    let (_temp, root) = temp_root();
    let mut session = start(&root, |_| LaunchResult::AlreadyRunning);
    assert_eq!(view_json(&session)["launch"], json!({ "outcome": "joined", "reason": null }));
    assert!(session.stop());
}

// The three tests below and the stress were designed by the independent verifier of T8a.

#[test]
fn a_failed_launch_never_creates_or_takes_the_ownership_lock() {
    let (_temp, root) = temp_root();
    let mut session = start(&root, |_| LaunchResult::Failed(LaunchFailure::NotReady));
    assert!(!root.as_path().join("observer.lock").exists());
    assert_eq!(view_json(&session)["launch"], json!({ "outcome": "fallback", "reason": "notReady" }));
    assert!(session.stop());
}

#[test]
fn the_actual_failure_reason_passes_through_and_nothing_is_captured() {
    for (failure, reason, why) in [
        (LaunchFailure::SpawnFailed, "spawnFailed", "no se pudo lanzar el proceso"),
        (LaunchFailure::ExitedEarly(3), "exitedEarly", "el observador terminó al iniciar"),
        (LaunchFailure::NotReady, "notReady", "el observador no respondió a tiempo"),
    ] {
        let (_temp, root) = temp_root();
        let mut session = start(&root, |_| LaunchResult::Failed(failure));
        assert!(!root.as_path().join("observer.lock").exists(), "{reason}");
        wait_until("an honest status", || matches!(session.snapshot().report.map(|r| r.status), Some(Status::ObserverUnavailable)));
        let view = view_json(&session);
        assert_eq!(view["mode"], "client", "{reason}");
        assert_eq!(view["launch"], json!({ "outcome": "fallback", "reason": reason }));
        assert_eq!(session.hud().word, format!("Sin observador · Motivo: {why}"));
        assert!(timestamps(&session).is_empty());
        assert!(session.snapshot().usage.is_empty());
        assert!(!root.memory_path().exists());
        assert!(session.stop());
    }
}

#[test]
fn a_failed_launch_does_not_create_an_absent_root() {
    let absent = std::env::temp_dir().join(format!("aether-tui-absent-{}", uuid::Uuid::new_v4()));
    let root = DataRoot::new(absent.clone()).unwrap();
    let mut session = start(&root, |_| LaunchResult::Failed(LaunchFailure::SpawnFailed));
    assert!(session.stop());
    assert!(!absent.exists(), "the terminal must never create the observer's folder");
}

#[test]
fn a_root_held_by_someone_else_is_left_alone() {
    let (_temp, root) = temp_root();
    let held = Ownership::try_acquire(&root).unwrap().unwrap();
    let mut session = start(&root, |_| LaunchResult::Failed(LaunchFailure::ExitedEarly(3)));
    assert_eq!(view_json(&session)["launch"], json!({ "outcome": "fallback", "reason": "exitedEarly" }));
    assert!(session.stop());
    drop(held);
}

#[test]
fn the_status_accessor_matches_the_snapshot_view_without_cloning_events() {
    let (_temp, root) = temp_root();
    let mut session = start(&root, |_| LaunchResult::AlreadyRunning);
    assert_eq!(serde_json::to_value(session.status()).unwrap()["launch"], json!({ "outcome": "joined", "reason": null }));
    assert!(session.stop());
}

#[test]
fn an_observer_that_appears_later_is_picked_up_by_a_client_that_started_unavailable() {
    let (_temp, root) = temp_root();
    let mut session = start(&root, |_| LaunchResult::Failed(LaunchFailure::NotReady));
    wait_until("unavailable", || matches!(session.snapshot().report.map(|r| r.status), Some(Status::ObserverUnavailable)));
    let (remote, usage, stop) = (EventStore::new(8), UsageStore::new(), AtomicBool::new(false));
    remote.push(event(42));
    std::thread::scope(|s| {
        let server = s.spawn(|| serve(&label(&root), Duration::from_secs(3), &remote, &usage, || HostStatus { capture_enabled: true }, &stop));
        let _guard = StopOnDrop(&stop);
        wait_until("the late observer", || timestamps(&session) == [42]);
        assert!(session.stop());
        stop.store(true, Ordering::SeqCst);
        assert!(server.join().unwrap().is_ok());
    });
}

#[test]
fn dropping_a_session_joins_its_workers_too() {
    let (_temp, root) = temp_root();
    let session = start(&root, |_| LaunchResult::Running);
    let started = Instant::now();
    drop(session);
    assert!(started.elapsed() < Duration::from_secs(3));
}

fn round(offset_us: i64) -> (bool, bool, bool) {
    let root = temp_root().1;
    let child_root = DataRoot::new(root.as_path().to_path_buf()).unwrap();
    let mut handle = None;
    let launcher = |_: &DataRoot| {
        let t0 = Instant::now();
        let target = t0 + Duration::from_nanos((3_000_000i64 + offset_us * 1000).max(0) as u64);
        handle = Some(std::thread::spawn(move || {
            while Instant::now() < target { std::hint::spin_loop(); }
            Ownership::try_acquire(&child_root)
        }));
        while t0.elapsed() < Duration::from_millis(3) { std::hint::spin_loop(); }
        LaunchResult::Failed(LaunchFailure::NotReady)
    };
    let session = start(&root, launcher);
    let child = handle.unwrap().join().unwrap();
    let (won, lost) = (matches!(child, Ok(Some(_))), matches!(child, Ok(None)));
    let free = Ownership::try_acquire(&root).map(|g| g.is_some()).unwrap_or(false);
    drop(session);
    (won, lost, free)
}

#[test]
#[ignore = "stress: ~2 min"]
fn a_slow_child_is_never_orphaned_by_the_tui() {
    let mut orphans = 0;
    for off in (-300i64..=700).step_by(25) {
        for _ in 0..40 { let (_, lost, free) = round(off); if lost && free { orphans += 1; } }
    }
    println!("orphans: {orphans}");
    assert_eq!(orphans, 0);
}

// ---------- what the panels read (T8c) ----------

#[test]
fn coverage_is_live_exactly_when_the_badge_says_the_observer_is_connected() {
    use crate::tui::radar::Coverage;
    let now = 1_000_000u64;
    let mut checked = 0;
    for status in ["live", "gap", "busy", "unavailable", "rejected", "disconnected", "observerError", "notConnected", "weird"] {
        for ended in [json!(null), json!("stopped"), json!("panicked"), json!("")] {
            for last_ok in [json!(null), json!(now), json!(now - 14_999), json!(now - 15_001), json!(now + 5_000)] {
                let view = client(json!({ "status": status, "lastOkAtMs": last_ok, "endedReason": ended }));
                let live = coverage(&view, now) == Coverage::Live;
                assert_eq!(live, badge(&view, now).unwrap().text == "Observador conectado", "{view}");
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 9 * 4 * 5);
    assert_eq!(coverage(&json!({ "mode": "client", "mirror": null }), now), Coverage::Incomplete);
    assert_eq!(coverage(&json!({}), now), Coverage::Incomplete);
}

#[test]
fn the_local_offset_is_a_real_timezone_offset() {
    let offset = local_offset_min();
    assert!((-14 * 60..=14 * 60).contains(&offset), "{offset}");
}

#[test]
fn the_panels_clone_the_event_store_only_when_the_change_token_moved() {
    use crate::tui::radar::Coverage;
    let (_temp, root) = temp_root();
    let mut session = start(&root, |_| LaunchResult::Failed(LaunchFailure::NotReady));
    wait_until("unavailable", || matches!(session.snapshot().report.map(|r| r.status), Some(Status::ObserverUnavailable)));
    let first = session.mirror(None);
    assert!(first.events.is_some(), "a caller with no token gets the events");
    assert_eq!(first.coverage, Coverage::Incomplete, "an unavailable observer is not live");
    let again = session.mirror(Some(&first.key));
    assert!(again.events.is_none(), "same token: nothing cloned");
    assert_eq!(again.key, first.key);
    assert!(session.mirror(Some(&[u64::MAX; 3])).events.is_some(), "a different token refetches");
    assert!(session.stop());
}

// ---------- T20f (S27): what is left in DeepSeek ----------

#[test]
fn a_session_built_by_start_reads_no_balance_and_shows_none() {
    // Only `start_real` gives the session a balance reader: every other session, the tests' included, never touches the
    // credential store or the network, and its quota panel has no DeepSeek entry.
    let (_temp, root) = temp_root();
    let mut session = start(&root, |_| LaunchResult::Failed(LaunchFailure::NotReady));
    assert!(session.balance.is_none());
    assert!(session.hud().quota.entries.iter().all(|e| e.id != "deepseek"));
    assert!(session.stop());
}

#[test]
fn the_hud_of_a_session_carries_the_last_balance_reading_and_stop_ends_its_reader() {
    use crate::deepseek_balance::Report;
    let (_temp, root) = temp_root();
    let mut session = start(&root, |_| LaunchResult::Failed(LaunchFailure::NotReady));
    let reads = std::sync::Arc::new(AtomicUsize::new(0));
    let count = reads.clone();
    session.balance = Some(Balance::start(Duration::from_millis(5), move |_| {
        count.fetch_add(1, Ordering::SeqCst);
        Report::Ok { available: true, currency: "USD".into(), total: 7.25, granted: 0.0, topped_up: 7.25, updated_ms: 1 }
    }));
    let start_at = Instant::now();
    while session.hud().quota.entries.iter().all(|e| e.id != "deepseek") {
        assert!(start_at.elapsed() < Duration::from_secs(5), "the reading never reached the HUD");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(session.hud().segments.last().map(String::as_str), Some("DeepSeek Saldo $7.25"));
    // Stopping the session drops the reader: no reading after it, and the HUD no longer lists DeepSeek.
    assert!(session.stop());
    assert!(session.balance.is_none());
    std::thread::sleep(Duration::from_millis(40));
    let after = reads.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(reads.load(Ordering::SeqCst), after);
    assert!(session.hud().quota.entries.iter().all(|e| e.id != "deepseek"));
}

// ---------- an observer built from other code is replaced, not warned about ----------

use std::cell::{Cell, RefCell};

/// An observer that reports `build`, accepts or refuses a stop and leaves after `leaves_after` questions (`None`: never).
struct Fake {
    build: Option<Option<String>>,
    stop_ok: bool,
    leaves_after: Option<usize>,
    asked: Cell<usize>,
    log: RefCell<Vec<&'static str>>,
    naps: Cell<u32>,
}

impl Fake {
    fn new(build: Option<Option<&str>>) -> Self {
        Self { build: build.map(|b| b.map(str::to_owned)), stop_ok: true, leaves_after: Some(2), asked: Cell::new(0), log: RefCell::default(), naps: Cell::new(0) }
    }
}

impl Observed for Fake {
    fn build(&self) -> Option<Option<String>> { self.log.borrow_mut().push("build"); self.build.clone() }
    fn stop(&self) -> bool { self.log.borrow_mut().push("stop"); self.stop_ok }
    fn gone(&self) -> bool {
        self.asked.set(self.asked.get() + 1);
        self.leaves_after.is_some_and(|n| self.asked.get() > n)
    }
    fn nap(&self, _: Duration) { self.naps.set(self.naps.get() + 1); }
}

/// A launcher that answers `answers` in turn (the last repeats) and counts its calls.
fn launcher<'a>(answers: &'a [LaunchResult], calls: &'a Cell<usize>) -> impl Fn(&DataRoot) -> LaunchResult + 'a {
    move |_| {
        let i = calls.get();
        calls.set(i + 1);
        answers[i.min(answers.len() - 1)]
    }
}

const OWN: &str = "build-new";

#[test]
fn an_observer_of_another_build_is_stopped_and_replaced_by_one_of_this_build() {
    let (_temp, root) = temp_root();
    let (observed, calls) = (Fake::new(Some(Some("build-old"))), Cell::new(0));
    let out = launch_current(&root, OWN, launcher(&[LaunchResult::AlreadyRunning, LaunchResult::Running], &calls), &observed);
    assert_eq!(out, LaunchResult::Running, "the second launch is what stands");
    assert_eq!(calls.get(), 2);
    assert_eq!(*observed.log.borrow(), ["build", "stop"], "asked its build once, then told it to stop");
    assert_eq!(observed.naps.get(), 2, "waited for it to leave, polling, before launching again");
}

#[test]
fn an_observer_that_predates_build_identity_counts_as_another_build() {
    let (_temp, root) = temp_root();
    let (observed, calls) = (Fake::new(Some(None)), Cell::new(0));
    let out = launch_current(&root, OWN, launcher(&[LaunchResult::AlreadyRunning, LaunchResult::Running], &calls), &observed);
    assert_eq!((out, calls.get()), (LaunchResult::Running, 2));
}

#[test]
fn an_observer_of_this_build_is_joined_untouched() {
    let (_temp, root) = temp_root();
    let (observed, calls) = (Fake::new(Some(Some(OWN))), Cell::new(0));
    let out = launch_current(&root, OWN, launcher(&[LaunchResult::AlreadyRunning], &calls), &observed);
    assert_eq!((out, calls.get()), (LaunchResult::AlreadyRunning, 1));
    assert_eq!(*observed.log.borrow(), ["build"], "never stopped");
}

#[test]
fn a_fresh_launch_or_a_failed_one_asks_nothing_about_the_build() {
    let (_temp, root) = temp_root();
    for first in [LaunchResult::Running, LaunchResult::Failed(LaunchFailure::NotReady), LaunchResult::Failed(LaunchFailure::SpawnFailed), LaunchResult::Failed(LaunchFailure::ExitedEarly(3))] {
        let (observed, calls) = (Fake::new(Some(Some("build-old"))), Cell::new(0));
        assert_eq!(launch_current(&root, OWN, launcher(&[first], &calls), &observed), first);
        assert!(observed.log.borrow().is_empty() && calls.get() == 1, "{first:?}");
    }
}

#[test]
fn an_observer_that_does_not_answer_about_its_build_is_left_alone() {
    let (_temp, root) = temp_root();
    let (observed, calls) = (Fake::new(None), Cell::new(0));
    let out = launch_current(&root, OWN, launcher(&[LaunchResult::AlreadyRunning, LaunchResult::Running], &calls), &observed);
    assert_eq!((out, calls.get()), (LaunchResult::AlreadyRunning, 1), "busy or refused is not proof of another build");
    assert_eq!(*observed.log.borrow(), ["build"]);
}

#[test]
fn a_refused_stop_keeps_the_observer_that_was_joined() {
    let (_temp, root) = temp_root();
    let mut observed = Fake::new(Some(Some("build-old")));
    observed.stop_ok = false;
    let calls = Cell::new(0);
    let out = launch_current(&root, OWN, launcher(&[LaunchResult::AlreadyRunning, LaunchResult::Running], &calls), &observed);
    assert_eq!((out, calls.get(), observed.naps.get()), (LaunchResult::AlreadyRunning, 1, 0), "no waiting and no second launch");
}

#[test]
fn an_observer_that_will_not_leave_is_given_a_bounded_time_and_then_kept() {
    let (_temp, root) = temp_root();
    let mut observed = Fake::new(Some(Some("build-old")));
    observed.leaves_after = None;
    let calls = Cell::new(0);
    let out = launch_current(&root, OWN, launcher(&[LaunchResult::AlreadyRunning, LaunchResult::Running], &calls), &observed);
    assert_eq!((out, calls.get()), (LaunchResult::AlreadyRunning, 1), "the first answer stands, nothing was launched over a live one");
    assert_eq!(observed.naps.get(), (REPLACE_WAIT.as_millis() / REPLACE_POLL.as_millis()) as u32, "exactly the wait, in polls");
}

#[test]
fn only_one_replacement_is_made_per_start() {
    let (_temp, root) = temp_root();
    let (observed, calls) = (Fake::new(Some(Some("build-old"))), Cell::new(0));
    let out = launch_current(&root, OWN, launcher(&[LaunchResult::AlreadyRunning], &calls), &observed);
    assert_eq!((out, calls.get()), (LaunchResult::AlreadyRunning, 2), "another observer won the race: joined, no second stop");
    assert_eq!(observed.log.borrow().iter().filter(|w| **w == "stop").count(), 1);
}

#[test]
fn a_session_started_over_a_replaced_observer_says_launched() {
    let (_temp, root) = temp_root();
    let (observed, calls) = (Fake::new(Some(Some("build-old"))), Cell::new(0));
    let mut session = start(&root, |r| launch_current(r, OWN, launcher(&[LaunchResult::AlreadyRunning, LaunchResult::Running], &calls), &observed));
    assert_eq!(view_json(&session)["launch"], json!({ "outcome": "launched", "reason": null }));
    assert!(session.stop());
}

#[test]
fn the_real_observer_is_asked_its_build_through_its_pipe_and_is_gone_once_it_stops() {
    let (_temp, root) = temp_root();
    let (remote, usage, stop) = (EventStore::new(8), UsageStore::new(), AtomicBool::new(false));
    std::thread::scope(|s| {
        let server = s.spawn(|| serve(&label(&root), Duration::from_secs(3), &remote, &usage, || HostFacts { status: HostStatus { capture_enabled: true }, claude: None, write_failures: None, feed: None, away: None, agy: None }, &stop));
        let live = Live::new(&root);
        wait_until("the server to answer", || live.build().is_some());
        assert_eq!(live.build(), Some(Some(BUILD_ID.to_owned())), "the serving binary's own identity");
        assert!(!live.gone(), "an observer that answers has not left");
        stop.store(true, Ordering::SeqCst);
        assert!(server.join().unwrap().is_ok());
        wait_until("the pipe to close", || live.gone());
        assert_eq!(live.build(), None, "nobody answers any more");
    });
}

fn feed_of(source: crate::agent_feed::schedule::Source, session: &str, coverage: crate::agent_feed::Coverage) -> crate::agent_feed::worker::CoverageSnapshot {
    Arc::new(Mutex::new(vec![(crate::agent_feed::schedule::StreamKey { source, session_id: session.to_owned(), actor_id: None }, coverage)]))
}

#[test]
fn the_observers_feed_coverage_is_mirrored_into_the_sessions_snapshot() {
    use crate::agent_feed::{schedule::Source, Coverage};
    let (_temp, root) = temp_root();
    let (remote, usage, stop) = (EventStore::new(8), UsageStore::new(), AtomicBool::new(false));
    let observed = feed_of(Source::Codex, "c1", Coverage::Partial);
    std::thread::scope(|s| {
        let server = s.spawn(|| serve(&label(&root), Duration::from_secs(3), &remote, &usage, || HostFacts { status: HostStatus { capture_enabled: true }, claude: None, write_failures: None, feed: Some(observed.clone()), away: None, agy: None }, &stop));
        let _guard = StopOnDrop(&stop);
        let slot: Arc<Mutex<Option<crate::observer::mirror::Report>>> = Default::default();
        let gate = crate::observer::startup::start_mirror(
            &root, crate::observer::event_sink(Arc::new(EventStore::new(8)), Arc::new(|_| {})), Arc::new(EventStore::new(8)), slot.clone(), Arc::new(|| {}), Arc::new(|| {}),
        );
        wait_until("the server to answer", || slot.lock().unwrap().is_some_and(|r| matches!(r.status, Status::Live { .. })));
        gate.join().unwrap();
        let mut session = start(&root, |_| LaunchResult::Running);
        let mirrored = session.chat_feed();
        assert!(mirrored.lock().unwrap().is_empty(), "nothing is known before the first answer");
        wait_until("the coverage", || !mirrored.lock().unwrap().is_empty());
        assert_eq!(*mirrored.lock().unwrap(), vec![(crate::agent_feed::schedule::StreamKey { source: Source::Codex, session_id: "c1".into(), actor_id: None }, Coverage::Partial)]);
        assert!(session.stop());
        stop.store(true, Ordering::SeqCst);
        assert!(server.join().unwrap().is_ok());
    });
}

#[test]
fn an_observer_without_a_feed_leaves_the_sessions_coverage_empty() {
    let (_temp, root) = temp_root();
    let (remote, usage, stop) = (EventStore::new(8), UsageStore::new(), AtomicBool::new(false));
    std::thread::scope(|s| {
        let server = s.spawn(|| serve(&label(&root), Duration::from_secs(3), &remote, &usage, || HostFacts { status: HostStatus { capture_enabled: true }, claude: None, write_failures: None, feed: None, away: None, agy: None }, &stop));
        let _guard = StopOnDrop(&stop);
        // A missed first usage poll waits ten seconds, racing the facts assertion's deadline.
        // Synchronize with the real server, without changing either production or test timeouts.
        wait_until("test observer ready", || matches!(
            query(&label(&root), Query::Status, Duration::from_millis(500)),
            Ok(crate::observer::api::Response::Status { .. })
        ));
        let mut session = start(&root, |_| LaunchResult::Running);
        wait_until("facts, so Status was answered", || !view_json(&session)["observer"].is_null());
        assert!(session.chat_feed().lock().unwrap().is_empty(), "absent is unknown, never an invented stream");
        assert!(session.stop());
        stop.store(true, Ordering::SeqCst);
        assert!(server.join().unwrap().is_ok());
    });
}

// ---------- hidden agents (the flag lives in radar_memory.db; this process only reads it) ----------

#[test]
fn the_terminal_mirror_drops_an_agent_hidden_in_the_database_and_brings_it_back_when_shown() {
    let (_temp, root) = temp_root();
    let mut session = start(&root, |_| LaunchResult::Failed(LaunchFailure::NotReady));
    for id in ["keep", "gone"] { session.events.push(AgentEvent::new(Agent::Claude, id, 1, Kind::Prompt)); }
    let ids = |m: &Mirror| m.events.clone().unwrap().into_iter().map(|e| e.session_id).collect::<Vec<_>>();
    let Mirror { key: k, events: first, .. } = session.mirror(None);
    assert_eq!(first.unwrap().len(), 2);
    let seen = Some(k);
    assert!(session.mirror(seen.as_ref()).events.is_none(), "nothing changed: no new snapshot");
    let memory = crate::persistence::Memory::open(&root.memory_path()).unwrap();
    memory.hide_agent("gone", 5).unwrap();
    session.poll_db_now(); // run the off-thread DB poll immediately instead of waiting out the poll interval
    assert_eq!(ids(&session.mirror(seen.as_ref())), vec!["keep".to_string()], "a changed flag refreshes the snapshot even when no event arrived");
    memory.unhide_agent("gone").unwrap();
    session.poll_db_now();
    assert_eq!(ids(&session.mirror(seen.as_ref())).len(), 2);
    assert!(session.stop());
}

#[test]
fn hud_reads_api_spend_refreshed_on_the_background_poller_without_blocking_ui_thread() {
    let (_temp, root) = temp_root();
    let mut session = start(&root, |_| LaunchResult::Failed(LaunchFailure::NotReady));
    assert!(session.hud().quota.entries.iter().all(|e| e.id != "anthropic-api"));
    let memory = crate::persistence::Memory::open(&root.memory_path()).unwrap();
    memory.record_api_spend("anthropic-api", "claude-sonnet-4-6", collector::now_ms(), Some(1_500_000));
    session.poll_db_now();
    assert!(session.hud().quota.entries.iter().any(|e| e.id == "anthropic-api"));
    assert!(session.stop());
}

#[test]
fn the_terminal_mirror_drops_an_agent_this_client_hid_itself_at_once() {
    // tui-remodel S4: `d` on the radar and `/hide` write the flag through the chat's own `Memory`, which shares the
    // mirrored store's hidden set (`tui::assistant`): the set already holds the id when the next tick reads the
    // database, so the flag there is no news. The snapshot must be read again all the same, with no event arriving.
    let (_temp, root) = temp_root();
    let mut session = start(&root, |_| LaunchResult::Failed(LaunchFailure::NotReady));
    for id in ["keep", "gone"] { session.events.push(AgentEvent::new(Agent::Claude, id, 1, Kind::Prompt)); }
    let ids = |m: &Mirror| m.events.clone().unwrap().into_iter().map(|e| e.session_id).collect::<Vec<_>>();
    let seen = Some(session.mirror(None).key);
    assert!(session.mirror(seen.as_ref()).events.is_none());
    let memory = crate::persistence::Memory::open(&root.memory_path()).unwrap();
    memory.attach_hidden(&session.events.hidden());
    memory.hide_agent("gone", 5).unwrap();
    assert_eq!(ids(&session.mirror(seen.as_ref())), vec!["keep".to_string()], "the very next tick, inside the poll interval");
    assert!(session.mirror(seen.as_ref()).events.is_none(), "and only once");
    memory.unhide_agent("gone").unwrap();
    assert_eq!(ids(&session.mirror(seen.as_ref())).len(), 2);
    assert!(session.stop());
}

#[test]
fn the_terminal_never_creates_the_database_to_read_the_hidden_flag() {
    let (_temp, root) = temp_root();
    let mut session = start(&root, |_| LaunchResult::Failed(LaunchFailure::NotReady));
    let _ = session.mirror(None);
    assert!(!root.memory_path().exists());
    assert!(session.stop());
}

#[test]
fn mirror_detects_direct_event_store_pushes_from_cloud_feed_without_observer_ticks() {
    let (_temp, root) = temp_root();
    let mut session = start(&root, |_| LaunchResult::Failed(LaunchFailure::NotReady));
    let seen = Some(session.mirror(None).key);
    assert!(session.mirror(seen.as_ref()).events.is_none(), "idle tick does not clone");

    // Simulate live::Feed pushing a cloud-<run> SessionStart directly into the shared EventStore.
    let shared = session.chat_parts().store;
    let mut cloud = AgentEvent::new(Agent::Codex, "cloud-e21a59f3", 10, Kind::SessionStart);
    cloud.source = Some("cloud:Codex@lab-agente".into());
    shared.push(cloud);

    let updated = session.mirror(seen.as_ref());
    let events = updated.events.expect("direct push into EventStore must trigger a snapshot");
    assert!(events.iter().any(|e| e.session_id == "cloud-e21a59f3"), "{events:?}");
    assert!(session.mirror(seen.as_ref()).events.is_none(), "only once until another push arrives");
    assert!(session.stop());
}

#[cfg(unix)]
#[test]
fn the_offset_helper_stays_inside_the_real_timezone_range_all_year() {
    // Winter and summer of both hemispheres' DST rules, plus the epoch itself.
    for secs in [0_i64, 1_704_067_200, 1_720_000_000, 1_735_689_600, 4_000_000_000] {
        let offset = offset_min_at(secs);
        assert!((-14 * 60..=14 * 60).contains(&offset), "{secs}: {offset}");
    }
}

#[cfg(unix)]
#[test]
fn the_unix_offset_is_the_one_the_c_library_reports_for_the_same_instant() {
    // An independent computation: broken-down local time minus broken-down UTC time of the same instant.
    let secs = 1_720_000_000_i64;
    let t = secs as libc::time_t;
    let (mut local, mut utc) = (unsafe { std::mem::zeroed::<libc::tm>() }, unsafe { std::mem::zeroed::<libc::tm>() });
    assert!(!unsafe { libc::localtime_r(&t, &mut local) }.is_null() && !unsafe { libc::gmtime_r(&t, &mut utc) }.is_null());
    let minutes = |tm: &libc::tm| i64::from(tm.tm_yday) * 1440 + i64::from(tm.tm_hour) * 60 + i64::from(tm.tm_min);
    let mut diff = minutes(&local) - minutes(&utc);
    if diff > 720 * 2 { diff -= 365 * 1440 } else if diff < -720 * 2 { diff += 365 * 1440 }
    assert_eq!(i64::from(offset_min_at(secs)), diff);
}

#[test]
fn typed_tick_helpers_match_json_observer_view_contract() {
    use crate::observer::mirror::{Counters, End, Report, Status};
    use crate::observer::status_view::{Launch, LaunchReason, ObserverView};
    let now = 50_000u64;
    let behind = Report { status: Status::Live { at_ms: now }, last_ok_at_ms: Some(now),
        counters: Counters { behind: 3, ..Default::default() }, consecutive_failures: 0, ended: None };
    let view = serde_json::to_value(ObserverView::client(Some(&behind), true, None)).unwrap();
    assert_eq!(coverage_from_report(Some(&behind), now), Coverage::Incomplete);
    assert_eq!(coverage(&view, now), Coverage::Incomplete);
    assert_eq!(hud_word_from_report(Some(&behind), None, now), "Actualizando");
    assert_eq!(hud_text(&view, now), "Actualizando");
    let statuses = [
        Status::NotConnected,
        Status::Live { at_ms: 49_000 },
        Status::Gap { at_ms: 49_000, cause: crate::store::CursorGap::RetentionLoss },
        Status::ObserverBusy,
        Status::ObserverUnavailable,
        Status::Rejected,
        Status::Disconnected,
        Status::ObserverError,
    ];
    let launches = [
        None,
        Some(Launch::LAUNCHED),
        Some(Launch::JOINED),
        Some(Launch::fallback(LaunchReason::SpawnFailed)),
        Some(Launch::fallback(LaunchReason::ExitedEarly)),
        Some(Launch::fallback(LaunchReason::NotReady)),
    ];
    for launch in launches {
        let view = ObserverView::client(None, false, None).with_launch(launch);
        let json = serde_json::to_value(&view).unwrap();
        assert_eq!(coverage_from_report(None, now), coverage(&json, now));
        assert_eq!(hud_word_from_report(None, launch, now), hud_text(&json, now));
        for status in statuses {
            for last_ok in [None, Some(49_000), Some(10_000)] {
                for ended in [None, Some(End::Stopped), Some(End::Panicked)] {
                    let report = Report { status, counters: Counters::default(), last_ok_at_ms: last_ok, consecutive_failures: 0, ended };
                    let view = ObserverView::client(Some(&report), false, None).with_launch(launch);
                    let json = serde_json::to_value(&view).unwrap();
                    assert_eq!(coverage_from_report(Some(&report), now), coverage(&json, now), "{status:?} {last_ok:?} {ended:?}");
                    assert_eq!(hud_word_from_report(Some(&report), launch, now), hud_text(&json, now), "{status:?} {last_ok:?} {ended:?} {launch:?}");
                }
            }
        }
    }
}
