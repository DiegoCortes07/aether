//! Headless capture and persistence for the standalone observer (Windows only).
//!
//! Composes only `capture::start`, one shared `EventStore`/`UsageStore` and `Memory`. The
//! observation sink stores each event, notes it for Gentle origin routing and calls
//! `Memory::observe`. There is no UI emit, notifier, away log, monitor, verification
//! scheduler or Jarvis/AETHER/Backend (decision D6).
//!
//! Workers: collector, Claude transcript tailer, Pi watcher, AGY and Codex watchers, the
//! OpenCode watcher and digest feed (when Memory opened). `Config::opencode` enables the live
//! OpenCode CLI watcher (`capture::Inputs::opencode`) and wires `OpenCodeSource` into the digest
//! feed (`feed_sources_with_opencode`); `Config::standard` turns it on while tests leave it off so
//! tests never spawn a provider CLI. `capture::Inputs::offline = true` keeps the usage pollers off
//! inside `capture::start_with_feed`, so the AGY, Codex and Claude OAuth usage pollers
//! (credentials/network) are started apart, through `capture::start_usage` (AGY only while
//! `agy_usage::ENABLED`, off by default), when `Config::usage_pollers` holds: the observer is what
//! the TUI mirrors, so it reads the quotas (S21; `Config::standard` turns them on, tests leave them
//! off). An OAuth outcome folds into the Claude status the `Usage` reply carries. `opencode_usage`
//! is disabled by its own constant and the DeepSeek reader lives in `Backend`. No monitor ticker is
//! started. The Antigravity status line reader (`agy_statusline`) starts with those pollers; it
//! only looks at a local file.
use super::api::{AwaySource, HostFacts, HostStatus};
use crate::away::AwayLog;
use crate::monitor::Monitor;
use super::capture::{self, Callbacks, Capture, Inputs, Roots};
use crate::agent_feed::{opencode::OpenCodeSource, pi::PiSource, worker::NativeSources};
use crate::native_transcript::{NativeSource, NativeTranscriptStore};
use crate::opencode_transcript::OpenCodeTranscriptStore;
use crate::pi_transcript::TranscriptStore;
use super::data_root::DataRoot;
use crate::claude_origin::{ClaudeOrigin, GentleSessions, DEFAULT_HOLD_MS};
use crate::persistence::Memory;
use crate::store::EventStore;
use crate::usage::{AgyUsageStatus, ClaudeUsageStatus, OauthStatus, UsageStore};
use crate::{agy_statusline, agy_watcher, codex_watcher, collector, pi_watcher, tailer};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// The observer's event retention; the TUI mirror keeps the same capacity, so clients see the same window.
const EVENT_CAPACITY: usize = 5000;

pub(crate) struct Config {
    pub addr: String,
    pub roots: Roots,
    pub capture_text: bool,
    /// Start the AGY, Codex and Claude OAuth usage pollers (they read provider credentials and call the network),
    /// and the reader of the Antigravity status line reading (a local file).
    pub usage_pollers: bool,
    /// Observe active OpenCode sessions through `OpenCodeWatcher` and feed retained OpenCode transcripts into
    /// `agent_digest` through `OpenCodeSource`. On in `Config::standard`, off in isolated tests.
    pub opencode: bool,
}

impl Config {
    /// The real collector address and source roots, with text capture, OpenCode observation and the usage pollers on.
    pub fn standard() -> Self {
        Self {
            addr: collector::DEFAULT_ADDR.into(),
            roots: Roots {
                claude: tailer::claude_projects_dir(), agy: agy_watcher::default_roots(),
                codex: codex_watcher::default_roots(), pi: pi_watcher::default_roots(),
            },
            capture_text: true,
            usage_pollers: true,
            opencode: true,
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
    /// What happened while nobody looked (bandeja-riel-orbita S15): loops (from `monitor`), errors, finished turns
    /// and quotas nearly spent, since this observer started.
    away: Arc<AwayLog>,
    /// Feeds `away` its loops. No ticker: the timer rules (blocks, stalls) are not part of what it tells.
    monitor: Arc<Monitor>,
    capture: Capture,
    usage_workers: capture::UsageWorkers,
    /// Latest state of the Antigravity status line reading (`None` until the reader looked, or without a reader).
    agy_status: Arc<Mutex<Option<AgyUsageStatus>>>,
    agy_reader: Option<agy_statusline::Worker>,
}

/// Where the Antigravity reading of this data root is, and the `settings.json` next to the watched `agy` folder
/// (the roots are `<agy folder>/brain`), which says whether the hook is installed.
fn agy_sources(root: &DataRoot, roots: &Roots) -> agy_statusline::Sources {
    agy_statusline::Sources {
        reading: root.as_path().join(agy_statusline::READING_FILE),
        settings: roots.agy.first().and_then(|brain| brain.parent()).map(|folder| folder.join("settings.json")),
    }
}

/// An OAuth poll outcome folded into the Claude status slot, through `ClaudeUsageStatus::with_oauth`.
pub(crate) fn oauth_sink(slot: Arc<Mutex<Option<ClaudeUsageStatus>>>) -> Arc<dyn Fn(OauthStatus) + Send + Sync> {
    Arc::new(move |oauth| {
        let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
        *slot = Some(slot.clone().unwrap_or_default().with_oauth(oauth, collector::now_ms()));
    })
}

/// Feed sources over the configured roots only, with OpenCode stubbed so isolated callers never start a provider CLI.
#[cfg(test)]
pub(crate) fn feed_sources(roots: &Roots) -> NativeSources {
    feed_sources_with_opencode(roots, false)
}

/// Feed sources over the configured roots; when `opencode` is true, also wires the real fixed-GET OpenCode retained store.
pub(crate) fn feed_sources_with_opencode(roots: &Roots, opencode: bool) -> NativeSources {
    let mut native = vec![(NativeSource::Claude, roots.claude.clone())];
    native.extend(roots.codex.iter().map(|p| (NativeSource::Codex, p.clone())));
    native.extend(roots.agy.iter().map(|p| (NativeSource::Agy, p.clone())));
    let native_store = Arc::new(NativeTranscriptStore::new(native).feed_scoped());
    let pi = PiSource::new(Arc::new(TranscriptStore::new(roots.pi.clone()).feed_scoped()));
    if opencode {
        NativeSources::with_all_stores(
            native_store,
            pi,
            OpenCodeSource::new(Arc::new(OpenCodeTranscriptStore::default())),
        )
    } else {
        NativeSources::with_stores(native_store, pi)
    }
}

impl Headless {
    /// Opens Memory best effort (no pragma or journal change), binds the
    /// collector, then starts the producers. A bind error starts no producer.
    pub fn start(root: &DataRoot, config: Config) -> Result<Self, String> {
        let memory = Memory::open(&root.memory_path()).ok().map(Arc::new);
        let events = Arc::new(EventStore::new(EVENT_CAPACITY));
        let usage = Arc::new(UsageStore::new());
        let capture_text = Arc::new(AtomicBool::new(config.capture_text));
        let claude_status: Arc<Mutex<Option<ClaudeUsageStatus>>> = Arc::default();
        let status_slot = claude_status.clone();
        let gentle = Arc::new(GentleSessions::new());
        let away = Arc::new(AwayLog::new(collector::now_ms()));
        let alerts = away.clone();
        let monitor = Arc::new(Monitor::new(Arc::new(move |alert| alerts.on_alert(alert))));
        let (noted, persisted, watched, logged) = (gentle.clone(), memory.clone(), monitor.clone(), away.clone());
        let sink = super::event_sink(events.clone(), Arc::new(move |event| {
            noted.note(&event);
            watched.observe(&event);
            logged.on_event(&event, collector::now_ms());
            if let Some(memory) = &persisted { memory.observe(&event); }
        }));
        let origin = ClaudeOrigin::new(Arc::new(move |cwd: &str| gentle.is_live(cwd, collector::now_ms())), DEFAULT_HOLD_MS);
        let feed = feed_sources_with_opencode(&config.roots, config.opencode);
        let agy_sources = agy_sources(root, &config.roots);
        let quotas = away.clone();
        let usage_sink = super::usage_sink(usage.clone(), Arc::new(move |u| quotas.on_usage(&u, collector::now_ms())));
        let oauth = oauth_sink(claude_status.clone());
        let capture = capture::start_with_feed(
            Inputs {
                addr: config.addr, roots: config.roots, offline: true, opencode: config.opencode, sink,
                usage: usage_sink.clone(),
                capture_text: capture_text.clone(), origin, memory: memory.clone(), ticker: None,
                #[cfg(test)] on_start: Arc::new(|| {}),
            },
            Callbacks {
                status: Arc::new(move |status| *status_slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(status)), live: None,
                opencode_usage: Arc::new(|_| {}), oauth: Arc::new(|_| {}),
            },
            Some(feed), true,
        )?;
        // After the bind: a bind error starts no poller either.
        let usage_workers = capture::start_usage(!config.usage_pollers, usage_sink.clone(), oauth);
        let agy_status: Arc<Mutex<Option<AgyUsageStatus>>> = Arc::default();
        let agy_slot = agy_status.clone();
        let agy_reader = config.usage_pollers.then(|| {
            agy_statusline::spawn(agy_sources, usage_sink, Arc::new(move |status| *agy_slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(status)))
        });
        Ok(Self { events, usage, capture_text, claude_status, memory, away, monitor, capture, usage_workers, agy_status, agy_reader })
    }

    pub fn events(&self) -> &EventStore { &self.events }
    /// The same store, shared: the live evaluation (`aether::eval_live`) builds AETHER over what this observer sees.
    /// Also the MCP spike server (`aether::mcp_serve`).
#[cfg_attr(not(windows), allow(dead_code))] // its callers, `aether::eval_live` and `aether::mcp_serve`, are Windows-only
    pub fn events_arc(&self) -> Arc<EventStore> { self.events.clone() }
    pub fn usage(&self) -> &UsageStore { &self.usage }
    pub fn persists(&self) -> bool { self.memory.is_some() }
    #[cfg(test)]
    pub fn collector_addr(&self) -> std::net::SocketAddr { self.capture.collector.local_addr() }

    /// Read per request, so the reported flag is the one the watchers use; the Claude status is the
    /// collector's latest (`None` until a status line report arrives).
    pub fn status(&self) -> HostFacts {
        HostFacts {
            status: HostStatus { capture_enabled: self.capture_text.load(Ordering::SeqCst) },
            claude: self.claude_status.lock().unwrap_or_else(PoisonError::into_inner).clone(),
            write_failures: self.memory.as_ref().map(|memory| memory.write_failures()),
            feed: self.capture.native.feed.as_ref().map(|feed| feed.coverage_snapshot()),
            away: Some(AwaySource { log: self.away.clone(), memory: self.memory.clone() }),
            agy: *self.agy_status.lock().unwrap_or_else(PoisonError::into_inner),
        }
    }

    /// Exit order: signal collector, readers, native workers; then join them; then the
    /// stores and Memory are dropped. The caller drops the ownership guard afterwards.
    pub fn stop(self) {
        let Self { events, usage, capture_text, claude_status, memory, away, monitor, capture, usage_workers, agy_status, agy_reader } = self;
        let Capture { collector, tailer, pi, mut native, readers } = capture;
        collector.stop();
        for reader in &readers { reader.stop(); }
        native.stop();
        usage_workers.stop();
        if let Some(reader) = &agy_reader { reader.stop(); }
        let _ = collector.join();
        for reader in readers { let _ = reader.join(); }
        native.join();
        usage_workers.join();
        if let Some(reader) = agy_reader { reader.join(); }
        drop((tailer, pi, native, events, usage, capture_text, claude_status, memory, away, monitor, agy_status));
    }
}

#[cfg(test)]
pub(crate) mod tests;
