//! The sky of the radar (tui-constelacion S1, S3): every project is a constellation and every session a star. Pure:
//! the tree lines of `tree.rs` in, positioned marks out. Nothing is classified here; the lines, their order, their ids
//! and what is selected are the tree's, so the keys and the mouse keep working on the same list.
//!
//! ```text
//!  agent-radar                  hackamine2026               notes
//!   ❯ ❀ gentle-shell              ✻ claude ∗∗                ϟ opencode
//!        ∗ scout                       ·
//!      ∗ review-risk                    ⬡ codex
//!          ∗ general-purpose            espera permiso · 3 min
//!
//!  voybus
//!    ✦ agy
//!    error · 4 min
//!       ·
//!          ◈ deepseek 50 min
//! ```
//!
//! The calm rule (S1). A state has no glyph of its own. A session that is not idle is bright (its brand colour, bold);
//! one that rests is dim and says for how long. Only what needs a look takes a state colour: a permission wait adds one
//! amber line under its star, an error one ruby line, and a sub-agent in either state turns its satellite that colour.
//! Which of «trabajando» and «ejecutando herramienta» a bright star is doing is read in the detail panel.
//!
//! Attention and unread (terminal-manager S8). A star that needs the user also wears its badge right after its name,
//! the state's own glyph in its colour (`◆` amber, `✕` ruby), so it is found on the row itself; and a star whose
//! observed activity changed since the user last selected it (or had its terminal open) wears the cyan «unread» dot
//! `•` after that. Both are what the telemetry bar counts («N avisos», «N sin leer»).
//!
//! A constellation. The project name, then its root sessions in the tree's order, each star indented by the next step
//! of a zigzag (`ZIG`) and joined to the one before it by a dot, so a project reads as a figure and not as a list. The
//! sub-agents of a star are satellites, one `∗` each right after its name; while the star or one of them is selected
//! the constellation is open and they are listed under it by the role they were launched as (`RadarRow::role`, or
//! «subagente»). A folded project is its name and how many sessions it hides.
//!
//! Every tree line has exactly one mark that carries its index (`Mark::line`), so each one can be selected and clicked;
//! the selected one has the `❯` cursor and the tinted band. An alert line carries the index of its star.
//!
//! Placement. Constellations go side by side while they fit the width and wrap below (`GAP_X`, `GAP_Y`); the room a
//! shelf leaves is shared between them and every second one starts a row lower, so the sky is not a table. The result
//! may be taller than the panel: `scroll` keeps the selection in view.
//!
//! The legend (`legend.rs`, S8) explains these marks with samples it draws through `star`, `alert`, `orbit`, `link` and
//! `project`, the functions the sky is drawn with: that is why they are visible to it, and why a mark has one look.
use super::radar::{age_text, clean, RadarRow};
use super::theme;
use super::tree::{needs_user, TreeLine, CURSOR};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use std::ops::Range;

#[cfg(test)]
mod tests;

const MAX_FIELD: usize = 40;
/// Where the star of each root session of a project starts, in turn.
const ZIG: [usize; 4] = [1, 7, 3, 9];
/// Where each sub-agent of an open constellation starts, in turn, counted from its star.
const ZAG: [usize; 3] = [5, 3, 7];
/// Cells between two constellations on a shelf, and rows between two shelves.
const GAP_X: usize = 4;
const GAP_Y: usize = 1;
/// Cells left free at the left edge of the sky.
const MARGIN: usize = 1;
/// Most extra cells a constellation gets from the room its shelf leaves.
const SPREAD_MAX: usize = 12;
/// Most satellites drawn beside a star; the rest is a count.
const SATELLITES_MAX: usize = 6;
/// A sub-agent: a satellite beside its star, or the glyph before its role in an open constellation.
pub(super) const SATELLITE: &str = "∗";
/// The dot that joins two stars of a project.
pub(super) const LINK: &str = "·";
/// What a sub-agent is called when nothing named what it was launched as.
const NO_ROLE: &str = "subagente";

/// Something drawn at a cell of the sky.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Mark {
    pub(super) x: usize,
    pub(super) y: usize,
    pub(super) spans: Vec<Span<'static>>,
    /// The tree line a click on this mark picks; `None` for what is only drawn (the dot between two stars).
    pub(super) line: Option<usize>,
}

impl Mark {
    pub(super) fn width(&self) -> usize {
        self.spans.iter().map(Span::width).sum()
    }
}

/// The whole sky for one width, before scrolling.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Sky {
    pub(super) marks: Vec<Mark>,
    /// Rows the sky takes.
    pub(super) height: usize,
    /// The rows of the selected line: its own and, for a star with an alert, the alert's.
    pub(super) selected: Option<Range<usize>>,
}

/// The first row to draw so that a panel of `height` rows shows the selection: the top while it fits, else scrolled
/// just enough to bring its last row in.
pub(super) fn scroll(sky: &Sky, height: usize) -> usize {
    if height == 0 || sky.height <= height {
        return 0;
    }
    sky.selected.as_ref().map_or(0, |rows| rows.end.saturating_sub(height).min(sky.height - height))
}

/// The colour that says a session needs a look, when it does.
fn alert_colour(state: &str) -> Option<Color> {
    match state {
        "waiting-permission" => Some(theme::AMBER),
        "error" => Some(theme::RUBY),
        _ => None,
    }
}

/// The one line under a star that needs the user: what it waits for or how it ended, and since when.
pub(super) fn alert(row: &RadarRow) -> Option<Span<'static>> {
    let words = match row.state {
        "waiting-permission" => "espera permiso",
        "error" => "error",
        _ => return None,
    };
    Some(Span::styled(format!("{words} · {}", age_text(row.age_ms)), Style::new().fg(alert_colour(row.state)?)))
}

fn gutter(selected: bool) -> Span<'static> {
    if selected { Span::styled(CURSOR, Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)) } else { Span::raw("  ") }
}

/// The selected line wears the tinted band from its cursor to one cell past its text (never REVERSED).
fn banded(mut spans: Vec<Span<'static>>, selected: bool) -> Vec<Span<'static>> {
    if selected {
        for span in &mut spans {
            span.style = span.style.bg(theme::SELECTED_BG);
        }
        spans.push(Span::styled(" ", Style::new().bg(theme::SELECTED_BG)));
    }
    spans
}

/// Secondary text: muted, and one step lighter on the band of the selected line so it stays readable.
fn quiet(selected: bool) -> Style {
    Style::new().fg(if selected { theme::NEUTRAL } else { theme::MUTED })
}

/// A sub-agent as a satellite beside its star: quiet, or the colour that says it needs a look. `selected` is its star.
pub(super) fn orbit(kid: &RadarRow, selected: bool) -> Span<'static> {
    Span::styled(SATELLITE, alert_colour(kid.state).map_or(quiet(selected), |colour| Style::new().fg(colour)))
}

/// The dot that joins a star to the one before it in its project.
pub(super) fn link() -> Span<'static> {
    Span::styled(LINK, Style::new().fg(theme::MUTED))
}

/// A project: the gutter, its name (brighter while the selection is `inside` it) and, when it is folded, how many
/// sessions it `hides`. `picked` is the project line itself being the selected one.
pub(super) fn project(name: &str, hides: Option<usize>, inside: bool, picked: bool) -> Vec<Span<'static>> {
    let mut spans = vec![gutter(picked), Span::styled(name.to_owned(), Style::new().fg(if inside { theme::TEXT } else { theme::NEUTRAL }).add_modifier(Modifier::BOLD))];
    if let Some(sessions) = hides {
        spans.push(Span::styled(format!(" · {sessions} {}", if sessions == 1 { "sesión" } else { "sesiones" }), quiet(picked)));
    }
    spans
}

/// The «unread» dot (terminal-manager S8): what the session did since the user last selected it is not seen yet.
pub(super) const UNREAD: &str = "•";

/// The badge of a root session that needs the user (terminal-manager S8, `tree::needs_user`, what the «avisos» pill of
/// the telemetry bar counts): its state glyph, bold in the state's colour (◆ a permission wait, ✕ an error).
pub(super) fn badge(row: &RadarRow) -> Option<Span<'static>> {
    if row.depth > 0 || !needs_user(row) {
        return None;
    }
    let (glyph, colour) = theme::state_glyph(row.state);
    Some(Span::styled(glyph, Style::new().fg(colour).add_modifier(Modifier::BOLD)))
}

/// The «unread» dot, bright cyan like the keys and the cursor.
pub(super) fn unread() -> Span<'static> {
    Span::styled(UNREAD, Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD))
}

/// A root session: its brand glyph and name, bright while it is not idle; then its badge when it needs the user and its
/// «unread» dot (terminal-manager S8); its sub-agents as satellites unless the constellation is `open`; its age while it
/// rests.
pub(super) fn star(row: &RadarRow, kids: &[&RadarRow], open: bool, selected: bool) -> Vec<Span<'static>> {
    let who = theme::identity_of(&row.agent, row.source.as_deref());
    let name = clean(theme::display_name(&row.agent, row.source.as_deref()), MAX_FIELD);
    let idle = row.state == "idle";
    let style = if idle { quiet(selected) } else { Style::new().fg(who.color).add_modifier(Modifier::BOLD) };
    // The name this computer gave the terminal (`/alias`, `r`) follows the program's (terminal-manager S8).
    let named = row.alias.as_deref().map(|alias| format!(" «{alias}»")).unwrap_or_default();
    let mut spans = vec![gutter(selected), Span::styled(format!("{} {name}{named}", who.icon), style)];
    for mark in [badge(row), row.unread.then(unread)].into_iter().flatten() {
        spans.push(Span::raw(" "));
        spans.push(mark);
    }
    if !open && !kids.is_empty() {
        spans.push(Span::raw(" "));
        for kid in kids.iter().take(SATELLITES_MAX) {
            spans.push(orbit(kid, selected));
        }
        if kids.len() > SATELLITES_MAX {
            spans.push(Span::styled(format!("+{}", kids.len() - SATELLITES_MAX), quiet(selected)));
        }
    }
    if idle {
        spans.push(Span::styled(format!(" {}", age_text(row.age_ms)), quiet(selected)));
    }
    banded(spans, selected)
}

/// A sub-agent of an open constellation: the satellite glyph and the role it was launched as, brighter while it is not
/// idle; one that needs a look says so in its colour.
fn satellite(row: &RadarRow, selected: bool) -> Vec<Span<'static>> {
    let role = row.role.clone().unwrap_or_else(|| NO_ROLE.to_owned());
    let text = Style::new().fg(match (selected, row.state == "idle") {
        (true, false) => theme::TEXT,
        (false, true) => theme::MUTED,
        _ => theme::NEUTRAL,
    });
    let accent = alert_colour(row.state).map(|colour| Style::new().fg(colour));
    let mut spans = vec![gutter(selected), Span::styled(SATELLITE, accent.unwrap_or(text)), Span::styled(format!(" {role}"), text)];
    match (row.state, accent) {
        ("waiting-permission", Some(style)) => spans.push(Span::styled(" espera permiso", style)),
        ("error", Some(style)) => spans.push(Span::styled(" falló", style)),
        _ => {}
    }
    banded(spans, selected)
}

/// A piece of one constellation, placed inside it.
struct Piece {
    x: usize,
    spans: Vec<Span<'static>>,
    line: Option<usize>,
}

/// One project, before it is placed in the sky: its rows of pieces and the rows the selection takes.
struct Constellation {
    rows: Vec<Piece>,
    selected: Option<Range<usize>>,
}

impl Constellation {
    fn width(&self) -> usize {
        self.rows.iter().map(|p| p.x + p.spans.iter().map(Span::width).sum::<usize>()).max().unwrap_or(0)
    }
}

fn session(line: &TreeLine) -> Option<&RadarRow> {
    match line {
        TreeLine::Session { row, .. } => Some(row),
        TreeLine::Header { .. } => None,
    }
}

/// The constellation of the project drawn by `span` (its header first): one piece per row.
fn constellation(tree: &[TreeLine], span: Range<usize>, selected: Option<usize>) -> Constellation {
    let mut out = Constellation { rows: Vec::new(), selected: None };
    let inside = selected.is_some_and(|s| span.contains(&s));
    let mut at = span.start;
    if let TreeLine::Header { name, collapsed, sessions, .. } = &tree[at] {
        let picked = selected == Some(at);
        if picked {
            out.selected = Some(0..1);
        }
        out.rows.push(Piece { x: 0, spans: banded(project(name, collapsed.then_some(*sessions), inside, picked), picked), line: Some(at) });
        at += 1;
    }
    let mut before: Option<usize> = None;
    let mut turn = 0;
    while at < span.end {
        let Some(row) = session(&tree[at]) else {
            at += 1;
            continue;
        };
        // A star owns the lines under it, down to the next root session.
        let end = (at + 1..span.end).find(|&j| session(&tree[j]).is_some_and(|r| r.depth == 0)).unwrap_or(span.end);
        let x = ZIG[turn % ZIG.len()];
        if let Some(before) = before {
            // Midway between the two glyphs, which sit right after their two-cell gutters.
            out.rows.push(Piece { x: 2 + (before + x) / 2, spans: vec![link()], line: None });
        }
        let kids: Vec<&RadarRow> = tree[at + 1..end].iter().filter_map(session).collect();
        let open = selected.is_some_and(|s| (at..end).contains(&s));
        let picked = selected == Some(at);
        let top = out.rows.len();
        out.rows.push(Piece { x, spans: star(row, &kids, open, picked), line: Some(at) });
        if let Some(alert) = alert(row) {
            out.rows.push(Piece { x, spans: vec![Span::raw("  "), alert], line: Some(at) });
        }
        if picked {
            out.selected = Some(top..out.rows.len());
        }
        if open {
            for (turn, kid_at) in (at + 1..end).enumerate() {
                let Some(kid) = session(&tree[kid_at]) else { continue };
                if selected == Some(kid_at) {
                    out.selected = Some(out.rows.len()..out.rows.len() + 1);
                }
                let deeper = 2 * kid.depth.saturating_sub(1);
                out.rows.push(Piece { x: x + ZAG[turn % ZAG.len()] + deeper, spans: satellite(kid, selected == Some(kid_at)), line: Some(kid_at) });
            }
        }
        before = Some(x);
        turn += 1;
        at = end;
    }
    out
}

/// The sky of `tree` for an inner width of `width` cells, `selected` being the selected tree line.
pub(super) fn sky(tree: &[TreeLine], selected: Option<usize>, width: usize) -> Sky {
    let mut projects = Vec::new();
    let mut at = 0;
    while at < tree.len() {
        let end = (at + 1..tree.len()).find(|&j| tree[j].is_header()).unwrap_or(tree.len());
        projects.push(constellation(tree, at..end, selected));
        at = end;
    }
    // Shelves: constellations side by side while they fit, in the tree's order.
    let room = width.saturating_sub(MARGIN);
    let mut shelves: Vec<Vec<Constellation>> = Vec::new();
    let mut used = 0;
    for project in projects {
        let wide = project.width();
        match shelves.last_mut() {
            Some(shelf) if used + GAP_X + wide <= room => {
                used += GAP_X + wide;
                shelf.push(project);
            }
            _ => {
                used = wide;
                shelves.push(vec![project]);
            }
        }
    }
    let mut out = Sky::default();
    let mut y = 0;
    for shelf in shelves {
        let taken: usize = shelf.iter().map(Constellation::width).sum::<usize>() + GAP_X * (shelf.len() - 1);
        let spread = (room.saturating_sub(taken) / shelf.len()).min(SPREAD_MAX);
        let staggered = shelf.len() > 1;
        let mut x = MARGIN;
        let mut tall = 0;
        for (slot, project) in shelf.into_iter().enumerate() {
            let down = usize::from(staggered && slot % 2 == 1);
            let wide = project.width();
            tall = tall.max(project.rows.len() + down);
            if let Some(rows) = project.selected {
                out.selected = Some(y + down + rows.start..y + down + rows.end);
            }
            for (row, piece) in project.rows.into_iter().enumerate() {
                out.marks.push(Mark { x: x + piece.x, y: y + down + row, spans: piece.spans, line: piece.line });
            }
            x += wide + GAP_X + spread;
        }
        y += tall + GAP_Y;
    }
    out.height = y.saturating_sub(GAP_Y);
    out
}
