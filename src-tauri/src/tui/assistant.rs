//! AETHER inside the terminal client (T9b, decision D10): the core engine
//! (`aether.rs` with `world.rs` and `quota.rs`), assembled through `observer::backend::Backend`.
//! There is no alternative system prompt: every message enters through `Aether::say`, whatever the engine.
//!
//! What this assembly decides is where AETHER lives and what it can reach:
//! * **Conversation**: bound to the `tui` family (table `aether_conversation_turns`); the legacy `aether_turns` (the
//!   conversation of the removed desktop app, kept so existing databases keep reading) is left alone.
//!   `tui` is the conversation of earlier builds; `/reset` and `/compact` start `tui-<8 hex>` ones, `/resume` goes back
//!   to any of them, and a start goes on with the one used last (`aether/conversation.rs`, metadata in
//!   `aether_conversations`). `forget` here clears only the current conversation.
//! * **Database**: the observer's, in the shared data root (settings, autonomy, audit log, engine choice).
//!   It must already exist: the terminal never creates it (the observer does, when it opens `Memory`). Without it
//!   the chat is unavailable, with a fixed reason (`UNAVAILABLE`), and no file or folder is created. Opening an existing database adds the
//!   conversation table (`CREATE TABLE IF NOT EXISTS`) and touches no existing row.
//! * **Terminals**: `HostTerminals`: the shared terminal host (this same executable started with
//!   `--terminal-host`, state in `host.json`) through `TerminalClient`, so AETHER lists, tails, writes to, stops and
//!   starts agents from the chat. A host that is not running lists nothing (proposing never starts one); starting an
//!   agent starts it, and a host that cannot start is refused with its own message. The programs come from this
//!   machine (`gentle-shell`, `claude`, `codex`, `opencode`, `agy`), host or not, so the world lists what could be started.
//! * **Monitor**: built without a ticker and never fed, so the world of this instance lists no alerts.
//! * **Quota**: the usage and Claude status this client mirrors, and an empty OpenCode report; what it does
//!   not have reads «sin datos», never zero.
//! * **Feed coverage** (S4): the last coverage the observer reported in its `Status` answer (`Inputs.feed`), so
//!   `digestCoverage` and `agent_status` read what the observer reported. The terminal starts no feed worker and writes no
//!   cursor; an observer that sends none leaves it empty, which reads «sin datos», never zero.
//! * **Spend**: `SpendLog` lives only in memory, so DeepSeek spend is counted per process and starts at zero. The chat
//!   keeps a handle to the same log (and to the quota brief) for `/cost`.
//! * **DeepSeek key**: read from the credential store on each request (never here, never copied or logged).
//!
//! Per-process (not shared with another client running at the same time): the stop flag and epoch, pending
//! confirmations (60 s, in memory), the spend log, the monitor and Jarvis state. "Parar todo" sets
//! `enabled = false` in the shared database, which blocks new autonomous actions in both processes; a turn
//! already running in the other process finishes its current step.
//! The chat panel that renders `Chat::events` is T9c.

#![cfg_attr(not(test), allow(dead_code))] // the chat panel (T9c) is its only caller

use crate::aether::{self, AetherEvent};
use crate::agent_feed::worker::CoverageSnapshot;
use crate::assistant::actions::Terminals;
use crate::assistant::{self, Provider};
use crate::assistant_deepseek::{KeySource, SpendLog};
use crate::deepseek_balance;
use crate::monitor::Monitor;
use crate::observer::backend::{Backend, Callbacks, Inputs};
use crate::observer::data_root::DataRoot;
use crate::opencode_usage;
use crate::persistence::Memory;
use crate::store::EventStore;
use crate::terminal::{self, client::{ClientConfig, TerminalClient}};
use crate::terminal::protocol::{self, ExpectedOwner, LaunchOptions, ProgramInfo, SessionInfo, TermError};
use crate::usage::{ClaudeUsageStatus, PlanUsage};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, OnceLock};

/// The conversation key of the terminal client.
pub(super) const CONVERSATION: &str = "tui";

/// Shown when the database is not there. Fixed words; nothing from the filesystem is echoed.
pub(super) const UNAVAILABLE: &str = "Chat no disponible: la base de datos de Aether todavía no existe. Reinicia aether-tui para que el observador la cree.";

/// Shown when the file exists but cannot be opened as the database.
pub(super) const UNREADABLE: &str = "Chat no disponible: no se pudo abrir la base de datos de Aether.";

/// What the client already mirrors, as readers so this module does not depend on where it is kept.
pub(super) struct Parts {
    pub store: Arc<EventStore>,
    pub usage: Arc<dyn Fn() -> Vec<PlanUsage> + Send + Sync>,
    pub claude: Arc<dyn Fn() -> ClaudeUsageStatus + Send + Sync>,
}

/// The model side of the assembly; `from_env` is what the real client uses.
pub(super) struct Providers {
    pub primary: Arc<dyn Provider>,
    pub fallback: Option<Arc<dyn Provider>>,
    pub limits: assistant::Limits,
    pub key_reader: KeySource,
}

impl Providers {
    /// The default choices: AGY first, OpenCode only when the environment asks for it, DeepSeek's key read
    /// from the same store on every request.
    pub(super) fn from_env() -> Self {
        let service = Arc::new(deepseek_balance::Service::system());
        Self {
            primary: Arc::new(crate::assistant_agy::AgyProvider::detect()),
            fallback: crate::assistant_opencode::OpenCodeProvider::from_env().map(|p| Arc::new(p) as Arc<dyn Provider>),
            limits: assistant::Limits::from_env(),
            key_reader: Arc::new(move || service.stored_key()),
        }
    }
}

/// A ready AETHER and the stream of what it does, for the chat panel to drain.
pub(super) struct Chat {
    pub backend: Backend,
    pub events: Receiver<AetherEvent>,
    /// Where `/export` writes by default: `EXPORTS` in the data root, next to the database (never the working directory).
    pub exports: PathBuf,
    /// The very spend log the DeepSeek provider of this assembly writes to (`/cost`): shared, never a copy.
    pub spend: Arc<SpendLog>,
    /// The quota brief AETHER's world reads (`/cost`): the same closure, shared.
    pub quota: Arc<dyn Fn() -> String + Send + Sync>,
}

/// The folder of the data root `/export` writes to.
pub(super) const EXPORTS: &str = "exports";

/// `open_with_feed` without a feed (the observer sends none): coverage reads «sin datos».
pub(super) fn open(root: &DataRoot, parts: Parts) -> Result<Chat, &'static str> { open_with_feed(root, parts, None) }

/// The real assembly for `root`. The providers are only built once the database is known to exist. The feed coverage
/// the observer sends (S4) goes in with it: AETHER's coverage tools read it as the observer reported it.
pub(super) fn open_with_feed(root: &DataRoot, parts: Parts, feed: Option<CoverageSnapshot>) -> Result<Chat, &'static str> {
    let terminals = Arc::new(HostTerminals::system().with_store(parts.store.clone()));
    let chat = assemble_feed(&root.memory_path(), parts, Providers::from_env, terminals, feed)?;
    // The orders go on in a process of their own, and this window sees to it that there is one. A test starts none.
    #[cfg(not(test))]
    chat.backend.aether.carried_by({
        let root = root.as_path().to_owned();
        move || aether::orders::worker::ensure(&root)
    });
    Ok(chat)
}

/// Builds the chat over the database at `db`, which must already be a file.
pub(super) fn assemble(db: &Path, parts: Parts, providers: impl FnOnce() -> Providers) -> Result<Chat, &'static str> {
    let terminals = Arc::new(HostTerminals::system().with_store(parts.store.clone()));
    assemble_with(db, parts, providers, terminals)
}

/// `assemble` over any terminals, so a test does not depend on what this machine has installed.
pub(super) fn assemble_with(db: &Path, parts: Parts, providers: impl FnOnce() -> Providers, terminals: Arc<dyn Terminals>) -> Result<Chat, &'static str> {
    assemble_feed(db, parts, providers, terminals, None)
}

/// `assemble_with` plus the coverage snapshot handed to AETHER (`Inputs.feed`). The TUI never starts a feed worker
/// nor writes a cursor: the snapshot is only ever filled from what the observer reported.
pub(super) fn assemble_feed(db: &Path, parts: Parts, providers: impl FnOnce() -> Providers, terminals: Arc<dyn Terminals>, feed: Option<CoverageSnapshot>) -> Result<Chat, &'static str> {
    // `Memory::open` creates what is missing, and the terminal must not create the database.
    if !db.is_file() { return Err(UNAVAILABLE); }
    let memory = Arc::new(Memory::open(db).map_err(|_| UNREADABLE)?);
    // One hidden set with the observer mirror's store: hiding from the chat leaves every listing of this client at once.
    memory.attach_hidden(&parts.store.hidden());
    let Providers { primary, fallback, limits, key_reader } = providers();
    let (tx, events) = channel();
    let tx = Mutex::new(tx);
    let usage = parts.usage.clone();
    let claude = parts.claude.clone();
    let spend = Arc::new(SpendLog::new());
    let quota: Arc<dyn Fn() -> String + Send + Sync> = Arc::new(move || quota_text(&*usage, &*claude));
    let backend = Backend::new(Inputs {
        store: parts.store, primary, fallback, limits, memory: Some(memory),
        monitor: Arc::new(Monitor::new(Arc::new(|_| {}))),
        key_reader, spend: spend.clone(),
        jarvis_slot: Arc::new(OnceLock::new()), feed,
    }, Callbacks {
        // Jarvis is not started in the terminal, so there is nothing to note.
        note: Arc::new(|_| {}),
        event: Arc::new(move |event| { let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(event.clone()); }),
        quota: quota.clone(),
    });
    backend.wire_terminal(None, Some(terminals));
    // A run survives UI closure. After a machine restart a single owner
    // reconciles open attempts before scheduling anything else.
    #[cfg(not(test))]
    if let Some(memory) = backend.assistant.memory() {
        use aether::workbench::night::daemon;
        if let Ok(mut rows) = memory.workbenches_active() {
            rows.retain(|w| w.night.as_ref().is_some_and(|n|
                w.status == aether::workbench::Status::Running ||
                n.attempts.iter().any(|a| matches!(a.state.as_str(), "launching" | "running"))
            ));
            if !rows.is_empty() && memory.night_database().is_ok() && daemon::launch(&memory).is_err() {
                for w in &mut rows {
                    let _ = daemon::pause_unconfirmed(&backend.aether, &memory, w);
                }
            }
        }
    }
    // The conversation of the `tui` family the user was in last (`tui` itself until a `/reset` or `/resume`).
    backend.aether.bind_last_conversation(CONVERSATION);
    // `db` is `<data root>/radar_memory.db` (`DataRoot::memory_path`); the folder is only created by an export.
    let root = std::path::absolute(db).ok().and_then(|db| db.parent().map(Path::to_path_buf));
    let exports = root.unwrap_or_default().join(EXPORTS);
    Ok(Chat { backend, events, exports, spend, quota })
}


/// What `HostTerminals` needs from the terminal hosts. The real one is `ClientLink` (a `TerminalClient`); a test
/// injects a fake, because a unit test never starts a host process.
pub(super) trait HostLink: Send + Sync {
    /// True when a host is already up. Never starts one.
    fn running(&self) -> bool;
    fn list(&self) -> Result<Vec<SessionInfo>, TermError>;
    fn link(&self, _host: &str, _session: &str) -> Result<(), TermError> { Err(TermError::bad_request()) }
    fn write_guarded(&self, id: &str, bytes: &[u8], owner: &ExpectedOwner) -> Result<(), TermError>;
    fn kill(&self, id: &str) -> Result<(), TermError>;
    fn tail(&self, id: &str, lines: usize) -> Result<Vec<String>, TermError>;
    fn screen(&self, _id: &str) -> Result<Vec<String>, TermError> { Err(TermError::bad_request()) }
    /// Starts the host when it is not running (the client does it on its first request).
    fn spawn_launch(&self, program: &str, cwd: &str, title: &str, options: &LaunchOptions) -> Result<String, TermError>;
    /// `spawn_launch` continuing the agent session `resume` (`/restart`). A link that cannot refuses.
    fn spawn_resume(&self, _program: &str, _cwd: &str, _title: &str, _resume: &str, _options: &LaunchOptions) -> Result<String, TermError> {
        Err(TermError::resume_unsupported())
    }
    fn preflight_launch(&self, _program: &str, _options: &LaunchOptions) -> Result<(), TermError> { Ok(()) }
    fn launch_compatibility(&self, program: &str, options: &LaunchOptions) -> protocol::LaunchCompatibility {
        protocol::LaunchCompatibility { blocker: self.preflight_launch(program, options).err(), adaptations: Vec::new() }
    }
    fn cloud_view(&self, _cwd: &str, _title: &str, _run: &str) -> Result<String, TermError> {
        Err(TermError::resume_unsupported())
    }
    /// Whether `spawn_resume` works over this link.
    fn resumes(&self) -> bool { false }
    /// Drops an ended terminal and its scrollback (`/forget`). A link that cannot refuses.
    fn forget(&self, _id: &str) -> Result<(), TermError> {
        Err(TermError::new("forget_unsupported", "Este host no puede olvidar terminales"))
    }
}

/// The real link: the client of the shared host, which is this same executable started with `--terminal-host`
/// (`ClientConfig::for_app` uses the running executable, and `lib::dispatch_helper` runs that flag before the entry of
/// `aether-tui` too), with its state in `host.json` under `terminal::base_dir()`.
struct ClientLink {
    client: TerminalClient,
}

impl ClientLink {
    fn system() -> Self {
        Self { client: TerminalClient::new(ClientConfig::for_app(), Arc::new(|_| {})) }
    }
}

impl HostLink for ClientLink {
    fn running(&self) -> bool { self.client.running() }
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> { self.client.list() }
    fn link(&self, host: &str, session: &str) -> Result<(), TermError> { self.client.link(host, session) }
    fn write_guarded(&self, id: &str, bytes: &[u8], owner: &ExpectedOwner) -> Result<(), TermError> {
        self.client.write_guarded(id, &terminal::base64::encode(bytes), owner)
    }
    fn kill(&self, id: &str) -> Result<(), TermError> { self.client.kill(id) }
    fn forget(&self, id: &str) -> Result<(), TermError> { self.client.forget(id) }
    fn tail(&self, id: &str, lines: usize) -> Result<Vec<String>, TermError> { self.client.tail(id, lines) }
    fn screen(&self, id: &str) -> Result<Vec<String>, TermError> { self.client.screen(id) }
    fn spawn_launch(&self, program: &str, cwd: &str, title: &str, options: &LaunchOptions) -> Result<String, TermError> {
        self.client.spawn_launch(program, cwd, Some(title), None, options, 120, 30).map(|s| s.id)
    }
    fn spawn_resume(&self, program: &str, cwd: &str, title: &str, resume: &str, options: &LaunchOptions) -> Result<String, TermError> {
        self.client.spawn_launch(program, cwd, Some(title), Some(resume), options, 120, 30).map(|s| s.id)
    }
    fn preflight_launch(&self, program: &str, options: &LaunchOptions) -> Result<(), TermError> {
        self.client.preflight_launch(program, options)
    }
    fn launch_compatibility(&self, program: &str, options: &LaunchOptions) -> protocol::LaunchCompatibility {
        self.client.launch_compatibility(program, options)
    }
    fn cloud_view(&self, cwd: &str, title: &str, run: &str) -> Result<String, TermError> {
        self.client.spawn_resume(protocol::PROGRAM_CLOUD, cwd, Some(title), Some(run), 120, 30).map(|s| s.id)
    }
    fn resumes(&self) -> bool { true }
}

/// The terminals AETHER drives from the terminal client: the shared terminal host.
/// A host that is not running reports no terminals, so merely proposing an action never starts one;
/// starting an agent does start it. Failures (a host that cannot start reads `TermError::unavailable`) reach the
/// model in the host's own words, never as silence. The program list is read from the environment (`PATH`,
/// `LOCALAPPDATA`) the way the host reads it (`terminal::protocol::programs`), so AETHER knows what exists with no host.
pub(super) struct HostTerminals {
    link: Box<dyn HostLink>,
    env: Box<dyn Fn(&str) -> Option<String> + Send + Sync>,
    /// What the last `list` found: `HOST_UNKNOWN` before the first, then `HOST_UP` or `HOST_DOWN` (`connected`).
    up: AtomicU8,
    store: Option<Arc<EventStore>>,
}

const HOST_UNKNOWN: u8 = 0;
const HOST_UP: u8 = 1;
const HOST_DOWN: u8 = 2;

impl HostTerminals {
    pub(super) fn system() -> Self {
        // A unit test never reads this machine's environment (what is installed, and on WSL the whole Windows `PATH`, whose
        // walk costs seconds a time); the ones that need programs build their own (`offline`).
        #[cfg(test)]
        return Self::with_link(Box::new(ClientLink::system()), |_| None);
        #[cfg(not(test))]
        return Self::with_link(Box::new(ClientLink::system()), |key| std::env::var(key).ok());
    }

    pub(super) fn with_store(mut self, store: Arc<EventStore>) -> Self {
        self.store = Some(store);
        self
    }

    pub(super) fn with_link(link: Box<dyn HostLink>, env: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> Self {
        Self { link, env: Box::new(env), up: AtomicU8::new(HOST_UNKNOWN), store: None }
    }
}

/// True iff at least one alive terminal in `list` still waits to be linked by `protocol::session_links`.
/// Matches `console_link::console_links`'s `waiting` check so idle polls skip `EventStore::snapshot_arc()`.
fn needs_session_link(list: &[SessionInfo]) -> bool {
    list.iter().filter(|s| s.alive).any(|s| {
        if s.program == terminal::console::PROGRAM_SHELL {
            s.agents.iter().any(|r| r.running() && r.session_id.is_none())
        } else {
            protocol::native_launch_owner(s).is_some()
        }
    })
}

impl Terminals for HostTerminals {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> {
        self.list_observed().map(|(list, _)| list)
    }
    fn list_observed(&self) -> Result<(Vec<SessionInfo>, Option<bool>), TermError> {
        let running = self.link.running();
        self.up.store(if running { HOST_UP } else { HOST_DOWN }, Ordering::SeqCst);
        if !running { return Ok((vec![], Some(false))); }
        let list = self.link.list()?;
        let mut linked = false;
        if let Some(store) = &self.store {
            if needs_session_link(&list) {
                let events = store.snapshot_arc();
                for (host, session) in protocol::session_links(&list, &events) {
                    linked |= self.link.link(&host, &session).is_ok();
                }
            }
        }
        // Linking changes ExpectedOwner synchronously. Never return the pre-link owner;
        // one refresh is enough here (later changes still face the host's guarded write).
        Ok((if linked { self.link.list()? } else { list }, Some(true)))
    }
    /// What the last `list` found; asks nothing.
    fn connected(&self) -> Option<bool> {
        match self.up.load(Ordering::SeqCst) {
            HOST_UP => Some(true),
            HOST_DOWN => Some(false),
            _ => None,
        }
    }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { Ok(protocol::programs(&*self.env)) }
    fn write_guarded(&self, id: &str, bytes: &[u8], owner: &ExpectedOwner) -> Result<(), TermError> { self.link.write_guarded(id, bytes, owner) }
    fn kill(&self, id: &str) -> Result<(), TermError> { self.link.kill(id) }
    fn forget(&self, id: &str) -> Result<(), TermError> { self.link.forget(id) }
    fn tail(&self, id: &str, lines: usize) -> Result<Vec<String>, TermError> { self.link.tail(id, lines) }
    fn screen(&self, id: &str) -> Result<Vec<String>, TermError> { self.link.screen(id) }
    fn spawn(&self, program: &str, cwd: &str, title: &str) -> Result<String, TermError> {
        self.link.spawn_launch(program, cwd, title, &LaunchOptions::default())
    }
    fn spawn_launch(&self, program: &str, cwd: &str, title: &str, options: &LaunchOptions) -> Result<String, TermError> {
        self.link.spawn_launch(program, cwd, title, options)
    }
    fn spawn_resume(&self, program: &str, cwd: &str, title: &str, resume: &str, options: &LaunchOptions) -> Result<String, TermError> {
        self.link.spawn_resume(program, cwd, title, resume, options)
    }
    fn cloud_view(&self, cwd: &str, title: &str, run: &str) -> Result<String, TermError> {
        self.link.cloud_view(cwd, title, run)
    }
    fn resumes(&self) -> bool { self.link.resumes() }
    fn preflight_launch(&self, program: &str, options: &LaunchOptions) -> Result<(), TermError> {
        self.link.preflight_launch(program, options)
    }
    fn launch_adaptations(&self, program: &str, options: &LaunchOptions) -> Vec<protocol::LaunchAdaptation> {
        self.link.launch_compatibility(program, options).adaptations
    }
    fn launch_compatibility(&self, program: &str, options: &LaunchOptions) -> protocol::LaunchCompatibility {
        self.link.launch_compatibility(program, options)
    }
}

/// Latest complete shared-host observation. Polling runs off the UI thread; dropping the
/// receiver stops the worker after its current bounded host request. No child is started.
pub(super) struct HostObservation {
    rx: Receiver<(std::time::Instant, Result<Vec<SessionInfo>, ()>)>,
    stop: std::sync::mpsc::Sender<()>,
    /// What the newest observation saw, kept for `/status` (the loop drains `rx`).
    seen: Arc<Mutex<Option<HostSeen>>>,
    /// The newest listing that answered, numbered (`/watch` compares watched terminals on each new one; the loop
    /// keeps draining `rx` for the radar).
    latest: Arc<Mutex<Option<(u64, Vec<SessionInfo>)>>>,
    /// Every terminal of the newest listing that answered, the ones the user hid included and never an integrator's:
    /// what the command selectors offer to show again.
    all: Arc<Mutex<Vec<SessionInfo>>>,
}

/// One observation in numbers (S12 `/status`): whether the host was up (`None`: this link cannot tell) and the
/// terminals the radar shows, alive and ended. A failed listing reads as a host that did not answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HostSeen {
    pub(super) connected: Option<bool>,
    pub(super) alive: usize,
    pub(super) ended: usize,
}

impl HostObservation {
    pub(super) fn start(terminals: Arc<dyn Terminals>, hidden: crate::persistence::Hidden) -> Self {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let (stop, stopped) = channel();
        let seen = Arc::new(Mutex::new(None));
        let record = seen.clone();
        let latest = Arc::new(Mutex::new(None));
        let keep = latest.clone();
        let all = Arc::new(Mutex::new(Vec::new()));
        let whole = all.clone();
        let mut had_roster = false;
        std::thread::spawn(move || loop {
            let at = std::time::Instant::now();
            let mut connected = None;
            let snapshot = terminals.list_observed().map_err(|_| ()).and_then(|(mut list, up)| {
                // Startup with no host is ordinary. Losing an observed roster is not.
                if had_roster && up == Some(false) { return Err(()); }
                connected = up;
                list.retain(|s| !hidden.internal_terminal(s));
                had_roster = !list.is_empty();
                whole.lock().unwrap_or_else(|e| e.into_inner()).clone_from(&list);
                list.retain(|s| !hidden.flags_terminal(s));
                Ok(list)
            });
            let counted = match &snapshot {
                Ok(list) => HostSeen { connected, alive: list.iter().filter(|s| s.alive).count(), ended: list.iter().filter(|s| !s.alive).count() },
                Err(()) => HostSeen { connected: Some(false), alive: 0, ended: 0 },
            };
            *record.lock().unwrap_or_else(|e| e.into_inner()) = Some(counted);
            if let Ok(list) = &snapshot {
                let mut kept = keep.lock().unwrap_or_else(|e| e.into_inner());
                let seq = kept.as_ref().map_or(0, |(seq, _)| seq + 1);
                *kept = Some((seq, list.clone()));
            }
            match tx.try_send((at, snapshot)) {
                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => break,
                _ => {}
            }
            match stopped.recv_timeout(std::time::Duration::from_millis(250)) {
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {},
                _ => break,
            }
        });
        Self { rx, stop, seen, latest, all }
    }

    pub(super) fn take(&self) -> Option<(std::time::Instant, Result<Vec<SessionInfo>, ()>)> { self.rx.try_iter().last() }

    /// What the newest observation saw (`None` before the first); asks nothing.
    pub(super) fn seen(&self) -> Option<HostSeen> { *self.seen.lock().unwrap_or_else(|e| e.into_inner()) }

    /// The newest listing that answered, when it is newer than the one numbered `after` (`None`: none yet). Asks nothing.
    pub(super) fn latest_after(&self, after: Option<u64>) -> Option<(u64, Vec<SessionInfo>)> {
        let kept = self.latest.lock().unwrap_or_else(|e| e.into_inner());
        kept.as_ref().filter(|(seq, _)| after.is_none_or(|a| *seq > a)).cloned()
    }

    /// The newest observed terminals, the ones the user hid included (`all`). Asks nothing.
    pub(super) fn every_session(&self) -> Vec<SessionInfo> { self.all.lock().unwrap_or_else(|e| e.into_inner()).clone() }

    /// The newest observed session list without asking the host (`Vec::new()` before the first observation).
    pub(super) fn latest_sessions(&self) -> Vec<SessionInfo> {
        self.latest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(_, list)| list.clone())
            .unwrap_or_default()
    }
}

impl Drop for HostObservation {
    fn drop(&mut self) { let _ = self.stop.send(()); }
}

/// AETHER's quota brief over this client's data and an empty OpenCode report.
fn quota_text(usage: &(dyn Fn() -> Vec<PlanUsage> + Send + Sync), claude: &(dyn Fn() -> ClaudeUsageStatus + Send + Sync)) -> String {
    aether::quota::brief(&usage(), &claude(), &opencode_usage::Report::default(), crate::collector::now_ms())
}

/// Headless observer mode: never enters the terminal, opens a PTY or runs
/// legacy startup recovery on a second UI's live missions. Only the fixed
/// per-user database is accepted; command-line paths cannot supply grants.
pub(crate) fn night_worker(argc: usize) -> i32 {
    use aether::workbench::night::daemon;
    if argc != 1 { return 2; }
    let Ok(root) = super::root::data_root() else { return 1 };
    let Ok(db) = root.memory_path().canonicalize() else { return 1 };
    if !db.is_file() || !daemon::expected_database(&db) { return 1; }
    let Ok(memory) = Memory::open(&db) else { return 1 };
    let memory = Arc::new(memory);
    let session = super::observer::start(&root, |_| crate::observer::startup::LaunchResult::AlreadyRunning);
    let Parts { store, usage, claude } = session.chat_parts();
    let Providers { primary, fallback, limits, key_reader } = Providers::from_env();
    // Aether::new runs legacy recovery if given a database. Attach it only
    // afterwards; the queue owner reconciles the night journal under lock.
    let backend = Backend::new(Inputs {
        store, primary, fallback, limits, memory: None,
        monitor: Arc::new(Monitor::new(Arc::new(|_| {}))),
        key_reader, spend: Arc::new(SpendLog::new()),
        jarvis_slot: Arc::new(OnceLock::new()), feed: None,
    }, Callbacks {
        note: Arc::new(|_| {}),
        event: Arc::new(|_| {}),
        quota: Arc::new(move || quota_text(&*usage, &*claude)),
    });
    backend.assistant.set_memory(memory.clone());
    match daemon::drain(root.as_path(), &backend.aether, &memory) {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("No se pudo procesar la cola nocturna: {}", crate::assistant::redact(&why));
            1
        }
    }
}

/// The process that carries the orders (`orders::worker`): the engine of the chat without a window, apart from the ones that
/// are open. What belongs to a window stays with them.
pub(crate) fn orders_worker() -> i32 {
    use crate::observer::startup::launch_real;
    let Ok(root) = super::root::data_root() else { return 1 };
    aether::orders::worker::carry(root.as_path(), |memory| {
        let session = super::observer::start_whole(&root, launch_real);
        let Parts { store, usage, claude } = session.chat_parts();
        let Providers { primary, fallback, limits, key_reader } = Providers::from_env();
        let (spent, known) = (usage.clone(), usage.clone());
        let backend = Backend::new(Inputs {
            store: store.clone(), primary, fallback, limits, memory: None,
            monitor: Arc::new(Monitor::new(Arc::new(|_| {}))),
            key_reader, spend: Arc::new(SpendLog::new()),
            jarvis_slot: Arc::new(OnceLock::new()), feed: None,
        }, Callbacks {
            note: Arc::new(|_| {}),
            event: Arc::new(|_| {}),
            quota: Arc::new(move || quota_text(&*spent, &*claude)),
        });
        // Before it knows the database: what waits there for a window is not its own.
        backend.aether.work_apart();
        backend.assistant.set_memory(memory.clone());
        backend.wire_terminal(None, Some(Arc::new(HostTerminals::system().with_store(store))));
        aether::orders::worker::Hands {
            aether: backend.aether.clone(),
            ready: Box::new(move || !known().is_empty()),
            observe: Box::new(|| if let Ok(root) = super::root::data_root() { let _ = launch_real(&root); }),
            held: Box::new((session, backend)),
        }
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod list_perf_tests {
    use super::*;
    use crate::model::{Agent, AgentEvent, Kind};

    struct StubLink {
        sessions: Arc<Mutex<Vec<SessionInfo>>>,
    }

    impl HostLink for StubLink {
        fn running(&self) -> bool { true }
        fn list(&self) -> Result<Vec<SessionInfo>, TermError> { Ok(self.sessions.lock().unwrap().clone()) }
        fn link(&self, host: &str, session: &str) -> Result<(), TermError> {
            let mut list = self.sessions.lock().unwrap();
            let s = list.iter_mut().find(|s| s.id == host).ok_or_else(TermError::not_found)?;
            s.linked_session_id = Some(session.to_owned());
            s.agents.clear();
            Ok(())
        }
        fn write_guarded(&self, _: &str, _: &[u8], _: &ExpectedOwner) -> Result<(), TermError> { Ok(()) }
        fn kill(&self, _: &str) -> Result<(), TermError> { Ok(()) }
        fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> { Ok(vec![]) }
        fn spawn_launch(&self, _: &str, _: &str, _: &str, _: &LaunchOptions) -> Result<String, TermError> { Ok("t-1".into()) }
    }

    #[test]
    fn host_terminals_list_skips_event_snapshot_when_no_unlinked_terminal_waits() {
        let store = Arc::new(EventStore::new(16));
        let mut ev = AgentEvent::new(Agent::Codex, "codex-1", 1_100, Kind::SessionStart);
        ev.project = Some("C:/work/app".into());
        store.push(ev);

        let linked_native = SessionInfo {
            id: "t-linked".into(), program: "codex".into(), title: "Codex".into(), cwd: "C:/work/app".into(),
            linked_session_id: Some("codex-0".into()), started_ms: 900, alive: true, exit_code: None, idle_ms: None, agents: vec![],
        };
        let ended_native = SessionInfo {
            id: "t-dead".into(), program: "codex".into(), title: "Codex".into(), cwd: "C:/work/app".into(),
            linked_session_id: None, started_ms: 900, alive: false, exit_code: Some(0), idle_ms: None,
            agents: vec![protocol::native_launch_run("t-dead", "codex", "C:/work/app", 900).unwrap()],
        };
        let settled_shell = SessionInfo {
            id: "t-shell".into(), program: terminal::console::PROGRAM_SHELL.into(), title: "Shell".into(), cwd: "C:/work/app".into(),
            linked_session_id: None, started_ms: 900, alive: true, exit_code: None, idle_ms: None,
            agents: vec![terminal::console::AgentRun {
                run_id: Some("r1".into()), agent: "claude".into(), cwd: "C:/work/app".into(),
                started_ms: 950, ended_ms: None, session_id: Some("already-linked".into()),
            }],
        };

        let sessions = Arc::new(Mutex::new(vec![linked_native, ended_native, settled_shell]));
        let terminals = HostTerminals::with_link(Box::new(StubLink { sessions: sessions.clone() }), |_| None)
            .with_store(store.clone());

        assert!(!store.has_cached_snapshot());
        let got = terminals.list().unwrap();
        assert_eq!(got.len(), 3);
        assert!(!store.has_cached_snapshot(), "list must skip EventStore::snapshot_arc when no terminal needs linking");

        // Adding a live unlinked native terminal triggers linking through snapshot_arc.
        let waiting_native = SessionInfo {
            id: "t-new".into(), program: "codex".into(), title: "Codex".into(), cwd: "C:/work/app".into(),
            linked_session_id: None, started_ms: 1_000, alive: true, exit_code: None, idle_ms: None,
            agents: vec![protocol::native_launch_run("t-new", "codex", "C:/work/app", 1_000).unwrap()],
        };
        sessions.lock().unwrap().push(waiting_native);
        let after = terminals.list().unwrap();
        assert!(store.has_cached_snapshot(), "unlinked waiting terminal must consult snapshot_arc");
        let bound = after.iter().find(|s| s.id == "t-new").unwrap();
        assert_eq!(bound.linked_session_id.as_deref(), Some("codex-1"));

        // A live shell with an active unlinked run is also recognized as waiting.
        let waiting_shell = SessionInfo {
            id: "t-shell-wait".into(), program: terminal::console::PROGRAM_SHELL.into(), title: "Shell".into(), cwd: "C:/work/app".into(),
            linked_session_id: None, started_ms: 1_000, alive: true, exit_code: None, idle_ms: None,
            agents: vec![terminal::console::AgentRun {
                run_id: Some("r2".into()), agent: "claude".into(), cwd: "C:/work/app".into(),
                started_ms: 1_050, ended_ms: None, session_id: None,
            }],
        };
        assert!(needs_session_link(&[waiting_shell]));
    }
}
