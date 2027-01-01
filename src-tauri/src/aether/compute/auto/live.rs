//! A read-only follower for one approved run. The cursor belongs to the local event ring,
//! never to the job record. A page says nothing about whether the job succeeded.
use super::*;
use crate::{model::{Agent, AgentEvent, Kind, Status}, store::EventStore};

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    steps: Vec<Step>,
    next: u64,
    more: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step { kind: ActionKind, text: String }

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum ActionKind { Says, Thinks, Runs, Edits, Prints, Fails }

/// Edits can contain prose or a patch instead of a path. Show at most the
/// basename of a recognizable source file, never an arbitrary payload.
fn edit_label(text: &str) -> String {
    let name = crate::assistant::base_name(text);
    let source = matches!(name.rsplit_once('.').map(|(_, ext)| ext),
        Some("rs" | "go" | "py" | "js" | "jsx" | "ts" | "tsx" | "vue" | "svelte" | "html" |
            "css" | "scss" | "md" | "c" | "h" | "cpp" | "java" | "kt" | "swift" | "rb" | "cs"));
    if source && name.len() <= 60 && !name.starts_with('.')
        && text.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '/' | '\\')) {
        format!("Edit · {name}")
    } else {
        "Edit · archivo".into()
    }
}

impl Page {
    fn checked(value: Value, after: u64) -> Option<Self> {
        let steps = value["steps"].as_array()?;
        if steps.len() > 128 || steps.iter().any(|s| !s.is_object() || !s["kind"].is_string())
            || serde_json::to_vec(&value).ok()?.len() >= 512 * 1024 {
            return None;
        }
        let page: Self = serde_json::from_value(value).ok()?;
        if page.next < after || (page.next == after && (page.more || !page.steps.is_empty()))
            || page.steps.iter().any(|s| s.text.chars().count() > 6000) { return None; }
        Some(page)
    }
}

/// The steps that the machine still keeps of a job, for who asks later. They stay out of the events of the program,
/// which are of what happens now. Empty when it does not give them.
pub(in crate::aether::compute) fn steps(db: &Store, r: &Record, root: &Path, now: &dyn Fn() -> u64, request: &Transport<'_>) -> Vec<AgentEvent> {
    // Room for every page that `read` takes, as each step leaves two events at the most.
    let events = EventStore::new(32 * 128 * 2 + 1);
    Feed::with_steps(&events, root, true).read(db, r, now, request);
    events.snapshot()
}

/// Does not launch, advance, collect or deliver anything. A manual follower can drive
/// the same feed with its own status loop, without adopting the chat's approval.
pub(in crate::aether::compute) struct Feed<'a> {
    events: &'a EventStore,
    project: String,
    epoch: String,
    after: u64,
    due: u64,
    started: bool,
    steps: bool,
    provider: Option<Agent>,
    /// Last observed actions for the chat, never output or reasoning.
    pub(super) recent: Vec<String>,
}

impl<'a> Feed<'a> {
    #[allow(dead_code)]
    pub(in crate::aether::compute) fn new(events: &'a EventStore, root: &Path) -> Self {
        Self::with_steps(events, root, true)
    }

    pub(in crate::aether::compute) fn with_steps(events: &'a EventStore, root: &Path, steps: bool) -> Self {
        Self { events, project: root.to_string_lossy().into_owned(), epoch: events.highwater().epoch,
            after: 0, due: 0, started: false, steps, provider: None, recent: Vec::new() }
    }

    /// Emits `SessionStart` immediately once the cloud agent job is accepted/active so the sidebar lists it without
    /// waiting for the first `Query::Steps` response (and even when the remote node does not support `agent_steps`).
    pub(in crate::aether::compute) fn announce(&mut self, r: &Record, now: &dyn Fn() -> u64) {
        if r.agent().is_none() || r.stop_requested || !matches!(r.phase, Phase::Active | Phase::Offered | Phase::Uncertain) {
            return;
        }
        self.ensure_started(r, now);
    }

    fn ensure_started(&mut self, r: &Record, now: &dyn Fn() -> u64) {
        let epoch = self.events.highwater().epoch;
        if self.epoch != epoch {
            self.epoch = epoch;
            self.recent.clear();
            self.after = 0;
            self.started = false;
        }
        if !self.started {
            if r.agent() == Some(PROFILE_GENTLE_SHELL) {
                self.provider = continuity::bound_target(r).ok().and_then(|t| t.profile)
                    .and_then(|p| crate::pi_session::agent_for_model(&p.model));
            }
            self.events.push(self.event(r, now(), Kind::SessionStart));
            self.started = true;
        }
    }

    pub(in crate::aether::compute) fn poll(&mut self, db: &Store, r: &Record, now: &dyn Fn() -> u64, request: &Transport<'_>) {
        if r.phase != Phase::Active || r.stop_requested || r.agent().is_none() || now() < self.due { return; }
        self.ensure_started(r, now);
        // The node may already be writing the log while the last status still says accepted.
        // Step queries are read-only and never advance the run or stand in for its status.
        if !self.steps || !r.receipt.as_ref().is_some_and(|v| matches!(v["state"].as_str(), Some("accepted" | "running"))) { return; }
        let delay = if self.read(db, r, now, request) { 2_000 } else { 6_000 };
        self.due = now().saturating_add(delay);
    }

    pub(in crate::aether::compute) fn finish(&mut self, db: &Store, r: &Record, now: &dyn Fn() -> u64, request: &Transport<'_>) {
        if r.phase != Phase::Ended || r.agent().is_none() { return; }
        // At exit there is no more cancellation to service. Allow a final burst,
        // but cap both the page count and time spent on an untrusted 'more'.
        if self.steps {
            self.read(db, r, now, request);
        }
        if self.started {
            let mut end = self.event(r, now(), Kind::TurnEnd);
            end.status = Some(if r.outcome == Some(Outcome::Passed) { Status::Ok } else { Status::Error });
            self.events.push(end);
        }
    }

    /// Back off on a missing or invalid page without advancing past it.
    fn read(&mut self, db: &Store, r: &Record, now: &dyn Fn() -> u64, request: &Transport<'_>) -> bool {
        self.ensure_started(r, now);
        let started = std::time::Instant::now();
        let pages = if r.phase == Phase::Ended { 32 } else { 2 };
        for _ in 0..pages {
            if started.elapsed() >= Duration::from_secs(10) { break; }
            let query = continuity::Query::Steps { after: self.after };
            let Ok(value) = continuity::query(db, r, query, now, request) else { return false };
            let Some(page) = Page::checked(value, self.after) else { return false };
            if self.events.highwater().epoch != self.epoch { return false; }
            for step in page.steps { self.push(r, now(), step); }
            self.after = page.next;
            if !page.more { break; }
        }
        true
    }

    fn event(&self, r: &Record, ts: u64, kind: Kind) -> AgentEvent {
        let agent = match r.agent() {
            Some(PROFILE_CLAUDE) => Agent::Claude,
            Some(PROFILE_ANTIGRAVITY) => Agent::Agy,
            Some(aether_run::agent::PROFILE_OPENCODE) => Agent::Opencode,
            Some(PROFILE_GENTLE_SHELL) => self.provider.unwrap_or(Agent::Codex),
            _ => Agent::Codex,
        };
        let mut e = AgentEvent::new(agent, format!("cloud-{}", r.id()), ts, kind);
        e.project = Some(self.project.clone());
        e.source = Some(format!("cloud:{}@{}", r.agent_name(), r.plan.run.destination));
        e
    }

    fn push(&mut self, r: &Record, ts: u64, step: Step) {
        use ActionKind::*;
        let lines = crate::terminal::protocol::strip_ansi(step.text.as_bytes());
        let plain: String = lines.join(" ").chars().filter(|c| !matches!(*c,
            '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
            && (!c.is_control() || c.is_whitespace())).collect();
        let text = clean(&plain, 6000);
        if text.is_empty() { return; }
        let (kind, tool) = match step.kind {
            Says => (Kind::Message, None),
            Thinks => (Kind::Reasoning, None),
            Runs => (Kind::ToolStart, Some("Bash")),
            Edits => (Kind::ToolStart, Some("Edit")),
            Prints => (Kind::Observation, None),
            Fails => (Kind::Error, None),
        };
        let mut e = self.event(r, ts, kind);
        if let Some(tool) = tool {
            let label = if tool == "Bash" {
                format!("$ {}", crate::aether::activity::command_label(&text))
            } else {
                edit_label(&text)
            };
            if self.recent.len() == 3 { self.recent.remove(0); }
            self.recent.push(label);
        }
        if matches!(kind, Kind::Message | Kind::Reasoning) { e.text = Some(text); }
        else { e.detail = Some(text); }
        e.tool = tool.map(str::to_owned);
        self.events.push(e);
        // The log describes actions, not open calls. No inferred success or waiting tool.
        if let Some(tool) = tool {
            let mut closed = self.event(r, ts, Kind::ToolEnd);
            closed.tool = Some(tool.into());
            self.events.push(closed);
        }
    }
}
