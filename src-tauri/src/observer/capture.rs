//! Concrete capture assembly, shared without a UI or a second observation owner.
//! Desktop supplies source defaults and callbacks; binding precedes producer startup.

use crate::{
    agent_feed, agy_usage, agy_watcher, claude_oauth_usage, claude_origin,
    codex_usage, codex_watcher, collector, monitor, opencode_usage,
    opencode_watcher, persistence, pi_watcher, tailer,
    usage::{ClaudeStatusSink, OauthStatus, UsageSink},
};
use super::{ReaderWorker, runtime::NativeWorkers};
use std::{path::PathBuf, sync::{Arc, atomic::AtomicBool}};

pub(crate) struct Roots {
    pub claude: PathBuf,
    pub agy: Vec<PathBuf>,
    pub codex: Vec<PathBuf>,
    pub pi: Vec<PathBuf>,
}

pub(crate) struct Inputs {
    pub addr: String,
    pub roots: Roots,
    pub offline: bool,
    pub sink: collector::Sink,
    pub usage: UsageSink,
    pub capture_text: Arc<AtomicBool>,
    pub origin: claude_origin::ClaudeOrigin,
    pub memory: Option<Arc<persistence::Memory>>,
    // Already running before capture assembly, as in desktop setup.
    pub ticker: Option<monitor::Ticker>,
    #[cfg(test)]
    pub on_start: Arc<dyn Fn() + Send + Sync>,
}

pub(crate) struct Callbacks {
    pub status: ClaudeStatusSink,
    pub live: Option<collector::LiveSink>,
    pub opencode_usage: Arc<dyn Fn(opencode_usage::Report) + Send + Sync>,
    pub oauth: Arc<dyn Fn(OauthStatus) + Send + Sync>,
}

pub(crate) struct Capture {
    pub collector: collector::Collector,
    pub tailer: Arc<tailer::Tailer>,
    pub pi: Arc<pi_watcher::PiWatcher>,
    pub native: NativeWorkers,
    pub readers: [ReaderWorker; 2],
}

/// Return the existing concrete owners for AppState and backend feed coverage.
/// No stores, provider detection, quota preparation or UI state are created here.
/// The collector's exact bind error is propagated before any producer below starts.
pub(crate) fn start(input: Inputs, callbacks: Callbacks) -> Result<Capture, String> {
    start_with_feed(input, callbacks, None, false)
}

/// `feed_sources: None` keeps the default feed (user roots and the OpenCode CLI store), as the
/// desktop uses; `Some` replaces it, so a headless host can keep the feed on injected local roots.
pub(crate) fn start_with_feed(
    input: Inputs, callbacks: Callbacks, feed_sources: Option<agent_feed::worker::NativeSources>,
    replay_agy_recent: bool,
) -> Result<Capture, String> {
    let Inputs { addr, roots, offline, sink, usage, capture_text, origin, memory, ticker,
        #[cfg(test)] on_start,
    } = input;
    let tailer = tailer::Tailer::new(sink.clone(), capture_text.clone(), roots.claude);
    let collector = collector::start_owned_with_origin(
        &addr, sink.clone(), tailer.clone(), usage.clone(), callbacks.status, callbacks.live, origin,
    )?;
    #[cfg(test)]
    on_start();
    let agy = agy_watcher::AgyWatcher::new(sink.clone(), capture_text.clone(), roots.agy);
    if replay_agy_recent {
        if let Some(memory) = memory.as_deref() { agy.replay_recent_history(memory); }
    }
    let opencode = opencode_watcher::OpenCodeWatcher::new(sink.clone(), capture_text.clone());
    let codex = codex_watcher::CodexWatcher::new(sink.clone(), capture_text.clone(), roots.codex);
    let mut native = NativeWorkers { agy, opencode, codex, feed: None, handles: Vec::new(), oauth: None, codex_usage: None, ticker };
    native.handles.push(native.agy.spawn());
    if !offline {
        native.handles.push(native.opencode.spawn());
    }
    native.handles.push(native.codex.spawn());
    if opencode_usage::ENABLED {
        native.handles.push(opencode_usage::spawn(callbacks.opencode_usage));
    }
    // Same low-priority feed and Memory; never a second evidence store.
    if let Some(m) = memory {
        native.feed = Some(match feed_sources {
            None => agent_feed::worker::spawn(m),
            Some(sources) => agent_feed::worker::spawn_with(
                m, sources.clone(), sources, Arc::new(collector::now_ms), agent_feed::worker::WorkerConfig::default()),
        });
    }
    let tailer_worker = tailer.spawn_owned();
    let pi = pi_watcher::PiWatcher::new(sink, capture_text, roots.pi);
    let pi_worker = pi.spawn_owned();
    // The only spawn seam of the usage producers; NativeWorkers keeps owning them field by field.
    let mut usage = start_usage(offline, usage, callbacks.oauth);
    native.handles.extend(usage.agy.take());
    native.codex_usage = usage.codex.take();
    native.oauth = usage.oauth.take();
    Ok(Capture { collector, tailer, pi, native, readers: [tailer_worker, pi_worker] })
}

/// The usage producers `start` launches when online: AGY, the Codex app-server poller and Claude OAuth.
/// A client-mode host can own them without the collector or any watcher. Stop, then join, as
/// `NativeWorkers` does; dropping without joining still stops them (the threads finish detached).
pub(crate) struct UsageWorkers {
    agy: Option<std::thread::JoinHandle<()>>,
    codex: Option<codex_usage::Worker>,
    oauth: Option<claude_oauth_usage::Worker>,
}

/// Offline starts nothing. Online spawns AGY, then Codex, then OAuth.
pub(crate) fn start_usage(
    offline: bool, usage: UsageSink, oauth: Arc<dyn Fn(OauthStatus) + Send + Sync>,
) -> UsageWorkers {
    let mut workers = UsageWorkers { agy: None, codex: None, oauth: None };
    if offline {
        return workers;
    }
    // Built incrementally: if a later spawn panics, dropping `workers` stops what already started.
    workers.agy = Some(agy_usage::spawn(usage.clone()));
    workers.codex = Some(codex_usage::spawn_owned(usage.clone()));
    workers.oauth = Some(claude_oauth_usage::spawn_owned(usage, oauth));
    workers
}

impl UsageWorkers {
    /// Nothing was started (offline).
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool { self.agy.is_none() && self.codex.is_none() && self.oauth.is_none() }

    /// Nonblocking. AGY's STOPPED flag is process-global, so it is raised only when AGY was started here.
    pub(crate) fn stop(&self) {
        if self.agy.is_some() { agy_usage::stop(); }
        if let Some(oauth) = &self.oauth { oauth.stop(); }
        if let Some(codex) = &self.codex { codex.stop(); }
    }

    /// Joins OAuth, Codex, then AGY (the `NativeWorkers::join` order); call `stop` first.
    pub(crate) fn join(mut self) {
        if let Some(oauth) = self.oauth.take() { let _ = oauth.join(); }
        if let Some(codex) = self.codex.take() { let _ = codex.join(); }
        if let Some(agy) = self.agy.take() { let _ = agy.join(); }
    }
}

impl Drop for UsageWorkers {
    /// Signals only; after `join` or after `start` moved the handles out, there is nothing left to stop.
    fn drop(&mut self) { self.stop(); }
}

#[cfg(test)]
mod tests;
