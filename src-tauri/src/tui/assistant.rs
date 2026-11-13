//! AETHER inside the terminal client (T9b, decision D10): the same engine the desktop runs
//! (`aether.rs` with `world.rs` and `quota.rs`), assembled without Tauri through `observer::backend::Backend`.
//! There is no alternative system prompt: every message enters through `Aether::say`, whatever the engine.
//!
//! What differs from the desktop is only where it lives and what it can reach:
//! * **Conversation**: bound to `tui` (table `aether_conversation_turns`); the desktop keeps `aether_turns`.
//!   `forget` here clears only this conversation.
//! * **Database**: the existing one, shared with the desktop (settings, autonomy, audit log, engine choice).
//!   It must already exist: the terminal never creates it. Without it the chat is unavailable, with a fixed
//!   reason (`UNAVAILABLE`), and no file or folder is created. Opening an existing database adds the
//!   conversation table (`CREATE TABLE IF NOT EXISTS`) and touches no existing row.
//! * **Terminals**: `PathTerminals`: the programs found on this machine (`gentle-shell`, `claude`, `codex`, `opencode`,
//!   `agy`), so the world lists what could be started, and no hosted terminal, so writing to, tailing, stopping or
//!   starting one is refused with `NO_HOST`.
//! * **Monitor**: built without a ticker and never fed, so the world of this instance lists no alerts.
//! * **Quota**: the usage and Claude status this client mirrors, and an empty OpenCode report; what it does
//!   not have reads «sin datos», never zero.
//! * **Feed coverage** (S4): the last coverage the observer reported in its `Status` answer (`Inputs.feed`), so
//!   `digestCoverage` and `agent_status` read what the desktop reads. The terminal starts no feed worker and writes no
//!   cursor; an observer that sends none leaves it empty, which reads «sin datos», never zero.
//! * **Spend**: `SpendLog` lives only in memory, so DeepSeek spend is counted per process and starts at zero.
//! * **DeepSeek key**: read from the credential store on each request (never here, never copied or logged).
//!
//! Per-process (not shared with a desktop running at the same time): the stop flag and epoch, pending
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
use crate::terminal::protocol::{self, ExpectedOwner, ProgramInfo, SessionInfo, TermError};
use crate::usage::{ClaudeUsageStatus, PlanUsage};
use std::path::Path;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, OnceLock};

/// The conversation key of the terminal client.
pub(super) const CONVERSATION: &str = "tui";

/// Shown when the database is not there. Fixed words; nothing from the filesystem is echoed.
pub(super) const UNAVAILABLE: &str = "Chat no disponible: la base de datos de Aether todavía no existe. Ábrela una vez con la aplicación de escritorio.";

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
    /// The desktop's choices: AGY first, OpenCode only when the environment asks for it, DeepSeek's key read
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
}

/// `open_with_feed` without a feed (the observer sends none): coverage reads «sin datos».
pub(super) fn open(root: &DataRoot, parts: Parts) -> Result<Chat, &'static str> { open_with_feed(root, parts, None) }

/// The real assembly for `root`. The providers are only built once the database is known to exist. The feed coverage
/// the observer sends (S4) goes in with it: AETHER's coverage tools read it exactly as the desktop's.
pub(super) fn open_with_feed(root: &DataRoot, parts: Parts, feed: Option<CoverageSnapshot>) -> Result<Chat, &'static str> {
    assemble_feed(&root.memory_path(), parts, Providers::from_env, Arc::new(PathTerminals::system()), feed)
}

/// Builds the chat over the database at `db`, which must already be a file.
pub(super) fn assemble(db: &Path, parts: Parts, providers: impl FnOnce() -> Providers) -> Result<Chat, &'static str> {
    assemble_with(db, parts, providers, Arc::new(PathTerminals::system()))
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
    let Providers { primary, fallback, limits, key_reader } = providers();
    let (tx, events) = channel();
    let tx = Mutex::new(tx);
    let usage = parts.usage.clone();
    let claude = parts.claude.clone();
    let backend = Backend::new(Inputs {
        store: parts.store, primary, fallback, limits, memory: Some(memory),
        monitor: Arc::new(Monitor::new(Arc::new(|_| {}))),
        key_reader, spend: Arc::new(SpendLog::new()),
        jarvis_slot: Arc::new(OnceLock::new()), feed,
    }, Callbacks {
        // Jarvis is not started in the terminal, so there is nothing to note.
        note: Arc::new(|_| {}),
        event: Arc::new(move |event| { let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(event.clone()); }),
        quota: Arc::new(move || quota_text(&*usage, &*claude)),
    });
    backend.wire_terminal(None, Some(terminals));
    backend.aether.bind_conversation(CONVERSATION);
    Ok(Chat { backend, events })
}


/// The programs this machine can start, read from the environment (`PATH`, `LOCALAPPDATA`) the way the terminal
/// host reads them (`terminal::protocol::programs`), with no host and no desktop window behind it. The terminal
/// client hosts no terminals of its own, so there is nothing to list, write to, tail or stop, and starting one is
/// refused with its own words: AETHER can know what exists without this client pretending to run it.
pub(super) struct PathTerminals {
    env: Box<dyn Fn(&str) -> Option<String> + Send + Sync>,
}

/// Why every action other than the program list is refused here.
pub(super) const NO_HOST: &str = "Esta terminal no aloja agentes: inícialos desde Radar de escritorio";

impl PathTerminals {
    pub(super) fn system() -> Self {
        Self::with_env(|key| std::env::var(key).ok())
    }

    pub(super) fn with_env(env: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> Self {
        Self { env: Box::new(env) }
    }
}

impl Terminals for PathTerminals {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> { Ok(vec![]) }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { Ok(protocol::programs(&*self.env)) }
    fn write_guarded(&self, _: &str, _: &[u8], _: &ExpectedOwner) -> Result<(), TermError> { Err(no_host()) }
    fn kill(&self, _: &str) -> Result<(), TermError> { Err(no_host()) }
    fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> { Err(no_host()) }
    fn spawn(&self, _: &str, _: &str, _: &str) -> Result<String, TermError> { Err(no_host()) }
    fn spawn_refusal(&self) -> Option<&'static str> { Some(NO_HOST) }
}

fn no_host() -> TermError { TermError::new("no_host", NO_HOST) }
/// The desktop's quota brief over this client's data and an empty OpenCode report.
fn quota_text(usage: &(dyn Fn() -> Vec<PlanUsage> + Send + Sync), claude: &(dyn Fn() -> ClaudeUsageStatus + Send + Sync)) -> String {
    aether::quota::brief(&usage(), &claude(), &opencode_usage::Report::default(), crate::collector::now_ms())
}

#[cfg(test)]
mod tests;
