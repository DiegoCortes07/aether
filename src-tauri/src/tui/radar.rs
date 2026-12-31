//! Radar, selection and detail of the terminal (T8c; S4, S13, S14): pure models over the events the session mirrored.
//!
//! S13: the classification is `assistant::session_rows` as it is, never a second reading of the events. A row
//! is listed by the callers' own rule (`global_overview`, assistant.rs:687): not ended and last seen within
//! `LIVE_WINDOW_MS` (`now - last_ts <= window`, saturating). Ended sessions therefore leave the radar, like they
//! leave the assistant's overview; `state_word` still covers `ended` for the detail panel.
//!
//! State words (a fixed table, no echo of unknown input). The only existing Spanish wording is a private closure
//! for a sentence (aether.rs:213: «trabajando», «ejecutando una herramienta», «esperando tu permiso», «en reposo»,
//! «con un error»); the table shortens it for a column and adds `ended`:
//!
//! | session_rows state | word                     |
//! |--------------------|--------------------------|
//! | working            | trabajando               |
//! | running-tool       | ejecutando herramienta   |
//! | waiting-permission | esperando permiso        |
//! | idle               | en reposo                |
//! | error              | con error                |
//! | ended              | terminada                |
//! | anything else      | estado desconocido       |
//!
//! S4: a closed terminal is not a finished task. The detail panel says which of «terminó: fin de sesión observado»
//! (a `session.end` was seen), «falló: error observado» (an `error` was seen) or «observación perdida» (the mirror
//! is not live, so nothing can be said about a session that looked active) holds, and a non-live mirror is also
//! announced in the radar header.
//!
//! Selection: rows are selected by session id, so the selection survives re-ordering; when the selected id leaves
//! the list, the row now at its old position (clamped to the last row) is selected, i.e. the nearest neighbour.
//! Moves are clamped (no wrap). The detail follows the selection (S22 retired the thread panel and with it Enter's pin).
//! Only `Action::Move`/`Action::Select` act, and the key state machine never emits them while the
//! input has focus (S14), which `Selection::apply` relies on and the tests assert.
//!
//! S20: the radar panel shows the project tree of `tree.rs` (as an aligned list, `roster.rs`, tui-remodel S1), whose lines
//! (project headers and sessions) are what is selected, so a selection id is a session id or a header id (`tree::header_id`). The first selection is the first
//! session; while a header is selected the detail shows the project summary.
use super::keys::{Action, Dir};
#[cfg(test)]
use super::theme;
use super::tree::is_header_id;
use crate::assistant::{base_name, fmt_utc, SessionRow, LIVE_WINDOW_MS};
#[cfg(test)]
use ratatui::style::{Modifier, Style};
#[cfg(test)]
use ratatui::text::{Line, Span};
use std::collections::{HashMap, HashSet};

#[cfg(test)]
mod tests;

const MAX_DEPTH: usize = 4;
/// How long a sub-agent may rest before it leaves the radar by itself (T20d, S27): it finished its work and nothing
/// has happened in it since. The request says «bastante inactivo» without a number; ten minutes is the choice here.
pub(super) const SUBAGENT_REST_MS: u64 = 10 * 60_000;
const MAX_FIELD: usize = 40;
const HEADER_INCOMPLETE: &str = "datos posiblemente incompletos: el observador no está en vivo";

/// Whether the mirror vouches for what is on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Coverage {
    Live,
    /// Gap, unavailable, disconnected, ended or unconfirmed: events may be missing.
    Incomplete,
}

/// The fixed Spanish word of a `session_rows` state; anything outside the table is neutral.
pub(super) fn state_word(state: &str) -> &'static str {
    match state {
        "working" => "trabajando",
        "running-tool" => "ejecutando herramienta",
        "waiting-permission" => "esperando permiso",
        "waiting-answer" => "esperando tu respuesta",
        "idle" => "en reposo",
        "interrupted" => "interrumpida",
        "error" => "con error",
        "ended" => "terminada",
        "host-alive" => "proceso activo · sin telemetría",
        "host-exited" => "proceso terminado",
        "host-stale" => "host sin observación actual",
        _ => "estado desconocido",
    }
}

/// One-line text from mirrored data: control characters become spaces (no escape sequence reaches the terminal).
pub(super) fn clean(text: &str, max: usize) -> String {
    let flat: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let mut cut: String = flat.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// `YYYY-MM-DD HH:MM:SS` at a fixed UTC offset in minutes (the offset of now; no per-date DST), never before the epoch.
pub(super) fn local(ts_ms: u64, offset_min: i32) -> String {
    let shifted = (i64::try_from(ts_ms).unwrap_or(i64::MAX) + i64::from(offset_min) * 60_000).max(0);
    fmt_utc(shifted as u64).trim_end_matches('Z').to_string()
}

/// «<1 min», «N min», «H h MM min».
pub(super) fn age_text(ms: u64) -> String {
    let minutes = ms / 60_000;
    match minutes {
        0 => "<1 min".to_string(),
        1..=59 => format!("{minutes} min"),
        _ => format!("{} h {:02} min", minutes / 60, minutes % 60),
    }
}

/// The most characters of an open tool's name a row keeps.
const TOOL_CHARS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RadarRow {
    pub(super) id: String,
    pub(super) depth: usize,
    pub(super) agent: String,
    /// The event source of the session (`gentle-shell` wears the rose, theme::identity_of).
    pub(super) source: Option<String>,
    /// Canonical program for the artwork, independent of the machine label and event provider.
    pub(super) cloud_profile: Option<&'static str>,
    pub(super) project: Option<String>,
    /// The model the session reported (`SessionRow.model`), for the provider tag of a Gentle Shell row (S20).
    pub(super) model: Option<String>,
    /// The raw `session_rows` state, kept so tests can compare it with the word.
    pub(super) state: &'static str,
    pub(super) word: &'static str,
    pub(super) age_ms: u64,
    pub(super) open_tools: usize,
    /// What a sub-agent was launched as (`Explore`, `general-purpose`, …), for the radar's list of an open session
    /// (tui-constelacion S3). `radar_rows` leaves it empty: the board fills it from the engine's reading of the one
    /// session whose sub-agents are listed, never for the whole radar.
    pub(super) role: Option<String>,
    /// Its observed activity changed since the user last selected it or had its terminal open (terminal-manager S8): the
    /// list draws an «unread» dot. `radar_rows` leaves it false; the board marks it (`Board::rebuild`).
    pub(super) unread: bool,
    /// The name this computer gave its hosted terminal (`/alias`, `r`; terminal-manager S8), already one clean line:
    /// the list draws it after the program's name. `radar_rows` leaves it empty; the board fills it (`Board::rebuild`).
    pub(super) alias: Option<String>,
    /// This root session declared its task done and has not worked since: the list
    /// draws a check beside its name. `radar_rows` leaves it false; the board marks it (`Board::rebuild`).
    pub(super) done: bool,
    /// The name of the last tool the session has open (`SessionRow.open_tools`), one clean line: the chip reads it.
    pub(super) tool: Option<String>,
    /// The stable nickname of a root session (`nick`; panel-agentes-apodos). `radar_rows` leaves it empty: the board fixes
    /// it once (`Board::rebuild`) and never changes it.
    pub(super) nick: Option<String>,
    /// A safe, short title for the root session's assigned task, when captured or recorded by Aether.
    /// Sub-agents and sessions without a known task have none; this never contains a raw prompt or worktree path.
    pub(super) task: Option<String>,
}

impl RadarRow {
    #[cfg(test)] // the radar panel draws `tree::TreeLine::line` since S20; the S13 text model stays pinned by tests
    pub(super) fn line(&self) -> String {
        let project = self.project.as_deref().map_or_else(|| "sin proyecto".to_string(), |p| clean(base_name(p), MAX_FIELD));
        let mut line = format!("{}{} · {project} · {} · {}", "  ".repeat(self.depth), clean(&self.agent, MAX_FIELD), self.word, age_text(self.age_ms));
        match self.open_tools {
            0 => {}
            1 => line.push_str(" · 1 herramienta abierta"),
            n => line.push_str(&format!(" · {n} herramientas abiertas")),
        }
        line
    }

    #[cfg(test)] // the radar panel draws `tree::TreeLine::spans` since S20; this stays as the S19 reference the tests pin
    /// The row as drawn (S19): `line()` with the mascot before the agent name (bold, brand colour) and the state
    /// glyph before the state word (semantic colour), behind a `> `/`  ` gutter. The selected row has a Cyan bold
    /// marker and a subtle background across the whole row (never REVERSED). With the icon, the glyph and the
    /// gutter removed the text is `line()` (a Gentle Shell session shows its source name instead of the agent's).
    pub(super) fn spans(&self, selected: bool) -> Line<'static> {
        let who = theme::identity_of(&self.agent, self.source.as_deref());
        let name = clean(theme::display_name(&self.agent, self.source.as_deref()), MAX_FIELD);
        let (glyph, state_color) = theme::state_glyph(self.state);
        let project = self.project.as_deref().map_or_else(|| "sin proyecto".to_string(), |p| clean(base_name(p), MAX_FIELD));
        let gutter = if selected { Span::styled("> ", Style::new().fg(ratatui::style::Color::Cyan).add_modifier(Modifier::BOLD)) } else { Span::raw("  ") };
        let mut spans = vec![
            gutter,
            Span::raw("  ".repeat(self.depth)),
            Span::styled(format!("{} {name}", who.icon), Style::new().fg(who.color).add_modifier(Modifier::BOLD)),
            Span::raw(format!(" · {project} · ")),
            Span::styled(format!("{glyph} {}", self.word), Style::new().fg(state_color)),
            Span::raw(format!(" · {}", age_text(self.age_ms))),
        ];
        match self.open_tools {
            0 => {}
            1 => spans.push(Span::raw(" · 1 herramienta abierta")),
            n => spans.push(Span::raw(format!(" · {n} herramientas abiertas"))),
        }
        let line = Line::from(spans);
        if selected { line.style(Style::new().bg(theme::SELECTED_BG)) } else { line }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Radar {
    pub(super) rows: Vec<RadarRow>,
    pub(super) incomplete: bool,
}

impl Radar {
    /// The fixed warning shown above the rows while the mirror is not live (S4).
    pub(super) fn header(&self) -> Option<String> {
        self.incomplete.then(|| HEADER_INCOMPLETE.to_string())
    }
}

#[cfg(test)] // production builds the rows from `session_rows` it already holds (`radar_rows`)
pub(super) fn radar(events: &[crate::model::AgentEvent], now: u64, coverage: Coverage) -> Radar {
    radar_rows(&crate::assistant::session_rows_with_actors(events), now, coverage)
}

<<<<<<< HEAD
/// Display and direct opening use the same identity, not a nickname or a shortened run.
/// This is only a selection: Compute checks it against the approved record before opening.
pub(super) fn cloud_identity<'a>(id: &'a str, source: &'a str) -> Option<(&'a str, &'a str, &'a str)> {
    let run = id.strip_prefix("cloud-")?;
    if run.len() != 32 || !run.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) { return None; }
    let (name, machine) = source.strip_prefix("cloud:")?.split_once('@')?;
    if !aether_run::agent::profiles().any(|id| aether_run::agent::profile_name(id) == Some(name))
        || !(1..=32).contains(&machine.len())
        || !machine.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') { return None; }
    Some((run, name, machine))
}

/// Only accept a run and destination from the cloud adapter. Resolve its display
/// name against the same catalog the node uses, including OpenCode and Gentle Shell.
fn cloud_profile(id: &str, name: &str, machine: &str) -> Option<&'static str> {
    let run = id.strip_prefix("cloud-")?;
    if run.len() != 32 || !run.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) { return None; }
    if !(1..=32).contains(&machine.len())
        || !machine.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') { return None; }
    aether_run::agent::profiles().find(|profile| aether_run::agent::profile_name(profile) == Some(name))
}

pub(super) fn cloud_session(row: &SessionRow) -> Option<(&'static str, String)> {
    let (_, name, machine) = cloud_identity(&row.id, row.source.as_deref()?)?;
    Some((cloud_profile(&row.id, name, machine)?, format!("{name} @{machine}")))
}

/// Before the first event, only a linked cloud terminal has a title from `open_view`.
pub(super) fn cloud_host(s: &crate::terminal::protocol::SessionInfo) -> Option<&'static str> {
    if s.program != crate::terminal::protocol::PROGRAM_CLOUD { return None; }
    let (name, machine) = s.title.split_once(" @")?;
    cloud_profile(s.linked_session_id.as_deref()?, name, machine)
}

/// Rows of `session_rows` inside the live window, each sub-agent right under its listed parent.
///
/// A sub-agent that finished and stayed idle leaves by itself (T20d, S27): a row with a listed parent whose state is
/// `idle` and whose last event is older than `SUBAGENT_REST_MS` is not listed, once every sub-agent under it has left
/// too (so no row ever loses its parent). Anything else keeps it: working, a tool open, waiting for a permission, an
/// error (it needs a look), or any new event, which brings it back. Root sessions never leave this way. This is the
/// radar's own view: `session_rows` is untouched, so AETHER still sees every session. This timed rule
/// is the terminal's own.
pub(super) fn radar_rows(rows: &[SessionRow], now: u64, coverage: Coverage) -> Radar {
    let mut shown: Vec<&SessionRow> = rows.iter().filter(|r| !r.ended && now.saturating_sub(r.last_ts) <= LIVE_WINDOW_MS).collect();
    // A Gentle Shell sub-agent is listed only under its parent. Without one on the radar (its task record does not
    // name its session yet, or its parent is not listed) it would be drawn as an agent of its own that is neither the
    // original nor has a terminal: it waits off the radar until the link arrives. AETHER still sees it.
    loop {
        let listed: HashSet<&str> = shown.iter().map(|r| r.id.as_str()).collect();
        let before = shown.len();
        shown.retain(|r| !r.spawned || r.parent.as_deref().is_some_and(|p| p != r.id && listed.contains(p)));
        if shown.len() == before {
            break;
        }
    }
    let listed: HashSet<&str> = shown.iter().map(|r| r.id.as_str()).collect();
    let mut kids: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut roots = Vec::new();
    for (i, r) in shown.iter().enumerate() {
        match r.parent.as_deref() {
            Some(p) if p != r.id && listed.contains(p) => kids.entry(p).or_default().push(i),
            _ => roots.push(i),
        }
    }
    let rested = |r: &SessionRow| matches!(r.state, "idle" | "interrupted") && now.saturating_sub(r.last_ts) > SUBAGENT_REST_MS;
    let is_child = |r: &SessionRow| r.parent.as_deref().is_some_and(|p| p != r.id && listed.contains(p));
    let mut gone = vec![false; shown.len()];
    // Leaves first: a pass hides the rested sub-agents with nothing listed under them, until a pass hides none.
    loop {
        let mut changed = false;
        for (i, r) in shown.iter().enumerate() {
            if !gone[i] && is_child(r) && rested(r) && kids.get(r.id.as_str()).is_none_or(|k| k.iter().all(|c| gone[*c])) {
                gone[i] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut seen = gone.clone();
    let mut order: Vec<(usize, usize)> = Vec::with_capacity(shown.len());
    // Roots first; whatever a parent cycle left unreached is walked as a root of its own, so no session disappears.
    for start in roots.into_iter().chain(0..shown.len()) {
        if seen[start] {
            continue;
        }
        let mut stack = vec![(start, 0)];
        while let Some((i, depth)) = stack.pop() {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            order.push((i, depth));
            if let Some(children) = kids.get(shown[i].id.as_str()) {
                stack.extend(children.iter().rev().filter(|c| !gone[**c]).map(|c| (*c, depth + 1)));
            }
        }
    }
    let rows = order
        .into_iter()
        .map(|(i, depth)| {
            let r = shown[i];
            let cloud = cloud_session(r);
            RadarRow {
                id: r.id.clone(),
                depth: depth.min(MAX_DEPTH),
                cloud_profile: cloud.as_ref().map(|(profile, _)| *profile),
                agent: cloud.map_or_else(|| r.agent.clone(), |(_, label)| label),
                source: r.source.clone(),
                project: r.project.clone(),
                model: r.model.clone(),
                state: r.state,
                word: state_word(r.state),
                age_ms: now.saturating_sub(r.last_ts),
                open_tools: r.open_tools.len(),
                role: None,
                unread: false,
                alias: None,
                done: false,
                tool: r.open_tools.last().map(|(_, name, _)| clean(name, TOOL_CHARS)),
                nick: None, task: None,
            }
        })
        .collect();
    Radar { rows, incomplete: coverage == Coverage::Incomplete }
}

/// How long a session may rest and still keep its project on the radar (tui-remodel S5).
pub(super) const RECENT_REST_MS: u64 = 30 * 60_000;

/// Whether a row is an active session, one that keeps its project on the radar (tui-remodel S5): it works, runs a
/// tool, waits for a permission, ended in an error nobody attended, is a hosted terminal that is alive, or rests since
/// less than `RECENT_REST_MS`. A closed terminal (`host-exited`) and one the host no longer vouches for keep nothing. A
/// hosted terminal that is alive behind a session that rests is the board's to add: a row does not say who hosts it.
pub(super) fn keeps_project(row: &RadarRow) -> bool {
    match row.state {
        "idle" | "interrupted" => row.age_ms < RECENT_REST_MS,
        "host-exited" | "host-stale" => false,
        _ => true,
    }
}

/// Stable host target before telemetry; a later link uses the real session id for
/// all existing detail/chat paths. Board transfers selection across that alias.
pub(super) fn host_row_id(s: &crate::terminal::protocol::SessionInfo) -> String {
    let linked = if s.program == crate::terminal::console::PROGRAM_SHELL {
        s.agents.iter().rev().find(|a| a.running()).and_then(|a| a.session_id.as_ref())
    } else { s.linked_session_id.as_ref() };
    linked.filter(|id| !id.is_empty()).cloned().unwrap_or_else(|| format!("t-{}", s.id))
}

/// The same active-console semantics as chat action targets, without requiring
/// that the host process itself be alive (exit detail still needs its last facts).
pub(super) fn host_agent(s: &crate::terminal::protocol::SessionInfo) -> (&str, &str) {
    if s.program == crate::terminal::console::PROGRAM_SHELL {
        if let Some(run) = s.agents.iter().rev().find(|r| r.running()) {
            return (&run.agent, &run.cwd);
        }
    }
    (&s.program, &s.cwd)
}

/// Overlay process facts, never invent work/tool/session telemetry. Hosted rows do
/// not expire with the feed window: a running process can be silent indefinitely.
pub(super) fn reconcile_hosted(radar: &mut Radar, hosted: &[crate::terminal::protocol::SessionInfo], now: u64) {
    for s in hosted {
        let id = host_row_id(s);
        let cloud = s.program == crate::terminal::protocol::PROGRAM_CLOUD;
        // A closed SSH view says nothing about the remote job. It must not
        // replace live telemetry or hide a newer view of the same run.
        if cloud && !s.alive { continue; }
        let (agent, cwd) = host_agent(s);
        if let Some(row) = radar.rows.iter_mut().find(|r| r.id == id) {
            if s.program == crate::terminal::console::PROGRAM_SHELL {
                row.agent = agent.into();
            }
            if !cwd.trim().is_empty() && (row.project.as_ref().map_or(true, |p| p.trim().is_empty()) || s.program == crate::terminal::console::PROGRAM_SHELL) {
                row.project = Some(crate::assistant::norm(cwd));
            }
            if !s.alive {
                row.state = "host-exited";
                row.word = state_word(row.state);
            }
            continue;
        }
        radar.rows.push(RadarRow {
            id, depth: 0, agent: if cloud { crate::assistant::clean(&s.title, 64) } else { agent.into() }, source: None,
            cloud_profile: cloud_host(s),
            project: Some(crate::assistant::norm(cwd)), model: None,
            state: if s.alive { "host-alive" } else { "host-exited" },
            word: state_word(if s.alive { "host-alive" } else { "host-exited" }),
            age_ms: now.saturating_sub(s.started_ms), open_tools: 0, role: None, unread: false, alias: None, done: false, tool: None, nick: None, task: None,
        });
    }
}

pub(super) fn show_waits(radar: &mut Radar, hosted: &[crate::terminal::protocol::SessionInfo], waits: &[crate::aether::live_wait::Signal]) {
    for wait in waits {
        let Some(host) = hosted.iter().find(|s| wait.matches(s)) else { continue };
        let id = host_row_id(host);
        if hosted.iter().filter(|s| s.alive && (s.id == host.id || host_row_id(s) == id)).count() != 1 { continue; }
        let Some(row) = radar.rows.iter_mut().find(|r| r.id == id && r.agent == wait.source.agent) else { continue };
        if row.state == "waiting-permission" || row.source.as_deref() == Some(crate::pi_session::SOURCE) { continue; }
        row.state = wait.prompt.need.state();
        row.word = wait.prompt.need.badge();
    }
}

#[cfg(test)]
mod hosted_correlation_tests {
    use super::*;

    #[test]
    fn hosted_session_correlation_keeps_one_openable_row_with_project() {
        let now = 1_000;
        let event = crate::model::AgentEvent::new(crate::model::Agent::Claude, "seeded-id", now, crate::model::Kind::SessionStart);
        let hosted: crate::terminal::protocol::SessionInfo = serde_json::from_value(serde_json::json!({
            "id": "host-1", "program": "claude", "title": "Claude", "cwd": "C:/work/project",
            "linkedSessionId": "seeded-id", "startedMs": now, "alive": true, "exitCode": null,
            "idleMs": 2000, "agents": []
        })).unwrap();
        let mut radar = radar(&[event], now, Coverage::Live);
        reconcile_hosted(&mut radar, &[hosted.clone()], now);
        assert_eq!(radar.rows.len(), 1, "no phantom no-project duplicate");
        // Windows folds the case of a project path into its key; Linux keeps it.
        assert_eq!(radar.rows[0].project.as_deref(), Some(if cfg!(windows) { "c:/work/project" } else { "C:/work/project" }));
        assert_eq!(host_row_id(&hosted), radar.rows[0].id, "selection resolves the exact attachable host");
        assert_eq!(crate::hosted_id_for(&[hosted], &radar.rows[0].id).as_deref(), Some("host-1"));
    }
}

/// `text` folded for the radar filter (terminal-manager S8): lower case, the Spanish accents taken off (`ñ` stays), so
/// «sesion» finds «sesión» and «CLAUDE» finds «claude».
pub(super) fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            other => other,
        })
        .collect()
}

/// Whether the radar filter `needle` (already `fold`ed, not empty) is in what the radar shows of `row`: its agent and
/// the name it is drawn with (`gentle-shell`), its model, its project's folder name, its state word, the role of a
/// sub-agent, or one of `titles` (what the host knows of its terminal: title and program).
pub(super) fn matches(row: &RadarRow, needle: &str, titles: &[&str]) -> bool {
    let project = row.project.as_deref().map(base_name);
    let fields = [Some(row.agent.as_str()), Some(super::theme::display_name(&row.agent, row.source.as_deref())), row.model.as_deref(), project, Some(row.word), row.role.as_deref()];
    fields.into_iter().flatten().chain(titles.iter().copied()).any(|field| fold(field).contains(needle))
}

/// The rows a filter keeps (terminal-manager S8), in their order: every family (a root session and the sub-agents under
/// it, which the radar order keeps together) where one row is `kept`, whole, so no sub-agent is left without its star.
pub(super) fn filtered(rows: &[RadarRow], kept: impl Fn(&RadarRow) -> bool) -> Vec<RadarRow> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < rows.len() {
        let end = (at + 1..rows.len()).find(|&i| rows[i].depth == 0).unwrap_or(rows.len());
        if rows[at..end].iter().any(&kept) {
            out.extend_from_slice(&rows[at..end]);
        }
        at = end;
    }
    out
}

#[derive(Debug, Default)]
pub(super) struct Selection {
    id: Option<String>,
    /// Position of `id` at the last reconcile; where to fall back to when the id vanishes.
    index: usize,
}

impl Selection {
    pub(super) fn selected(&self) -> Option<&str> {
        self.id.as_deref()
    }

    pub(super) fn selected_is_header(&self) -> bool {
        self.id.as_deref().is_some_and(is_header_id)
    }

    pub(super) fn index(&self) -> Option<usize> {
        self.id.as_ref().map(|_| self.index)
    }

    /// Re-anchors on `ids` (the displayed order): the same id keeps its selection wherever it moved to; a vanished one
    /// falls to the row now at its old position (clamped). With nothing selected yet, the first session is (a project
    /// header above it is not what the user came for: the detail has something to show).
    pub(super) fn reconcile(&mut self, ids: &[String]) {
        if ids.is_empty() {
            self.id = None;
            self.index = 0;
            return;
        }
        if let Some(at) = self.id.as_deref().and_then(|id| ids.iter().position(|x| x == id)) {
            self.index = at;
            return;
        }
        self.index = if self.id.is_none() { ids.iter().position(|id| !is_header_id(id)).unwrap_or(0) } else { self.index.min(ids.len() - 1) };
        self.id = Some(ids[self.index].clone());
    }

    pub(super) fn step(&mut self, dir: Dir, ids: &[String]) {
        self.reconcile(ids);
        if ids.is_empty() {
            return;
        }
        self.index = match dir {
            Dir::Up => self.index.saturating_sub(1),
            Dir::Down => (self.index + 1).min(ids.len() - 1),
        };
        self.id = Some(ids[self.index].clone());
    }

    /// Moves the selection to the displayed line `id`; an id that is not displayed changes nothing.
    pub(super) fn select_id(&mut self, id: &str, ids: &[String]) {
        if let Some(at) = ids.iter().position(|x| x == id) {
            self.index = at;
            self.id = Some(id.to_owned());
        }
    }

    /// Applies a key-machine action; true when it was a selection action (the caller redraws). Enter (`Select`) selects
    /// nothing new: the detail follows the selection, and on a project header the caller folds the group.
    pub(super) fn apply(&mut self, action: &Action, ids: &[String]) -> bool {
        match action {
            Action::Move(dir) => self.step(*dir, ids),
            Action::Select => {}
            _ => return false,
        }
        true
    }
}

/// The detail panel of one session: facts from `session_rows`, then the honest end reason (S4).
/// `None` when the session is not in the rows.
pub(super) fn detail(rows: &[SessionRow], id: &str, now: u64, coverage: Coverage, offset_min: i32) -> Option<Vec<String>> {
    let r = rows.iter().find(|r| r.id == id)?;
    let live = coverage == Coverage::Live;
    let age = now.saturating_sub(r.last_ts);
    let project = r.project.as_deref().map_or_else(|| "sin proyecto".to_string(), |p| clean(base_name(p), MAX_FIELD));
    let model = match (&r.model, &r.effort) {
        (Some(m), Some(e)) => format!("{} · esfuerzo {}", clean(m, MAX_FIELD), clean(e, MAX_FIELD)),
        (Some(m), None) => clean(m, MAX_FIELD),
        (None, _) => "sin lectura".to_string(),
    };
    let tools = if r.open_tools.is_empty() {
        "0".to_string()
    } else {
        let names: Vec<String> = r.open_tools.iter().take(3).map(|(_, name, _)| clean(name, MAX_FIELD)).collect();
        let more = r.open_tools.len().saturating_sub(3);
        format!("{} — {}{}", r.open_tools.len(), names.join(", "), if more > 0 { format!(" (+{more})") } else { String::new() })
    };
    // What was seen before a loss stays what it was; only a session that merely looks active becomes «perdida».
    let reason = match r.state {
        "ended" => "terminó: fin de sesión observado",
        "error" => "falló: error observado",
        _ if !live => "observación perdida: no se puede confirmar si sigue activa",
        "idle" => "turno completado (observado)",
        "waiting-answer" => "el turno terminó con una pregunta para ti (observado)",
        "interrupted" => "turno interrumpido antes de terminar (observado)",
        _ if age > LIVE_WINDOW_MS => "sin actividad reciente: no se sabe si terminó",
        _ => "en curso",
    };
    Some(vec![
        format!("agente: {}", clean(&r.agent, MAX_FIELD)),
        format!("proyecto: {project}"),
        format!("modelo: {model}"),
        format!("inicio: {}", local(r.first_ts, offset_min)),
        format!("última actividad: {} (hace {})", local(r.last_ts, offset_min), age_text(age)),
        format!("estado: {}", state_word(r.state)),
        format!("terminada: {}", if r.ended { "sí" } else { "no" }),
        format!("herramientas abiertas: {tools}"),
        format!("observación: {}", if live { "en vivo" } else { "no en vivo, datos posiblemente incompletos" }),
        format!("motivo: {reason}"),
    ])
}
