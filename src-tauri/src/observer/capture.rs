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
    let sink = dedupe_pi_tools(sink);
    let live = live_sink(sink.clone(), capture_text.clone(), callbacks.live);
    let tailer = tailer::Tailer::new(sink.clone(), capture_text.clone(), roots.claude);
    let collector = collector::start_owned_with_origin(
        &addr, sink.clone(), tailer.clone(), usage.clone(), callbacks.status, live, origin,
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

/// Live Pi frames also feed AETHER: every frame still goes to the desktop UI sink unchanged, and the ones that mean a child
/// started, ended or ran a tool become events in the store. Present even without a UI sink, so a headless observer accepts
/// the route too. The capture flag is read per frame.
pub(crate) fn live_sink(sink: collector::Sink, capture: Arc<AtomicBool>, ui: Option<collector::LiveSink>) -> Option<collector::LiveSink> {
    Some(Arc::new(move |frame| {
        if let Some(event) = crate::pi_live::to_event(&frame, capture.load(std::sync::atomic::Ordering::Relaxed), collector::now_ms()) { sink(event); }
        if let Some(ui) = &ui { ui(frame); }
    }))
}

/// A Gentle Shell tool call can be reported twice (the tailed session file and the live frame): the second report of the same
/// (session, call, kind) is dropped. Only gentle-shell tool events are looked at; the memory is bounded and simply restarts.
pub(crate) fn dedupe_pi_tools(sink: collector::Sink) -> collector::Sink {
    use std::collections::HashSet;
    let seen: std::sync::Mutex<HashSet<(String, String, bool)>> = std::sync::Mutex::new(HashSet::new());
    Arc::new(move |event| {
        let tool = matches!(event.kind, crate::model::Kind::ToolStart | crate::model::Kind::ToolEnd);
        if tool && event.source.as_deref() == Some(crate::pi_session::SOURCE) {
            if let Some(call) = event.call_id.clone() {
                let mut seen = seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if seen.len() >= 8192 { seen.clear(); }
                if !seen.insert((event.session_id.clone(), call, event.kind == crate::model::Kind::ToolEnd)) { return; }
            }
        }
        sink(event);
    })
}

#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::model::{AgentEvent, Kind};
    use crate::pi_live::{Frame, Kind as FrameKind, Phase};
    use std::sync::{Mutex, atomic::Ordering};

    fn tool_frame(seq: u64, phase: Phase) -> Frame {
        Frame { schema: "aether.pi-live/v1".into(), observer_id: "o".into(), session_id: "kid".into(), parent_session_id: Some("orch".into()),
            cwd: "/w".into(), stream_id: "s".into(), sequence: seq, kind: FrameKind::Tool, phase, text: "cargo test".into(),
            tool_name: Some("bash".into()), tool_call_id: Some("c1".into()), truncated: false }
    }
    fn collect() -> (collector::Sink, Arc<Mutex<Vec<AgentEvent>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let copy = seen.clone();
        (Arc::new(move |e| copy.lock().unwrap().push(e)), seen)
    }

    #[test]
    fn the_live_route_exists_without_a_ui_sink_and_delivers_events_honouring_the_capture_flag() {
        let (sink, seen) = collect();
        let capture = Arc::new(AtomicBool::new(true));
        let live = live_sink(sink, capture.clone(), None).expect("headless gets a live sink too");
        live(tool_frame(1, Phase::Start));
        capture.store(false, Ordering::Relaxed);
        live(tool_frame(2, Phase::End));
        let seen = seen.lock().unwrap();
        assert_eq!(seen.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Kind::ToolStart, Kind::ToolEnd]);
        assert!(seen[0].text.is_some() && seen[1].text.is_none() && seen[1].detail.is_none(), "the flag is read per frame");
    }

    #[test]
    fn the_ui_sink_still_receives_every_frame_unchanged() {
        let (sink, _) = collect();
        let ui_seen = Arc::new(Mutex::new(Vec::<Frame>::new()));
        let copy = ui_seen.clone();
        let ui: collector::LiveSink = Arc::new(move |f| copy.lock().unwrap().push(f));
        let live = live_sink(sink, Arc::new(AtomicBool::new(false)), Some(ui)).unwrap();
        live(tool_frame(1, Phase::Update));
        assert_eq!(ui_seen.lock().unwrap().len(), 1, "even a frame that is no event reaches the desktop UI");
    }

    #[test]
    fn a_gentle_shell_tool_call_seen_by_both_paths_is_delivered_once() {
        let (sink, seen) = collect();
        let sink = dedupe_pi_tools(sink);
        let call = |kind: Kind, source: Option<&str>| {
            let mut e = AgentEvent::new(crate::model::Agent::Claude, "kid", 1, kind);
            e.call_id = Some("c1".into());
            e.source = source.map(str::to_owned);
            e
        };
        for _ in 0..2 { sink(call(Kind::ToolStart, Some("gentle-shell"))); sink(call(Kind::ToolEnd, Some("gentle-shell"))); }
        for _ in 0..2 { sink(call(Kind::ToolStart, None)); }
        let kinds: Vec<Kind> = seen.lock().unwrap().iter().map(|e| e.kind).collect();
        assert_eq!(kinds, vec![Kind::ToolStart, Kind::ToolEnd, Kind::ToolStart, Kind::ToolStart], "only gentle-shell tool calls are deduped");
    }
}
