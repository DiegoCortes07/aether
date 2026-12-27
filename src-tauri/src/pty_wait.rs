//! A guess, over the visible text of a terminal hosted by Aether, that an agent without a native permission hook waits
//! for the user's approval. Codex, OpenCode and AGY tell Aether nothing live about approvals, so the only trace is the
//! screen: an approval prompt at its bottom that has not moved, from an agent that has said nothing, for a while.
//!
//! Everything here is pure: the caller reads the terminal at a cadence it already has and hands in what it read. Events
//! carry `Confidence::InferredPty`, never `native`: a heuristic can be wrong, and the alert says so.
//!
//! Threshold: `AETHER_PTY_WAIT_IDLE_SECS` (environment of the process that evaluates), clamped to 5..=300 seconds.
use crate::model::{Agent, AgentEvent, Confidence, Kind};
use crate::terminal::protocol::{PROGRAM_AGY, PROGRAM_CODEX, PROGRAM_OPENCODE};
use std::collections::HashMap;

pub const ENV_IDLE_SECS: &str = "AETHER_PTY_WAIT_IDLE_SECS";
pub const DEFAULT_IDLE_MS: u64 = 20_000;
pub const MIN_IDLE_MS: u64 = 5_000;
pub const MAX_IDLE_MS: u64 = 300_000;
/// Only this many non-blank lines at the bottom of the screen are looked at.
pub const BOTTOM_LINES: usize = 8;
pub const MAX_DETAIL_CHARS: usize = 120;
/// Terminals followed at once; a terminal beyond it is not followed until another is gone.
pub const MAX_TRACKED: usize = 64;
/// `AgentEvent::source` of the events built here.
pub const SOURCE: &str = "pty";

/// The idle threshold from the environment, clamped; the default when unset or not a number of seconds.
pub fn idle_ms() -> u64 { idle_ms_from(std::env::var(ENV_IDLE_SECS).ok().as_deref()) }

fn idle_ms_from(raw: Option<&str>) -> u64 {
    raw.and_then(|v| v.trim().parse::<u64>().ok()).map_or(DEFAULT_IDLE_MS, |s| s.saturating_mul(1_000).clamp(MIN_IDLE_MS, MAX_IDLE_MS))
}

/// The agent behind a hosted program that has no native permission hook.
pub fn agent_of(program: &str) -> Option<Agent> {
    match program { PROGRAM_CODEX => Some(Agent::Codex), PROGRAM_OPENCODE => Some(Agent::Opencode), PROGRAM_AGY => Some(Agent::Agy), _ => None }
}

pub struct Observation<'a> {
    pub program: &'a str,
    pub screen: &'a [String],
    /// How long the terminal has written nothing.
    pub unchanged_ms: u64,
    /// How long since the last event of the agent's session.
    pub since_event_ms: u64,
}

fn clean(line: &str) -> String {
    line.trim_matches(|c: char| c.is_whitespace() || "│┃║╭╮╰╯─━".contains(c)).to_owned()
}

fn is_prompt(lower: &str, explicit_only: bool) -> bool {
    const ANSWERS: [&str; 6] = ["(y/n)", "[y/n]", "(yes/no)", "[yes/no]", "(y/n/", "[y/n/"];
    const OPENERS: [&str; 6] = ["do you want", "would you like", "allow ", "approve ", "do you approve", "apply this"];
    ANSWERS.iter().any(|a| lower.contains(a))
        || lower.contains("allow once") || lower.contains("allow always") || lower.contains("permission required")
        || (!explicit_only && OPENERS.iter().any(|o| lower.starts_with(o)) && (lower.ends_with('?') || lower.ends_with(':')))
}

/// `› 1. Yes`: the selected row of a numbered menu.
fn selected_option(line: &str) -> bool {
    let mut chars = line.chars();
    matches!(chars.next(), Some('❯' | '›' | '>' | '▶')) && line[line.chars().next().map_or(0, char::len_utf8)..].trim_start().chars().next().is_some_and(|c| c.is_ascii_digit())
}

/// The agent's own input box (`› Ask Codex…`, `>`): whatever sits above it is history, not a pending question.
fn composer(line: &str) -> bool {
    let Some(first) = line.chars().next().filter(|c| matches!(c, '❯' | '›' | '>')) else { return false };
    !selected_option(line) && (line.len() == first.len_utf8() || line[first.len_utf8()..].starts_with(' '))
}

/// Ignore earlier dialogs even when the program has already drawn a new input.
pub(crate) fn after_composer(screen: &[String]) -> &[String] {
    screen.iter().rposition(|line| composer(&clean(line))).map_or(screen, |i| &screen[i + 1..])
}

fn decides(lower: &str) -> bool {
    ["yes", "no,", "no ", "allow", "approve", "deny", "reject"].iter().any(|w| lower.contains(w)) && lower.contains(|c: char| c.is_ascii_digit())
}

/// The prompt line when the screen shows an approval prompt that has waited `idle_ms`; `None` otherwise.
pub fn detect(obs: &Observation, idle_ms: u64) -> Option<String> {
    agent_of(obs.program)?;
    if obs.unchanged_ms < idle_ms || obs.since_event_ms < idle_ms { return None; }
    permission_line(obs.screen, false)
}

/// Match the drawing independently of the caller's idle clock. For unsolicited
/// notices, an ordinary "would you like ...?" sentence is not enough.
pub(crate) fn permission_line(screen: &[String], explicit_only: bool) -> Option<String> {
    let lines: Vec<String> = screen.iter().map(|l| clean(l)).filter(|l| !l.is_empty()).collect();
    let bottom = &lines[lines.len().saturating_sub(BOTTOM_LINES)..];
    let lower: Vec<String> = bottom.iter().map(|l| l.to_lowercase()).collect();
    let prompts: Vec<usize> = (0..bottom.len()).filter(|&i| is_prompt(&lower[i], explicit_only)).collect();
    let menu = bottom.iter().position(|l| selected_option(l)).filter(|_| lower.iter().any(|l| decides(l)));
    let (first, last) = match (prompts.first(), prompts.last(), menu) {
        (Some(&f), Some(&l), _) => (f, l),
        (None, None, Some(m)) => (m, m),
        _ => return None,
    };
    if bottom[last + 1..].iter().any(|l| composer(l)) { return None; }
    let line = crate::assistant::redact(&bottom[first]);
    Some(if line.chars().count() <= MAX_DETAIL_CHARS { line } else { format!("{}…", line.chars().take(MAX_DETAIL_CHARS - 1).collect::<String>().trim_end()) })
}

/// One reading of a hosted terminal.
pub struct Sample<'a> {
    pub program: &'a str,
    /// The terminal host's id of the terminal, which keys the waiting span.
    pub terminal: &'a str,
    /// The agent session the terminal is linked to; without it there is nothing to attach an event to.
    pub session_id: Option<&'a str>,
    pub project: &'a str,
    pub screen: &'a [String],
    pub unchanged_ms: u64,
    pub since_event_ms: u64,
    pub now: u64,
}

struct Span { session_id: String, agent: Agent, project: String, call_id: String }

/// Turns readings into at most one request per waiting span and one resolution when the prompt is gone.
pub struct Tracker {
    idle_ms: u64,
    spans: HashMap<String, Span>,
}

impl Tracker {
    pub fn new(idle_ms: u64) -> Self { Self { idle_ms: idle_ms.clamp(MIN_IDLE_MS, MAX_IDLE_MS), spans: HashMap::new() } }

    pub fn tracked(&self) -> usize { self.spans.len() }

    /// Forgets the terminals `keep` rejects (closed ones).
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) { self.spans.retain(|terminal, _| keep(terminal)); }

    pub fn poll(&mut self, s: &Sample) -> Option<AgentEvent> {
        let agent = agent_of(s.program)?;
        let session_id = s.session_id?;
        let found = detect(&Observation { program: s.program, screen: s.screen, unchanged_ms: s.unchanged_ms, since_event_ms: s.since_event_ms }, self.idle_ms);
        match (self.spans.contains_key(s.terminal), found) {
            (false, Some(detail)) => {
                if self.spans.len() >= MAX_TRACKED { return None; }
                let call_id = format!("{}:{}", s.terminal, s.now);
                self.spans.insert(s.terminal.to_owned(), Span { session_id: session_id.to_owned(), agent, project: s.project.to_owned(), call_id: call_id.clone() });
                let mut e = event(agent, session_id, s.project, s.now, Kind::PermissionRequest, &call_id);
                e.detail = Some(detail);
                Some(e)
            }
            (true, None) => {
                let span = self.spans.remove(s.terminal)?;
                Some(event(span.agent, &span.session_id, &span.project, s.now, Kind::PermissionResolved, &span.call_id))
            }
            _ => None,
        }
    }
}

fn event(agent: Agent, session_id: &str, project: &str, now: u64, kind: Kind, call_id: &str) -> AgentEvent {
    let mut e = AgentEvent::new(agent, session_id, now, kind);
    e.id = format!("pty-wait:{call_id}:{}", if kind == Kind::PermissionRequest { "ask" } else { "done" });
    e.source = Some(SOURCE.to_owned());
    e.project = Some(project.to_owned()).filter(|p| !p.is_empty());
    e.call_id = Some(call_id.to_owned());
    e.confidence = Some(Confidence::InferredPty);
    e
}

#[cfg(test)]
mod tests;
