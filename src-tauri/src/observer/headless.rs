//! Headless capture and persistence for the standalone observer (Windows only).
//!
//! Composes only `capture::start`, one shared `EventStore`/`UsageStore` and `Memory`. The
//! observation sink stores each event, notes it for Gentle origin routing and calls
//! `Memory::observe`. There is no Tauri emit, notifier, away log, monitor, verification
//! scheduler, Jarvis/AETHER/Backend or provider credential read (decision D6).
//!
//! Workers: collector, Claude transcript tailer, Pi watcher, AGY and Codex watchers, and the
//! digest feed (when Memory opened). The feed gets `feed_sources` built from the configured roots,
//! with OpenCode stubbed, so it reads only those local roots and never starts a provider CLI.
//! `capture::Inputs::offline = true` is the existing switch that leaves out the OpenCode watcher
//! (CLI poller) and the AGY, Codex and Claude OAuth usage pollers (credentials/network);
//! `opencode_usage` is disabled by its own constant and the DeepSeek reader lives in `Backend`.
//! No monitor ticker is started.
use super::api::{HostFacts, HostStatus};
use super::capture::{self, Callbacks, Capture, Inputs, Roots};
use crate::agent_feed::{pi::PiSource, worker::NativeSources};
use crate::native_transcript::{NativeSource, NativeTranscriptStore};
use crate::pi_transcript::TranscriptStore;
use super::data_root::DataRoot;
use crate::claude_origin::{ClaudeOrigin, GentleSessions, DEFAULT_HOLD_MS};
use crate::persistence::Memory;
use crate::store::EventStore;
use crate::usage::{ClaudeUsageStatus, UsageStore};
use crate::{agy_watcher, codex_watcher, collector, pi_watcher, tailer};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// The desktop's event retention (`lib.rs` `RING_CAPACITY`), so clients see the same window.
const EVENT_CAPACITY: usize = 5000;

pub(crate) struct Config {
    pub addr: String,
    pub roots: Roots,
    pub capture_text: bool,
}

impl Config {
    /// The desktop's own collector address, source roots and text flag (always on in `lib.rs`).
    pub fn desktop() -> Self {
        Self {
            addr: collector::DEFAULT_ADDR.into(),
            roots: Roots {
                claude: tailer::claude_projects_dir(), agy: agy_watcher::default_roots(),
                codex: codex_watcher::default_roots(), pi: pi_watcher::default_roots(),
            },
            capture_text: true,
        }
    }
}

pub(crate) struct Headless {
    events: Arc<EventStore>,
    usage: Arc<UsageStore>,
    capture_text: Arc<AtomicBool>,
    /// Latest status the collector produced from a Claude status line report (replaced, never merged).
    claude_status: Arc<Mutex<Option<ClaudeUsageStatus>>>,
    memory: Option<Arc<Memory>>,
    capture: Capture,
}

/// Feed sources over the configured roots only. `NativeSources::with_stores` stubs OpenCode with a
/// fixed error, so the feed never starts a provider CLI.
pub(crate) fn feed_sources(roots: &Roots) -> NativeSources {
    let mut native = vec![(NativeSource::Claude, roots.claude.clone())];
    native.extend(roots.codex.iter().map(|p| (NativeSource::Codex, p.clone())));
    native.extend(roots.agy.iter().map(|p| (NativeSource::Agy, p.clone())));
    NativeSources::with_stores(
        Arc::new(NativeTranscriptStore::new(native)),
        PiSource::new(Arc::new(TranscriptStore::new(roots.pi.clone()))),
    )
}

impl Headless {
    /// Opens Memory best effort (as the desktop does; no pragma or journal change), binds the
    /// collector, then starts the producers. A bind error starts no producer.
    pub fn start(root: &DataRoot, config: Config) -> Result<Self, String> {
        let memory = Memory::open(&root.memory_path()).ok().map(Arc::new);
        let events = Arc::new(EventStore::new(EVENT_CAPACITY));
        let usage = Arc::new(UsageStore::new());
        let capture_text = Arc::new(AtomicBool::new(config.capture_text));
        let claude_status: Arc<Mutex<Option<ClaudeUsageStatus>>> = Arc::default();
        let status_slot = claude_status.clone();
        let gentle = Arc::new(GentleSessions::new());
        let (noted, persisted) = (gentle.clone(), memory.clone());
        let sink = super::event_sink(events.clone(), Arc::new(move |event| {
            noted.note(&event);
            if let Some(memory) = &persisted { memory.observe(&event); }
        }));
        let origin = ClaudeOrigin::new(Arc::new(move |cwd: &str| gentle.is_live(cwd, collector::now_ms())), DEFAULT_HOLD_MS);
        let feed = feed_sources(&config.roots);
        let capture = capture::start_with_feed(
            Inputs {
                addr: config.addr, roots: config.roots, offline: true, sink,
                usage: super::usage_sink(usage.clone(), Arc::new(|_| {})),
                capture_text: capture_text.clone(), origin, memory: memory.clone(), ticker: None,
                #[cfg(test)] on_start: Arc::new(|| {}),
            },
            Callbacks {
                status: Arc::new(move |status| *status_slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(status)), live: None,
                opencode_usage: Arc::new(|_| {}), oauth: Arc::new(|_| {}),
            },
            Some(feed),
        )?;
        Ok(Self { events, usage, capture_text, claude_status, memory, capture })
    }

    pub fn events(&self) -> &EventStore { &self.events }
    pub fn usage(&self) -> &UsageStore { &self.usage }
    pub fn persists(&self) -> bool { self.memory.is_some() }
    pub fn collector_addr(&self) -> SocketAddr { self.capture.collector.local_addr() }

    /// Read per request, so the reported flag is the one the watchers use; the Claude status is the
    /// collector's latest (`None` until a status line report arrives).
    pub fn status(&self) -> HostFacts {
        HostFacts {
            status: HostStatus { capture_enabled: self.capture_text.load(Ordering::SeqCst) },
            claude: self.claude_status.lock().unwrap_or_else(PoisonError::into_inner).clone(),
            write_failures: self.memory.as_ref().map(|memory| memory.write_failures()),
        }
    }

    /// Desktop exit order: signal collector, readers, native workers; then join them; then the
    /// stores and Memory are dropped. The caller drops the ownership guard afterwards.
    pub fn stop(self) {
        let Self { events, usage, capture_text, claude_status, memory, capture } = self;
        let Capture { collector, tailer, pi, mut native, readers } = capture;
        collector.stop();
        for reader in &readers { reader.stop(); }
        native.stop();
        let _ = collector.join();
        for reader in readers { let _ = reader.join(); }
        native.join();
        drop((tailer, pi, native, events, usage, capture_text, claude_status, memory));
    }
}

#[cfg(test)]
pub(crate) mod tests;
