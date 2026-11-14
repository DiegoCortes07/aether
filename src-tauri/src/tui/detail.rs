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
use super::chat;
use super::keys::Pane;
use super::last::{self, Modified};
use super::radar::{self, Coverage};
use super::theme;
use crate::aether::agents;
use crate::assistant::SessionRow;
use crate::model::AgentEvent;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Padding, Paragraph};
use ratatui::Frame;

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
    /// The last thing it said (`last`), or the fixed sentence that stands for it.
    pub(super) message: last::Shown,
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
            // Looked up for the selected session alone, here where the board already rebuilds on change.
            message: last::shown(last::find(events, id).as_ref(), now),
        })
    }
}

/// The 2×2 grid of windows needs at least this inner width and height: the two header rows and two rows of windows,
/// each a border pair around two summary rows. A smaller panel gets one row per window.
pub(super) const GRID_MIN_WIDTH: u16 = 40;
pub(super) const GRID_MIN_HEIGHT: u16 = 10;

/// Where the overview puts its parts inside the panel: the header rows on top and the four windows in the order of
/// their numbers, as a 2×2 `grid` or as one row each. A part that does not fit is an empty rectangle. Drawn and
/// hit-tested through this one function, so a click lands on what the last frame showed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Plan {
    pub(super) header: Rect,
    pub(super) windows: [Rect; 4],
    pub(super) grid: bool,
}

/// Rows of the header: who and with what, then in which state.
const HEADER_ROWS: u16 = 2;

/// Grid: the header's two rows, then two rows of two windows sharing what is left (the lower row takes the odd row, the
/// right column the odd cell) with one blank cell between the columns. Compact: one row per window, and as many header
/// rows as are left over (a panel of five rows or fewer gives its header up before any window).
pub(super) fn plan(inner: Rect) -> Plan {
    let Rect { x, y, width, height } = inner;
    if width >= GRID_MIN_WIDTH && height >= GRID_MIN_HEIGHT {
        let (top, rows) = (y + HEADER_ROWS, height - HEADER_ROWS);
        let (upper, left) = (rows / 2, (width - 1) / 2);
        let right = width - 1 - left;
        let cell = |col: bool, row: bool| Rect::new(if col { x + left + 1 } else { x }, if row { top + upper } else { top }, if col { right } else { left }, if row { rows - upper } else { upper });
        return Plan { header: Rect::new(x, y, width, HEADER_ROWS), windows: [cell(false, false), cell(true, false), cell(false, true), cell(true, true)], grid: true };
    }
    let rows = height.min(4);
    let head = (height - rows).min(HEADER_ROWS);
    let mut windows = [Rect::new(x, y, 0, 0); 4];
    for (i, window) in windows.iter_mut().enumerate().take(usize::from(rows)) {
        *window = Rect::new(x, y + head + i as u16, width, 1);
    }
    Plan { header: Rect::new(x, y, width, head), windows, grid: false }
}

/// The inside of the «Detalle» block that sits at `panel`.
pub(super) fn inner(panel: Rect) -> Rect {
    theme::block("Detalle").inner(panel)
}

fn title(pane: Pane) -> &'static str {
    match pane {
        Pane::Subagents => "Subagentes",
        Pane::Activity => "Actividad",
        Pane::Files => "Archivos",
        Pane::Message => "Mensaje",
    }
}

/// The key that opens a window, drawn on it.
fn number(pane: Pane) -> &'static str {
    match pane {
        Pane::Subagents => "1",
        Pane::Activity => "2",
        Pane::Files => "3",
        Pane::Message => "4",
    }
}

fn text(text: impl Into<String>) -> Span<'static> {
    Span::styled(text.into(), Style::new().fg(theme::TEXT))
}

fn muted(text: impl Into<String>) -> Span<'static> {
    Span::styled(text.into(), Style::new().fg(theme::MUTED))
}

fn quiet(text: impl Into<String>) -> Span<'static> {
    Span::styled(text.into(), Style::new().fg(theme::NEUTRAL))
}

/// The dot between the parts of one row.
fn dot() -> Span<'static> {
    muted(" · ")
}

/// `spans` as one row of at most `width` cells: what does not fit is cut and the row ends in «…».
fn fit(spans: Vec<Span<'static>>, width: usize) -> Line<'static> {
    if spans.iter().map(Span::width).sum::<usize>() <= width {
        return Line::from(spans);
    }
    let room = width.saturating_sub(1);
    let (mut out, mut used) = (Vec::new(), 0);
    for span in spans {
        if used + span.width() <= room {
            used += span.width();
            out.push(span);
            continue;
        }
        let mut kept = String::new();
        for c in span.content.chars() {
            if used + last::cells(c) > room {
                break;
            }
            used += last::cells(c);
            kept.push(c);
        }
        if !kept.is_empty() {
            out.push(Span::styled(kept, span.style));
        }
        break;
    }
    if width > 0 {
        out.push(muted("…"));
    }
    Line::from(out)
}

/// `left` and, against the right edge, `right`: the left part is cut to leave the right one whole, with a blank between.
/// When the right part alone does not fit, only the left one is drawn.
fn spread(left: Vec<Span<'static>>, right: Vec<Span<'static>>, width: usize) -> Line<'static> {
    let tail: usize = right.iter().map(Span::width).sum();
    if tail == 0 || tail + 2 > width {
        return fit(left, width);
    }
    let mut line = fit(left, width - tail - 1);
    let gap = width - tail - line.width();
    line.spans.push(Span::raw(" ".repeat(gap)));
    line.spans.extend(right);
    line
}

/// The two header rows: the agent with its mascot in its brand colour, its model and its effort when reported; then its
/// state (glyph and colour of `theme::state_glyph`), the age of its last activity and whether the observation is live.
fn header(model: &Model, width: usize) -> Vec<Line<'static>> {
    let mut who = vec![Span::styled(format!("{} {}", model.who.icon, model.name), Style::new().fg(model.who.color).add_modifier(Modifier::BOLD)), dot()];
    who.push(match &model.model {
        Some(name) => text(name.clone()),
        None => muted(format!("modelo {NO_READING}")),
    });
    if let Some(effort) = &model.effort {
        who.extend([dot(), muted(format!("esfuerzo {effort}"))]);
    }
    let (glyph, colour) = theme::state_glyph(model.state);
    let live = if model.live { Span::styled("● vivo", Style::new().fg(theme::EMERALD)) } else { Span::styled("no en vivo", Style::new().fg(theme::AMBER)) };
    let state = |age: String| vec![Span::styled(format!("{glyph} {}", radar::state_word(model.state)), Style::new().fg(colour)), dot(), muted(age), dot(), live.clone()];
    // A row too wide for the panel drops the word «hace» before it loses the live flag at its end.
    let full = state(format!("hace {}", model.age));
    let state = if full.iter().map(Span::width).sum::<usize>() > width { state(model.age.clone()) } else { full };
    vec![fit(who, width), fit(state, width)]
}

/// How a window looks from outside: the accent of what is live in it, and whether it has nothing to show.
#[derive(Clone, Copy)]
struct Look {
    accent: Option<Color>,
    empty: bool,
}

/// Subagentes is ruby when one failed (it needs a look) and cyan while one runs; Actividad is cyan while a tool is open.
fn look(model: &Model, pane: Pane) -> Look {
    let any = |state: SubState| model.subs.iter().any(|s| s.state == state);
    match pane {
        Pane::Subagents => Look { accent: if any(SubState::Failed) { Some(theme::RUBY) } else if any(SubState::Running) { Some(theme::CYAN) } else { None }, empty: model.subs.is_empty() },
        Pane::Activity => Look { accent: (!model.open.is_empty()).then_some(theme::CYAN), empty: model.open.is_empty() && finished(model).next().is_none() },
        Pane::Files => Look { accent: None, empty: model.files.is_empty() },
        Pane::Message => Look { accent: None, empty: model.message.placeholder },
    }
}

/// The name of a window: its accent while something is live, quiet at rest, muted when empty.
fn name_style(look: Look) -> Style {
    Style::new().fg(if look.empty { theme::MUTED } else { look.accent.unwrap_or(theme::NEUTRAL) }).add_modifier(Modifier::BOLD)
}

/// The number of a window as a key cap, like the keys of every legend; the one of an empty window does not shine.
fn cap(pane: Pane, look: Look) -> Span<'static> {
    if look.empty { Span::styled(format!(" {} ", number(pane)), Style::new().fg(theme::NEUTRAL).bg(theme::PILL_BG)) } else { theme::key(number(pane)) }
}

/// A window of the grid: a rounded border in its accent (a dimmer one when empty) with its number and its name on top.
fn window_block(pane: Pane, look: Look) -> Block<'static> {
    let border = if look.empty { theme::mix(theme::CANVAS, theme::BORDER, 0.7) } else { look.accent.unwrap_or(theme::BORDER) };
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(border))
        .padding(Padding::horizontal(1))
        .title(Line::from(vec![cap(pane, look), Span::styled(format!(" {} ", title(pane)), name_style(look))]))
}

/// Glyph and colour of a sub-agent state.
fn sub_glyph(state: SubState) -> (&'static str, Color) {
    match state {
        SubState::Running => ("●", theme::EMERALD),
        SubState::Done => ("✓", theme::EMERALD),
        SubState::Failed => ("✕", theme::RUBY),
        SubState::Unobserved => ("○", theme::MUTED),
        SubState::Lost => ("◌", theme::AMBER),
    }
}

/// The word for `n` sub-agents in `state`.
fn sub_word(state: SubState, n: usize) -> &'static str {
    match (state, n == 1) {
        (SubState::Running, _) => "corriendo",
        (SubState::Done, true) => "terminado",
        (SubState::Done, false) => "terminados",
        (SubState::Failed, true) => "fallido",
        (SubState::Failed, false) => "fallidos",
        (SubState::Unobserved, _) => "sin resultado",
        (SubState::Lost, true) => "perdido",
        (SubState::Lost, false) => "perdidos",
    }
}

/// The states in the order they are counted.
const STATES: [SubState; 5] = [SubState::Running, SubState::Done, SubState::Failed, SubState::Unobserved, SubState::Lost];

fn count(subs: &[Sub], state: SubState) -> usize {
    subs.iter().filter(|s| s.state == state).count()
}

/// `● 2 corriendo`: the glyph and the number in the colour of the state, then its word when asked for.
fn counted(state: SubState, n: usize, word: bool) -> Vec<Span<'static>> {
    let (glyph, colour) = sub_glyph(state);
    let mut spans = vec![Span::styled(format!("{glyph} {n}"), Style::new().fg(colour))];
    if word {
        spans.push(text(format!(" {}", sub_word(state, n))));
    }
    spans
}

/// The states that have sub-agents, with how many.
fn stated(subs: &[Sub]) -> Vec<(SubState, usize)> {
    STATES.iter().map(|state| (*state, count(subs, *state))).filter(|(_, n)| *n > 0).collect()
}

/// A tool that is open: `⚙ Bash cargo test`. `short` names a file by its base name alone (a path is long for a summary).
fn tool_spans(tool: &Tool, short: bool) -> Vec<Span<'static>> {
    let detail = if short && crate::assistant::classify_file_tool(&tool.name).is_some() { last::named(&tool.detail).name } else { tool.detail.clone() };
    let mut spans = vec![Span::styled("⚙ ", Style::new().fg(theme::CYAN)), text(tool.name.clone())];
    if !detail.is_empty() {
        spans.push(quiet(format!(" {detail}")));
    }
    spans
}

/// What the tool reported for a command: its glyph, its colour and its words.
fn verdict(ok: Option<bool>) -> (&'static str, Color, &'static str) {
    match ok {
        Some(true) => ("✓", theme::EMERALD, "ok"),
        Some(false) => ("✕", theme::RUBY, "falló"),
        None => ("○", theme::MUTED, "sin resultado observado"),
    }
}

fn command_text(command: &Command) -> Span<'static> {
    match &command.text {
        Some(words) => text(words.clone()),
        None => muted("comando no capturado"),
    }
}

/// A finished command in a summary: `✓ cargo build`.
fn command_spans(command: &Command) -> Vec<Span<'static>> {
    let (glyph, colour, _) = verdict(command.ok);
    vec![Span::styled(format!("{glyph} "), Style::new().fg(colour)), command_text(command)]
}

/// The commands that ended, newest first (one that is still running is listed as an open tool).
fn finished(model: &Model) -> impl Iterator<Item = &Command> {
    model.commands.iter().rev().filter(|c| !c.running)
}

/// `+120 −80`: the added lines in emerald, the removed ones in ruby; nothing when the data carried neither.
fn delta_spans(file: &Modified) -> Vec<Span<'static>> {
    let added = file.added.map(|n| Span::styled(format!("+{n}"), Style::new().fg(theme::EMERALD)));
    let removed = file.removed.map(|n| Span::styled(format!("−{n}"), Style::new().fg(theme::RUBY)));
    match (added, removed) {
        (Some(added), Some(removed)) => vec![added, Span::raw(" "), removed],
        (added, removed) => added.into_iter().chain(removed).collect(),
    }
}

/// A file and, against the right edge, its `+/−`.
fn file_line(file: &Modified, width: usize) -> Line<'static> {
    spread(vec![text(file.name.clone())], delta_spans(file), width)
}

fn modified_count(n: usize) -> String {
    if n == 1 { "1 modificado".to_owned() } else { format!("{n} modificados") }
}

/// The last message as rows of `width` cells (S5): the Markdown look of AETHER's answers (`chat::markdown`: headings and
/// bullets by level, gold bold, cyan code chips, code slots) drawn flush on the panel's own canvas, so an agent's words
/// are read the way AETHER's are. A placeholder (no message yet, text not captured) is one muted sentence.
fn message_rows(message: &last::Shown, width: usize) -> Vec<Line<'static>> {
    if message.placeholder {
        return last::wrap(&message.body, width).into_iter().map(|row| Line::from(muted(row))).collect();
    }
    chat::markdown(&message.body, width, chat::Paper::flush(theme::CANVAS))
}

/// The summary a window of the grid shows in `width`×`height` cells (two or three rows in the smallest grid, more when
/// the panel is taller). An empty window says so, quietly.
fn summary(model: &Model, pane: Pane, width: usize, height: usize) -> Vec<Line<'static>> {
    match pane {
        // Counts by state, then the roles. When the counts would push the roles out, they share one row.
        Pane::Subagents if model.subs.is_empty() => vec![Line::from(muted("sin subagentes"))],
        Pane::Subagents => {
            let states = stated(&model.subs);
            let mut rows: Vec<Line<'static>> = if states.len() + 1 > height { vec![fit(brief(model, pane, width), width)] } else { states.iter().map(|(state, n)| fit(counted(*state, *n, true), width)).collect() };
            let mut roles: Vec<&str> = Vec::new();
            for sub in &model.subs {
                if !roles.contains(&sub.role.as_str()) {
                    roles.push(&sub.role);
                }
            }
            rows.push(fit(vec![quiet(roles.join(" · "))], width));
            rows
        }
        // The open tools (newest first), then the latest commands, then how many are open.
        Pane::Activity => {
            let items: Vec<Vec<Span<'static>>> = model.open.iter().rev().map(|tool| tool_spans(tool, true)).chain(finished(model).map(command_spans)).collect();
            if items.is_empty() {
                return vec![Line::from(muted("sin actividad"))];
            }
            let open = match model.open.len() {
                0 => "ninguna abierta ahora".to_owned(),
                1 => "1 abierta ahora".to_owned(),
                n => format!("{n} abiertas ahora"),
            };
            let mut rows: Vec<Line<'static>> = items.into_iter().take(height.saturating_sub(1).max(1)).map(|item| fit(item, width)).collect();
            rows.push(fit(vec![muted(open)], width));
            rows
        }
        // How many were modified, then the newest ones with their `+/−`.
        Pane::Files if model.files.is_empty() => vec![Line::from(muted("sin archivos"))],
        Pane::Files => std::iter::once(Line::from(quiet(modified_count(model.files.len())))).chain(model.files.iter().map(|file| file_line(file, width))).collect(),
        // Its age, then the end of the message.
        Pane::Message if model.message.placeholder => message_rows(&model.message, width),
        Pane::Message => {
            let body = message_rows(&model.message, width);
            let room = height.saturating_sub(1);
            std::iter::once(fit(vec![muted(model.message.head.clone())], width)).chain(body[body.len().saturating_sub(room)..].iter().cloned()).collect()
        }
    }
}

/// The one-row summary of a window in the compact layout, for `width` cells: `● 2 corriendo · ✓ 1`.
fn brief(model: &Model, pane: Pane, width: usize) -> Vec<Span<'static>> {
    match pane {
        Pane::Subagents if model.subs.is_empty() => vec![muted("sin subagentes")],
        // The first state carries its word; the others are their glyph and their number.
        Pane::Subagents => stated(&model.subs).into_iter().enumerate().flat_map(|(i, (state, n))| (i > 0).then(dot).into_iter().chain(counted(state, n, i == 0))).collect(),
        Pane::Activity => match (model.open.last(), finished(model).next()) {
            (Some(tool), _) => {
                let mut spans = tool_spans(tool, true);
                if model.open.len() > 1 {
                    spans.extend([dot(), muted(format!("{} abiertas", model.open.len()))]);
                }
                spans
            }
            (None, Some(command)) => command_spans(command),
            (None, None) => vec![muted("sin actividad")],
        },
        Pane::Files if model.files.is_empty() => vec![muted("sin archivos")],
        Pane::Files => vec![quiet(modified_count(model.files.len())), dot(), text(model.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(", "))],
        // Its age, then its last row with the format it has.
        Pane::Message if model.message.placeholder => vec![muted(model.message.body.clone())],
        Pane::Message => {
            let mut spans = vec![muted(model.message.head.clone()), dot()];
            let room = width.saturating_sub(spans.iter().map(Span::width).sum()).max(1);
            spans.extend(message_rows(&model.message, room).into_iter().rev().find(|row| row.width() > 0).map(|row| row.spans).unwrap_or_default());
            spans
        }
    }
}

/// Cells the name of a window takes in a compact row: the longest one, so the summaries start in one column.
const NAME_CELLS: usize = 10;

/// A window as one row (the compact layout): its number as a key cap, its name, its one-row summary.
fn compact_row(model: &Model, pane: Pane, look: Look, width: usize) -> Line<'static> {
    let mut spans = vec![cap(pane, look), Span::styled(format!(" {:<NAME_CELLS$}  ", title(pane)), name_style(look))];
    let used: usize = spans.iter().map(Span::width).sum();
    spans.extend(brief(model, pane, width.saturating_sub(used)));
    fit(spans, width)
}

/// Draws the panel of a selected session into `inner` (the inside of the «Detalle» block): the header rows and the four
/// windows, where `plan` puts them.
pub(super) fn render(frame: &mut Frame, inner: Rect, model: &Model) {
    let plan = plan(inner);
    let head: Vec<Line<'static>> = header(model, usize::from(inner.width)).into_iter().take(usize::from(plan.header.height)).collect();
    frame.render_widget(Paragraph::new(head), plan.header);
    for (pane, area) in Pane::WINDOWS.into_iter().zip(plan.windows) {
        if area.height == 0 {
            continue;
        }
        let look = look(model, pane);
        if plan.grid {
            let block = window_block(pane, look);
            let inside = block.inner(area);
            frame.render_widget(block, area);
            frame.render_widget(Paragraph::new(summary(model, pane, usize::from(inside.width), usize::from(inside.height))), inside);
        } else {
            frame.render_widget(Paragraph::new(compact_row(model, pane, look, usize::from(area.width))), area);
        }
    }
}
