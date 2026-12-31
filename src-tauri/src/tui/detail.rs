//! The «Detalle» panel of a selected session (detail windows; S1–S5): a header (the session's mascot beside it when
//! there is room) and four small windows (Subagentes, Actividad, Archivos, Mensaje) that open over the whole panel, with
//! the «Sesión» sheet behind the header. The overview follows the calm rule (tui-constelacion S1, S5): a state is said
//! in words, never with a glyph of its own, and only what needs a look carries colour.
//!
//! `Model` is what the panel shows of one session, built once per board rebuild from data the terminal already holds: the
//! row of `assistant::session_rows`, the mirrored events and the engine's own reading of them (`aether::agents::observed`,
//! the typed twin of `agent_status`). State, task and «ahora» of a sub-agent are the engine's, so the terminal and AETHER
//! never disagree about one; only the words are the panel's. Nothing is read, asked or invented here: a value that was
//! not observed is a fixed quiet text. Every text is cleaned before it is kept (`radar::clean` here, `assistant::clean`
//! and its redaction in the engine, `last::sanitize` for paths), and every age is kept as its words, so two models are
//! equal exactly when they draw the same panel.
use super::chat;
use super::commands;
use super::keys::{Dir, Pane, Win};
use super::last::{self, Modified};
use super::radar::{self, Coverage};
use super::sprite;
use super::theme;
use crate::aether::agents;
use crate::assistant::SessionRow;
use crate::model::AgentEvent;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Paragraph};
use ratatui::Frame;
use std::ops::Range;

pub(super) mod coordinator;

#[cfg(test)]
pub(in crate::tui) mod tests; // its sample fleet is shared with the mouse and loop tests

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

/// A shell command and what its tool reported. The terminal has no exit codes (they live in the observer's digest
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
    /// Raw internal session/actor key for matching against radar rows; never rendered.
    pub(super) key: String,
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
    pub(super) activity: Vec<String>,
    pub(super) messages: Vec<last::Shown>,
    pub(super) subs: Vec<Sub>,
}

/// What the panel shows of the selected session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Model {
    pub(super) who: theme::Identity,
    pub(super) name: String,
    /// Both sizes keep the same identity, without interpreting a display label as an agent key.
    pub(super) mascot: Vec<Line<'static>>,
    miniature: [Vec<Span<'static>>; 2],
    /// The project it works in, in the words of the «proyecto» fact of `radar::detail`.
    pub(super) project: String,
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    /// The `session_rows` state (its glyph is `theme::state_glyph`, its word `radar::state_word`).
    pub(super) state: &'static str,
    /// The age of its last activity.
    pub(super) age: String,
    /// Whether the mirror vouches for what is shown.
    pub(super) live: bool,
    /// False when only host process facts are available, not an agent activity reading.
    pub(super) telemetry: bool,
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
    /// The last prompt it received (`last::find_prompt`), closing the «Sesión» sheet. `None` without an observation of
    /// the agent (a hosted terminal known only by its process facts).
    pub(super) prompt: Option<last::Shown>,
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
            key: seen.key.clone(),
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
            activity: seen.activity.iter().map(|a| {
                let phase = if a.ended { match a.ok { Some(true) => "fin: ok", Some(false) => "fin: falló", None => "fin: resultado no observado" } } else { "inicio" };
                format!("{} · {} · {} {}", radar::local(a.ts, offset_min), phase,
                    radar::clean(&a.tool, FIELD), a.detail.as_deref().map(|s| radar::clean(s, 160)).unwrap_or_else(|| "detalle no capturado".into()))
            }).collect(),
            messages: seen.messages.iter().map(|m| last::shown(Some(&last::Last {
                ts: m.ts, actor: None, text: m.text.as_deref().map(last::sanitize),
            }), now)).collect(),
            subs: seen.subagents.iter().map(|s| Sub::of(s, now, offset_min)).collect(),
        }
    }
}

impl Model {
    /// A complete detail layout without claiming that process facts are agent telemetry.
    pub(super) fn hosted(s: &crate::terminal::protocol::SessionInfo, current: bool, facts: Vec<String>) -> Self {
        let (agent, cwd) = radar::host_agent(s);
        let cloud = radar::cloud_host(s);
        let portrait = sprite::portrait(agent, None, cloud);
        Self {
            who: portrait.who,
            name: radar::clean(if cloud.is_some() { &s.title } else { agent }, FIELD),
            mascot: portrait.lines(),
            miniature: portrait.miniature(),
            project: radar::clean(cwd, 240),
            model: None, effort: None,
            state: if !current { "host-stale" } else if s.alive { "host-alive" } else { "host-exited" },
            age: NO_READING.into(), live: current, telemetry: false, facts,
            subs: Vec::new(), open: Vec::new(), commands: Vec::new(), files: Vec::new(),
            message: last::Shown { head: String::new(), body: "sin observación".into(), placeholder: true },
            prompt: None,
        }
    }

    /// The model of session `id`; `None` when it is not in `rows` (`assistant::session_rows` of `events`).
    pub(super) fn build(events: &[AgentEvent], rows: &[SessionRow], id: &str, now: u64, coverage: Coverage, offset_min: i32) -> Option<Self> {
        let row = rows.iter().find(|r| r.id == id)?;
        let seen = agents::observed(events, rows, id, now)?;
        let facts = radar::detail(rows, id, now, coverage, offset_min)?;
        let summary = last::session_summary(events, id);
        let cloud = radar::cloud_session(row);
        let source = row.source.as_deref();
        let portrait = sprite::portrait(&row.agent, source, cloud.as_ref().map(|(profile, _)| *profile));
        let name = cloud.as_ref().map_or_else(|| theme::display_name(&row.agent, source), |(_, label)| label.as_str());
        Some(Model {
            who: portrait.who,
            name: radar::clean(name, FIELD),
            mascot: portrait.lines(),
            miniature: portrait.miniature(),
            project: facts.iter().find_map(|fact| fact.strip_prefix("proyecto: ")).unwrap_or_default().to_owned(),
            model: row.model.as_deref().and_then(field),
            effort: row.effort.as_deref().and_then(field),
            state: row.state,
            age: radar::age_text(now.saturating_sub(row.last_ts)),
            live: coverage == Coverage::Live,
            telemetry: true,
            facts: facts.into_iter().filter(|fact| !fact.starts_with("agente: ") && !fact.starts_with("modelo: "))
                .chain(coverage_fact(&row.agent, row.source.as_deref())).collect(),
            subs: seen.subagents.iter().map(|s| Sub::of(s, now, offset_min)).collect(),
            open: seen.open.iter().map(tool).collect(),
            commands: commands(&seen.commands),
            files: summary.files,
            // Looked up for the selected session alone, here where the board already rebuilds on change.
            message: last::shown(summary.message.as_ref(), now),
            prompt: Some(last::shown_prompt(summary.prompt.as_ref(), now)),
        })
    }
}

/// Only the role labels of `id`'s sub-agents (`sub.key -> role`), without building the parent's full `Model`,
/// `radar::detail`, mascot, modified files, last message, or last prompt.
pub(super) fn subagent_roles(events: &[AgentEvent], rows: &[SessionRow], id: &str, now: u64) -> Option<std::collections::HashMap<String, String>> {
    fn collect(subs: &[agents::SubAgent], roles: &mut std::collections::HashMap<String, String>) {
        for seen in subs {
            let role = seen.role.as_deref().and_then(field).unwrap_or_else(|| NO_ROLE.to_owned());
            roles.insert(seen.key.clone(), role);
            collect(&seen.subagents, roles);
        }
    }
    let seen = agents::observed(events, rows, id, now)?;
    let mut roles = std::collections::HashMap::new();
    collect(&seen.subagents, &mut roles);
    Some(roles)
}

/// What is observed live for the harness of the session, from the capabilities table; nothing for an agent without a row.
fn coverage_fact(agent: &str, source: Option<&str>) -> Option<String> {
    crate::adapters::capabilities::for_agent_name(agent, source).map(|c| c.short())
}

/// The 2×2 grid of windows needs at least this inner width and height: the two header rows, a blank one, and two rows of
/// windows with a blank row between them, each a title row over two summary rows. A smaller panel gets one row per window.
pub(super) const GRID_MIN_WIDTH: u16 = 40;
pub(super) const GRID_MIN_HEIGHT: u16 = 10;
/// From this inner width and height on, the header of the grid takes the four rows of the mascot: every window still
/// has its title and two rows, and the words beside the mascot 34 cells.
pub(super) const MASCOT_MIN_WIDTH: u16 = 48;
pub(super) const MASCOT_MIN_HEIGHT: u16 = 12;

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
/// Rows of the header that carries the mascot: the sprite's own (those two, then the project and the key of the sheet).
const MASCOT_ROWS: u16 = sprite::ROWS;
/// Cells the mascot takes at the left of its header: the sprite and two blank ones.
const MASCOT_CELLS: u16 = sprite::COLS as u16 + 2;
/// Blank cells between the two columns of windows.
const COLUMN_GAP: u16 = 3;

/// Grid: the header (two rows, or the mascot's four when the panel has room for it), a blank row, then two rows of two
/// windows sharing what is left (the lower row takes the odd row, the right column the odd cell), with three blank cells
/// between the columns and a blank row between the rows. Compact: one row per window, and as many header rows as are
/// left over (a panel of five rows or fewer gives its header up before any window).
pub(super) fn plan(inner: Rect) -> Plan {
    let Rect { x, y, width, height } = inner;
    if width >= GRID_MIN_WIDTH && height >= GRID_MIN_HEIGHT {
        let head = if width >= MASCOT_MIN_WIDTH && height >= MASCOT_MIN_HEIGHT { MASCOT_ROWS } else { HEADER_ROWS };
        // Two rows are nobody's: the one under the header and the one between the windows.
        let (top, rows) = (y + head + 1, height - head - 2);
        let (upper, left) = (rows / 2, (width - COLUMN_GAP) / 2);
        let right = width - COLUMN_GAP - left;
        let cell = |col: bool, row: bool| Rect::new(if col { x + left + COLUMN_GAP } else { x }, if row { top + upper + 1 } else { top }, if col { right } else { left }, if row { rows - upper } else { upper });
        return Plan { header: Rect::new(x, y, width, head), windows: [cell(false, false), cell(true, false), cell(false, true), cell(true, true)], grid: true };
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
        Pane::Session => "Sesión",
        Pane::Subagents => "Subagentes",
        Pane::Activity => "Actividad",
        Pane::Files => "Archivos",
        Pane::Message => "Mensaje",
    }
}

/// The key that opens a window, drawn on it.
fn number(pane: Pane) -> &'static str {
    match pane {
        Pane::Session => "0",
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

/// Cells a message is drawn in to get its last line whole, for the one-row summary (prose is never laid out wider).
const LINE_CELLS: usize = 100;

/// `spans` as a run of at most `width` cells that keeps its end: the blanks at its end go (a code row is padded to its
/// slot), and what does not fit is cut from the start, which then reads «…» before a word.
fn fit_tail(mut spans: Vec<Span<'static>>, width: usize) -> Vec<Span<'static>> {
    while let Some(last) = spans.last_mut() {
        let kept = last.content.trim_end().to_owned();
        if !kept.is_empty() {
            last.content = kept.into();
            break;
        }
        spans.pop();
    }
    if spans.iter().map(Span::width).sum::<usize>() <= width {
        return spans;
    }
    let room = width.saturating_sub(1);
    let (mut tail, mut used) = (Vec::new(), 0);
    for span in spans.into_iter().rev() {
        if used + span.width() <= room {
            used += span.width();
            tail.push(span);
            continue;
        }
        let mut kept: Vec<char> = Vec::new();
        for c in span.content.chars().rev() {
            if used + last::cells(c) > room {
                break;
            }
            used += last::cells(c);
            kept.push(c);
        }
        if !kept.is_empty() {
            tail.push(Span::styled(kept.into_iter().rev().collect::<String>(), span.style));
        }
        break;
    }
    tail.reverse();
    if let Some(first) = tail.first_mut() {
        first.content = first.content.trim_start().to_owned().into();
    }
    if width > 0 {
        tail.insert(0, muted("…"));
    }
    tail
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

/// The rail preview, below its rule. Give the state the full width and keep the age
/// with the name, never past the end of a long state like «ejecutando herramienta».
pub(super) fn peek_header(model: &Model, width: usize, height: usize) -> Vec<Line<'static>> {
    let brand = Style::new().fg(model.who.color).add_modifier(Modifier::BOLD);
    let name = Span::styled(format!("{} {}", model.who.icon, model.name), brand);
    let age = muted(model.age.clone());
    let state = Span::styled(radar::state_word(model.state), Style::new().fg(theme::state_glyph(model.state).1));
    let mut facts = vec![fit(vec![state], width)];
    let project = quiet(model.project.clone());
    match model.model.clone().map(muted) {
        Some(label) if !model.project.is_empty() && project.width() + dot().width() + label.width() <= width => {
            facts.push(Line::from(vec![project, dot(), label]));
        }
        label => {
            if !model.project.is_empty() { facts.push(fit(vec![project], width)); }
            if let Some(label) = label { facts.push(fit(vec![label], width)); }
        }
    }

    // Opening a branch takes rows from the preview. Drop the blank lines before
    // dropping the portrait; keep the facts even when only text fits.
    let label_width = name.width().max(age.width());
    let beside = sprite::COLS + 1 + label_width <= width;
    let needed = model.mascot.len() + usize::from(!beside) + facts.len();
    let portrait = width >= sprite::COLS && height >= needed;
    let mut lines = Vec::new();
    if portrait {
        if height > needed + 1 { lines.push(Line::raw("")); }
        for (i, mut row) in model.mascot.iter().cloned().enumerate() {
            if beside && (1..=2).contains(&i) {
                row.spans.push(Span::raw(" "));
                row.spans.push(if i == 1 { name.clone() } else { age.clone() });
            }
            lines.push(row);
        }
        if height > needed { lines.push(Line::raw("")); }
        if !beside { lines.push(spread(vec![name], vec![age], width)); }
    } else if height >= facts.len() + 2 && sprite::MINI_COLS + 1 + label_width <= width {
        let [mut head, mut feet] = model.miniature.clone();
        head.extend([Span::raw(" "), name]);
        feet.extend([Span::raw(" "), age]);
        lines.extend([Line::from(head), Line::from(feet)]);
    } else {
        lines.push(spread(vec![name], vec![age], width));
    }
    lines.extend(facts);
    lines
}

/// The first of `rows` that fits `width` cells, else the last one cut to it: a row gives up its least important part
/// before any of it is cut.
fn widest(rows: Vec<Vec<Span<'static>>>, width: usize) -> Line<'static> {
    let fits = |row: &Vec<Span<'static>>| row.iter().map(Span::width).sum::<usize>() <= width;
    let at = rows.iter().position(fits).unwrap_or(rows.len().saturating_sub(1));
    fit(rows.into_iter().nth(at).unwrap_or_default(), width)
}

/// The two header rows: the agent with its icon in its brand colour, its model and its effort when reported; then its
/// state, said once as its word in the colour of `theme::state_glyph` (no glyph: tui-constelacion S1), and the age of its
/// last activity. A live mirror adds nothing; one that is not says «no en vivo» at the end. A narrow panel drops the
/// effort from the first row, and from the second the word «hace», then the age: who it is, its state and that warning
/// stay whole.
fn header(model: &Model, width: usize) -> Vec<Line<'static>> {
    let mut who = vec![Span::styled(format!("{} {}", model.who.icon, model.name), Style::new().fg(model.who.color).add_modifier(Modifier::BOLD)), dot()];
    who.push(match &model.model {
        Some(name) => text(name.clone()),
        None => muted(format!("modelo {NO_READING}")),
    });
    let with_effort = model.effort.as_ref().map(|effort| who.iter().cloned().chain([dot(), muted(format!("esfuerzo {effort}"))]).collect::<Vec<_>>());
    let (_, colour) = theme::state_glyph(model.state);
    let blocked = matches!(model.state, "waiting-permission" | "waiting-answer" | "error");
    let state = |age: Option<String>| {
        let style = if blocked {
            Style::new().fg(theme::NEUTRAL).bg(theme::tint(colour)).add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(colour).add_modifier(Modifier::BOLD)
        };
        let mut row = vec![Span::styled(radar::state_word(model.state), style)];
        row.extend(age.into_iter().flat_map(|age| [dot(), muted(age)]));
        if !model.live {
            row.extend([dot(), Span::styled("no en vivo", Style::new().fg(theme::AMBER))]);
        }
        row
    };
    vec![widest(with_effort.into_iter().chain([who]).collect(), width), widest(vec![state(Some(format!("hace {}", model.age))), state(Some(model.age.clone())), state(None)], width)]
}

/// The two rows under those in the header that carries the mascot: the project with how many sub-agents the session has
/// (only when it has any), and the key that opens the «Sesión» sheet.
fn header_more(model: &Model, width: usize) -> [Line<'static>; 2] {
    // Keep the hosted reference and local alias visible, as in the former process-only panel.
    // Its cwd remains in the session sheet; no observed session header changes.
    let label = if model.telemetry { model.project.as_str() }
        else { model.facts.first().map(String::as_str).unwrap_or(&model.project) };
    let mut project = vec![muted(label.to_owned())];
    match model.subs.len() {
        0 => {}
        1 => project.extend([dot(), muted("1 subagente")]),
        n => project.extend([dot(), muted(format!("{n} subagentes"))]),
    }
    [fit(project, width), fit(vec![theme::key(number(Pane::Session)), muted(" ficha de la sesión")], width)]
}

/// How a window looks from outside: whether something in it needs a look, and whether it has nothing to show.
#[derive(Clone, Copy)]
struct Look {
    alert: bool,
    empty: bool,
}

/// Only Subagentes can need a look: when one of them failed. Something running marks no window (tui-constelacion S1).
fn look(model: &Model, pane: Pane) -> Look {
    match pane {
        Pane::Subagents => Look { alert: model.subs.iter().any(|s| s.state == SubState::Failed), empty: model.subs.is_empty() },
        Pane::Activity => Look { alert: false, empty: model.open.is_empty() && finished(model).next().is_none() },
        Pane::Files => Look { alert: false, empty: model.files.is_empty() },
        Pane::Message => Look { alert: false, empty: model.message.placeholder },
        // The sheet behind the header is not a window of the overview.
        Pane::Session => Look { alert: false, empty: false },
    }
}

/// The name of a window: ruby when it needs a look, quiet otherwise, muted when empty.
fn name_style(look: Look) -> Style {
    Style::new().fg(if look.alert { theme::RUBY } else if look.empty { theme::MUTED } else { theme::NEUTRAL }).add_modifier(Modifier::BOLD)
}

/// The number of a window as a key cap, like the keys of every legend; the one of an empty window does not shine.
fn cap(pane: Pane, look: Look) -> Span<'static> {
    if look.empty { Span::styled(format!(" {} ", number(pane)), Style::new().fg(theme::NEUTRAL).bg(theme::PILL_BG)) } else { theme::key(number(pane)) }
}

/// The first row of a window of the grid, `width` cells: its number, its name and a hairline to the end of the cell. The
/// first of `tails` that fits (the age of the message, then a shorter wording of it) ends the row after the hairline,
/// which keeps one cell; when none fits the hairline runs to the end.
fn title_row(pane: Pane, look: Look, tails: &[String], width: usize) -> Line<'static> {
    let mut spans = vec![cap(pane, look), Span::styled(format!(" {} ", title(pane)), name_style(look))];
    let used: usize = spans.iter().map(Span::width).sum();
    let tail = tails.iter().map(|tail| muted(tail.clone())).find(|tail| used + 2 + tail.width() <= width);
    let taken = tail.as_ref().map_or(0, |tail| tail.width() + 1);
    spans.push(Span::styled("─".repeat(width.saturating_sub(used + taken)), Style::new().fg(theme::BORDER)));
    spans.extend(tail.into_iter().flat_map(|tail| [Span::raw(" "), tail]));
    fit(spans, width)
}

/// What ends the title row of Mensaje: the age of the message as it is said, then without the word «hace». A
/// placeholder shows no age there, as it showed none in its summary.
fn message_tails(message: &last::Shown) -> Vec<String> {
    if message.placeholder || message.head.is_empty() {
        return Vec::new();
    }
    let short = message.head.rfind("hace ").map(|at| format!("{}{}", &message.head[..at], &message.head[at + "hace ".len()..]));
    std::iter::once(message.head.clone()).chain(short).collect()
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

/// `2 corriendo · 1 terminado`: every state that has sub-agents, as text. Only a failed count (ruby) and a lost one
/// (amber) carry colour.
fn counts(subs: &[Sub]) -> Vec<Span<'static>> {
    let colour = |state: SubState| match state {
        SubState::Failed => theme::RUBY,
        SubState::Lost => theme::AMBER,
        _ => theme::NEUTRAL,
    };
    stated(subs).into_iter().enumerate().flat_map(|(i, (state, n))| (i > 0).then(dot).into_iter().chain([Span::styled(format!("{n} {}", sub_word(state, n)), Style::new().fg(colour(state)))])).collect()
}

/// A sub-agent in the summary: its role, bright while it runs and dim otherwise, and against the right edge how it
/// ended (nothing for one that runs). Only a failure carries colour.
fn sub_line(sub: &Sub, width: usize) -> Line<'static> {
    let role = if sub.state == SubState::Running { text(sub.role.clone()) } else { muted(sub.role.clone()) };
    let fate = match sub.state {
        SubState::Running => Vec::new(),
        SubState::Done => vec![muted("terminó")],
        SubState::Failed => vec![failed()],
        SubState::Unobserved => vec![muted("sin resultado")],
        SubState::Lost => vec![muted("perdido")],
    };
    spread(vec![role], fate, width)
}

/// The word of something that failed, in a summary.
fn failed() -> Span<'static> {
    Span::styled("falló", Style::new().fg(theme::RUBY))
}

/// The word of a tool that is open, in a summary.
fn now() -> Span<'static> {
    Span::styled("ahora", Style::new().fg(theme::CYAN))
}

/// A tool that is open, in a summary: `Bash cargo test`, a file by its base name alone (a path is long for a summary).
fn tool_spans(tool: &Tool) -> Vec<Span<'static>> {
    let detail = tool_detail(tool, true);
    let mut spans = vec![text(tool.name.clone())];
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

/// A finished command in a summary: its text, dim (what is over is not what is read first).
fn command_brief(command: &Command) -> Span<'static> {
    muted(command.text.clone().unwrap_or_else(|| "comando no capturado".to_owned()))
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

/// Cached Markdown/wrapped layout for `message_rows` so steady frames do not re-parse Markdown on every draw.
fn cached_message_rows(message: &last::Shown, width: usize) -> std::rc::Rc<Vec<Line<'static>>> {
    struct Cached {
        placeholder: bool,
        width: usize,
        hash: u64,
        body: String,
        rows: std::rc::Rc<Vec<Line<'static>>>,
    }
    thread_local! {
        static MSG_CACHE: std::cell::RefCell<Vec<Cached>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let hash = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        message.placeholder.hash(&mut h);
        width.hash(&mut h);
        message.body.hash(&mut h);
        h.finish()
    };
    MSG_CACHE.with_borrow_mut(|cache| {
        if let Some(pos) = cache.iter().position(|c| c.hash == hash && c.width == width && c.placeholder == message.placeholder && c.body == message.body) {
            let found = std::rc::Rc::clone(&cache[pos].rows);
            if pos + 1 < cache.len() {
                let entry = cache.remove(pos);
                cache.push(entry);
            }
            return found;
        }
        let rows = if message.placeholder {
            last::wrap(&message.body, width).into_iter().map(|row| Line::from(muted(row))).collect()
        } else {
            let mut rows = chat::markdown(&message.body, width, chat::Paper::flush(theme::CANVAS));
            if let Some(last) = rows.iter_mut().rev().find(|row| row.spans.iter().any(|span| !span.content.trim().is_empty())) {
                // Don't spend any of the message's columns on a marker: it may end in code or a table.
                for span in &mut last.spans {
                    if span.style.fg == Some(theme::TEXT) {
                        span.style = span.style.fg(theme::CYAN).add_modifier(Modifier::BOLD);
                    }
                }
            }
            rows
        };
        let rows = std::rc::Rc::new(rows);
        if cache.len() >= 16 {
            cache.remove(0);
        }
        cache.push(Cached { placeholder: message.placeholder, width, hash, body: message.body.clone(), rows: std::rc::Rc::clone(&rows) });
        rows
    })
}

/// The last message as rows of `width` cells (S5): the Markdown look of AETHER's answers (`chat::markdown`: headings and
/// bullets by level, gold bold, cyan code chips, code slots) drawn flush on the panel's own canvas, so an agent's words
/// are read the way AETHER's are. A placeholder (no message yet, text not captured) is one muted sentence.
fn message_rows(message: &last::Shown, width: usize) -> Vec<Line<'static>> {
    (*cached_message_rows(message, width)).clone()
}

/// The summary a window of the grid shows under its title, in `width`×`height` cells (two or three rows in the smallest
/// grid, more when the panel is taller). No row carries a state glyph (tui-constelacion S1). An empty window says so,
/// quietly.
fn summary(model: &Model, pane: Pane, width: usize, height: usize) -> Vec<Line<'static>> {
    if !model.telemetry && pane != Pane::Session {
        return vec![Line::from(muted("sin observación"))];
    }
    match pane {
        // The counts by state on one row, then a row per sub-agent; when they do not all fit, the last row counts the rest.
        Pane::Subagents if model.subs.is_empty() => vec![Line::from(muted("sin subagentes"))],
        Pane::Subagents => {
            let room = height.saturating_sub(1);
            let shown = if model.subs.len() > room { room.saturating_sub(1) } else { model.subs.len() };
            // Counts that do not fit are not cut in the middle of a word: the row says how many there are, and the
            // rows under it say the fate of each.
            let total = quiet(if model.subs.len() == 1 { "1 subagente".to_owned() } else { format!("{} subagentes", model.subs.len()) });
            let mut rows = vec![widest(vec![counts(&model.subs), vec![total]], width)];
            rows.extend(model.subs.iter().take(shown).map(|sub| sub_line(sub, width)));
            if shown < model.subs.len() {
                rows.push(fit(vec![muted(format!("+{} más", model.subs.len() - shown))], width));
            }
            rows
        }
        // The open tools (newest first), each with «ahora» against the right edge; then the latest commands, a failed one
        // with «falló» there. Only when nothing is open does the last row say so.
        Pane::Activity => {
            let tools = model.open.iter().rev().map(|tool| spread(tool_spans(tool), vec![now()], width));
            let ran = finished(model).map(|command| spread(vec![command_brief(command)], (command.ok == Some(false)).then(failed).into_iter().collect(), width));
            let mut rows: Vec<Line<'static>> = tools.chain(ran).collect();
            if rows.is_empty() {
                return vec![Line::from(muted("sin actividad"))];
            }
            if model.open.is_empty() {
                rows.truncate(height.saturating_sub(1).max(1));
                rows.push(fit(vec![muted("ninguna abierta ahora")], width));
            }
            rows
        }
        // How many were modified, then the newest ones with their `+/−`.
        Pane::Files if model.files.is_empty() => vec![Line::from(muted("sin archivos"))],
        Pane::Files => std::iter::once(Line::from(quiet(modified_count(model.files.len())))).chain(model.files.iter().map(|file| file_line(file, width))).collect(),
        Pane::Session => Vec::new(),
        // The end of the message, alone: its age is on the title row (`message_tails`).
        Pane::Message if model.message.placeholder => message_rows(&model.message, width),
        Pane::Message => {
            let body = cached_message_rows(&model.message, width);
            body[body.len().saturating_sub(height)..].to_vec()
        }
    }
}

/// The one-row summary of a window in the compact layout, for `width` cells: `2 corriendo · 1 terminado`.
fn brief(model: &Model, pane: Pane, width: usize) -> Vec<Span<'static>> {
    if !model.telemetry && pane != Pane::Session {
        return vec![muted("sin observación")];
    }
    match pane {
        Pane::Subagents if model.subs.is_empty() => vec![muted("sin subagentes")],
        Pane::Subagents => counts(&model.subs),
        // The newest open tool, that it is open now and how many are; else the newest command, and whether it failed.
        Pane::Activity => match (model.open.last(), finished(model).next()) {
            (Some(tool), _) => {
                let mut spans = tool_spans(tool);
                spans.extend([dot(), now()]);
                if model.open.len() > 1 {
                    spans.extend([dot(), muted(format!("{} abiertas", model.open.len()))]);
                }
                spans
            }
            (None, Some(command)) => std::iter::once(command_brief(command)).chain((command.ok == Some(false)).then(|| [dot(), failed()]).into_iter().flatten()).collect(),
            (None, None) => vec![muted("sin actividad")],
        },
        Pane::Files if model.files.is_empty() => vec![muted("sin archivos")],
        Pane::Files => vec![quiet(modified_count(model.files.len())), dot(), text(model.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(", "))],
        // Its age, then its last row with the format it has.
        Pane::Session => Vec::new(),
        Pane::Message if model.message.placeholder => vec![muted(model.message.body.clone())],
        Pane::Message => {
            let mut spans = vec![muted(model.message.head.clone()), dot()];
            let room = width.saturating_sub(spans.iter().map(Span::width).sum()).max(1);
            // Its last line as one row (drawn wide, so it is the whole line), then its end when it does not fit.
            let body = cached_message_rows(&model.message, LINE_CELLS);
            let last = body.iter().rev().find(|row| row.spans.iter().any(|span| !span.content.trim().is_empty())).map(|row| row.spans.clone());
            spans.extend(fit_tail(last.unwrap_or_default(), room));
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

/// Where the user is inside the panel (S2–S4): which window is open, and where in it. Panel-local state: the board
/// keeps it and hands a copy to every frame, so a change of it is a change on screen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Nav {
    /// The open window; `None` is the overview.
    pub(super) pane: Option<Pane>,
    /// Subagentes: the sub-agent the cursor is on.
    pub(super) cursor: usize,
    /// Subagentes: the id of the sub-agent whose sheet is open.
    pub(super) sub: Option<String>,
    /// Rows scrolled: down from the top, except in Mensaje, which counts up from its end (0 is pinned to the newest words).
    pub(super) scroll: usize,
    /// «Riel · Órbita»: the overview is held on screen as the floating detail (`Win::Overview`), whatever session is
    /// selected, until `Win::Back` closes it. The classic panel is always on screen and does not read it.
    pub(super) overview: bool,
}

/// Rows a wheel notch scrolls in a window of text (the chat's own step).
const WHEEL_ROWS: usize = 3;

impl Nav {
    /// The Subagentes list itself is on screen (not the sheet of one of them): the keys move its cursor.
    fn in_list(&self) -> bool {
        self.pane == Some(Pane::Subagents) && self.sub.is_none()
    }

    /// Applies `win` to the windows of `model`, drawn in `width`×`height` cells (the inside of the panel); true when what
    /// is drawn changed. Opening a window starts it from its beginning; going back leaves the sheet of a sub-agent for
    /// its list (the cursor where it was), any other window for the overview, and a held overview (`Win::Overview`) for
    /// nothing on screen.
    pub(super) fn apply(&mut self, win: Win, model: &Model, width: usize, height: usize) -> bool {
        let before = self.clone();
        match win {
            Win::Open(pane) => {
                if self.pane != Some(pane) || self.sub.is_some() {
                    *self = Nav { pane: Some(pane), overview: self.overview, ..Nav::default() };
                }
            }
            Win::Overview => *self = Nav { overview: true, ..Nav::default() },
            // One level back: the sheet of a sub-agent, then its list, then the overview; from a held overview, out.
            Win::Back => {
                if self.sub.take().is_none() {
                    if self.pane.take().is_none() {
                        self.overview = false;
                    }
                    self.cursor = 0;
                }
                self.scroll = 0;
            }
            Win::Step(dir) => self.travel(dir, 1, model, width, height),
            Win::Wheel(dir) => self.travel(dir, if self.in_list() { 1 } else { WHEEL_ROWS }, model, width, height),
            Win::Page(dir) => {
                let room = usize::from(self.view(model, width, height).body.height);
                // A sub-agent takes two or three rows of the list; a page of text keeps one row of context.
                self.travel(dir, if self.in_list() { (room / 3).max(1) } else { room.saturating_sub(1).max(1) }, model, width, height);
            }
            Win::Enter => self.open_sub(self.cursor, model),
            Win::Sub(i) => self.open_sub(i, model),
        }
        *self != before
    }

    /// The sheet of sub-agent `i` of the list; nothing outside the list or for one that is not there.
    fn open_sub(&mut self, i: usize, model: &Model) {
        if let (true, Some(sub)) = (self.in_list(), model.subs.get(i)) {
            (self.cursor, self.sub, self.scroll) = (i, Some(sub.id.clone()), 0);
        }
    }

    /// Moves `rows` towards `dir`, clamped: the cursor of the list, or the scroll of any other window.
    fn travel(&mut self, dir: Dir, rows: usize, model: &Model, width: usize, height: usize) {
        if self.pane.is_none() {
            return;
        }
        if self.in_list() {
            let last = model.subs.len().saturating_sub(1);
            self.cursor = match dir {
                Dir::Up => self.cursor.saturating_sub(rows),
                Dir::Down => (self.cursor + rows).min(last),
            };
            return;
        }
        let view = self.view(model, width, height);
        let max = view.max_scroll();
        // Mensaje counts up from its end, so there «up» is the way the count grows.
        let grows = (dir == Dir::Down) != view.sheet.from_end;
        let at = self.scroll.min(max);
        self.scroll = if grows { (at + rows).min(max) } else { at.saturating_sub(rows) };
    }

    fn view(&self, model: &Model, width: usize, height: usize) -> Open {
        Open::of(model, self, Rect::new(0, 0, u16::try_from(width).unwrap_or(u16::MAX), u16::try_from(height).unwrap_or(u16::MAX)))
    }

    /// Another session was selected: the window stays open, its cursor and its scroll start again.
    pub(super) fn restart(&mut self) {
        (self.cursor, self.sub, self.scroll) = (0, None, 0);
    }

    /// Keeps the state inside what `model` has now: the cursor on a sub-agent that exists, no sheet of one that left.
    pub(super) fn reconcile(&mut self, model: &Model) {
        self.cursor = self.cursor.min(model.subs.len().saturating_sub(1));
        if self.sub.is_some() && self.opened(model).is_none() {
            (self.sub, self.scroll) = (None, 0);
        }
    }

    /// The sub-agent whose sheet is open. Ids are not unique (the engine masks a hash-like id, such as a UUID, with the
    /// same text for all of them), so the one at the list position it was opened from comes first, as long as it still
    /// has that id; if the list moved under it, the first one with its id.
    fn opened<'a>(&self, model: &'a Model) -> Option<&'a Sub> {
        let id = self.sub.as_ref()?;
        model.subs.get(self.cursor).filter(|s| &s.id == id).or_else(|| model.subs.iter().find(|s| &s.id == id))
    }
}

/// The title of a section inside an open window.
fn section(title: &'static str) -> Line<'static> {
    Line::from(Span::styled(title, Style::new().fg(theme::NEUTRAL).add_modifier(Modifier::BOLD)))
}

/// `spans` two cells in: a row under a section title.
fn indented(mut line: Line<'static>) -> Line<'static> {
    line.spans.insert(0, Span::raw("  "));
    line
}

/// A fact of the «Sesión» sheet, `label: value`, wrapped to `width`: the label muted, the value in the text colour (the
/// observation emerald while it is live, amber when it is not), its next rows two cells in.
/// The last prompt the agent received, closing the «Sesión» sheet (S4): a blank row, `último prompt: hace N min` like
/// any other fact, then the prompt itself, whole and indented, as plain text (it is the sender's words, not Markdown
/// to lay out). With no prompt observed the fact says so on its one row; text that was not captured says so under it.
fn prompt_rows(prompt: &last::Shown, width: usize) -> Vec<Line<'static>> {
    const LABEL: &str = "último prompt";
    let mut rows = vec![Line::default()];
    if prompt.head.is_empty() {
        rows.extend(fact_rows(&format!("{LABEL}: {}", prompt.body), width));
        return rows;
    }
    rows.extend(fact_rows(&format!("{LABEL}: {}", prompt.head), width));
    let body = last::wrap(&prompt.body, width.saturating_sub(2).max(1));
    rows.extend(body.into_iter().map(|row| indented(Line::from(if prompt.placeholder { muted(row) } else { text(row) }))));
    rows
}

fn fact_rows(fact: &str, width: usize) -> Vec<Line<'static>> {
    let Some((label, value)) = fact.split_once(": ") else { return last::wrap(fact, width).into_iter().map(|row| Line::from(muted(row))).collect() };
    let colour = match label {
        "observación" if value == "en vivo" => theme::EMERALD,
        "observación" => theme::AMBER,
        _ => theme::TEXT,
    };
    let value_span = |words: &str| Span::styled(words.to_owned(), Style::new().fg(colour));
    let Some(first) = last::wrap(fact, width).into_iter().next() else { return Vec::new() };
    let head = format!("{label}: ");
    let mut rows = vec![match first.strip_prefix(&head) {
        Some(words) => Line::from(vec![muted(head), value_span(words)]),
        None => Line::from(muted(first.clone())),
    }];
    // The first row is the start of the fact (a wrapped row drops nothing but a glyph wider than the panel).
    let rest = fact.get(first.len()..).unwrap_or("").trim_start();
    rows.extend(last::wrap(rest, width.saturating_sub(2).max(1)).into_iter().map(|row| indented(Line::from(value_span(&row)))));
    rows
}

/// The states of the list on top of it: running, done and failed are always said (a zero is a fact too), the other two
/// only when someone is in them. What does not fit a row of `width` goes to the next one.
fn counts_rows(subs: &[Sub], width: usize) -> Vec<Line<'static>> {
    let mut rows: Vec<Vec<Span<'static>>> = vec![Vec::new()];
    for state in STATES {
        let n = count(subs, state);
        if n == 0 && matches!(state, SubState::Unobserved | SubState::Lost) {
            continue;
        }
        let chunk = counted(state, n, true);
        let (used, more): (usize, usize) = (rows.last().map_or(0, |row| row.iter().map(Span::width).sum()), chunk.iter().map(Span::width).sum());
        if used > 0 && used + 3 + more > width {
            rows.push(Vec::new());
        } else if used > 0 {
            rows.last_mut().expect("never empty").push(Span::raw("   "));
        }
        rows.last_mut().expect("never empty").extend(chunk);
    }
    rows.into_iter().map(|row| fit(row, width)).collect()
}

/// The detail of an open tool: a file by its base name when `short`, else the detail as it is.
fn tool_detail(tool: &Tool, short: bool) -> String {
    if short && crate::assistant::classify_file_tool(&tool.name).is_some() { last::named(&tool.detail).name } else { tool.detail.clone() }
}

/// What a running sub-agent does now, the engine's fact worded for a narrow panel: `ahora: ejecutando <herramienta> ·
/// <detalle>` while it has a tool open, `ahora: sin herramienta abierta` otherwise. `quiet` is the colour of the
/// secondary words (the cursor row of the list is tinted, where the muted grey is too dim).
fn now_spans(sub: &Sub, short: bool, quiet: Color) -> Vec<Span<'static>> {
    let mut spans = vec![Span::styled("ahora: ", Style::new().fg(quiet))];
    match &sub.tool {
        Some(tool) => {
            spans.push(text(format!("ejecutando {}", tool.name)));
            let detail = tool_detail(tool, short);
            if !detail.is_empty() {
                spans.extend([Span::styled(" · ", Style::new().fg(quiet)), text(detail)]);
            }
        }
        None => spans.push(Span::styled("sin herramienta abierta", Style::new().fg(quiet))),
    }
    spans
}

/// The rows of one sub-agent in the list, `width` cells wide: who it is and how long (a running one's time against the
/// right edge, an ended one's fate beside its role), then its task, then, for a running one, what it does now. The one
/// under the cursor wears the `❯` and the selection tint on all its rows.
fn sub_rows(sub: &Sub, selected: bool, width: usize) -> Vec<Line<'static>> {
    let quiet = if selected { theme::NEUTRAL } else { theme::MUTED };
    let soft = |words: String| Span::styled(words, Style::new().fg(quiet));
    let (glyph, colour) = sub_glyph(sub.state);
    let gutter = if selected { Span::styled("❯ ", Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)) } else { Span::raw("  ") };
    let mut left = vec![gutter, Span::styled(format!("{glyph} "), Style::new().fg(colour)), Span::styled(sub.role.clone(), Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD))];
    let mut right = Vec::new();
    let fate = match sub.state {
        SubState::Running => {
            right.push(soft(sub.age.clone()));
            sub.model.clone()
        }
        SubState::Done => Some(format!("terminó hace {}", sub.age)),
        SubState::Failed => Some(format!("falló hace {}", sub.age)),
        SubState::Unobserved => Some(format!("sin resultado · hace {}", sub.age)),
        SubState::Lost => Some(format!("sin eventos hace {}", sub.age)),
    };
    if let Some(words) = fate {
        left.extend([soft(" · ".to_owned()), soft(words)]);
    }
    let task = match &sub.task {
        Some(task) => vec![Span::raw("    "), soft("tarea: ".to_owned()), text(task.clone())],
        None => vec![Span::raw("    "), soft("tarea no capturada".to_owned())],
    };
    let mut rows = vec![spread(left, right, width), fit(task, width)];
    if sub.state == SubState::Running {
        rows.push(fit(std::iter::once(Span::raw("    ")).chain(now_spans(sub, true, quiet)).collect(), width));
    }
    if selected {
        rows = rows.into_iter().map(|row| row.style(Style::new().bg(theme::SELECTED_BG))).collect();
    }
    rows
}

/// The state of a sub-agent in words, for its sheet: its colour, the state, and since when.
fn state_phrase(sub: &Sub) -> Vec<Span<'static>> {
    let (_, colour) = sub_glyph(sub.state);
    let (word, since) = match sub.state {
        SubState::Running => ("corriendo", sub.age.clone()),
        SubState::Done => ("terminado", format!("hace {}", sub.age)),
        SubState::Failed => ("fallido", format!("hace {}", sub.age)),
        SubState::Unobserved => ("terminó sin resultado observado", format!("hace {}", sub.age)),
        SubState::Lost => ("observación perdida", format!("sin eventos hace {}", sub.age)),
    };
    vec![Span::styled(word, Style::new().fg(colour)), dot(), muted(since)]
}

/// A finished command with what its tool reported against the right edge: `cargo build … ✓ ok`.
fn command_line(command: &Command, width: usize) -> Line<'static> {
    let (glyph, colour, word) = verdict(command.ok);
    spread(vec![command_text(command)], vec![Span::styled(format!("{glyph} {word}"), Style::new().fg(colour))], width)
}

/// The commands of a stream that ended, newest first, under their section; a fixed quiet row when there is none.
fn command_rows<'a>(commands: impl Iterator<Item = &'a Command>, width: usize) -> Vec<Line<'static>> {
    let rows: Vec<Line<'static>> = commands.map(|command| indented(command_line(command, width.saturating_sub(2)))).collect();
    if rows.is_empty() { vec![indented(Line::from(muted("sin comandos")))] } else { rows }
}

fn file_rows(files: &[Modified], width: usize) -> Vec<Line<'static>> {
    if files.is_empty() {
        return vec![indented(Line::from(muted("sin archivos")))];
    }
    files.iter().map(|file| indented(file_line(file, width.saturating_sub(2)))).collect()
}

/// The sheet of one sub-agent: role and model, state, what it does now, start and end, the whole task, its commands
/// with their result, the files it modified and its own sub-agents. What was not observed is said, quietly.
fn sub_sheet(sub: &Sub, width: usize) -> Vec<Line<'static>> {
    let (glyph, colour) = sub_glyph(sub.state);
    let model = match &sub.model {
        Some(name) => text(name.clone()),
        None => muted(format!("modelo {NO_READING}")),
    };
    let mut rows = vec![
        fit(vec![Span::styled(format!("{glyph} "), Style::new().fg(colour)), Span::styled(sub.role.clone(), Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD)), dot(), model], width),
        fit(state_phrase(sub), width),
    ];
    if sub.state == SubState::Running {
        rows.push(fit(now_spans(sub, false, theme::MUTED), width));
    }
    let clock = |label: &str, at: Option<&String>| {
        let value = at.map_or_else(|| muted(NO_READING), |at| text(at.clone()));
        fit(vec![muted(format!("{label}: ")), value], width)
    };
    rows.push(clock("inicio", sub.started.as_ref()));
    if sub.ended.is_some() {
        rows.push(clock("fin", sub.ended.as_ref()));
    }
    rows.extend([Line::default(), section("tarea")]);
    match &sub.task {
        Some(task) => rows.extend(last::wrap(task, width.saturating_sub(2).max(1)).into_iter().map(|row| indented(Line::from(text(row))))),
        None => rows.push(indented(Line::from(muted("tarea no capturada")))),
    }
    let prose = |value: &str| -> Vec<Line<'static>> {
        last::wrap(value, width.saturating_sub(2).max(1)).into_iter().map(|s| indented(Line::from(text(s)))).collect()
    };
    rows.extend([Line::default(), section("comandos")]);
    rows.extend(command_rows(sub.commands.iter().rev().filter(|c| !c.running), width));
    rows.extend([Line::default(), section("archivos")]);
    if sub.files.is_empty() { rows.extend(prose("sin archivos observados")); }
    else { rows.extend(file_rows(&sub.files, width)); }
    rows.extend([Line::default(), section("subagentes")]);
    if sub.subs.is_empty() {
        rows.push(indented(Line::from(muted("sin subagentes"))));
    }
    for nested in &sub.subs {
        let (glyph, colour) = sub_glyph(nested.state);
        let mut spans = vec![Span::styled(format!("{glyph} "), Style::new().fg(colour)), text(nested.role.clone()), dot()];
        spans.extend(state_phrase(nested));
        rows.push(indented(fit(spans, width.saturating_sub(2))));
    }
    rows.extend([Line::default(), section("actividad observada")]);
    if sub.activity.is_empty() { rows.extend(prose("sin actividad observada")); }
    for activity in sub.activity.iter().rev() { rows.extend(prose(activity)); }
    rows.extend([Line::default(), section("mensajes")]);
    if sub.messages.is_empty() { rows.extend(prose("sin mensajes observados")); }
    for message in sub.messages.iter().rev() {
        rows.push(fit(vec![muted(message.head.clone())], width));
        rows.extend(message_rows(message, width.saturating_sub(2).max(1)).into_iter().map(indented));
    }
    rows.into_iter().map(|line| fit(line.spans, width)).collect()
}

/// An open tool with its whole detail, wrapped under its glyph: nothing of a long command or path is lost.
fn tool_rows(tool: &Tool, width: usize) -> Vec<Line<'static>> {
    let words = format!("{} {}", tool.name, tool.detail);
    last::wrap(words.trim_end(), width.saturating_sub(2).max(1))
        .into_iter()
        .enumerate()
        .map(|(i, row)| {
            let head = if i == 0 { Span::styled("⚙ ", Style::new().fg(theme::CYAN)) } else { Span::raw("  ") };
            // The first row starts with the tool's name; the rest of it, and every next row, is its detail.
            match row.strip_prefix(tool.name.as_str()).filter(|_| i == 0) {
                Some(detail) => Line::from(vec![head, text(tool.name.clone()), quiet(detail.to_owned())]),
                None => Line::from(vec![head, quiet(row)]),
            }
        })
        .collect()
}

/// Actividad, open: the tools open now with their detail (newest first), then the latest commands with what the tool
/// reported. No exit code is shown: the terminal has none.
fn activity_rows(model: &Model, width: usize) -> Vec<Line<'static>> {
    if model.open.is_empty() && finished(model).next().is_none() {
        return vec![Line::from(muted("sin actividad"))];
    }
    let mut rows = vec![section("abiertas ahora")];
    if model.open.is_empty() {
        rows.push(indented(Line::from(muted("sin herramientas abiertas"))));
    }
    rows.extend(model.open.iter().rev().flat_map(|tool| tool_rows(tool, width.saturating_sub(2))).map(indented));
    rows.extend([Line::default(), section("últimos comandos")]);
    rows.extend(command_rows(finished(model), width));
    rows
}

/// The content of an open window before it is placed: the rows that stay on top, the rows that scroll and the row at the
/// bottom.
struct Sheet {
    head: Vec<Line<'static>>,
    body: Vec<Line<'static>>,
    /// The Subagentes list: for each body row, the sub-agent it belongs to.
    owners: Vec<usize>,
    foot: Option<Line<'static>>,
    /// The body is read from its end (Mensaje): the view is pinned there and the scroll counts up from it.
    from_end: bool,
}

/// The sheet of what `nav` has open, for a panel `width` cells wide. The body is one cell narrower: its right cell is
/// the margin of the scroll thumb.
fn sheet(model: &Model, nav: &Nav, width: usize) -> Sheet {
    let room = width.saturating_sub(1).max(1);
    let plain = |head: Vec<Line<'static>>, body: Vec<Line<'static>>| Sheet { head, body, owners: Vec::new(), foot: None, from_end: false };
    let sub = nav.opened(model);
    match (nav.pane, sub) {
        (None, _) => plain(Vec::new(), Vec::new()),
        // The header stays on top of its own sheet, then the facts the panel used to list.
        (Some(Pane::Session), _) => plain(
            header(model, width).into_iter().chain([Line::default()]).collect(),
            model.facts.iter().flat_map(|fact| fact_rows(fact, room)).chain(model.prompt.iter().flat_map(|prompt| prompt_rows(prompt, room))).collect(),
        ),
        (Some(_), _) if !model.telemetry => plain(Vec::new(), vec![Line::from(muted("sin observación"))]),
        (Some(Pane::Subagents), Some(sub)) => plain(Vec::new(), sub_sheet(sub, room)),
        (Some(Pane::Subagents), None) => {
            let head: Vec<Line<'static>> = counts_rows(&model.subs, width).into_iter().chain([Line::default()]).collect();
            if model.subs.is_empty() {
                return plain(head, vec![Line::from(muted("sin subagentes"))]);
            }
            let (mut body, mut owners) = (Vec::new(), Vec::new());
            for (i, sub) in model.subs.iter().enumerate() {
                let rows = sub_rows(sub, i == nav.cursor, room);
                owners.extend(std::iter::repeat_n(i, rows.len()));
                body.extend(rows);
            }
            let foot = fit(vec![theme::key("↑↓"), theme::hint(" mover · "), theme::key("Enter"), theme::hint(" abrir · clic en una fila")], width);
            Sheet { head, body, owners, foot: Some(foot), from_end: false }
        }
        (Some(Pane::Activity), _) => plain(Vec::new(), activity_rows(model, room)),
        (Some(Pane::Files), _) if model.files.is_empty() => plain(Vec::new(), vec![Line::from(muted("sin archivos"))]),
        (Some(Pane::Files), _) => plain(vec![Line::from(quiet(modified_count(model.files.len()))), Line::default()], model.files.iter().map(|file| file_line(file, room)).collect()),
        // The agent's mark in its brand colour and the age of the message, then the whole message, read from its end.
        (Some(Pane::Message), _) => {
            let mut mark = vec![Span::styled(format!("{} {}", model.who.icon, model.name), Style::new().fg(model.who.color).add_modifier(Modifier::BOLD))];
            if !model.message.head.is_empty() {
                mark.extend([dot(), muted(model.message.head.clone())]);
            }
            Sheet { head: vec![fit(mark, width), Line::default()], body: message_rows(&model.message, room), owners: Vec::new(), foot: None, from_end: true }
        }
    }
}

/// An open window as it sits inside the panel: where its head, its body and its foot go, and which rows of the body
/// are in view. Drawn, scrolled and hit-tested through this one value.
struct Open {
    sheet: Sheet,
    head: Rect,
    body: Rect,
    foot: Option<Rect>,
    span: Range<usize>,
}

impl Open {
    fn of(model: &Model, nav: &Nav, inner: Rect) -> Open {
        let sheet = sheet(model, nav, usize::from(inner.width));
        let head_rows = u16::try_from(sheet.head.len()).unwrap_or(u16::MAX).min(inner.height);
        let rest = inner.height - head_rows;
        // The foot takes the last row, under a blank one, only while the body keeps two rows of its own.
        let foot = (sheet.foot.is_some() && rest >= 4).then(|| Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1));
        let body = Rect::new(inner.x, inner.y + head_rows, inner.width, rest - if foot.is_some() { 2 } else { 0 });
        let (room, total) = (usize::from(body.height), sheet.body.len());
        let max = total.saturating_sub(room);
        let start = if nav.in_list() {
            // The list follows its cursor: just far enough down to keep the whole sub-agent under it in view.
            let first = sheet.owners.iter().position(|owner| *owner == nav.cursor).unwrap_or(0);
            let end = sheet.owners.iter().rposition(|owner| *owner == nav.cursor).map_or(0, |last| last + 1);
            end.saturating_sub(room).min(first).min(max)
        } else if sheet.from_end {
            max - nav.scroll.min(max)
        } else {
            nav.scroll.min(max)
        };
        Open { head: Rect { height: head_rows, ..inner }, body, foot, span: start..(start + room).min(total), sheet }
    }

    /// How far the body can scroll: the rows that do not fit.
    fn max_scroll(&self) -> usize {
        self.sheet.body.len().saturating_sub(usize::from(self.body.height))
    }
}

/// Where the user is, for the title of the panel: `Detalle › Subagentes › Explore`. `None` in the overview.
fn crumbs(model: &Model, nav: &Nav) -> Option<String> {
    let mut path = format!("Detalle › {}", title(nav.pane?));
    if let Some(sub) = nav.opened(model) {
        path.push_str(&format!(" › {}", sub.role));
    }
    Some(path)
}

/// Cells of the way back on the top border: the `Esc` key cap and ` volver `.
const HINT_CELLS: u16 = 13;
/// Narrowest panel that shows the hint beside a title; a narrower one keeps the title alone (Esc still goes back).
const HINT_FROM: u16 = 30;

/// Where the «Esc volver» hint of an open window sits on the top border of the panel at `panel`: right before its
/// corner. Drawn and hit-tested through this one function.
fn hint_area(panel: Rect) -> Option<Rect> {
    (panel.height > 0 && panel.width >= HINT_FROM).then(|| Rect::new(panel.x + panel.width - 1 - HINT_CELLS, panel.y, HINT_CELLS, 1))
}

/// What a click at `at` asks of the panel that sits at `panel`, by the same geometry the frame drew it with. Overview: a
/// window opens it, the header opens the «Sesión» sheet. A window open: the hint on the border goes back, and any row of
/// a sub-agent of the list opens its sheet.
pub(super) fn click(model: &Model, nav: &Nav, panel: Rect, at: Position) -> Option<Win> {
    if nav.pane.is_some() {
        if hint_area(panel).is_some_and(|hint| hint.contains(at)) {
            return Some(Win::Back);
        }
        let view = Open::of(model, nav, inner(panel));
        if !nav.in_list() || !view.body.contains(at) {
            return None;
        }
        let row = view.span.start + usize::from(at.y - view.body.y);
        return view.sheet.owners.get(row).filter(|_| row < view.span.end).map(|owner| Win::Sub(*owner));
    }
    let plan = plan(inner(panel));
    if plan.header.contains(at) {
        return Some(Win::Open(Pane::Session));
    }
    Pane::WINDOWS.into_iter().zip(plan.windows).find(|(_, area)| area.contains(at)).map(|(pane, _)| Win::Open(pane))
}

/// The overview inside `inner`: the header rows and the four windows, where `plan` puts them. A header taller than its
/// two rows is the one with the mascot: the sprite at its left, two blank cells, then the rows of text. A window of the
/// grid is a titled section: its title row, then its summary flush under it.
fn overview(frame: &mut Frame, inner: Rect, model: &Model) {
    let plan = plan(inner);
    let (mut words, mut head) = (plan.header, Vec::new());
    if plan.header.height > HEADER_ROWS {
        frame.render_widget(Paragraph::new(model.mascot.clone()), Rect { width: sprite::COLS as u16, ..plan.header });
        (words.x, words.width) = (words.x + MASCOT_CELLS, words.width - MASCOT_CELLS);
        head.extend(header_more(model, usize::from(words.width)));
    }
    head.splice(0..0, header(model, usize::from(words.width)));
    head.truncate(usize::from(words.height));
    frame.render_widget(Paragraph::new(head), words);
    for (pane, area) in Pane::WINDOWS.into_iter().zip(plan.windows) {
        if area.height == 0 {
            continue;
        }
        let look = look(model, pane);
        if plan.grid {
            let tails = if pane == Pane::Message { message_tails(&model.message) } else { Vec::new() };
            let under = Rect { y: area.y + 1, height: area.height - 1, ..area };
            frame.render_widget(Paragraph::new(title_row(pane, look, &tails, usize::from(area.width))), Rect { height: 1, ..area });
            frame.render_widget(Paragraph::new(summary(model, pane, usize::from(under.width), usize::from(under.height))), under);
        } else {
            frame.render_widget(Paragraph::new(compact_row(model, pane, look, usize::from(area.width))), area);
        }
    }
}

/// The scroll thumb of an open window that does not fit, in the right margin of its body: where the view is in the
/// whole. Nothing is drawn while everything fits.
fn thumb(buf: &mut Buffer, view: &Open) {
    let (room, total) = (usize::from(view.body.height), view.sheet.body.len());
    if total <= room || room < 2 || view.body.width < 2 {
        return;
    }
    let size = (room * room / total).clamp(1, room - 1);
    let top = view.span.start * (room - size) / (total - room);
    let x = view.body.x + view.body.width - 1;
    for row in 0..room {
        let lit = (top..top + size).contains(&row);
        if let Some(cell) = buf.cell_mut((x, view.body.y + row as u16)) {
            cell.set_symbol(if lit { "┃" } else { "│" }).set_style(Style::new().fg(if lit { theme::NEUTRAL } else { theme::BORDER }));
        }
    }
}

/// Draws the «Detalle» panel of a selected session at `panel`, wearing `halo`: the overview (header and four windows)
/// or, when `nav` has a window open, that window over the whole inside, with where the user is in the title
/// (`Detalle › Subagentes › Explore`) and the way back (`Esc volver`) at the end of the top border.
pub(super) fn render(frame: &mut Frame, panel: Rect, model: &Model, nav: &Nav, halo: theme::Halo) {
    let inner = inner(panel);
    let Some(path) = crumbs(model, nav) else {
        frame.render_widget(theme::panel("Detalle", halo), panel);
        return overview(frame, inner, model);
    };
    // The title is cut so it never runs into the hint or the corner (two border cells, its own two blanks).
    let hint = hint_area(panel);
    let room = usize::from(panel.width).saturating_sub(4 + hint.map_or(0, |area| usize::from(area.width) + 1));
    let title_colour = if halo == theme::Halo::Idle { theme::NEUTRAL } else { halo.color() };
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(halo.color()))
        .title(Span::styled(format!(" {} ", commands::clip(&path, room)), Style::new().fg(title_colour).add_modifier(Modifier::BOLD)));
    frame.render_widget(block, panel);
    if let Some(area) = hint {
        frame.render_widget(Paragraph::new(Line::from(vec![theme::key("Esc"), theme::hint(" volver ")])), area);
    }
    let view = Open::of(model, nav, inner);
    frame.render_widget(Paragraph::new(view.sheet.head.clone()), view.head);
    frame.render_widget(Paragraph::new(view.sheet.body[view.span.clone()].to_vec()), view.body);
    if let (Some(area), Some(foot)) = (view.foot, &view.sheet.foot) {
        frame.render_widget(Paragraph::new(foot.clone()), area);
    }
    thumb(frame.buffer_mut(), &view);
}
