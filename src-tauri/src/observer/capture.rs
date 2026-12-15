//! Concrete capture assembly, shared without a UI or a second observation owner.
//! The caller supplies source defaults and callbacks; binding precedes producer startup.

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
    /// Start the OpenCode CLI activity watcher even when `offline` keeps usage pollers off (the headless observer runs
    /// usage pollers separately through `start_usage`, gated by its own `usage_pollers` flag).
    pub opencode: bool,
    pub sink: collector::Sink,
    pub usage: UsageSink,
    pub capture_text: Arc<AtomicBool>,
    pub origin: claude_origin::ClaudeOrigin,
    pub memory: Option<Arc<persistence::Memory>>,
    // Already running before capture assembly.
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

/// The default feed and no recent AGY replay (the capture tests' entry).
#[cfg(test)]
pub(crate) fn start(input: Inputs, callbacks: Callbacks) -> Result<Capture, String> {
    start_with_feed(input, callbacks, None, false)
}

/// `feed_sources: None` keeps the default feed (user roots and the OpenCode CLI store); `Some` replaces it, so a
/// headless host can keep the feed on injected local roots.
pub(crate) fn start_with_feed(
    input: Inputs, callbacks: Callbacks, feed_sources: Option<agent_feed::worker::NativeSources>,
    replay_agy_recent: bool,
) -> Result<Capture, String> {
    let Inputs { addr, roots, offline, opencode: watch_opencode, sink, usage, capture_text, origin, memory, ticker,
        #[cfg(test)] on_start,
    } = input;
    let (sink, agents) = track_pi_agents(sink);
    let live = live_sink(sink.clone(), callbacks.live, agents);
    let tailer = tailer::Tailer::new(sink.clone(), capture_text.clone(), roots.claude);
    let collector = collector::start_owned_with_origin(
        &addr, sink.clone(), tailer.clone(), usage.clone(), callbacks.status, live, origin,
    )?;
    #[cfg(test)]
    on_start();
    let agy = agy_watcher::AgyWatcher::with_bridge(sink.clone(), capture_text.clone(), roots.agy, agy_watcher::bridge_maps(&roots.pi));
    if replay_agy_recent {
        if let Some(memory) = memory.as_deref() { agy.replay_recent_history(memory); }
    }
    let opencode = opencode_watcher::OpenCodeWatcher::new(sink.clone(), capture_text.clone());
    let codex = codex_watcher::CodexWatcher::new(sink.clone(), capture_text.clone(), roots.codex);
    let mut native = NativeWorkers { agy, opencode, codex, feed: None, handles: Vec::new(), oauth: None, codex_usage: None, ticker };
    native.handles.push(native.agy.spawn());
    if !offline || watch_opencode {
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

/// Offline starts nothing. Online spawns AGY (only while `agy_usage::ENABLED`), then Codex, then OAuth.
pub(crate) fn start_usage(
    offline: bool, usage: UsageSink, oauth: Arc<dyn Fn(OauthStatus) + Send + Sync>,
) -> UsageWorkers {
    let mut workers = UsageWorkers { agy: None, codex: None, oauth: None };
    if offline {
        return workers;
    }
    // Built incrementally: if a later spawn panics, dropping `workers` stops what already started.
    if agy_usage::ENABLED {
        workers.agy = Some(agy_usage::spawn(usage.clone()));
    }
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

/// The agent of every gentle-shell session already seen in tailed events, so a live lifecycle event can borrow it.
pub(crate) type PiAgents = Arc<std::sync::Mutex<std::collections::HashMap<String, crate::model::Agent>>>;

/// Wraps the sink to remember the agent of each gentle-shell session. Live events (id `pi-live:`) never teach it anything.
pub(crate) fn track_pi_agents(sink: collector::Sink) -> (collector::Sink, PiAgents) {
    let agents = PiAgents::default();
    let known = agents.clone();
    let wrapped: collector::Sink = Arc::new(move |event| {
        if event.source.as_deref() == Some(crate::pi_session::SOURCE) && !event.id.starts_with("pi-live:") {
            let mut map = known.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if map.len() >= 4096 { map.clear(); }
            map.insert(event.session_id.clone(), event.agent);
        }
        sink(event);
    });
    (wrapped, agents)
}

/// Live Pi frames also feed AETHER, lifecycle only (start, shutdown) and only for a session whose agent a tailed event already
/// showed. Every frame still goes to the UI sink, when there is one, unchanged. Present even without a UI sink, so a headless observer
/// accepts the route too.
pub(crate) fn live_sink(sink: collector::Sink, ui: Option<collector::LiveSink>, agents: PiAgents) -> Option<collector::LiveSink> {
    Some(Arc::new(move |frame| {
        let agent = agents.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&frame.session_id).copied();
        if let Some(event) = agent.and_then(|a| crate::pi_live::to_event(&frame, a, collector::now_ms())) { sink(event); }
        if let Some(ui) = &ui { ui(frame); }
    }))
}

#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::model::{Agent, AgentEvent, Kind, Status};
    use crate::pi_live::{Frame, Kind as FrameKind, Phase};
    use std::sync::Mutex;

    fn frame(session: &str, seq: u64, kind: FrameKind, phase: Phase) -> Frame {
        let tool = kind == FrameKind::Tool;
        Frame { schema: "aether.pi-live/v1".into(), observer_id: "o".into(), session_id: session.into(), parent_session_id: Some("orch".into()),
            cwd: "/w".into(), stream_id: "session".into(), sequence: seq, kind, phase, text: "cargo test".into(),
            tool_name: tool.then(|| "bash".to_owned()), tool_call_id: tool.then(|| "c1".to_owned()), truncated: false }
    }
    fn collect() -> (collector::Sink, Arc<Mutex<Vec<AgentEvent>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let copy = seen.clone();
        (Arc::new(move |e| copy.lock().unwrap().push(e)), seen)
    }
    fn tailed(session: &str, agent: Agent, kind: Kind) -> AgentEvent {
        let mut e = AgentEvent::new(agent, session, 1, kind);
        e.source = Some("gentle-shell".into());
        e
    }

    #[test]
    fn a_live_tool_frame_produces_no_store_event_while_the_tailed_tool_end_with_its_status_is_kept() {
        let (sink, seen) = collect();
        let (sink, agents) = track_pi_agents(sink);
        let live = live_sink(sink.clone(), None, agents).expect("headless gets a live sink too");
        sink(tailed("kid", Agent::Codex, Kind::ToolStart));
        live(frame("kid", 1, FrameKind::Tool, Phase::Start));
        live(frame("kid", 2, FrameKind::Tool, Phase::End));
        let mut end = tailed("kid", Agent::Codex, Kind::ToolEnd);
        end.status = Some(Status::Error);
        end.call_id = Some("c1".into());
        sink(end);
        let seen = seen.lock().unwrap();
        assert_eq!(seen.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Kind::ToolStart, Kind::ToolEnd]);
        assert_eq!(seen[1].status, Some(Status::Error));
        assert!(seen.iter().all(|e| !e.id.starts_with("pi-live:")), "no live tool event reached the store");
    }

    #[test]
    fn a_live_start_does_not_relabel_a_codex_pi_session() {
        let (sink, seen) = collect();
        let (sink, agents) = track_pi_agents(sink);
        let live = live_sink(sink.clone(), None, agents).unwrap();
        live(frame("unknown", 1, FrameKind::Session, Phase::Start));
        assert!(seen.lock().unwrap().is_empty(), "a live event never decides a session's agent: nothing is emitted for an unknown session");
        sink(tailed("kid", Agent::Codex, Kind::Prompt));
        live(frame("kid", 2, FrameKind::Session, Phase::Start));
        live(frame("kid", 3, FrameKind::Session, Phase::Shutdown));
        let seen = seen.lock().unwrap();
        let lifecycle: Vec<&AgentEvent> = seen.iter().filter(|e| e.id.starts_with("pi-live:")).collect();
        assert_eq!(lifecycle.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Kind::SessionStart, Kind::SessionEnd]);
        assert!(lifecycle.iter().all(|e| e.agent == Agent::Codex && e.status.is_none()));
    }

    #[test]
    fn live_event_ids_are_unique_across_sessions() {
        let (sink, seen) = collect();
        let (sink, agents) = track_pi_agents(sink);
        let live = live_sink(sink.clone(), None, agents).unwrap();
        for s in ["a", "b"] {
            sink(tailed(s, Agent::Codex, Kind::Prompt));
            live(frame(s, 1, FrameKind::Session, Phase::Start));
            live(frame(s, 2, FrameKind::Session, Phase::Shutdown));
        }
        let seen = seen.lock().unwrap();
        let ids: Vec<&String> = seen.iter().filter(|e| e.id.starts_with("pi-live:")).map(|e| &e.id).collect();
        assert_eq!(ids.len(), 4);
        assert_eq!(ids.iter().collect::<std::collections::HashSet<_>>().len(), 4, "{ids:?}");
    }

    #[test]
    fn the_ui_sink_still_receives_every_frame_unchanged() {
        let (sink, _) = collect();
        let (sink, agents) = track_pi_agents(sink);
        let ui_seen = Arc::new(Mutex::new(Vec::<Frame>::new()));
        let copy = ui_seen.clone();
        let ui: collector::LiveSink = Arc::new(move |f| copy.lock().unwrap().push(f));
        let live = live_sink(sink, Some(ui), agents).unwrap();
        live(frame("kid", 1, FrameKind::Tool, Phase::Update));
        live(frame("kid", 2, FrameKind::Tool, Phase::Start));
        assert_eq!(ui_seen.lock().unwrap().len(), 2, "every frame reaches the UI sink, event or not");
    }
}
