//! Deterministic anomaly detection over the live event stream. No model, no tokens: plain rules.
//!
//! Four rules, all structured (no free text is produced here, the UI words them):
//! * `file_collision`  - two unrelated sessions start editing the same file within five minutes.
//! * `execution_loop`  - three failures in a row of the same tool and command in one session.
//! * `stalled_session` - a tool call has been open with no event at all from its session for ten minutes.
//! * `unattended_block`- a permission request has waited three minutes for an answer.
//!
//! Only fresh events count: replayed history is never news, so it cannot raise or keep an alert.
//! An alert opens once, is announced through the sink, and is announced again as `resolved` when
//! its condition clears. State is bounded: sessions are evicted when idle and touches are pruned.
use crate::assistant::{classify_file_tool, clean, norm, split_detail_path};
#[cfg(test)]
use crate::assistant::INFERENCE_MARKER;
use crate::model::{AgentEvent, Confidence, Kind, Status};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, Weak};

pub const COLLISION_WINDOW_MS: u64 = 5 * 60_000;
pub const LOOP_THRESHOLD: u32 = 3;
pub const STALL_MS: u64 = 10 * 60_000;
pub const BLOCK_MS: u64 = 3 * 60_000;
/// The `subject` of an unattended block whose permission request was inferred from the terminal, not reported by the agent.
pub const INFERRED_SUBJECT: &str = "inferido por la terminal";
/// Events older than this when they arrive are replayed history.
const FRESH_MS: u64 = 60_000;
const IDLE_EVICT_MS: u64 = 6 * 60 * 60_000;
const MAX_SESSIONS: usize = 500;
const MAX_PATHS: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertKind { FileCollision, ExecutionLoop, StalledSession, UnattendedBlock }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertState { Open, Resolved }

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Alert {
    /// Stable per condition, so the UI can replace an alert instead of piling copies up.
    pub id: String,
    pub kind: AlertKind,
    pub state: AlertState,
    /// When the condition was detected (event time for rules fed by events, clock time for timers).
    pub ts: u64,
    pub agent: String,
    /// The sessions involved: one, or two for a collision.
    pub sessions: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The file path or the tool the rule is about (redacted, one line).
    pub subject: String,
    /// Failures in a row for a loop.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
}

impl Alert {
    /// A stalled session without a native hook can be waiting on an approval
    /// Aether never sees, even when some hosted dialogs can be inferred.
    pub fn detail(&self) -> Option<String> {
        use crate::adapters::capabilities::{for_agent_name, PermissionSignal};
        if self.kind == AlertKind::UnattendedBlock && self.subject == INFERRED_SUBJECT {
            return Some("aprobación pendiente inferido por la terminal (heurística PTY): el agente no la reportó, puede ser un falso positivo".to_owned());
        }
        let caps = for_agent_name(&self.agent, None)?;
        if self.kind != AlertKind::StalledSession { return None; }
        match caps.live_permission_signal {
            PermissionSignal::None => Some(format!("no se puede descartar una aprobación pendiente: {} no tiene señal de permiso en vivo", caps.harness)),
            PermissionSignal::PtyHeuristic => Some(format!("no se puede descartar una aprobación pendiente: {} solo tiene heurística PTY en terminales alojadas", caps.harness)),
            _ => None,
        }
    }
}

pub type AlertSink = Arc<dyn Fn(&Alert) + Send + Sync>;

struct OpenTool { call_id: Option<String>, tool: String, detail: Option<String> }

#[derive(Default)]
struct SessionState {
    agent: String,
    project: Option<String>,
    parent: Option<String>,
    last_ts: u64,
    open_tools: Vec<OpenTool>,
    pending_permission: Option<u64>,
    /// The pending permission was guessed from the terminal text (`Confidence::InferredPty`), not reported by the agent.
    pending_inferred: bool,
    /// Failure streak: (tool + command key, failures in a row).
    streak: Option<(String, u32)>,
    ignored: bool,
}

#[derive(Default)]
struct State {
    sessions: HashMap<String, SessionState>,
    /// normalized path -> (session, ts) of recent edits
    touches: HashMap<String, Vec<(String, u64)>>,
    open: HashMap<String, Alert>,
    /// last edit time per open collision alert, to know when it stops being current
    collision_last: HashMap<String, u64>,
}

pub struct Monitor {
    state: Mutex<State>,
    sink: AlertSink,
}

fn agent_name(e: &AgentEvent) -> String {
    serde_json::to_value(e.agent).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

fn command_key(tool: &str, detail: Option<&str>) -> String {
    let d = detail.map(|d| d.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
    format!("{tool}|{}", d.chars().take(200).collect::<String>())
}

impl State {
    /// True when `a` and `b` are the same session family (one calls the other, directly or not).
    fn related(&self, a: &str, b: &str) -> bool {
        let up = |start: &str, target: &str| {
            let mut cur = start.to_owned();
            for _ in 0..6 {
                match self.sessions.get(&cur).and_then(|s| s.parent.clone()) {
                    Some(p) if p == target => return true,
                    Some(p) => cur = p,
                    None => return false,
                }
            }
            false
        };
        up(a, b) || up(b, a)
    }

    fn open_alert(&mut self, out: &mut Vec<Alert>, alert: Alert) {
        if self.open.contains_key(&alert.id) { return; }
        self.open.insert(alert.id.clone(), alert.clone());
        out.push(alert);
    }

    fn resolve(&mut self, out: &mut Vec<Alert>, id: &str) {
        if let Some(mut a) = self.open.remove(id) {
            self.collision_last.remove(id);
            a.state = AlertState::Resolved;
            out.push(a);
        }
    }

    fn session_alert(&self, session: &str, kind: AlertKind, ts: u64, subject: String, count: Option<u32>) -> Alert {
        let s = self.sessions.get(session);
        Alert {
            id: format!("{}:{session}", kind_slug(kind)), kind, state: AlertState::Open, ts,
            agent: s.map(|s| s.agent.clone()).unwrap_or_default(), sessions: vec![session.to_owned()],
            project: s.and_then(|s| s.project.clone()), subject, count,
        }
    }
}

fn kind_slug(kind: AlertKind) -> &'static str {
    match kind {
        AlertKind::FileCollision => "collision",
        AlertKind::ExecutionLoop => "loop",
        AlertKind::StalledSession => "stalled",
        AlertKind::UnattendedBlock => "blocked",
    }
}

impl Monitor {
    pub fn new(sink: AlertSink) -> Self { Self { state: Mutex::new(State::default()), sink } }

    /// Checks the timer rules every `period` for as long as the monitor lives.
    pub fn spawn_ticker(monitor: &Arc<Monitor>, period: std::time::Duration) {
        let mut ticker = Self::spawn_ticker_owned(monitor, period);
        ticker.detached = true;
    }

    /// Owned ticker: stop interrupts the wait, not a tick already executing.
    pub fn spawn_ticker_owned(monitor: &Arc<Monitor>, period: std::time::Duration) -> Ticker {
        Ticker::start(Arc::downgrade(monitor), period, |m| m.tick_at(crate::collector::now_ms()))
    }

    pub fn open_alerts(&self) -> Vec<Alert> {
        let mut v: Vec<Alert> = self.state.lock().unwrap().open.values().cloned().collect();
        v.sort_by(|a, b| b.ts.cmp(&a.ts).then_with(|| a.id.cmp(&b.id)));
        v
    }

    pub fn observe(&self, e: &AgentEvent) { self.observe_at(e, crate::collector::now_ms()); }

    pub fn observe_at(&self, e: &AgentEvent, now: u64) {
        let alerts = {
            let mut st = self.state.lock().unwrap();
            let mut out = Vec::new();
            Self::apply(&mut st, &mut out, e, now);
            out
        };
        for a in &alerts { (self.sink)(a); }
    }

    fn apply(st: &mut State, out: &mut Vec<Alert>, e: &AgentEvent, now: u64) {
        let sid = e.session_id.clone();
        if crate::assistant::is_own_inference_event(e) {
            st.sessions.entry(sid.clone()).or_default().ignored = true;
        }
        let replayed = e.id.starts_with("bf-") || now.saturating_sub(e.ts) > FRESH_MS;
        if replayed || st.sessions.get(&sid).is_some_and(|s| s.ignored) { return; }
        if !st.sessions.contains_key(&sid) && st.sessions.len() >= MAX_SESSIONS {
            if let Some(oldest) = st.sessions.iter().min_by_key(|(_, s)| s.last_ts).map(|(k, _)| k.clone()) { st.sessions.remove(&oldest); }
        }
        {
            let s = st.sessions.entry(sid.clone()).or_default();
            if s.agent.is_empty() { s.agent = agent_name(e); }
            if e.parent_session_id.is_some() { s.parent = e.parent_session_id.clone(); }
            if let Some(p) = e.project.as_deref().filter(|p| !p.trim().is_empty()) { s.project = Some(norm(p)); }
            s.last_ts = s.last_ts.max(e.ts);
        }
        // Any sign of life ends a stall; anything but a new permission request ends a block.
        st.resolve(out, &format!("stalled:{sid}"));
        // An event older than the pending request (a tailed transcript line delivered late) is not a sign the user answered.
        let late = e.kind != Kind::PermissionResolved && st.sessions.get(&sid).and_then(|s| s.pending_permission).is_some_and(|t| e.ts < t);
        if e.kind != Kind::PermissionRequest && !late {
            st.resolve(out, &format!("blocked:{sid}"));
            st.sessions.get_mut(&sid).unwrap().pending_permission = None;
        }
        match e.kind {
            Kind::PermissionRequest => {
                let s = st.sessions.get_mut(&sid).unwrap();
                s.pending_permission = Some(e.ts);
                s.pending_inferred = e.confidence == Some(Confidence::InferredPty);
            }
            Kind::ToolStart => {
                let tool = e.tool.clone().unwrap_or_else(|| "tool".into());
                st.sessions.get_mut(&sid).unwrap().open_tools.push(OpenTool { call_id: e.call_id.clone(), tool: tool.clone(), detail: e.detail.clone() });
                if classify_file_tool(&tool) == Some("modified") {
                    if let Some((path, _)) = e.detail.as_deref().and_then(split_detail_path) { Self::touch(st, out, &sid, path, e.ts); }
                }
            }
            Kind::ToolEnd => Self::tool_end(st, out, &sid, e),
            Kind::TurnEnd | Kind::SessionEnd => {
                let s = st.sessions.get_mut(&sid).unwrap();
                s.open_tools.clear();
                s.streak = None;
                st.resolve(out, &format!("loop:{sid}"));
            }
            _ => {}
        }
    }

    fn touch(st: &mut State, out: &mut Vec<Alert>, sid: &str, path: &str, ts: u64) {
        // Relative tool paths only identify a file within their own checkout.
        // Never compare unanchored paths from two unknown workspaces.
        let path_key = norm(path);
        let absolute = path_key.starts_with('/') || path_key.as_bytes().get(1) == Some(&b':');
        let key = if absolute { path_key } else {
            let Some(project) = st.sessions.get(sid).and_then(|s| s.project.as_deref()) else { return; };
            format!("{project}/{path_key}")
        };
        if st.touches.len() >= MAX_PATHS && !st.touches.contains_key(&key) {
            let stale: Vec<String> = st.touches.iter().filter(|(_, v)| v.iter().all(|(_, t)| ts.saturating_sub(*t) > COLLISION_WINDOW_MS)).map(|(k, _)| k.clone()).collect();
            for k in stale { st.touches.remove(&k); }
            if st.touches.len() >= MAX_PATHS { return; }
        }
        let others: Vec<String> = {
            let list = st.touches.entry(key.clone()).or_default();
            list.retain(|(_, t)| ts.saturating_sub(*t) <= COLLISION_WINDOW_MS);
            let mut seen = HashSet::new();
            let others = list.iter().filter(|(s, _)| s != sid).map(|(s, _)| s.clone()).filter(|s| seen.insert(s.clone())).collect();
            list.push((sid.to_owned(), ts));
            others
        };
        for other in others {
            if st.related(sid, &other) { continue; }
            let mut pair = [sid.to_owned(), other.clone()];
            pair.sort();
            let id = format!("collision:{key}:{}:{}", pair[0], pair[1]);
            st.collision_last.insert(id.clone(), ts);
            let s = st.sessions.get(sid);
            let alert = Alert {
                id, kind: AlertKind::FileCollision, state: AlertState::Open, ts,
                agent: s.map(|s| s.agent.clone()).unwrap_or_default(), sessions: pair.to_vec(),
                project: s.and_then(|s| s.project.clone()), subject: clean(path, 160), count: None,
            };
            st.open_alert(out, alert);
        }
    }

    fn tool_end(st: &mut State, out: &mut Vec<Alert>, sid: &str, e: &AgentEvent) {
        let (tool, detail) = {
            let s = st.sessions.get_mut(sid).unwrap();
            let idx = e.call_id.as_ref().and_then(|c| s.open_tools.iter().rposition(|t| t.call_id.as_ref() == Some(c)));
            let started = match idx { Some(i) => Some(s.open_tools.remove(i)), None => s.open_tools.pop() };
            match started {
                Some(t) => (t.tool, t.detail.or_else(|| e.detail.clone())),
                None => (e.tool.clone().unwrap_or_else(|| "tool".into()), e.detail.clone()),
            }
        };
        if e.status == Some(Status::Error) {
            let key = command_key(&tool, detail.as_deref());
            let s = st.sessions.get_mut(sid).unwrap();
            let count = match &s.streak { Some((k, n)) if *k == key => n + 1, _ => 1 };
            s.streak = Some((key, count));
            if count == LOOP_THRESHOLD {
                let alert = st.session_alert(sid, AlertKind::ExecutionLoop, e.ts, clean(&tool, 60), Some(count));
                st.open_alert(out, alert);
            }
        } else {
            st.sessions.get_mut(sid).unwrap().streak = None;
            st.resolve(out, &format!("loop:{sid}"));
        }
    }

    /// The rules that depend on time passing. Safe to call as often as wanted.
    pub fn tick_at(&self, now: u64) {
        let alerts = {
            let mut st = self.state.lock().unwrap();
            let mut out = Vec::new();
            let due: Vec<(String, bool, bool, String, u64, bool)> = st.sessions.iter().filter(|(_, s)| !s.ignored).map(|(id, s)| (
                id.clone(),
                // A session waiting for an answer is blocked, not stalled.
                !s.open_tools.is_empty() && s.pending_permission.is_none() && now.saturating_sub(s.last_ts) > STALL_MS,
                s.pending_permission.is_some_and(|t| now.saturating_sub(t) > BLOCK_MS),
                s.open_tools.first().map(|t| clean(&t.tool, 60)).unwrap_or_default(),
                s.pending_permission.unwrap_or(0),
                s.pending_inferred,
            )).collect();
            for (id, stalled, blocked, tool, asked_at, inferred) in due {
                if stalled {
                    let a = st.session_alert(&id, AlertKind::StalledSession, now, tool, None);
                    st.open_alert(&mut out, a);
                }
                if blocked {
                    let subject = if inferred { INFERRED_SUBJECT.to_owned() } else { String::new() };
                    let a = st.session_alert(&id, AlertKind::UnattendedBlock, asked_at, subject, None);
                    st.open_alert(&mut out, a);
                }
            }
            let stale: Vec<String> = st.collision_last.iter().filter(|(_, t)| now.saturating_sub(**t) > COLLISION_WINDOW_MS).map(|(id, _)| id.clone()).collect();
            for id in stale { st.resolve(&mut out, &id); }
            let gone: Vec<String> = st.sessions.iter().filter(|(_, s)| now.saturating_sub(s.last_ts) > IDLE_EVICT_MS).map(|(id, _)| id.clone()).collect();
            for id in gone {
                st.sessions.remove(&id);
                for slug in ["stalled", "blocked", "loop"] { st.resolve(&mut out, &format!("{slug}:{id}")); }
            }
            st.touches.retain(|_, v| { v.retain(|(_, t)| now.saturating_sub(*t) <= COLLISION_WINDOW_MS); !v.is_empty() });
            out
        };
        for a in &alerts { (self.sink)(a); }
    }
}

/// No strong Monitor reference is held during waits, including in legacy detached mode.
pub struct Ticker {
    stop: Arc<(Mutex<bool>, std::sync::Condvar)>,
    thread: Option<std::thread::JoinHandle<()>>,
    detached: bool,
}

impl Ticker {
    fn start(weak: Weak<Monitor>, period: std::time::Duration, tick: impl FnMut(&Monitor) + Send + 'static) -> Self {
        let stop = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let signal = stop.clone();
        let thread = std::thread::spawn(move || {
            let (lock, wake) = &*signal;
            run_ticker(weak, period, |delay| {
                let stopped = wake.wait_timeout_while(lock.lock().unwrap(), delay, |stop| !*stop).unwrap().0;
                !*stopped
            }, tick);
        });
        Self { stop, thread: Some(thread), detached: false }
    }

    pub fn stop(&self) {
        let (lock, wake) = &*self.stop;
        *lock.lock().unwrap() = true;
        wake.notify_all();
    }

    pub fn join(mut self) -> std::thread::Result<()> {
        self.stop();
        self.thread.take().unwrap().join()
    }
}

impl Drop for Ticker {
    fn drop(&mut self) {
        if !self.detached { self.stop(); }
    }
}

fn run_ticker(weak: Weak<Monitor>, period: std::time::Duration, mut wait: impl FnMut(std::time::Duration) -> bool, mut tick: impl FnMut(&Monitor)) {
    while wait(period) {
        let Some(monitor) = weak.upgrade() else { break };
        tick(&monitor);
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn ticker_waits_before_each_tick_and_releases_weak_owner() {
        let _: fn(&Arc<Monitor>, Duration) = Monitor::spawn_ticker;
        let _: fn(&Arc<Monitor>, Duration) -> Ticker = Monitor::spawn_ticker_owned;
        let monitor = Arc::new(Monitor::new(Arc::new(|_| {})));
        let weak = Arc::downgrade(&monitor);
        let mut owner = Some(monitor);
        let ticks = std::cell::Cell::new(0);
        let mut waits = 0;
        run_ticker(weak.clone(), Duration::from_secs(15), |delay| {
            assert_eq!(delay, Duration::from_secs(15));
            assert_eq!(ticks.get(), waits);
            waits += 1;
            if waits == 2 { owner.take(); }
            true
        }, |_| ticks.set(ticks.get() + 1));
        assert_eq!(ticks.get(), 1);
        assert_eq!(waits, 2);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn ticker_stop_wakes_idle_wait_and_drop_does_not_wait_for_tick() {
        let monitor = Arc::new(Monitor::new(Arc::new(|_| {})));
        let worker = Monitor::spawn_ticker_owned(&monitor, Duration::from_secs(3600));
        worker.stop();
        worker.stop();
        worker.join().unwrap();

        let (entered, seen) = std::sync::mpsc::channel();
        let (release, resume) = std::sync::mpsc::channel();
        let mut worker = Ticker::start(Arc::downgrade(&monitor), Duration::ZERO, move |_| {
            entered.send(()).unwrap();
            resume.recv().unwrap();
        });
        seen.recv_timeout(Duration::from_secs(5)).unwrap();
        let thread = worker.thread.take().unwrap();
        drop(worker);
        release.send(()).unwrap();
        thread.join().unwrap();
        assert!(seen.try_recv().is_err());

        let mut detached = Monitor::spawn_ticker_owned(&monitor, Duration::ZERO);
        let thread = detached.thread.take().unwrap();
        detached.detached = true;
        drop(detached);
        drop(monitor);
        thread.join().unwrap();
    }
}
