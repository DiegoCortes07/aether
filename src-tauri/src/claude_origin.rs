//! Tells apart Claude Code sessions that Gentle Shell itself spawned (Agent SDK, one process per
//! orchestrator turn and per subagent) from native ones.
//!
//! Gentle Shell already shows those through its own Pi path (`source = gentle-shell`), so their
//! hook events and transcript would only be a duplicate agent in Aether. A session is classified by
//! the first `entrypoint` of its transcript: `cli` is interactive, `sdk-*` was spawned by an SDK
//! host. An SDK session whose cwd matches a live Gentle Shell session belongs to Gentle Shell and is
//! dropped. Until the transcript says which one it is, its events are held in a small bounded buffer
//! and released as native when the wait runs out, so an interactive session never loses events.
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
            return if entry.starts_with("sdk-") { Class::Sdk } else { Class::Interactive };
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

pub struct ClaudeOrigin {
    gentle: GentleLive,
    hold_ms: u64,
    decided: HashMap<String, Route>,
    /// Oldest first.
    held: Vec<Held>,
}

impl ClaudeOrigin {
    pub fn new(gentle: GentleLive, hold_ms: u64) -> Self {
        Self { gentle, hold_ms, decided: HashMap::new(), held: Vec::new() }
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

    fn take_held(&mut self, session: &str) -> Option<Held> {
        let at = self.held.iter().position(|h| h.session == session)?;
        Some(self.held.remove(at))
    }

    /// Routes one hook. `transcript` must already be inside the allowed root (or `None`).
    pub fn route(&mut self, session: &str, cwd: Option<&str>, transcript: Option<PathBuf>, event: Option<AgentEvent>, now: u64) -> Vec<Release> {
        match self.decided.get(session) {
            Some(Route::Gentle) => return Vec::new(),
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
                let mut events = self.take_held(session).map(|h| h.events).unwrap_or_default();
                events.extend(event);
                vec![Release { events, watch: Some(path), unwatch: None }]
            }
            Class::Sdk => {
                self.decide(session, Route::Gentle);
                self.take_held(session);
                // It may have been followed as native before Gentle Shell was live in this cwd.
                vec![Release { events: Vec::new(), watch: None, unwatch: Some(path) }]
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

    /// Releases as native every session still unclassified after the wait.
    pub fn tick(&mut self, now: u64) -> Vec<Release> {
        let hold = self.hold_ms;
        let (expired, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.held).into_iter().partition(|h| now.saturating_sub(h.since) >= hold);
        self.held = kept;
        expired
            .into_iter()
            .map(|h| {
                self.decide(&h.session.clone(), Route::Native);
                h.release()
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
    fn an_sdk_session_stays_dropped_and_is_never_watched_across_hooks() {
        let mut o = ClaudeOrigin::new(Arc::new(|_| true), DEFAULT_HOLD_MS);
        let file = temp("h.jsonl", QUEUE);
        let ev = || Some(AgentEvent::new(crate::model::Agent::Claude, "s", 1, crate::model::Kind::SessionStart));
        assert!(o.route("s", Some("/gs"), Some(file.clone()), ev(), 1).is_empty(), "unknown: held");
        std::fs::write(&file, format!("{QUEUE}{{\"entrypoint\":\"sdk-cli\"}}\n")).unwrap();
        let dropped = o.route("s", Some("/gs"), Some(file.clone()), ev(), 2);
        assert!(dropped.iter().all(|r| r.events.is_empty() && r.watch.is_none()));
        for now in 3..6 {
            assert!(o.route("s", Some("/gs"), Some(file.clone()), ev(), now).is_empty());
        }
        assert!(o.tick(u64::MAX).is_empty(), "nothing is left to release");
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
}
