//! The terminal as an observer CLIENT (T8a, S1/S4): it launches or joins the shared observer,
//! then mirrors it into local stores. It never captures, never holds the
//! ownership guard, opens no Memory, runs no notifier/verification/away log and has no local usage
//! producers (decision L128): everything on screen comes through the observer's protocol. The one exception is
//! what is left in DeepSeek (T20f, S27), which the observer does not carry: the real session reads it itself
//! (`balance`).
//!
//! `start` calls the launcher ONLY and maps its answer to the launch field (`Running` → launched,
//! `AlreadyRunning` → joined, `Failed(reason)` → fallback with that very reason). It never calls
//! `startup::decide`, never takes `observer.lock` and never creates the root folder: a guard held even
//! briefly after a failed launch makes a slow observer exit with nobody capturing. A failure is a client
//! whose observer is unavailable; the mirror keeps polling, so a late observer is picked up and the HUD
//! says honestly what happened meanwhile (the launch reason, in fixed words). The observer's mirror pieces
//! are reused as they are (`start_mirror`, `start_usage_mirror`) with the plain `event_sink`/`usage_sink`
//! over local stores.
//!
//! A joined observer built from other code (it keeps running after a rebuild) is replaced, not warned about:
//! `launch_current` asks its build through the pipe and, when it is not this binary's, stops it through the audited
//! `--observer-stop` path (its audit row is `observer_replace`, not approved), waits (bounded) for it to leave and launches a fresh one, once per start. Whatever cannot be
//! done (no answer, a refused stop, an observer that stays) leaves the joined one and the HUD's version warning.
//!
//! Setup cost and the choice made: the launch blocks for about 250 ms (worst case the exe copy + 10 s +
//! one 0.5 s probe; replacing an observer of another build adds, at worst, its stop (up to 3 x 2 s), a 5 s wait for it to
//! leave and a second launch with the same worst case as the first). It runs BEFORE the alternate screen, in the foreground, so a launch failure never
//! corrupts the screen and no render code needs a "connecting" frame for it; only when it exceeds
//! `WAIT_NOTICE_AFTER` does one fixed line (`WAIT_NOTICE`) go to stderr, so the user sees why nothing
//! appears. (The alternative, a background thread plus a "Conectando…" frame, was rejected: it would make
//! the first frame depend on a race and keep a second thread alive during the terminal's whole life.)
//!
//! Stop: `Session::stop` signals both workers and then joins each; the bound is that of the mirrors
//! (one poll in flight, at most `3 * POLL_TIMEOUT` = 1.5 s, plus one 50 ms slice and one callback; the
//! usage mirror the same, one query round in flight). It runs before the terminal guard restores, and
//! `Drop` does the same, so no worker writes after the session is gone.
use crate::collector::{self, Sink};
use crate::model::AgentEvent;
use super::balance::Balance;
use super::hud::{hud_model, HudModel};
use super::quota::fleet;
use super::radar::Coverage;
use super::{FeedKey, Mirror};
use crate::observer::api::Response;
use crate::observer::build_id::BUILD_ID;
use crate::observer::control;
use crate::persistence::Memory;
use crate::observer::data_root::DataRoot;
use crate::agent_feed::worker::CoverageSnapshot;
use crate::observer::mirror::{query, Client, FeedSink, Query, Report, TransportError, UsageMirror};
use crate::observer::ownership::Ownership;
use crate::observer::startup::{self, LaunchFailure, LaunchResult};
use crate::observer::status_view::{Launch, LaunchReason, Mode, ObserverFacts, ObserverView};
use crate::store::EventStore;
use crate::usage::{AgyStatusSink, AgyUsageStatus, ClaudeStatusSink, ClaudeUsageStatus, PlanUsage, UsageSink, UsageStore};
use serde_json::Value;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Same capacity the observer gives its event store (`headless::EVENT_CAPACITY`).
const RING_CAPACITY: usize = 5000;

/// How long the launch may run before the user is told we are waiting.
pub(super) const WAIT_NOTICE_AFTER: Duration = Duration::from_millis(500);
/// The one line printed on stderr (the normal screen) when the launch is slow.
pub(super) const WAIT_NOTICE: &str = "aether-tui: esperando al observador…";

/// Runs `work`; if it is still running after `after`, calls `notice` once. A quick `work` never calls it
/// and never waits for the timer: the helper thread wakes as soon as `work` returns.
pub(super) fn with_wait_notice<T>(after: Duration, notice: impl FnOnce() + Send, work: impl FnOnce() -> T) -> T {
    let (done, waiting) = mpsc::channel::<()>();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            // Disconnected (the sender dropped because `work` ended, even by panic) means no notice.
            if waiting.recv_timeout(after) == Err(RecvTimeoutError::Timeout) { notice(); }
        });
        let out = work();
        drop(done);
        out
    })
}

/// A consistent copy of everything the session mirrors, for rendering. T8b/T8c read the stores.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) struct Snapshot {
    pub events: Vec<AgentEvent>,
    pub usage: Vec<PlanUsage>,
    pub claude: ClaudeUsageStatus,
    pub report: Option<Report>,
    pub view: ObserverView,
}

enum DbPollCmd {
    Stop,
    #[cfg(test)]
    PollNow(mpsc::Sender<()>),
}

struct DbPoller {
    tx: mpsc::Sender<DbPollCmd>,
    handle: Option<std::thread::JoinHandle<()>>,
}

fn start_db_poller(
    memory_db: std::path::PathBuf,
    events: Arc<EventStore>,
    spend: Arc<Mutex<Vec<crate::persistence::ApiSpend>>>,
) -> Option<DbPoller> {
    let (tx, rx) = mpsc::channel();
    let poll_hidden = |db: &std::path::Path, store: &EventStore| {
        if !db.is_file() {
            return;
        }
        let hidden = store.hidden();
        let before = hidden.ids();
        // A database a writer holds right now is read on a later tick, never waited for here.
        if let Some(now) = crate::persistence::read_hidden_ids(db) {
            // If this client updated the shared set while our read was in flight, keep the newer local set.
            if now != before && hidden.ids() == before {
                hidden.replace_ids(now);
            }
        }
    };
    let poll_spend = |db: &std::path::Path, slot: &Mutex<Vec<crate::persistence::ApiSpend>>| {
        if !db.is_file() {
            return;
        }
        // Busy: keep the last sums and read again after the next `SPEND_POLL`.
        if let Some(fresh) = crate::persistence::read_api_spend(db, collector::now_ms()) {
            *slot.lock().unwrap_or_else(PoisonError::into_inner) = fresh;
        }
    };
    let handle = std::thread::Builder::new()
        .name("tui-db-poll".into())
        .spawn(move || {
            poll_hidden(&memory_db, &events);
            poll_spend(&memory_db, &spend);
            let mut next_hidden = std::time::Instant::now() + HIDDEN_POLL;
            let mut next_spend = std::time::Instant::now() + SPEND_POLL;
            loop {
                let now = std::time::Instant::now();
                let wait = next_hidden.min(next_spend).saturating_duration_since(now);
                match rx.recv_timeout(wait) {
                    Ok(DbPollCmd::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                    #[cfg(test)]
                    Ok(DbPollCmd::PollNow(ack)) => {
                        poll_hidden(&memory_db, &events);
                        poll_spend(&memory_db, &spend);
                        let done = std::time::Instant::now();
                        next_hidden = done + HIDDEN_POLL;
                        next_spend = done + SPEND_POLL;
                        let _ = ack.send(());
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        let now = std::time::Instant::now();
                        if now >= next_hidden {
                            poll_hidden(&memory_db, &events);
                            next_hidden = now + HIDDEN_POLL;
                        }
                        if now >= next_spend {
                            poll_spend(&memory_db, &spend);
                            next_spend = now + SPEND_POLL;
                        }
                    }
                }
            }
        })
        .ok()?;
    Some(DbPoller { tx, handle: Some(handle) })
}

pub(super) struct Session {
    events: Arc<EventStore>,
    usage: Arc<UsageStore>,
    claude: Arc<Mutex<ClaudeUsageStatus>>,
    /// The observer's last word on the Antigravity status line reading; `None` until it says one.
    agy: Arc<Mutex<Option<AgyUsageStatus>>>,
    facts: Arc<Mutex<Option<ObserverFacts>>>,
    /// The observer's last feed coverage (S4): replaced whole on each `Status` answer that carries one, never written by
    /// the terminal itself, so a reader copies it under a brief lock and AETHER sees what the observer reported.
    feed: CoverageSnapshot,
    report: Arc<Mutex<Option<Report>>>,
    launch: Option<Launch>,
    mirror: Option<Client>,
    usage_mirror: Option<UsageMirror>,
    /// The reader of what is left in DeepSeek (T20f). Only the real session has one: `start` never reads a credential.
    balance: Option<Balance>,
    /// The reader of the OpenCode Go subscription's usage, like the balance: only the real session has one.
    opencode_go: Option<Balance<crate::opencode_go_usage::Report>>,
    /// The machines of the person, asked only while the board shows them; the same.
    fleet: Option<fleet::Watch>,
    /// The hidden ids the last mirror was read with. The set is shared with the chat's own `Memory` (`tui::assistant`),
    /// so an agent hidden from this client (`/hide`, `d` on the radar, AETHER's `hide_agent`) is in it before the
    /// database is read again: comparing with what the panels last saw is what tells them to read the events again.
    hidden_seen: Mutex<std::collections::HashSet<String>>,
    /// Last `(epoch_gen, sequence)` returned by `mirror`, so direct `EventStore` pushes (e.g. cloud live feeds)
    /// trigger an immediate sidebar rebuild even when the observer pipe counters have not moved.
    events_seen: Mutex<(u64, u64)>,
    /// What the direct API keys spent, refreshed off the UI thread by `db_poller` (`SPEND_POLL`).
    spend: Arc<Mutex<Vec<crate::persistence::ApiSpend>>>,
    /// Background reader for read-only hidden-agents and direct-API spend queries so `mirror()` and `hud()` never touch SQLite on the UI thread.
    db_poller: Option<DbPoller>,
    /// Result of the last `stop`, so a second call answers the same.
    clean: bool,
}


// ---------- an observer built from other code ----------

/// How long a replaced observer gets to leave (pipe closed and ownership lock free) before the old one is kept.
const REPLACE_WAIT: Duration = Duration::from_secs(5);
/// How often that is checked.
const REPLACE_POLL: Duration = Duration::from_millis(50);
/// How often the hidden-agents flag is re-read from the database.
const HIDDEN_POLL: Duration = Duration::from_secs(1);
/// How often the spend of the direct API keys is re-read from the database: a turn that just ended shows within two
/// seconds, and the 250 ms tick opens the database at most that often (one small read-only query, no network).
const SPEND_POLL: Duration = Duration::from_secs(2);
/// How long one question about the observer's build may wait.
const STATUS_TIMEOUT: Duration = Duration::from_millis(500);

/// What replacing an observer needs from the outside world; `Live` is the real one, the tests bring their own.
pub(super) trait Observed {
    /// The build the observer answering for this root reports: `None` when it did not answer (busy, gone, refused),
    /// `Some(None)` when it answered without a build (older than build identity).
    fn build(&self) -> Option<Option<String>>;
    /// Asks it to stop; true when it acknowledged.
    fn stop(&self) -> bool;
    /// Nobody answers for the root any more and its ownership lock is free, so a new observer can start.
    fn gone(&self) -> bool;
    fn nap(&self, how_long: Duration);
}

/// Launches or joins through `launch`; when it joined an observer whose build is not `own` (it keeps running after a
/// rebuild), that observer is stopped and a fresh one is launched, so the terminal never mirrors a stale one. At most one
/// replacement per start: whatever the second launch answers stands (a refused stop, an observer that will not leave or one
/// that did not answer about its build leaves the first answer, and the HUD keeps saying it is another version).
pub(super) fn launch_current(root: &DataRoot, own: &str, launch: impl Fn(&DataRoot) -> LaunchResult, observed: &impl Observed) -> LaunchResult {
    let first = launch(root);
    // A launch that started the observer just now is this build; a failure has nothing to compare.
    if first != LaunchResult::AlreadyRunning { return first; }
    match observed.build() {
        Some(build) if build.as_deref() != Some(own) => {}
        _ => return first,
    }
    if !observed.stop() { return first; }
    let mut waited = Duration::ZERO;
    while !observed.gone() {
        if waited >= REPLACE_WAIT { return first; }
        observed.nap(REPLACE_POLL);
        waited += REPLACE_POLL;
    }
    launch(root)
}

/// The observer of `root`, reached through its pipe and stopped through the audited `--observer-stop` path.
pub(super) struct Live<'a> {
    root: &'a DataRoot,
    label: String,
}

impl<'a> Live<'a> {
    pub(super) fn new(root: &'a DataRoot) -> Self {
        Self { root, label: crate::observer::cli::label(root) }
    }
}

impl Observed for Live<'_> {
    fn build(&self) -> Option<Option<String>> {
        // A busy pipe (another client holds its single instance) is retried once; anything else is "no answer".
        for attempt in 0..2 {
            match query(&self.label, Query::Status, STATUS_TIMEOUT) {
                Ok(Response::Status { build, .. }) => return Some(build),
                Err(TransportError::Busy) if attempt == 0 => self.nap(Duration::from_millis(100)),
                _ => return None,
            }
        }
        None
    }

    fn stop(&self) -> bool {
        // The audited path of `--observer-stop` (the root's own database, opened only if it exists), recorded as the
        // terminal's own doing, never as a user approval. Without that database nothing is stopped.
        let memory = self.root.memory_path().is_file().then(|| Memory::open(&self.root.memory_path()).ok()).flatten();
        control::run_as(control::Origin::Replacement, Mode::Client, Some(&self.label), memory.as_ref(), crate::collector::now_ms(), control::COMMAND_TIMEOUT, control::stop).is_ok()
    }

    fn gone(&self) -> bool {
        let pipe_gone = matches!(query(&self.label, Query::Status, Duration::from_millis(100)), Err(TransportError::Unavailable));
        // The same probe `launch` makes first: a free lock is taken and dropped at once.
        pipe_gone && matches!(Ownership::try_acquire(self.root), Ok(Some(_)))
    }

    fn nap(&self, how_long: Duration) { std::thread::sleep(how_long); }
}
/// The real session for `root`: the real launcher.
pub(super) fn start_real(root: &DataRoot) -> Session {
    let mut session = start(root, |r| launch_current(r, BUILD_ID, startup::launch_real, &Live::new(r)));
    session.balance = Some(Balance::system());
    session.opencode_go = Some(Balance::opencode_go());
    // It asks nobody until the person looks at their machines (F8).
    session.fleet = root.memory_path().parent().map(|data| fleet::Watch::system(data.to_owned()));
    session
}

/// What the launcher's answer means for this client. The terminal NEVER asks `startup::decide` and
/// never takes `observer.lock`: after a failed launch a slow observer may still be starting, and a
/// guard held even briefly makes it exit (code 3) with nobody capturing (measured: 98 orphans in 2460
/// rounds). A failure is therefore just "a client whose observer is unavailable", with the actual
/// reason in fixed words; the mirror keeps polling, so a late observer is still picked up.
fn launch_of(result: LaunchResult) -> Launch {
    match result {
        LaunchResult::Running => Launch::LAUNCHED,
        LaunchResult::AlreadyRunning => Launch::JOINED,
        LaunchResult::Failed(LaunchFailure::SpawnFailed) => Launch::fallback(LaunchReason::SpawnFailed),
        LaunchResult::Failed(LaunchFailure::ExitedEarly(_)) => Launch::fallback(LaunchReason::ExitedEarly),
        LaunchResult::Failed(LaunchFailure::NotReady) => Launch::fallback(LaunchReason::NotReady),
    }
}

/// Launches or joins through `launcher`, then runs as a client whatever it answered. Creates no folder
/// and no lock file; opens no database.
pub(super) fn start(root: &DataRoot, launcher: impl FnOnce(&DataRoot) -> LaunchResult) -> Session {
    let mut session = start_whole(root, launcher);
    session.db_poller = start_db_poller(root.memory_path(), session.events.clone(), session.spend.clone());
    session
}

/// The same without what the user hid from their list, for whoever has to look after every agent.
pub(super) fn start_whole(root: &DataRoot, launcher: impl FnOnce(&DataRoot) -> LaunchResult) -> Session {
    let launch = Some(launch_of(launcher(root)));
    let events = Arc::new(EventStore::new(RING_CAPACITY));
    let usage = Arc::new(UsageStore::new());
    let claude: Arc<Mutex<ClaudeUsageStatus>> = Arc::default();
    let facts: Arc<Mutex<Option<ObserverFacts>>> = Arc::default();
    let report: Arc<Mutex<Option<Report>>> = Arc::default();

    let mirrored: Sink = crate::observer::event_sink(events.clone(), Arc::new(|_| {}));
    let mirror = startup::start_mirror(root, mirrored, events.clone(), report.clone(), Arc::new(|| {}), Arc::new(|| {}));

    let usage_sink: UsageSink = crate::observer::usage_sink(usage.clone(), Arc::new(|_| {}));
    let claude_slot = claude.clone();
    let on_status: ClaudeStatusSink = Arc::new(move |status| *claude_slot.lock().unwrap_or_else(PoisonError::into_inner) = status);
    let agy: Arc<Mutex<Option<AgyUsageStatus>>> = Arc::default();
    let agy_slot = agy.clone();
    let on_agy: AgyStatusSink = Arc::new(move |status| *agy_slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(status));
    let facts_slot = facts.clone();
    let on_facts = Arc::new(move |observed| *facts_slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(observed));
    let feed: CoverageSnapshot = Arc::default();
    let feed_slot = feed.clone();
    // The copy is made by the mirror before this runs; the lock is held only for the swap, never across IPC.
    let on_feed: FeedSink = Arc::new(move |coverage| *feed_slot.lock().unwrap_or_else(PoisonError::into_inner) = coverage);
    let usage_mirror = startup::start_usage_mirror_with_feed(root, usage_sink, usage.clone(), on_status, on_agy, on_facts, on_feed);
    let spend: Arc<Mutex<Vec<crate::persistence::ApiSpend>>> = Arc::default();

    Session { events, usage, claude, agy, facts, feed, report, launch, mirror: Some(mirror), usage_mirror: Some(usage_mirror), balance: None, opencode_go: None, fleet: None, hidden_seen: Mutex::default(), events_seen: Mutex::new((0, 0)), spend, db_poller: None, clean: true }
}

fn read<T: Clone>(slot: &Mutex<T>) -> T {
    slot.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

impl Session {
    /// The mirrored stores the AETHER chat reads its world from (T16c); the same ones the radar and HUD show.
    pub(super) fn chat_parts(&self) -> super::assistant::Parts {
        let (usage, claude) = (self.usage.clone(), self.claude.clone());
        super::assistant::Parts {
            store: self.events.clone(),
            usage: Arc::new(move || usage.all()),
            claude: Arc::new(move || read(&claude)),
        }
    }

    /// The handle AETHER reads its feed coverage through (`Inputs.feed`); empty until the observer sends one.
    pub(super) fn chat_feed(&self) -> CoverageSnapshot { self.feed.clone() }

    /// The observer view alone: reads only the report, facts and launch, never the event or usage
    /// stores (those are cloned by `snapshot`). This is what the 250 ms HUD tick uses.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn status(&self) -> ObserverView {
        let report = read(&self.report);
        let merging = self.usage_mirror.as_ref().is_some_and(|m| !m.is_finished());
        ObserverView::client(report.as_ref(), merging, read(&self.facts)).with_launch(self.launch)
    }

    #[cfg_attr(not(test), allow(dead_code))] // rendering of the panels (T8b/T8c) reads it
    pub(super) fn snapshot(&self) -> Snapshot {
        let report = read(&self.report);
        let merging = self.usage_mirror.as_ref().is_some_and(|m| !m.is_finished());
        let view = ObserverView::client(report.as_ref(), merging, read(&self.facts)).with_launch(self.launch);
        Snapshot { events: self.events.snapshot(), usage: self.usage.all(), claude: read(&self.claude), report, view }
    }

    /// Triggers an immediate off-thread DB poll and waits for it to finish (tests only).
    #[cfg(test)]
    pub(super) fn poll_db_now(&self) {
        if let Some(poller) = &self.db_poller {
            let (tx, rx) = mpsc::channel();
            if poller.tx.send(DbPollCmd::PollNow(tx)).is_ok() {
                let _ = rx.recv_timeout(Duration::from_secs(5));
            }
        }
    }

    /// What the panels read, cheaply: the change key and the coverage come from the mirror report alone, and the
    /// event store is cloned (up to 5000 events) only when `last` is not that key. The key moves when events were
    /// applied or the store was reset or lost history; it is read BEFORE the events, so at worst a later tick
    /// repeats a snapshot, never skips one. Never opens SQLite on the UI thread: periodic DB polls run in `db_poller`.
    pub(super) fn mirror(&self, last: Option<&FeedKey>) -> Mirror {
        let report = read(&self.report);
        let key = report.as_ref().map_or([0; 3], |r| {
            let c = r.counters;
            [c.events_applied, c.epoch_resets, c.retention_losses]
        });
        let now = collector::now_ms();
        let coverage = coverage_from_report(report.as_ref(), now);
        let version = self.events.version();
        let events_changed = {
            let mut seen = self.events_seen.lock().unwrap_or_else(PoisonError::into_inner);
            let changed = *seen != version;
            *seen = version;
            changed
        };
        // Whoever changed the set, another process through `db_poller` or this client through the shared set.
        let hidden_changed = self.events.hidden().sync_seen(&mut self.hidden_seen.lock().unwrap_or_else(PoisonError::into_inner));
        let events = (events_changed || hidden_changed || last != Some(&key)).then(|| self.events.snapshot());
        Mirror { key, coverage, offset_min: local_offset_min(), events }
    }

    /// What the HUD shows now: the observer word plus the usage strip. Reads only the status, the
    /// usage store (at most a few entries), the Claude slot and the cached spend snapshot, never the
    /// event store or SQLite, so the 250 ms tick stays cheap.
    pub(super) fn hud(&self) -> HudModel {
        let now = collector::now_ms();
        let report = read(&self.report);
        let word = hud_word_from_report(report.as_ref(), self.launch, now);
        let facts = read(&self.facts);
        let balance = self.balance.as_ref().and_then(Balance::report);
        let hud = hud_model(&word, &self.usage.all(), Some(&read(&self.claude)), now).with_agy(read(&self.agy));
        // Listed only where it is read (the real session); before its first reading it is the quiet «sin lectura».
        let hud = match &self.opencode_go {
            Some(reader) => hud.with_opencode_go(reader.report().as_ref(), now),
            None => hud,
        };
        hud.with_build(facts.as_ref(), BUILD_ID)
            .with_balance(balance.as_ref())
            .with_spend(&read(&self.spend))
            .with_machines(self.fleet.as_ref().filter(|_| fleet::showing()).map(fleet::Watch::fleet))
            .shown()
    }

    /// Signals all workers, then joins them (bounded, see the module docs). True when none had died of
    /// a panic. Idempotent: a second call joins nothing and answers the same.
    pub(super) fn stop(&mut self) -> bool {
        // The balance reader is not joined (see `balance`): dropping it ends it, and it never writes to the terminal.
        self.balance = None;
        self.opencode_go = None;
        self.fleet = None;
        if let Some(poller) = &self.db_poller { let _ = poller.tx.send(DbPollCmd::Stop); }
        if let Some(mirror) = &self.mirror { mirror.stop(); }
        if let Some(usage) = &self.usage_mirror { usage.stop(); }
        let db_ok = self.db_poller.take().and_then(|mut p| p.handle.take()).is_none_or(|h| h.join().is_ok());
        let mirror_ok = self.mirror.take().is_none_or(|m| m.join().is_ok());
        let usage_ok = self.usage_mirror.take().is_none_or(|m| m.join().is_ok());
        self.clean &= mirror_ok && usage_ok && db_ok;
        self.clean
    }
}

impl Drop for Session {
    fn drop(&mut self) { self.stop(); }
}

// ---------- HUD words ----------
// The observer badge: fixed words for the observer's state. It reads the serialized `ObserverView` (the JSON the
// status view produces), so the words cannot drift from that contract.
// Fixed tables only: anything outside them reads as unknown and is never echoed.

const STALE_MS: f64 = crate::store::MIRROR_STALE_MS as f64;
pub(super) const UNKNOWN: &str = "Estado desconocido";

/// The word for each mirror status.
fn mirror_word(status: &str) -> Option<&'static str> {
    Some(match status {
        "live" => "Observador conectado",
        "gap" => "Historial incompleto",
        "busy" => "Observador ocupado",
        "unavailable" => "Sin observador",
        "rejected" => "Conexión rechazada",
        "disconnected" => "Conexión perdida",
        "observerError" => "Error del observador",
        "notConnected" => "Conectando…",
        _ => return None,
    })
}

/// The word for each ended reason.
fn ended_word(reason: &str) -> Option<&'static str> {
    Some(match reason {
        "stopped" => "Observación detenida",
        "panicked" => "Observación caída",
        _ => return None,
    })
}

/// The words for each gap cause.
fn gap_word(cause: &str) -> Option<&'static str> {
    Some(match cause {
        "retentionLoss" => "pérdida de retención",
        "epochMismatch" => "el observador se reinició",
        "futureCursor" => "cursor adelantado",
        _ => return None,
    })
}

/// The words for each launch failure reason; anything else is `desconocido`.
fn launch_reason_word(reason: Option<&str>) -> &'static str {
    match reason {
        Some("spawnFailed") => "no se pudo lanzar el proceso",
        Some("exitedEarly") => "el observador terminó al iniciar",
        Some("notReady") => "el observador no respondió a tiempo",
        _ => "desconocido",
    }
}

/// What the observer badge shows for a view: the word, the detail lines and whether it warns.
#[derive(Debug, PartialEq)]
pub(super) struct Badge {
    pub text: String,
    pub lines: Vec<String>,
    pub warn: bool,
}

fn badge_of(text: &str, lines: Vec<String>, warn: bool) -> Badge {
    Badge { text: text.to_string(), lines, warn }
}

/// A counter of the view: a finite number above zero, floored; anything else is zero.
fn count(value: Option<&Value>) -> u64 {
    value.and_then(Value::as_f64).filter(|n| n.is_finite() && *n > 0.0).map_or(0, |n| n.floor() as u64)
}

/// JavaScript truthiness for the one field read that way (`endedReason`).
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// Port of `observerBadge(view, nowMs)`: `None` when there is nothing to show (a quiet owner, or no object).
pub(super) fn badge(view: &Value, now_ms: u64) -> Option<Badge> {
    let view = view.as_object()?;
    let launch = view.get("launch").and_then(Value::as_object);
    let outcome = launch.and_then(|l| l.get("outcome")).and_then(Value::as_str);
    let reason = launch.and_then(|l| l.get("reason")).and_then(Value::as_str);
    match view.get("mode").and_then(Value::as_str) {
        Some("owner") => {
            return match outcome {
                Some("fallback") => Some(badge_of(
                    "Captura local (sin observador)",
                    vec![
                        "No se pudo iniciar el observador compartido; esta ventana captura por su cuenta y la observación se detiene al cerrarla.".into(),
                        format!("Motivo: {}", launch_reason_word(reason)),
                    ],
                    true,
                )),
                Some("disabled") => Some(badge_of(
                    "Captura local",
                    vec!["La observación compartida está desactivada (AGENT_RADAR_OBSERVER=inprocess).".into()],
                    false,
                )),
                _ => None,
            };
        }
        Some("unguarded") => {
            return Some(badge_of("Captura sin propietario", vec!["Sin guardia de captura: no se pudo reclamar la propiedad.".into()], false));
        }
        Some("client") => {}
        _ => return Some(badge_of(UNKNOWN, vec![], false)),
    }
    let not_connected = serde_json::json!({ "status": "notConnected" });
    let m = view.get("mirror").filter(|m| m.is_object()).unwrap_or(&not_connected);
    let mut lines = vec!["Este proceso refleja al observador de otra instancia.".to_string()];
    match (outcome, reason) {
        (Some("launched"), _) => lines.push("Observador iniciado por esta ventana".into()),
        (Some("joined"), _) => lines.push("Observador ya en ejecución".into()),
        (Some("fallback"), Some("notReady")) => lines.push("El observador no respondió al iniciar.".into()),
        _ => {}
    }
    let status = m.get("status").and_then(Value::as_str);
    let last_ok = m.get("lastOkAtMs").and_then(Value::as_f64).filter(|n| n.is_finite());
    let age_ms = last_ok.map(|ok| (now_ms as f64 - ok).max(0.0));
    let ended = truthy(m.get("endedReason"));
    let behind = count(m.get("behind"));
    let stale = !ended && matches!(status, Some("live" | "gap")) && age_ms.is_some_and(|age| age > STALE_MS);
    let text = if ended {
        m.get("endedReason").and_then(Value::as_str).and_then(ended_word).unwrap_or(UNKNOWN)
    } else if stale {
        "Sin confirmar"
    } else if status == Some("live") && behind > 0 {
        "Actualizando"
    } else {
        status.and_then(mirror_word).unwrap_or(UNKNOWN)
    };
    if behind > 0 { lines.push(format!("Eventos pendientes en el último sondeo: {behind}")); }
    if status == Some("gap") {
        if let Some(word) = m.get("gapCause").and_then(Value::as_str).and_then(gap_word) {
            lines.push(format!("Causa del hueco: {word}"));
        }
    }
    if let Some(age) = age_ms { lines.push(format!("Última observación hace {} s", (age / 1000.0).round() as u64)); }
    for (key, label) in [("omitted", "Eventos omitidos"), ("retentionLosses", "Pérdidas de historial"), ("epochResets", "Reinicios del observador")] {
        let n = count(m.get(key));
        if n > 0 { lines.push(format!("{label}: {n}")); }
    }
    let observer = view.get("observer").filter(|o| o.is_object());
    let write_failures = observer.map_or(0, |o| count(o.get("writeFailures")));
    if write_failures > 0 { lines.push(format!("Fallos de escritura del observador: {write_failures}")); }
    if view.get("usageMergeRunning") == Some(&Value::Bool(false)) { lines.push("Uso del observador sin actualizar".into()); }
    // The observer's facts keep their last value while it is unreachable; only a live, recent link vouches for them.
    if observer.is_some() && (ended || stale || behind > 0 || status != Some("live")) {
        lines.push("Datos del observador posiblemente desactualizados".into());
    }
    Some(Badge { text: text.to_string(), lines, warn: write_failures > 0 })
}

/// Direct typed equivalent of `coverage(&serde_json::to_value(ObserverView::client(report, ...)), now_ms)` for the
/// 250 ms mirror tick, avoiding JSON serialization on every tick.
fn coverage_from_report(report: Option<&Report>, now_ms: u64) -> Coverage {
    let Some(r) = report else { return Coverage::Incomplete };
    let stale = r.last_ok_at_ms.is_some_and(|ok| (now_ms as f64 - ok as f64).max(0.0) > STALE_MS);
    if matches!(r.status, crate::observer::mirror::Status::Live { .. }) && r.ended.is_none() && !stale && r.counters.behind == 0 {
        Coverage::Live
    } else {
        Coverage::Incomplete
    }
}

/// Direct typed equivalent of `hud_text(&serde_json::to_value(ObserverView::client(report, ...).with_launch(launch)), now_ms)`.
fn hud_word_from_report(report: Option<&Report>, launch: Option<Launch>, now_ms: u64) -> String {
    use crate::observer::mirror::{End, Status};
    use crate::observer::status_view::{LaunchOutcome, LaunchReason};
    let status_word = match report.map(|r| r.status) {
        None | Some(Status::NotConnected) => "notConnected",
        Some(Status::Live { .. }) => "live",
        Some(Status::Gap { .. }) => "gap",
        Some(Status::ObserverBusy) => "busy",
        Some(Status::ObserverUnavailable) => "unavailable",
        Some(Status::Rejected) => "rejected",
        Some(Status::Disconnected) => "disconnected",
        Some(Status::ObserverError) => "observerError",
    };
    let ended = report.and_then(|r| r.ended);
    let age_ms = report.and_then(|r| r.last_ok_at_ms).map(|ok| (now_ms as f64 - ok as f64).max(0.0));
    let stale = ended.is_none() && matches!(status_word, "live" | "gap") && age_ms.is_some_and(|age| age > STALE_MS);
    let text = if let Some(end) = ended {
        let word = match end { End::Stopped => "stopped", End::Panicked => "panicked" };
        ended_word(word).unwrap_or(UNKNOWN)
    } else if stale {
        "Sin confirmar"
    } else if status_word == "live" && report.is_some_and(|r| r.counters.behind > 0) {
        "Actualizando"
    } else {
        mirror_word(status_word).unwrap_or(UNKNOWN)
    };
    if let Some(Launch { outcome: LaunchOutcome::Fallback, reason }) = launch {
        let reason_word = reason.map(|r| match r {
            LaunchReason::SpawnFailed => "spawnFailed",
            LaunchReason::ExitedEarly => "exitedEarly",
            LaunchReason::NotReady => "notReady",
        });
        return format!("{text} · Motivo: {}", launch_reason_word(reason_word));
    }
    text.to_string()
}

/// The HUD line for a view: the badge word, plus the fixed launch reason after a failed launch (the
/// terminal has no hover for the badge details). No badge reads as unknown.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn hud_text(view: &Value, now_ms: u64) -> String {
    let Some(badge) = badge(view, now_ms) else { return UNKNOWN.to_string() };
    let launch = view.get("launch").and_then(Value::as_object);
    if launch.and_then(|l| l.get("outcome")).and_then(Value::as_str) == Some("fallback") {
        let reason = launch.and_then(|l| l.get("reason")).and_then(Value::as_str);
        return format!("{} · Motivo: {}", badge.text, launch_reason_word(reason));
    }
    badge.text
}


// ---------- what the panels read ----------

/// Whether the mirror vouches for the events on screen (T8c, S4): only a live, recently confirmed link does. This
/// is the badge's own reading (`badge`): live status, no ended reason, not stale; every other state is incomplete.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn coverage(view: &Value, now_ms: u64) -> Coverage {
    let Some(m) = view.get("mirror").and_then(Value::as_object) else { return Coverage::Incomplete };
    let age_ms = m.get("lastOkAtMs").and_then(Value::as_f64).filter(|n| n.is_finite()).map(|ok| (now_ms as f64 - ok).max(0.0));
    let stale = age_ms.is_some_and(|age| age > STALE_MS);
    let live = m.get("status").and_then(Value::as_str) == Some("live") && !truthy(m.get("endedReason"))
        && !stale && count(m.get("behind")) == 0;
    if live { Coverage::Live } else { Coverage::Incomplete }
}

#[cfg(windows)]
#[repr(C)]
struct TimeZoneInformation {
    bias: i32,
    standard_name: [u16; 32],
    standard_date: [u16; 8],
    standard_bias: i32,
    daylight_name: [u16; 32],
    daylight_date: [u16; 8],
    daylight_bias: i32,
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetTimeZoneInformation(info: *mut TimeZoneInformation) -> u32;
}

/// Minutes to add to UTC for the local clock now (standard or daylight as the system says); 0 when unknown.
#[cfg(windows)]
pub(super) fn local_offset_min() -> i32 {
    // SAFETY: `info` is a properly sized, writable TIME_ZONE_INFORMATION that the call only fills in.
    let mut info: TimeZoneInformation = unsafe { std::mem::zeroed() };
    let id = unsafe { GetTimeZoneInformation(&mut info) };
    match id {
        0 | 1 => -(info.bias + info.standard_bias),
        2 => -(info.bias + info.daylight_bias),
        _ => 0,
    }
}

/// Minutes to add to UTC for the local clock now (the zone `TZ` or `/etc/localtime` says, daylight time included); 0 when unknown.
#[cfg(unix)]
pub(super) fn local_offset_min() -> i32 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    offset_min_at(i64::try_from(now).unwrap_or(0))
}

/// `tm_gmtoff / 60` of the local time at `epoch_secs`, from `localtime_r`; 0 when the C library cannot say.
#[cfg(unix)]
fn offset_min_at(epoch_secs: i64) -> i32 {
    // `time_t` is 64-bit on every target the releases are built for.
    let time = epoch_secs as libc::time_t;
    // SAFETY: `tm` is a zeroed, writable struct that `localtime_r` only fills in; `time` outlives the call.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&time, &mut tm) }.is_null() {
        return 0;
    }
    i32::try_from(i64::from(tm.tm_gmtoff) / 60).unwrap_or(0)
}

#[cfg(test)]
mod tests;
