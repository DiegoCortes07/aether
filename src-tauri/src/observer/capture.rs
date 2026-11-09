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
    start_with_feed(input, callbacks, None)
}

/// `feed_sources: None` keeps the default feed (user roots and the OpenCode CLI store), as the
/// desktop uses; `Some` replaces it, so a headless host can keep the feed on injected local roots.
pub(crate) fn start_with_feed(
    input: Inputs, callbacks: Callbacks, feed_sources: Option<agent_feed::worker::NativeSources>,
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
    if !offline {
        native.handles.push(agy_usage::spawn(usage.clone()));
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
    if !offline {
        native.codex_usage = Some(codex_usage::spawn_owned(usage.clone()));
    }
    if !offline {
        native.oauth = Some(claude_oauth_usage::spawn_owned(usage, callbacks.oauth));
    }
    Ok(Capture { collector, tailer, pi, native, readers: [tailer_worker, pi_worker] })
}

#[cfg(test)]
mod tests;
