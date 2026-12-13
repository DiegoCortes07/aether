//! Tells apart Claude Code sessions that Gentle Shell itself spawned (Agent SDK, one process per
//! orchestrator turn and per subagent) from native ones.
//!
//! Gentle Shell already shows those through its own Pi path (`source = gentle-shell`), so their
//! hook events and transcript would only be a duplicate agent in Aether. A session is classified by
//! the first `entrypoint` of its transcript: `cli` is interactive, `sdk-*` was spawned by an SDK
//! host. `sdk-cli` is `claude -p`, a native session the user (or a script) started: Gentle Shell spawns `sdk-ts`
//! (odd/tasks/aether-haiku-latency-live-detection.md S4). An SDK session whose cwd matches a live Gentle Shell session belongs to Gentle Shell and is
//! dropped (or, if it already emitted, closed once with a synthetic `SessionEnd`). Until the transcript
//! says which one it is, its events are held in a small bounded buffer
//! and released, still undecided, when the wait runs out, so an interactive session never loses events.
//!
//! State lives on the collector thread (`&mut self`); only `GentleSessions` is shared.

use crate::model::AgentEvent;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Whether a Gentle Shell session is live in this project (cwd).
pub type GentleLive = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// How long unclassified events are held before they are released as native.
pub const DEFAULT_HOLD_MS: u64 = 10_000;
/// Held events per session; one more releases the buffer as native.
pub const MAX_HELD_EVENTS: usize = 64;
/// Sessions held at once; one more releases the oldest as native.
pub const MAX_HELD_SESSIONS: usize = 32;
const MAX_DECIDED: usize = 512;
/// `detail` of the synthetic `SessionEnd` that folds a leaked SDK session into Gentle Shell.
pub const FOLDED_DETAIL: &str = "sesión de Gentle Shell";
/// A Gentle Shell session counts as live this long after its last event.
pub const GENTLE_LIVE_WINDOW_MS: u64 = 2 * 60 * 60 * 1000;
const MAX_GENTLE_PROJECTS: usize = 256;
const HEAD_BYTES: u64 = 64 * 1024;
const HEAD_LINES: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Interactive,
    Sdk,
    Unknown,
}

/// Reads a bounded head of the transcript and classifies it by the first `entrypoint`.
/// The caller has already confined `path` to the allowed Claude projects root.
pub fn classify_transcript(path: &Path) -> Class {
    let Ok(file) = std::fs::File::open(path) else { return Class::Unknown };
    let mut head = Vec::new();
    if file.take(HEAD_BYTES).read_to_end(&mut head).is_err() {
        return Class::Unknown;
    }
    let truncated = head.len() as u64 >= HEAD_BYTES;
    let mut lines: Vec<&[u8]> = head.split(|b| *b == b'\n').collect();
    // The last segment is a partial line unless the head ended on a newline.
    if let Some(last) = lines.pop() {
        if !truncated && !last.is_empty() {
            lines.push(last);
        }
    }
    for line in lines.into_iter().take(HEAD_LINES) {
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(line) else { continue };
        if let Some(entry) = value.get("entrypoint").and_then(|v| v.as_str()) {
            return if entry.starts_with("sdk-") && entry != "sdk-cli" { Class::Sdk } else { Class::Interactive };
        }
    }
    Class::Unknown
}

/// Case/separator-insensitive (Windows) project key.
pub fn project_key(cwd: &str) -> String {
    let s = cwd.replace('\\', "/");
    let s = s.trim_end_matches('/');
    if cfg!(windows) { s.to_lowercase() } else { s.to_owned() }
}

/// Projects where a Gentle Shell session was seen recently. Fed from the event sink.
#[derive(Default)]
pub struct GentleSessions {
    seen: Mutex<HashMap<String, u64>>,
}

impl GentleSessions {
    pub fn new() -> Self { Self::default() }

    pub fn note(&self, event: &AgentEvent) {
        if event.source.as_deref() != Some(crate::pi_session::SOURCE) { return; }
        let Some(project) = event.project.as_deref() else { return };
        let mut seen = self.seen.lock().unwrap();
        if seen.len() >= MAX_GENTLE_PROJECTS && !seen.contains_key(&project_key(project)) {
            if let Some(oldest) = seen.iter().min_by_key(|(_, ts)| **ts).map(|(k, _)| k.clone()) {
                seen.remove(&oldest);
            }
        }
        let ts = seen.entry(project_key(project)).or_insert(0);
        *ts = (*ts).max(event.ts);
    }

    pub fn is_live(&self, cwd: &str, now: u64) -> bool {
        self.seen.lock().unwrap().get(&project_key(cwd)).is_some_and(|ts| now.saturating_sub(*ts) <= GENTLE_LIVE_WINDOW_MS)
    }
}

/// What to do with a batch of events: emit them and follow the transcript.
pub struct Release {
    pub events: Vec<AgentEvent>,
    pub watch: Option<PathBuf>,
    /// A transcript this session may already be tailed from: stop following it.
    pub unwatch: Option<PathBuf>,
}

#[derive(Clone, Copy)]
enum Route {
    Native,
    Gentle,
    OwnInference,
}

struct Held {
    session: String,
    since: u64,
    transcript: PathBuf,
    events: Vec<AgentEvent>,
}

impl Held {
    fn release(self) -> Release {
        Release { events: self.events, watch: Some(self.transcript), unwatch: None }
    }
}

/// What a closing event needs from a session that already emitted as native but is not decided.
struct Emitted {
    agent: crate::model::Agent,
    parent_session_id: Option<String>,
    project: Option<String>,
    actor: Option<String>,
    actor_id: Option<String>,
}

pub struct ClaudeOrigin {
    gentle: GentleLive,
    hold_ms: u64,
    decided: HashMap<String, Route>,
    /// Undecided sessions that already emitted native events (start race, or released by the wait).
    emitted: HashMap<String, Emitted>,
    /// Oldest first.
    held: Vec<Held>,
}

impl ClaudeOrigin {
    pub fn new(gentle: GentleLive, hold_ms: u64) -> Self {
        Self { gentle, hold_ms, decided: HashMap::new(), emitted: HashMap::new(), held: Vec::new() }
    }

    /// No Gentle Shell ever matches: every session is native, nothing is held.
    pub fn disabled() -> Self {
        Self::new(Arc::new(|_| false), DEFAULT_HOLD_MS)
    }

    fn decide(&mut self, session: &str, route: Route) {
        if self.decided.len() >= MAX_DECIDED {
            self.decided.clear();
        }
        self.decided.insert(session.to_owned(), route);
    }

    fn note_emitted(&mut self, session: &str, releases: &[Release]) {
        // Only this session's own events: an overflow can release another session's held events in the same call.
        let Some(last) = releases.iter().flat_map(|r| r.events.iter()).filter(|e| e.session_id == session).last() else { return };
        if self.emitted.len() >= MAX_DECIDED && !self.emitted.contains_key(session) {
            self.emitted.clear();
        }
        self.emitted.insert(session.to_owned(), Emitted {
            agent: last.agent,
            parent_session_id: last.parent_session_id.clone(),
            project: last.project.clone(),
            actor: last.actor.clone(),
            actor_id: last.actor_id.clone(),
        });
    }

    fn take_held(&mut self, session: &str) -> Option<Held> {
        let at = self.held.iter().position(|h| h.session == session)?;
        Some(self.held.remove(at))
    }

    /// Routes one hook. `transcript` must already be inside the allowed root (or `None`).
    pub fn route(&mut self, session: &str, cwd: Option<&str>, transcript: Option<PathBuf>, event: Option<AgentEvent>, now: u64) -> Vec<Release> {
        let out = self.route_inner(session, cwd, transcript, event, now);
        if !self.decided.contains_key(session) {
            self.note_emitted(session, &out);
        }
        out
    }

    fn route_inner(&mut self, session: &str, cwd: Option<&str>, transcript: Option<PathBuf>, event: Option<AgentEvent>, now: u64) -> Vec<Release> {
        let own_inference = cwd.is_some_and(crate::assistant::is_assistant_workspace)
            || event.as_ref().is_some_and(crate::assistant::is_own_inference_event)
            || transcript.as_deref().is_some_and(crate::tailer::is_own_inference_transcript);
        if own_inference {
            self.decide(session, Route::OwnInference);
            self.take_held(session);
            self.emitted.remove(session);
            return transcript.map(|p| Release { events: Vec::new(), watch: None, unwatch: Some(p) }).into_iter().collect();
        }
        match self.decided.get(session) {
            Some(Route::Gentle | Route::OwnInference) => return Vec::new(),
            Some(Route::Native) => return vec![Release { events: event.into_iter().collect(), watch: transcript, unwatch: None }],
            None => {}
        }
        // Only a session in a project with a live Gentle Shell session can belong to it.
        let candidate = match (&transcript, cwd) {
            (Some(path), Some(cwd)) if (self.gentle)(cwd) => Some(path.clone()),
            _ => None,
        };
        let Some(path) = candidate else {
            let mut out = Vec::new();
            if let Some(mut held) = self.take_held(session) {
                held.events.extend(event);
                out.push(held.release());
            } else {
                out.push(Release { events: event.into_iter().collect(), watch: transcript, unwatch: None });
            }
            return out;
        };
        match classify_transcript(&path) {
            Class::Interactive => {
                self.decide(session, Route::Native);
                self.emitted.remove(session);
                let mut events = self.take_held(session).map(|h| h.events).unwrap_or_default();
                events.extend(event);
                vec![Release { events, watch: Some(path), unwatch: None }]
            }
            Class::Sdk => {
                self.decide(session, Route::Gentle);
                self.take_held(session);
                // It may have been followed as native before Gentle Shell was live in this cwd; if it
                // already emitted, close its row once (it is not an observed end by the user).
                let events = self.emitted.remove(session).map(|e| {
                    let mut end = AgentEvent::new(e.agent, session, now, crate::model::Kind::SessionEnd);
                    end.parent_session_id = e.parent_session_id;
                    end.project = e.project;
                    end.actor = e.actor;
                    end.actor_id = e.actor_id;
                    end.detail = Some(FOLDED_DETAIL.to_owned());
                    end
                });
                vec![Release { events: events.into_iter().collect(), watch: None, unwatch: Some(path) }]
            }
            // Released by the wait and still undecided: no new hold, keep classifying.
            Class::Unknown if self.emitted.contains_key(session) => {
                vec![Release { events: event.into_iter().collect(), watch: Some(path), unwatch: None }]
            }
            Class::Unknown => self.hold(session, path, event, now),
        }
    }

    fn hold(&mut self, session: &str, path: PathBuf, event: Option<AgentEvent>, now: u64) -> Vec<Release> {
        let mut out = Vec::new();
        if event.is_none() && !self.held.iter().any(|h| h.session == session) {
            return out;
        }
        if !self.held.iter().any(|h| h.session == session) {
            if self.held.len() >= MAX_HELD_SESSIONS {
                let oldest = self.held.remove(0);
                self.decide(&oldest.session.clone(), Route::Native);
                out.push(oldest.release());
            }
            self.held.push(Held { session: session.to_owned(), since: now, transcript: path.clone(), events: Vec::new() });
        }
        let at = self.held.iter().position(|h| h.session == session).expect("just inserted");
        self.held[at].transcript = path;
        self.held[at].events.extend(event);
        if self.held[at].events.len() > MAX_HELD_EVENTS {
            let full = self.held.remove(at);
            self.decide(session, Route::Native);
            out.push(full.release());
        }
        out
    }

    /// Releases as native every session still unclassified after the wait (without deciding it).
    pub fn tick(&mut self, now: u64) -> Vec<Release> {
        let hold = self.hold_ms;
        let (expired, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.held).into_iter().partition(|h| now.saturating_sub(h.since) >= hold);
        self.held = kept;
        // Released, not decided: a transcript whose entrypoint appears later is still classified.
        expired
            .into_iter()
            .map(|h| {
                let session = h.session.clone();
                let release = h.release();
                self.note_emitted(&session, std::slice::from_ref(&release));
                release
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str, text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("agent-radar-origin-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(name);
        std::fs::write(&file, text).unwrap();
        file
    }

    const QUEUE: &str = "{\"type\":\"queue-operation\"}\n";

    #[test]
    fn classifies_by_the_first_entrypoint() {
        let sdk = temp("a.jsonl", &format!("{QUEUE}{{\"type\":\"attachment\",\"entrypoint\":\"sdk-ts\"}}\n"));
        let cli = temp("b.jsonl", &format!("{QUEUE}{{\"type\":\"user\",\"entrypoint\":\"cli\"}}\n{{\"entrypoint\":\"sdk-ts\"}}\n"));
        let other = temp("c.jsonl", &format!("{QUEUE}{{\"entrypoint\":\"vscode\"}}\n"));
        assert_eq!(classify_transcript(&sdk), Class::Sdk);
        assert_eq!(classify_transcript(&cli), Class::Interactive);
        assert_eq!(classify_transcript(&other), Class::Interactive);
    }

    #[test]
    fn missing_file_or_no_entrypoint_yet_is_unknown() {
        assert_eq!(classify_transcript(Path::new("does/not/exist.jsonl")), Class::Unknown);
        assert_eq!(classify_transcript(&temp("d.jsonl", QUEUE)), Class::Unknown);
        // A line still being written is not parsed.
        assert_eq!(classify_transcript(&temp("e.jsonl", &format!("{QUEUE}{{\"entrypoint\":\"sdk-ts\""))), Class::Unknown);
    }

    #[test]
    fn the_head_is_bounded() {
        let filler = format!("{{\"type\":\"x\",\"pad\":\"{}\"}}\n", "a".repeat(1000));
        let late = format!("{}{{\"entrypoint\":\"sdk-ts\"}}\n", filler.repeat(70));
        assert_eq!(classify_transcript(&temp("f.jsonl", &late)), Class::Unknown);
        let many = format!("{}{{\"entrypoint\":\"sdk-ts\"}}\n", "{\"type\":\"x\"}\n".repeat(HEAD_LINES));
        assert_eq!(classify_transcript(&temp("g.jsonl", &many)), Class::Unknown);
    }

    #[test]
    fn a_claude_p_session_is_native_even_in_a_folder_with_a_live_gentle_shell() {
        let file = temp("p.jsonl", &format!("{QUEUE}{{\"type\":\"user\",\"entrypoint\":\"sdk-cli\"}}\n"));
        assert_eq!(classify_transcript(&file), Class::Interactive);
        let mut o = ClaudeOrigin::new(Arc::new(|_| true), DEFAULT_HOLD_MS);
        let ev = || Some(AgentEvent::new(crate::model::Agent::Claude, "p", 1, crate::model::Kind::SessionStart));
        let out = o.route("p", Some("/gs"), Some(file.clone()), ev(), 1);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].events.len(), 1, "its event is emitted");
        assert_eq!(out[0].watch.as_deref(), Some(file.as_path()), "and its transcript followed");
    }

    #[test]
    fn an_sdk_session_stays_dropped_and_is_never_watched_across_hooks() {
        let mut o = ClaudeOrigin::new(Arc::new(|_| true), DEFAULT_HOLD_MS);
        let file = temp("h.jsonl", QUEUE);
        let ev = || Some(AgentEvent::new(crate::model::Agent::Claude, "s", 1, crate::model::Kind::SessionStart));
        assert!(o.route("s", Some("/gs"), Some(file.clone()), ev(), 1).is_empty(), "unknown: held");
        std::fs::write(&file, format!("{QUEUE}{{\"entrypoint\":\"sdk-ts\"}}\n")).unwrap();
        let dropped = o.route("s", Some("/gs"), Some(file.clone()), ev(), 2);
        assert!(dropped.iter().all(|r| r.events.is_empty() && r.watch.is_none()));
        for now in 3..6 {
            assert!(o.route("s", Some("/gs"), Some(file.clone()), ev(), now).is_empty());
        }
        assert!(o.tick(u64::MAX).is_empty(), "nothing is left to release");
    }

    fn hook_event(kind: crate::model::Kind, ts: u64) -> Option<AgentEvent> {
        let mut e = AgentEvent::new(crate::model::Agent::Claude, "s", ts, kind);
        e.project = Some("/gs".into());
        e.actor = Some("Explore".into());
        e.actor_id = Some("a1".into());
        Some(e)
    }

    fn emitted(rs: &[Release]) -> Vec<&AgentEvent> {
        rs.iter().flat_map(|r| r.events.iter()).collect()
    }

    #[test]
    fn a_session_that_already_emitted_and_turns_out_sdk_gets_exactly_one_closing_event() {
        use crate::model::Kind;
        let live = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let l2 = live.clone();
        let mut o = ClaudeOrigin::new(Arc::new(move |_| l2.load(std::sync::atomic::Ordering::SeqCst)), DEFAULT_HOLD_MS);
        let file = temp("race.jsonl", &format!("{QUEUE}{{\"entrypoint\":\"sdk-ts\"}}\n"));
        let first = o.route("s", Some("/gs"), Some(file.clone()), hook_event(Kind::SessionStart, 1), 1);
        assert_eq!(emitted(&first).len(), 1, "not live yet: native");
        live.store(true, std::sync::atomic::Ordering::SeqCst);
        let folded = o.route("s", Some("/gs"), Some(file.clone()), hook_event(Kind::ToolStart, 5), 5);
        let ev = emitted(&folded);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].kind, Kind::SessionEnd);
        assert_eq!(ev[0].session_id, "s");
        assert_eq!(ev[0].agent, crate::model::Agent::Claude);
        assert_eq!(ev[0].project.as_deref(), Some("/gs"));
        assert_eq!(ev[0].actor.as_deref(), Some("Explore"));
        assert_eq!(ev[0].actor_id.as_deref(), Some("a1"));
        assert_eq!(ev[0].detail.as_deref(), Some(FOLDED_DETAIL));
        assert_eq!(ev[0].source, None, "never mistaken for a Gentle Shell Pi row");
        assert!(folded.iter().any(|r| r.unwatch.is_some()));
        for now in 6..9 {
            assert!(o.route("s", Some("/gs"), Some(file.clone()), hook_event(Kind::TurnEnd, now), now).is_empty());
        }
    }

    #[test]
    fn a_session_that_emitted_nothing_is_dropped_without_a_closing_event() {
        use crate::model::Kind;
        let mut o = ClaudeOrigin::new(Arc::new(|_| true), DEFAULT_HOLD_MS);
        let file = temp("quiet.jsonl", QUEUE);
        assert!(o.route("s", Some("/gs"), Some(file.clone()), hook_event(Kind::SessionStart, 1), 1).is_empty());
        std::fs::write(&file, format!("{QUEUE}{{\"entrypoint\":\"sdk-ts\"}}\n")).unwrap();
        let out = o.route("s", Some("/gs"), Some(file), hook_event(Kind::ToolStart, 2), 2);
        assert!(emitted(&out).is_empty(), "held events are dropped, nothing is closed");
    }

    #[test]
    fn the_release_by_the_clock_does_not_decide_and_later_hooks_are_not_held() {
        use crate::model::Kind;
        let mut o = ClaudeOrigin::new(Arc::new(|_| true), 10);
        let file = temp("clock.jsonl", QUEUE);
        assert!(o.route("s", Some("/gs"), Some(file.clone()), hook_event(Kind::SessionStart, 1), 1).is_empty());
        let released = o.tick(100);
        assert_eq!(emitted(&released).len(), 1);
        let next = o.route("s", Some("/gs"), Some(file.clone()), hook_event(Kind::ToolStart, 101), 101);
        assert_eq!(emitted(&next).len(), 1, "emitted at once, no new hold");
        assert!(next.iter().any(|r| r.watch.is_some()));
        std::fs::write(&file, format!("{QUEUE}{{\"entrypoint\":\"sdk-ts\"}}\n")).unwrap();
        let end = o.route("s", Some("/gs"), Some(file.clone()), hook_event(Kind::TurnEnd, 102), 102);
        assert_eq!(emitted(&end).iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Kind::SessionEnd]);
        assert!(o.tick(u64::MAX).is_empty());
    }

    #[test]
    fn an_interactive_session_is_never_closed_even_after_it_emitted() {
        use crate::model::Kind;
        let mut o = ClaudeOrigin::new(Arc::new(|_| true), 10);
        let file = temp("cli-late.jsonl", QUEUE);
        o.route("s", Some("/gs"), Some(file.clone()), hook_event(Kind::SessionStart, 1), 1);
        o.tick(100);
        std::fs::write(&file, format!("{QUEUE}{{\"entrypoint\":\"cli\"}}\n")).unwrap();
        for now in 101..104 {
            let out = o.route("s", Some("/gs"), Some(file.clone()), hook_event(Kind::ToolStart, now), now);
            assert_eq!(emitted(&out).iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Kind::ToolStart]);
            assert!(out.iter().all(|r| r.unwatch.is_none()));
        }
    }

    #[test]
    fn malformed_transcripts_never_panic_and_stay_unknown() {
        let long = format!("{}\n", "a".repeat(200_000));
        let binary: Vec<u8> = (0..4096u32).map(|i| (i * 31 % 256) as u8).collect();
        let bin = temp("bin.jsonl", "");
        std::fs::write(&bin, binary).unwrap();
        assert_eq!(classify_transcript(&bin), Class::Unknown);
        assert_eq!(classify_transcript(&temp("long.jsonl", &long)), Class::Unknown);
        for line in ["{\"entrypoint\":5}", "[1,2]", "null"] {
            assert_eq!(classify_transcript(&temp("odd.jsonl", &format!("{line}\n"))), Class::Unknown, "{line}");
        }
    }

    #[test]
    fn gentle_sessions_match_by_normalized_project_within_the_live_window() {
        use crate::model::{Agent, Kind};
        let g = GentleSessions::new();
        let mut ev = AgentEvent::new(Agent::Claude, "s", 1_000, Kind::Message);
        ev.project = Some("C:\\Work\\Proj\\".into());
        g.note(&ev);
        assert!(!g.is_live("C:/Work/Proj", 2_000), "events without the gentle-shell source do not count");
        ev.source = Some(crate::pi_session::SOURCE.to_owned());
        g.note(&ev);
        assert!(g.is_live("C:/Work/Proj", 2_000));
        assert!(g.is_live(if cfg!(windows) { "c:/work/proj/" } else { "C:/Work/Proj/" }, 2_000));
        assert!(!g.is_live("C:/Work/Other", 2_000));
        assert!(!g.is_live("C:/Work/Proj", 1_000 + GENTLE_LIVE_WINDOW_MS + 1));
    }
    /// Verifier probe (B1): an overflow release of another session must not make the new one count as emitted.
    #[test]
    fn an_overflow_release_of_another_session_does_not_make_the_new_one_emitted() {
        use crate::model::Kind;
        let mut o = ClaudeOrigin::new(Arc::new(|_| true), DEFAULT_HOLD_MS);
        let file = temp("ov.jsonl", QUEUE);
        for i in 0..MAX_HELD_SESSIONS {
            let sid = format!("s{i}");
            let mut e = AgentEvent::new(crate::model::Agent::Claude, &sid, 1, Kind::SessionStart);
            e.project = Some(format!("/p{i}"));
            assert!(o.route(&sid, Some("/gs"), Some(file.clone()), Some(e), 1).is_empty());
        }
        let mut e = AgentEvent::new(crate::model::Agent::Claude, "new", 2, Kind::SessionStart);
        e.project = Some("/pnew".into());
        let out = o.route("new", Some("/gs"), Some(file.clone()), Some(e), 2);
        assert_eq!(emitted(&out).len(), 1, "only the oldest (s0) is released");
        assert_eq!(emitted(&out)[0].session_id, "s0");
        std::fs::write(&file, format!("{QUEUE}{{\"entrypoint\":\"sdk-ts\"}}\n")).unwrap();
        let end = o.route("new", Some("/gs"), Some(file.clone()), hook_event(Kind::ToolStart, 3), 3);
        assert!(emitted(&end).is_empty(), "new emitted nothing: no closing event");
    }

    #[test]
    fn own_engine_claude_hooks_are_dropped_even_when_gentle_detection_is_disabled() {
        use crate::model::Kind;
        let mut o = ClaudeOrigin::disabled();
        let ws = crate::assistant::provider_workspace("claude").to_string_lossy().into_owned();
        let ws_json = serde_json::to_string(&ws).unwrap();
        let file = temp("own-claude.jsonl", &format!("{{\"type\":\"user\",\"entrypoint\":\"sdk-cli\",\"sessionId\":\"s-own\",\"cwd\":{ws_json},\"message\":{{\"role\":\"user\",\"content\":\"hola\"}}}}\n"));
        let r1 = o.route("s-own", Some(&ws), Some(file.clone()), hook_event(Kind::SessionStart, 1), 1);
        assert!(emitted(&r1).is_empty());
        assert!(r1.iter().all(|r| r.watch.is_none()));
        let r2 = o.route("s-own", None, None, hook_event(Kind::TurnEnd, 2), 2);
        assert!(emitted(&r2).is_empty(), "later hooks without cwd stay dropped");

        let user_file = temp("user-claude.jsonl", "{\"type\":\"user\",\"entrypoint\":\"cli\",\"sessionId\":\"s-user\",\"cwd\":\"C:/work/app\",\"message\":{\"role\":\"user\",\"content\":\"hola\"}}\n");
        let u = o.route("s-user", Some("C:/work/app"), Some(user_file.clone()), hook_event(Kind::SessionStart, 3), 3);
        assert_eq!(emitted(&u).len(), 1);
        assert_eq!(u[0].watch.as_deref(), Some(user_file.as_path()));
    }
}
