//! The «Detalle» panel of a selected session (detail windows; S1–S5): a two-row header and four small windows
//! (Subagentes, Actividad, Archivos, Mensaje) that open over the whole panel, with the «Sesión» sheet behind the header.
//!
//! `Model` is what the panel shows of one session, built once per board rebuild from data the terminal already holds: the
//! row of `assistant::session_rows`, the mirrored events and the engine's own reading of them (`aether::agents::observed`,
//! the typed twin of `agent_status`). State, task and «ahora» of a sub-agent are the engine's, so the terminal and AETHER
//! never disagree about one; only the words are the panel's. Nothing is read, asked or invented here: a value that was
//! not observed is a fixed quiet text. Every text is cleaned before it is kept (`radar::clean` here, `assistant::clean`
//! and its redaction in the engine, `last::sanitize` for paths), and every age is kept as its words, so two models are
//! equal exactly when they draw the same panel.
use super::last::{self, Modified};
use super::radar::{self, Coverage};
use super::theme;
use crate::aether::agents;
use crate::assistant::SessionRow;
use crate::model::AgentEvent;

#[cfg(test)]
mod tests;

/// Longest one-line field kept (a name, a model, a role).
const FIELD: usize = 40;
/// Longest task kept: the engine already caps a brief at this many characters.
const TASK: usize = 300;
/// What a sub-agent is called when nothing named what it was launched as.
const NO_ROLE: &str = "subagente";
const NO_READING: &str = "sin lectura";

/// A tool that is open now: its name and its detail (a command, a path), possibly empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Tool {
    pub(super) name: String,
    pub(super) detail: String,
}

/// A shell command and what its tool reported. The terminal has no exit codes (they live in the desktop's digest
/// store), so the verdict is the tool's own: ok, failed, or nothing either way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Command {
    /// `None` when text capture kept none.
    pub(super) text: Option<String>,
    pub(super) ok: Option<bool>,
    /// Its call has not ended: it is listed with the open tools, not with the finished commands.
    pub(super) running: bool,
}

/// The observed fate of a sub-agent (`agents::SubAgent::state`, the engine's five states).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SubState {
    Running,
    Done,
    Failed,
    /// It ended and nobody reported how.
    Unobserved,
    /// No end was seen and it has been quiet for too long: nothing can be said about it.
    Lost,
}

impl SubState {
    fn of(state: &str) -> Self {
        match state {
            "working" => SubState::Running,
            "ended_ok" => SubState::Done,
            "ended_failed" => SubState::Failed,
            "ended_result_unobserved" => SubState::Unobserved,
            _ => SubState::Lost,
        }
    }
}

/// One sub-agent of the selected session, of either shape (a child session, or one that lives inside the session).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Sub {
    pub(super) id: String,
    /// What it was launched as (`Explore`, `general-purpose`, …), or «subagente».
    pub(super) role: String,
    pub(super) model: Option<String>,
    pub(super) state: SubState,
    /// The tool it is executing now; only a running one has it.
    pub(super) tool: Option<Tool>,
    /// What its parent asked of it, when capture kept the text.
    pub(super) task: Option<String>,
    /// How long it has been running, or how long ago it ended or was last seen, in the radar's age words.
    pub(super) age: String,
    /// Local clock times; `None` when not observed (an end only once it ended).
    pub(super) started: Option<String>,
    pub(super) ended: Option<String>,
    pub(super) commands: Vec<Command>,
    pub(super) files: Vec<Modified>,
    pub(super) subs: Vec<Sub>,
}

/// What the panel shows of the selected session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Model {
    pub(super) who: theme::Identity,
    pub(super) name: String,
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    /// The `session_rows` state (its glyph is `theme::state_glyph`, its word `radar::state_word`).
    pub(super) state: &'static str,
    /// The age of its last activity.
    pub(super) age: String,
    /// Whether the mirror vouches for what is shown.
    pub(super) live: bool,
    /// The «Sesión» sheet: the facts of `radar::detail` the header does not already say.
    pub(super) facts: Vec<String>,
    pub(super) subs: Vec<Sub>,
    /// The tools the session itself has open, oldest first.
    pub(super) open: Vec<Tool>,
    /// Its newest shell commands, oldest first.
    pub(super) commands: Vec<Command>,
    /// The files it modified, newest first.
    pub(super) files: Vec<Modified>,
}

fn field(text: &str) -> Option<String> {
    Some(radar::clean(text, FIELD)).filter(|t| !t.is_empty())
}

fn tool(tool: &agents::Tool) -> Tool {
    Tool { name: radar::clean(&tool.name, FIELD), detail: radar::clean(&tool.detail, 120) }
}

fn commands(commands: &[agents::Command]) -> Vec<Command> {
    commands.iter().map(|c| Command { text: c.command.as_deref().map(|t| radar::clean(t, 160)).filter(|t| !t.is_empty()), ok: c.ok, running: c.running }).collect()
}

impl Sub {
    fn of(seen: &agents::SubAgent, now: u64, offset_min: i32) -> Self {
        let state = SubState::of(seen.state);
        // Running: since it started. Lost: since it was last seen. Ended: since its end.
        let since = match state {
            SubState::Running => seen.started_ms.unwrap_or(seen.last_ms),
            SubState::Lost => seen.last_ms,
            _ => seen.ended_ms.unwrap_or(seen.last_ms),
        };
        Sub {
            id: seen.id.clone(),
            role: seen.role.as_deref().and_then(field).unwrap_or_else(|| NO_ROLE.to_owned()),
            model: seen.model.as_deref().and_then(field),
            state,
            tool: seen.open.as_ref().map(tool),
            task: seen.task.as_deref().map(|t| radar::clean(t, TASK)).filter(|t| !t.is_empty()),
            age: if since == 0 { NO_READING.to_owned() } else { radar::age_text(now.saturating_sub(since)) },
            started: seen.started_ms.map(|ms| radar::local(ms, offset_min)),
            ended: seen.ended_ms.map(|ms| radar::local(ms, offset_min)),
            commands: commands(&seen.commands),
            files: seen.files.iter().map(|f| last::named(f)).collect(),
            subs: seen.subagents.iter().map(|s| Sub::of(s, now, offset_min)).collect(),
        }
    }
}

impl Model {
    /// The model of session `id`; `None` when it is not in `rows` (`assistant::session_rows` of `events`).
    pub(super) fn build(events: &[AgentEvent], rows: &[SessionRow], id: &str, now: u64, coverage: Coverage, offset_min: i32) -> Option<Self> {
        let row = rows.iter().find(|r| r.id == id)?;
        let seen = agents::observed(events, rows, id, now)?;
        let facts = radar::detail(rows, id, now, coverage, offset_min)?;
        Some(Model {
            who: theme::identity_of(&row.agent, row.source.as_deref()),
            name: radar::clean(theme::display_name(&row.agent, row.source.as_deref()), FIELD),
            model: row.model.as_deref().and_then(field),
            effort: row.effort.as_deref().and_then(field),
            state: row.state,
            age: radar::age_text(now.saturating_sub(row.last_ts)),
            live: coverage == Coverage::Live,
            facts: facts.into_iter().filter(|fact| !fact.starts_with("agente: ") && !fact.starts_with("modelo: ")).collect(),
            subs: seen.subagents.iter().map(|s| Sub::of(s, now, offset_min)).collect(),
            open: seen.open.iter().map(tool).collect(),
            commands: commands(&seen.commands),
            files: last::modified(events, id),
        })
    }
}
