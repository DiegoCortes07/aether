//! The list of the radar (tui-remodel S1): every project is a heading and every session one aligned row under it.
//! Pure: the tree lines of `tree.rs` in, positioned rows out. Nothing is classified here; the lines, their order, their
//! ids and what is selected are the tree's, so the keys and the mouse keep working on the same list.
//!
//! ```text
//!  agent-radar
//!  ❯ ● ✻ claude        opus-5-5       trabajando    2m
//!      ├ Explore                      trabajando
//!      └ review-risk                   en reposo
//!    ◆ ⬡ codex         gpt-5.3    espera permiso    5m
//!    ○ ❀ gentle-shell «revisor»        en reposo   18m
//!
//!  voybus
//!    ● ✦ agy           gemini-3.8     trabajando   <1m
//!    ○ ✻ claude +2     sonnet-5-5      en reposo    9m
//! ```
//!
//! A row. The state glyph in the state's colour (`theme::state_glyph`), the agent's brand glyph and its name (bright
//! and bold while the session is active, quiet while it rests), the name this computer gave its terminal (`«revisor»`),
//! the «unread» dot `•`, how many sub-agents it has (`+2`, amber or ruby when one of them needs a look), then its model,
//! what it does in a word or two (`word`) and how long ago it last moved (`age`). The state is written, so nothing has
//! to be read from brightness alone; only what needs a look takes amber or ruby.
//!
//! Sub-agents. Closed, a session says how many it has. While it, or one of them, is selected they are listed under it
//! by the role they were launched as (`RadarRow::role`, or «subagente») with what each one does.
//!
//! Columns. Every row of the radar shares the same columns, as wide as the widest cell needs. A panel too narrow for
//! all of them gives up, in this order: part of the model, the model, part of the name, the state word (its glyph
//! stays), the age. A panel much wider than the rows keeps them together at its left (`MAX_WIDTH`), and one wide enough
//! to show every column of several lists puts the projects side by side, in the tree's order, top to bottom and then
//! left to right; which list a project is in never depends on what is selected.
//!
//! Every tree line in view has exactly one row that carries its index (`Mark::line`), so each one can be selected and
//! clicked; the selected one has the `❯` cursor and the tinted band across its row. The result may be taller than the
//! panel: `scroll` keeps the selection in view.
//!
//! The legend (`legend.rs`) explains these marks with sample rows it draws through `roster`, `project`, `kids` and
//! `unread`, the functions the list is drawn with: that is why they are visible to it, and why a mark has one look.
use super::nick;
use super::radar::{clean, RadarRow};
use super::select::clip;
use super::theme;
use super::tree::{is_active, TreeLine, CURSOR};
use super::universe::orbit::{Doing, Moon, Travel};
use super::universe::NIGHT;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use std::ops::Range;

#[cfg(test)]
mod tests;

const MAX_FIELD: usize = 40;
/// Cells left free at the left edge of the panel.
const MARGIN: usize = 1;
/// The cursor's gutter, the state glyph and the cell after it: what comes before the name on every session row.
const LEFT: usize = 4;
/// The cell left free after the last column.
const END: usize = 1;
/// Cells between two columns of a row.
const GAP: usize = 2;
/// The widest a name and a model are drawn, and the narrowest they are cut to before their column gives way.
const NAME_MAX: usize = 30;
const NAME_MIN: usize = 8;
const MODEL_MAX: usize = 22;
const MODEL_MIN: usize = 8;
/// The widest a row is stretched to: past this the age would sit too far from its name to be read as one row.
const MAX_WIDTH: usize = 60;
/// Cells between two lists of projects that stand side by side.
const GAP_X: usize = 4;
/// Rows between two projects.
const GAP_Y: usize = 1;
/// What a sub-agent is called when nothing named what it was launched as.
const NO_ROLE: &str = "subagente";
/// The «unread» dot (terminal-manager S8): what the session did since the user last selected it is not seen yet.
pub(super) const UNREAD: &str = "•";
/// The check of a root session that just finished its task.
pub(super) const DONE: &str = "✔";

/// One row of the list at a cell of the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Mark {
    pub(super) x: usize,
    pub(super) y: usize,
    pub(super) spans: Vec<Span<'static>>,
    /// The tree line a click on this row picks.
    pub(super) line: Option<usize>,
}

impl Mark {
    pub(super) fn width(&self) -> usize {
        cells(&self.spans)
    }
}

/// The whole list for one width, before scrolling.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Roster {
    pub(super) marks: Vec<Mark>,
    /// Rows the list takes.
    pub(super) height: usize,
    /// The rows of the selected line.
    pub(super) selected: Option<Range<usize>>,
    /// When a parent is selected, keep its expanded children in view when space permits.
    context_end: Option<usize>,
    /// A compact session uses the empty left margin for focus instead of a background.
    pub(super) margin_cursor: bool,
}

/// The first row to draw so that a panel of `height` rows shows the selection: the top while it fits, else scrolled
/// just enough to bring its last row in.
pub(super) fn scroll(list: &Roster, height: usize) -> usize {
    if height == 0 || list.height <= height {
        return 0;
    }
    list.selected.as_ref().map_or(0, |rows| {
        let start = match list.context_end {
            Some(end) => end.max(rows.end).saturating_sub(height).min(rows.start),
            None => rows.end.saturating_sub(height),
        };
        start.min(list.height - height)
    })
}

/// What a session does, in the fewest words a column takes (the detail panel says it in full, `radar::state_word`).
pub(super) fn word(state: &str) -> &'static str {
    match state {
        "working" => "trabajando",
        "running-tool" => "ejecutando",
        "waiting-permission" => "espera permiso",
        "waiting-answer" => "te pregunta",
        "idle" => "en reposo",
        "interrupted" => "interrumpida",
        "error" => "con error",
        "ended" => "terminada",
        "host-alive" => "abierta",
        "host-exited" => "cerrada",
        "host-stale" => "sin host",
        _ => "desconocido",
    }
}

/// How long ago, in a column's width: «<1m», «18m», «2h05», «3d».
pub(super) fn age(ms: u64) -> String {
    let minutes = ms / 60_000;
    match minutes {
        0 => "<1m".to_owned(),
        1..=59 => format!("{minutes}m"),
        60..=1_439 => format!("{}h{:02}", minutes / 60, minutes % 60),
        _ => format!("{}d", minutes / 1_440),
    }
}

/// The model of a session as its column shows it: the agent's own name is not said twice («opus-5-5» beside «claude»).
/// A Gentle Shell session keeps the whole name, which is what says whose model it runs.
fn model(row: &RadarRow) -> String {
    let Some(model) = row.model.as_deref() else { return String::new() };
    let model = clean(model, 80);
    let own = format!("{}-", row.agent);
    match model.strip_prefix(&own).filter(|rest| !rest.is_empty() && row.source.as_deref() != Some("gentle-shell")) {
        Some(rest) => rest.to_owned(),
        None => model,
    }
}

fn cells(spans: &[Span]) -> usize {
    spans.iter().map(Span::width).sum()
}

fn wide(text: &str) -> usize {
    Span::raw(text).width()
}

fn blank(cells: usize) -> Span<'static> {
    Span::raw(" ".repeat(cells))
}

fn gutter(selected: bool) -> Span<'static> {
    if selected { Span::styled(CURSOR, Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)) } else { Span::raw("  ") }
}

/// The selected row wears the tinted band on every cell it has (never REVERSED).
fn banded(mut spans: Vec<Span<'static>>, selected: bool) -> Vec<Span<'static>> {
    if selected {
        for span in &mut spans {
            span.style = span.style.bg(theme::SELECTED_BG);
        }
    }
    spans
}

/// Secondary text: muted, and one step lighter on the band of the selected row so it stays readable.
fn quiet(selected: bool) -> Style {
    Style::new().fg(if selected { theme::NEUTRAL } else { theme::MUTED })
}

/// The colour that says a session needs a look, when it does.
fn alert_colour(state: &str) -> Option<Color> {
    match state {
        "waiting-permission" | "waiting-answer" => Some(theme::AMBER),
        "error" => Some(theme::RUBY),
        _ => None,
    }
}

/// The colour a state is said in: its own while the session is doing or needing something, quiet while it rests.
fn state_style(state: &str, selected: bool) -> Style {
    match theme::state_glyph(state) {
        (_, colour) if colour == theme::MUTED => quiet(selected),
        (_, colour) => Style::new().fg(colour),
    }
}

/// The state glyph at the start of a row: bold when it is what calls for the user (◆ a permission wait, ✕ an error).
fn glyph(state: &str, selected: bool) -> Span<'static> {
    let style = state_style(state, selected);
    Span::styled(theme::state_glyph(state).0, if alert_colour(state).is_some() { style.add_modifier(Modifier::BOLD) } else { style })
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

/// The «unread» dot, bright cyan like the keys and the cursor.
pub(super) fn unread() -> Span<'static> {
    Span::styled(UNREAD, Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD))
}

/// The mark of a root session that just finished its task: a bold check in the gold nothing else on the radar uses.
pub(super) fn done() -> Span<'static> {
    Span::styled(DONE, Style::new().fg(theme::GOLD).add_modifier(Modifier::BOLD))
}

/// The chip of what a session does now (`nick::chip`): its glyph in the colour of its state, which only reinforces it.
pub(super) fn chip_span(glyph: &'static str, state: &str, selected: bool) -> Span<'static> {
    Span::styled(glyph, state_style(state, selected))
}

/// How many sub-agents a session has, while they are not listed under it: quiet, or the colour of the one that needs a
/// look (a permission wait before an error: it is what stops the work).
pub(super) fn kids(kids: &[&RadarRow], selected: bool) -> Span<'static> {
    let waits = |state: &str| kids.iter().any(|kid| kid.state == state);
    let style = match (waits("waiting-permission") || waits("waiting-answer"), waits("error")) {
        (true, _) => Style::new().fg(theme::AMBER),
        (false, true) => Style::new().fg(theme::RUBY),
        (false, false) => quiet(selected),
    };
    Span::styled(format!("+{}", kids.len()), style)
}

/// A root session and the sub-agents under it, with the text of its cells.
struct Family<'a> {
    /// Its tree line.
    at: usize,
    row: &'a RadarRow,
    /// Its sub-agents: tree line, row, and whether each closes its branch.
    kids: Vec<(usize, &'a RadarRow, bool)>,
    /// The session or one of its sub-agents is selected: they are listed under it.
    open: bool,
    /// Its name and, after it, the name this computer gave its terminal or, with no such name, its nickname.
    label: String,
    /// The program's name and the nickname that follows it in `label` (`name·nick`): the part `label_in` cuts first.
    nicked: Option<(String, String)>,
    model: String,
    age: String,
}

impl Family<'_> {
    /// The short nickname already appears in the identity unless a terminal alias took its place.
    fn assignment(&self) -> Option<&str> {
        self.row.task.as_deref().or_else(|| self.row.alias.as_ref().and(self.row.nick.as_deref()))
    }

    /// In compact layouts the icon already identifies the program. Spend the name cell on the task
    /// unless a user alias, comparison side or collision suffix must also stay visible.
    fn compact_title(&self, room: usize, name: Style, picked: bool) -> Vec<Span<'static>> {
        let task = self.assignment();
        if let Some(title) = task.filter(|_| self.row.alias.is_none() && self.nicked.is_none()) {
            return vec![Span::styled(clip(title, room), name)];
        }
        let identity = clip(&called(self.row), room);
        let left = room.saturating_sub(wide(&identity));
        let mut spans = vec![Span::styled(identity, name)];
        if let Some(task) = task { append_task(&mut spans, task, left, picked); }
        spans
    }

    /// `label` in at most `room` cells. A nickname is what gives way, with «…», and the program's name stays whole while
    /// it fits; anything else is cut as a whole.
    fn label_in(&self, room: usize) -> String {
        match &self.nicked {
            Some((name, nick)) if wide(&self.label) > room && wide(name) <= room => {
                let left = room - wide(name);
                if left >= 2 { format!("{name}{}", clean(&format!("·{nick}"), left)) } else { name.clone() }
            }
            _ => cut(&self.label, room),
        }
    }

    /// The chip of what the session does now, `None` when there is nothing current to say.
    fn chip(&self) -> Option<&'static str> {
        nick::chip(self.row.state, self.row.tool.as_deref())
    }

    /// The chip the classic row draws: only on a row the nickname or an open tool says something about, since its state
    /// word already says the rest.
    fn row_chip(&self) -> Option<&'static str> {
        self.chip().filter(|_| self.row.nick.is_some() || self.row.task.is_some() || self.row.tool.is_some())
    }

    /// The marks after the name: the «unread» dot and, closed, the count of its sub-agents.
    fn extras(&self, selected: bool) -> Vec<Span<'static>> {
        let mut spans = Vec::new();
        if self.row.done {
            spans.extend([Span::raw(" "), done()]);
        }
        if self.row.unread {
            spans.extend([Span::raw(" "), unread()]);
        }
        if !self.open && !self.kids.is_empty() {
            let rows: Vec<&RadarRow> = self.kids.iter().map(|(_, kid, _)| *kid).collect();
            spans.extend([Span::raw(" "), kids(&rows, selected)]);
        }
        spans
    }

    /// Cells its name cell takes when nothing is cut: the brand glyph, the name, the chip and the marks.
    fn who_width(&self) -> usize {
        2 + wide(&self.label) + self.assignment().map_or(0, |task| 3 + wide(task))
            + self.row_chip().map_or(0, |_| 2) + cells(&self.extras(false))
    }
}

/// One project of the tree: its header line, when it has one, and its sessions.
struct Project<'a> {
    header: Option<(usize, &'a TreeLine)>,
    families: Vec<Family<'a>>,
    /// The selection is on its header or on one of its lines.
    inside: bool,
}

fn session(line: &TreeLine) -> Option<(&RadarRow, bool)> {
    match line {
        TreeLine::Session { row, last } => Some((row, *last)),
        TreeLine::Header { .. } | TreeLine::Section { .. } => None,
    }
}

fn heading(line: &TreeLine) -> Option<(&str, bool, usize)> {
    match line {
        TreeLine::Header { name, collapsed, sessions, .. } => Some((name, *collapsed, *sessions)),
        TreeLine::Section { kind, collapsed, sessions, .. } => Some((kind.label(), *collapsed, *sessions)),
        TreeLine::Session { .. } => None,
    }
}

/// The tree as projects of families. A sub-agent with no session above it in its project is listed as a session.
fn projects(tree: &[TreeLine], selected: Option<usize>) -> Vec<Project<'_>> {
    let mut out: Vec<Project> = Vec::new();
    let mut at = 0;
    while at < tree.len() {
        let end = (at + 1..tree.len()).find(|&j| tree[j].is_header()).unwrap_or(tree.len());
        let mut project = Project { header: tree[at].is_header().then(|| (at, &tree[at])), families: Vec::new(), inside: selected.is_some_and(|s| (at..end).contains(&s)) };
        let mut line = at + usize::from(project.header.is_some());
        while line < end {
            let Some((row, _)) = session(&tree[line]) else { break };
            let next = (line + 1..end).find(|&j| session(&tree[j]).is_some_and(|(r, _)| r.depth == 0)).unwrap_or(end);
            let kids: Vec<(usize, &RadarRow, bool)> = (line + 1..next).filter_map(|j| session(&tree[j]).map(|(kid, last)| (j, kid, last))).collect();
            let name = clean(theme::display_name(&row.agent, row.source.as_deref()), MAX_FIELD);
            // The alias wins over the nickname (panel-agentes-apodos D1); only a root session has either.
            // Do not say the first two words of a mission twice. Keep explicit comparison and collision markers.
            let nick = row.nick.as_deref().filter(|nick| row.task.is_none() || nick.contains('·') || nick.starts_with('≋'));
            let (label, nicked) = match (row.alias.as_deref(), nick) {
                (Some(alias), _) => (format!("{name} «{alias}»"), None),
                (None, Some(nick)) => (format!("{name}·{nick}"), Some((name, nick.to_owned()))),
                (None, None) => (name, None),
            };
            project.families.push(Family { at: line, row, kids, open: selected.is_some_and(|s| (line..next).contains(&s)), label, nicked, model: model(row), age: age(row.age_ms) });
            line = next;
        }
        out.push(project);
        at = end;
    }
    out
}

/// The cells each column of a session row takes; zero is a column the panel has no room for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Columns {
    name: usize,
    model: usize,
    state: usize,
    age: usize,
}

impl Columns {
    /// Cells a row with these columns needs.
    fn total(self) -> usize {
        let with_gap = |column: usize| if column == 0 { 0 } else { GAP + column };
        LEFT + self.name + with_gap(self.model) + with_gap(self.state) + with_gap(self.age) + END
    }

    /// The columns every row of `projects` shares when nothing is cut: as wide as the widest cell.
    fn natural(projects: &[Project]) -> Columns {
        let families = || projects.iter().flat_map(|p| &p.families);
        let states = families().flat_map(|f| std::iter::once(f.row.state).chain(f.kids.iter().filter(|_| f.open).map(|(_, kid, _)| kid.state)));
        Columns {
            name: families().map(Family::who_width).max().unwrap_or(0).min(NAME_MAX),
            model: families().map(|f| wide(&f.model)).max().unwrap_or(0).min(MODEL_MAX),
            state: states.map(|state| wide(word(state))).max().unwrap_or(0),
            age: families().map(|f| wide(&f.age)).max().unwrap_or(0),
        }
    }

    /// These columns in `width` cells: what does not fit gives way in the order the module says.
    fn fit(self, width: usize) -> Columns {
        if self.total() <= width {
            return self;
        }
        // Part of the model, then all of it.
        let bare = Columns { model: 0, ..self };
        if self.model > 0 && bare.total() + GAP + MODEL_MIN <= width {
            return Columns { model: width - bare.total() - GAP, ..self };
        }
        // Part of the name, then the state word, then the age.
        let narrowed = |columns: Columns| {
            let rest = Columns { name: 0, ..columns }.total();
            (rest + NAME_MIN.min(self.name) <= width).then(|| Columns { name: self.name.min(width - rest), ..columns })
        };
        narrowed(bare)
            .or_else(|| narrowed(Columns { state: 0, ..bare }))
            .unwrap_or(Columns { name: self.name.min(width.saturating_sub(LEFT + END)), model: 0, state: 0, age: 0 })
    }
}

/// `text` in at most `room` cells, cut with «…».
fn cut(text: &str, room: usize) -> String {
    if wide(text) <= room { text.to_owned() } else { clean(text, room.max(1)) }
}

fn append_task(spans: &mut Vec<Span<'static>>, task: &str, room: usize, selected: bool) {
    if room < 5 { return; }
    spans.push(Span::styled(" · ", quiet(selected)));
    spans.push(Span::styled(clip(task, room - 3), Style::new().fg(theme::TEXT)));
}

/// The right end of a row: the state word and the age, each at the right of its column, and the free cell after them.
fn tail(columns: Columns, state: &str, age: Option<&str>, selected: bool) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    if columns.state > 0 {
        let said = word(state);
        spans.push(blank(columns.state.saturating_sub(wide(said))));
        spans.push(Span::styled(said, state_style(state, selected)));
    }
    // The gap before the age is the one after the state word; without that column the row's own gap is enough.
    let gap = if columns.state > 0 { GAP } else { 0 };
    match age {
        Some(age) if columns.age > 0 => {
            spans.push(blank(gap + columns.age.saturating_sub(wide(age))));
            spans.push(Span::styled(age.to_owned(), quiet(selected)));
        }
        None if columns.age > 0 => spans.push(blank(gap + columns.age)),
        _ => {}
    }
    spans.push(blank(END));
    spans
}

/// `left` and `right` as one row of `width` cells, with at least a gap between them when both say something.
fn joined(mut left: Vec<Span<'static>>, right: Vec<Span<'static>>, width: usize, selected: bool) -> Vec<Span<'static>> {
    let gap = if cells(&right) > END { GAP } else { 0 };
    left.push(blank(width.saturating_sub(cells(&left) + cells(&right)).max(gap)));
    left.extend(right);
    banded(left, selected)
}

/// The row of a root session in `width` cells.
fn session_row(family: &Family, columns: Columns, width: usize, selected: bool) -> Vec<Span<'static>> {
    let row = family.row;
    let who = theme::identity_of(&row.agent, row.source.as_deref());
    let active = is_active(row.state);
    let brand = Style::new().fg(who.color);
    let name = if active { brand.add_modifier(Modifier::BOLD) } else { quiet(selected) };
    let extras = family.extras(selected);
    let chip = family.row_chip();
    let room = columns.name.saturating_sub(2 + cells(&extras) + chip.map_or(0, |_| 2));
    let label = family.label_in(room);
    let mut spans = vec![gutter(selected), glyph(row.state, selected), Span::raw(" ")];
    spans.push(Span::styled(who.icon, if active { brand.add_modifier(Modifier::BOLD) } else { brand }));
    spans.push(Span::styled(format!(" {label}"), name));
    if let Some(task) = family.assignment() {
        append_task(&mut spans, task, room.saturating_sub(wide(&label)), selected);
    }
    if let Some(glyph) = chip {
        spans.extend([Span::raw(" "), chip_span(glyph, row.state, selected)]);
    }
    spans.extend(extras);
    if columns.model > 0 {
        spans.push(blank((LEFT + columns.name + GAP).saturating_sub(cells(&spans))));
        spans.push(Span::styled(cut(&family.model, columns.model), quiet(selected)));
    }
    joined(spans, tail(columns, row.state, Some(&family.age), selected), width, selected)
}

/// The row of a sub-agent listed under its session: the branch, the role it was launched as, and what it does in the
/// state column. One that needs a look says so in its colour, on the branch too when the word has no room.
fn kid_row(kid: &RadarRow, last: bool, columns: Columns, width: usize, selected: bool) -> Vec<Span<'static>> {
    let text = Style::new().fg(match (selected, kid.state == "idle") {
        (true, false) => theme::TEXT,
        (false, true) => theme::MUTED,
        _ => theme::NEUTRAL,
    });
    let branch = alert_colour(kid.state).map_or(quiet(selected), |colour| Style::new().fg(colour));
    let right = tail(columns, kid.state, None, selected);
    let indent = 2 * kid.depth;
    let room = width.saturating_sub(2 + indent + 2 + GAP + cells(&right));
    let role = cut(kid.role.as_deref().unwrap_or(NO_ROLE), room);
    let spans = vec![gutter(selected), blank(indent), Span::styled(if last { "└ " } else { "├ " }, branch), Span::styled(role, text)];
    joined(spans, right, width, selected)
}

/// A terminal going quiet is not a successful completion. The mission's
/// completion flag and the observer's session state have different meanings.
pub(super) fn rail_state(row: &RadarRow) -> (&'static str, Color) {
    if row.done { return ("✓", theme::EMERALD); }
    match row.state {
        "working" | "running-tool" => ("●", theme::CYAN),
        "waiting-permission" | "waiting-answer" => ("◆", theme::AMBER),
        "error" => ("×", theme::RUBY),
        "idle" | "interrupted" | "host-alive" | "host-exited" | "ended" => ("○", theme::MUTED),
        _ => ("◌", theme::MUTED),
    }
}

/// The rail card of a session: identity/model, the stable observed mission title when one was observed (a session
/// without one has no row for it: the rail never says what it did not see), then readable state and age.
fn rail_card(family: &Family, width: usize, reserved: usize, selected: bool) -> (Vec<Span<'static>>, Option<Vec<Span<'static>>>, Vec<Span<'static>>) {
    let row = family.row;
    let who = theme::identity_of(&row.agent, row.source.as_deref());
    let brand = Style::new().fg(if is_active(row.state) { who.color } else { theme::MUTED });
    let title_style = if is_active(row.state) { brand.add_modifier(Modifier::BOLD) } else { quiet(selected) };
    let cursor = if selected { Span::styled(CURSOR, Style::new().fg(who.color).add_modifier(Modifier::BOLD)) } else { gutter(false) };
    let (symbol, colour) = rail_state(row);
    let state = Span::styled(symbol, Style::new().fg(colour).add_modifier(Modifier::BOLD));
    let mut top = vec![cursor, state, Span::raw(" "), Span::styled(who.icon, brand)];
    // Keep a readable program label and one gap even when the full model
    // identifier is longer than the rail. Never discard the child markers.
    let available = width.saturating_sub(cells(&top) + 1 + END + reserved);
    let label = family.label_in(available);
    top.push(Span::styled(format!(" {label}"), title_style));
    let room = available.saturating_sub(wide(&label) + 1);
    if !family.model.is_empty() && room >= 3 {
        top.push(Span::styled(format!(" {}", cut(&family.model, room)), quiet(selected)));
    }
    let top = cut_spans(top, width);

    let second = row.task.as_deref().or(row.nick.as_deref()).map(|task| {
        let title = Span::styled(clip(task, width.saturating_sub(6 + END)), Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD));
        pane(vec![blank(4), Span::styled("· ", quiet(selected)), title], selected, width)
    });

    let mut status = vec![blank(4), Span::styled(symbol, Style::new().fg(colour)), Span::raw(" ")];
    let mut activity = if row.done { "finalizada" } else { row_word(row) }.to_owned();
    let room = width.saturating_sub(cells(&status) + END);
    if let Some(tool) = row.tool.as_deref().filter(|_| !row.done && is_active(row.state)) {
        let extra = wide(" · ");
        if wide(&activity) + extra < room {
            activity.push_str(&format!(" · {}", cut(tool, room - wide(&activity) - extra)));
        }
    }
    if !family.age.is_empty() {
        for gap in [" · ", " "] {
            if wide(&activity) + wide(gap) + wide(&family.age) <= room {
                activity.push_str(&format!("{gap}{}", family.age));
                break;
            }
        }
    }
    status.push(Span::styled(cut(&activity, room), quiet(selected)));
    let third = pane(status, selected, width);
    (top, second, third)
}

fn cut_spans(spans: Vec<Span<'static>>, width: usize) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    let mut remaining = width;
    for span in spans {
        if remaining == 0 { break; }
        let content = span.content.as_ref();
        if span.width() <= remaining {
            remaining -= span.width();
            out.push(span);
        } else {
            let clipped = cut(content, remaining);
            remaining = remaining.saturating_sub(wide(&clipped));
            out.push(Span::styled(clipped, span.style));
        }
    }
    out
}

/// A project's rows, their tree lines and the range covered by the selection.
struct Block {
    rows: Vec<(Vec<Span<'static>>, usize)>,
    selected: Option<Range<usize>>,
    context_end: Option<usize>,
}

fn block(group: &Project, columns: Columns, width: usize, selected: Option<usize>) -> Block {
    let mut out = Block { rows: Vec::new(), selected: None, context_end: None };
    let push = |spans: Vec<Span<'static>>, line: usize, out: &mut Block| {
        if selected == Some(line) {
            out.selected = Some(out.rows.len()..out.rows.len() + 1);
        }
        out.rows.push((spans, line));
    };
    if let Some((at, line)) = group.header {
        if let Some((name, collapsed, sessions)) = heading(line) {
        let picked = selected == Some(at);
        push(banded(project(name, collapsed.then_some(sessions), group.inside, picked), picked), at, &mut out);
        }
    }
    for family in &group.families {
        push(session_row(family, columns, width, selected == Some(family.at)), family.at, &mut out);
        if family.open {
            for (at, kid, last) in &family.kids {
                push(kid_row(kid, *last, columns, width, selected == Some(*at)), *at, &mut out);
            }
            if selected == Some(family.at) { out.context_end = Some(out.rows.len()); }
        }
    }
    out
}

/// The family heads and their line ranges.
/// As in `projects`, a header or section breaks the family: even an orphan just after it starts a new one.
fn session_families(tree: &[TreeLine]) -> impl Iterator<Item = (&RadarRow, Range<usize>)> {
    let same_family = |prev: &TreeLine, next: &TreeLine| {
        !prev.is_header() && session(next).is_some_and(|(row, _)| row.depth > 0)
    };
    let mut at = 0;
    tree.chunk_by(same_family).filter_map(move |lines| {
        let start = at;
        at += lines.len();
        let (row, _) = session(&lines[0])?;
        Some((row, start..at))
    })
}

/// Drawing and hit testing must see the same sessions in the same order.
pub(super) fn orbit_families(tree: &[TreeLine]) -> impl Iterator<Item = (&RadarRow, Range<usize>)> {
    session_families(tree).filter(|(row, _)| !row.done)
}

/// The moons of the orbit (bandeja-riel-orbita S12): one per root session of `tree` the rail lists, in its order, with
/// what its agent does, its brand's colour and whether the cursor stands on it or on one of its sub-agents. A folded
/// project lists no session, so its sessions have no moon either. How far round each one is comes from `travel`.
pub(super) fn moons(tree: &[TreeLine], selected: Option<usize>, travel: &Travel) -> Vec<Moon> {
    orbit_families(tree)
        .map(|(row, lines)| Moon {
            doing: doing(row),
            colour: theme::identity_of(&row.agent, row.source.as_deref()).color,
            selected: selected.is_some_and(|at| lines.contains(&at)),
            leg: travel.leg(&row.id),
        })
        .collect()
}

/// Running a tool is work, so it keeps the same bright marker as a working session.
fn doing(row: &RadarRow) -> Doing {
    match row.state {
        "error" => Doing::Failed,
        "waiting-permission" | "waiting-answer" => Doing::Waiting,
        "working" | "running-tool" => Doing::Working,
        _ => Doing::Idle,
    }
}

/// The narrowest inner width that shows every column of `tree` whole, nothing cut and nothing stretched.
pub(super) fn natural_width(tree: &[TreeLine]) -> usize {
    MARGIN + Columns::natural(&projects(tree, None)).total()
}

/// The list of `tree` for an inner width of `width` cells, `selected` being the selected tree line.
pub(super) fn roster(tree: &[TreeLine], selected: Option<usize>, width: usize) -> Roster {
    let projects = projects(tree, selected);
    if projects.is_empty() {
        return Roster::default();
    }
    let room = width.saturating_sub(MARGIN);
    // As many lists side by side as show every column whole, never more than there are projects. How many, and which
    // projects each one takes, is decided with nothing selected: moving the selection opens and closes sessions, and
    // a project must not change lists because of it.
    let headings = tree.iter().filter_map(|line| heading(line).map(|(name, collapsed, sessions)| cells(&project(name, collapsed.then_some(sessions), false, false)) + END));
    let whole = headings.chain([Columns::natural(&self::projects(tree, None)).total()]).max().unwrap_or(0);
    let lists = ((room + GAP_X) / (whole + GAP_X)).clamp(1, projects.len());
    let list_width = (room.saturating_sub(GAP_X * (lists - 1))) / lists;
    let columns = Columns::natural(&projects).fit(list_width);
    let row_width = list_width.min(MAX_WIDTH.max(columns.total()));
    // Top to bottom, then left to right: a list takes projects until it is as tall as an even share of them all.
    let closed: Vec<usize> = projects.iter().map(|project| usize::from(project.header.is_some()) + project.families.len()).collect();
    let share = closed.iter().map(|rows| rows + GAP_Y).sum::<usize>().div_ceil(lists);
    let blocks: Vec<Block> = projects.iter().map(|project| block(project, columns, row_width, selected)).collect();
    let mut out = Roster::default();
    let (mut list, mut y, mut taken) = (0, 0, 0);
    for (block, closed) in blocks.into_iter().zip(closed) {
        if taken > 0 && taken + closed > share && list + 1 < lists {
            list += 1;
            (y, taken) = (0, 0);
        }
        taken += closed + GAP_Y;
        if let Some(rows) = block.selected {
            out.selected = Some(y + rows.start..y + rows.end);
            out.context_end = block.context_end.map(|end| y + end);
        }
        let x = MARGIN + list * (list_width + GAP_X);
        let rows = block.rows.len();
        for (row, (spans, line)) in block.rows.into_iter().enumerate() {
            out.marks.push(Mark { x, y: y + row, spans, line: Some(line) });
        }
        out.height = out.height.max(y + rows);
        y += rows + GAP_Y;
    }
    out
}

#[cfg(test)]
#[test]
fn comparison_badge_is_drawn_on_the_real_session_row_without_replacing_its_agent_name() {
    let row = RadarRow {
        id: "session-a".into(), depth: 0, agent: "claude".into(), source: None,
        project: Some("C:/repo-worktrees/one".into()), model: Some("claude-sonnet".into()),
        state: "working", word: "ejecutando", age_ms: 1_000, open_tools: 0, role: None,
        unread: false, alias: None, done: false, tool: None, nick: Some("≋pair001 · A · tests".into()), task: None,
    };
    let tree = [TreeLine::Session { row, last: false }];
    let listed = roster(&tree, None, 80);
    let text: String = listed.marks[0].spans.iter().map(|span| span.content.as_ref()).collect();
    assert!(text.contains("claude"), "the real agent name remains visible: {text}");
    assert!(text.contains("≋pair001 · A"), "the exact comparison side is drawn on the live session row: {text}");
}

/// A sub-agent as a dot of the rail (bandeja-riel-orbita S9): ruby when it failed, amber while it waits for the user,
/// cyan while it works, quiet otherwise.
fn dot(kid: &RadarRow) -> Span<'static> {
    let colour = match kid.state {
        "error" => theme::RUBY,
        "waiting-permission" | "waiting-answer" => theme::AMBER,
        "working" | "running-tool" => theme::CYAN,
        _ => theme::MUTED,
    };
    Span::styled(UNREAD, Style::new().fg(colour))
}

/// The cursor of the rail: `❯` in the colour of the agent it stands on (S9: «el cursor toma el color del agente»).
fn rail_gutter(selected: bool, colour: Color) -> Span<'static> {
    if selected { Span::styled(CURSOR, Style::new().fg(colour).add_modifier(Modifier::BOLD)) } else { Span::raw("  ") }
}

/// How far into the night a hairline of the rail is at its first cell and at its last.
const HAIRLINE: (f32, f32) = (0.55, 0.95);
/// How much of the light's colour the pane of the rail's selected row has at its first cell.
const PANE_LIGHT: f32 = 0.13;
/// How much of that light is gone at the pane's last cell.
const PANE_END: f32 = 0.85;

// Why these fades are a hue into the night and not a grey into it (`theme::FAINT`, `theme::SELECTED_BG`): `/theme`
// recolours a mix by finding the two colours it lies between (`theme::derived`), and the theme's greys and dark
// backgrounds sit on nearly one line, so a grey fade is found between a different pair at every cell and comes out in
// patches under the other themes. A fade of a hue is found between its own two colours. `roster/tests.rs` pins it.

/// The colour of a hairline of the rail `along` it (0 at its first cell, 1 at its last): the night sky's dim violet
/// (`theme::CALM`, the constellation's stars at rest), about as quiet as its lines, fading into the night.
fn hairline_ink(along: f32) -> Color {
    theme::mix(theme::CALM, NIGHT, HAIRLINE.0 + (HAIRLINE.1 - HAIRLINE.0) * along.clamp(0.0, 1.0))
}

/// A hairline of the rail, `cells` wide: a rule that fades into the night from its first cell to its last
/// (`hairline_ink`). Every cell is a mix of two of the theme's colours, so `/theme` recolours it.
pub(super) fn hairline(cells: usize) -> Vec<Span<'static>> {
    thread_local! {
        static HAIRLINE_CACHE: std::cell::RefCell<std::collections::HashMap<usize, Vec<Span<'static>>>> = std::cell::RefCell::default();
    }
    HAIRLINE_CACHE.with_borrow_mut(|cache| {
        if let Some(spans) = cache.get(&cells) {
            return spans.clone();
        }
        let last = cells.saturating_sub(1).max(1) as f32;
        let spans: Vec<Span<'static>> = (0..cells).map(|at| Span::styled("─", Style::new().fg(hairline_ink(at as f32 / last)))).collect();
        if cache.len() >= 32 {
            cache.clear();
        }
        cache.insert(cells, spans.clone());
        spans
    })
}

/// The band under the selected row of the rail `along` it (0 at its first cell, 1 at its last): the night with a little
/// of the light the keys have everywhere (`theme::CYAN`, `PANE_LIGHT`), less of it at every cell (`PANE_END`).
fn pane_ink(along: f32) -> Color {
    theme::mix(NIGHT, theme::CYAN, PANE_LIGHT * (1.0 - PANE_END * along.clamp(0.0, 1.0)))
}

/// Precomputed per-column background band colors for `pane` at `width`.
fn pane_colors(width: usize) -> std::rc::Rc<Vec<Color>> {
    thread_local! {
        static PANE_CACHE: std::cell::RefCell<std::collections::HashMap<usize, std::rc::Rc<Vec<Color>>>> = std::cell::RefCell::default();
    }
    PANE_CACHE.with_borrow_mut(|cache| {
        if let Some(colors) = cache.get(&width) {
            return std::rc::Rc::clone(colors);
        }
        let last = width.saturating_sub(1).max(1) as f32;
        let colors = std::rc::Rc::new((0..width).map(|x| pane_ink(x as f32 / last)).collect());
        if cache.len() >= 32 {
            cache.clear();
        }
        cache.insert(width, std::rc::Rc::clone(&colors));
        colors
    })
}

/// Static 1-byte slices for ASCII so per-cell ASCII panes allocate zero `String`s.
const ASCII_BYTES: [u8; 128] = {
    let mut b = [0u8; 128];
    let mut i = 0;
    while i < 128 {
        b[i] = i as u8;
        i += 1;
    }
    b
};
const ASCII_TABLE: &str = match std::str::from_utf8(&ASCII_BYTES) {
    Ok(s) => s,
    Err(_) => unreachable!(),
};

/// The selected row of the rail as a pane of glass, not a slab: light comes in at its first cell and dissolves into
/// the night towards the last of the rail's `width` (`pane_ink`). A cell each, so the band changes under every one;
/// the text and its colours are the row's own.
fn pane(spans: Vec<Span<'static>>, selected: bool, width: usize) -> Vec<Span<'static>> {
    if !selected {
        return spans;
    }
    let colors = pane_colors(width);
    let last = width.saturating_sub(1).max(1) as f32;
    let band_at = |x: usize| colors.get(x).copied().unwrap_or_else(|| pane_ink(x as f32 / last));
    let mut out = Vec::with_capacity(width);
    let mut x = 0;
    for span in &spans {
        let s = span.content.as_ref();
        if s.is_ascii() {
            for &b in s.as_bytes() {
                let sym = &ASCII_TABLE[b as usize..b as usize + 1];
                let band = band_at(x);
                x += if b >= 0x20 && b != 0x7f { 1 } else { wide(sym) };
                out.push(Span::styled(sym, span.style.bg(band)));
            }
        } else {
            for cell in span.styled_graphemes(Style::default()) {
                let band = band_at(x);
                x += wide(cell.symbol);
                out.push(Span::styled(cell.symbol.to_owned(), cell.style.bg(band)));
            }
        }
    }
    while x < width {
        let band = band_at(x);
        x += 1;
        out.push(Span::styled(" ", Style::new().bg(band)));
    }
    out
}

/// The row of a sub-agent under its session on the rail: its branch, its role and what it does, and its dot at the right.
fn rail_kid(kid: &RadarRow, last: bool, picked: bool, width: usize) -> Vec<Span<'static>> {
    let branch = alert_colour(kid.state).map_or(quiet(picked), |colour| Style::new().fg(colour));
    let text = if kid.state == "idle" && !picked { quiet(picked) } else { Style::new().fg(if picked { theme::TEXT } else { theme::NEUTRAL }) };
    let indent = 2 * kid.depth;
    let room = width.saturating_sub(2 + indent + 2 + GAP + 1 + END);
    let label = format!("{} · {}", kid.role.as_deref().unwrap_or(NO_ROLE), kid.word);
    let left = vec![gutter(picked), blank(indent), Span::styled(if last { "└ " } else { "├ " }, branch), Span::styled(cut(&label, room), text)];
    pane(joined(left, vec![dot(kid), blank(END)], width, false), picked, width)
}

// ---------- The list of the designs ----------

/// How far the mission of a session has come: the stages it has reached, of all the ones a mission goes through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stage {
    pub(super) reached: u8,
    pub(super) all: u8,
    /// Display-only: not a freshly checked worktree or advice to merge.
    pub(super) recovered: bool,
}

impl Stage {
    pub(super) fn from_phase(phase: crate::aether::mission_card::Phase, recovered: bool) -> Self {
        use crate::aether::mission_card::Phase;
        Self { reached: phase as u8 + 1, all: Phase::Ready as u8 + 1, recovered }
    }

    /// The last stage: its branch waits to be joined.
    fn ready(self) -> bool {
        self.reached >= self.all
    }

    pub(super) fn share(self) -> f64 {
        f64::from(self.reached) / f64::from(self.all.max(1))
    }
}

/// What a design says a root session does. Only what was observed: a session with no mission linked to it has no stage,
/// so it gets its state in words and never a bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Telling {
    /// It needs the user, or it failed: the word and its colour, one of the theme's constants.
    Alert(&'static str, Color),
    /// It works on a mission.
    Mission(Stage),
    /// It works: what it is doing, in a word or two.
    Working(String),
    /// It finished.
    Done(&'static str),
    /// It rests.
    Resting,
}

fn row_word(row: &RadarRow) -> &'static str {
    if row.word.ends_with(" · PTY") { row.word } else { word(row.state) }
}

pub(super) fn telling(row: &RadarRow, stage: Option<Stage>) -> Telling {
    if let Some(colour) = alert_colour(row.state) { return Telling::Alert(row_word(row), colour); }
    if row.state == "interrupted" && stage.is_some_and(|s| s.recovered) {
        return Telling::Alert(row_word(row), theme::MUTED);
    }
    let works = doing(row) == Doing::Working && !row.done;
    match stage {
        Some(stage) if stage.recovered && matches!(row.state, "working" | "running-tool" | "host-alive" | "idle") => Telling::Mission(stage),
        Some(stage) if stage.recovered => Telling::Resting,
        Some(stage) if stage.ready() && !works => Telling::Done("Listo para unir"),
        Some(stage) if works || row.state == "host-alive" => Telling::Mission(stage),
        _ if row.done => Telling::Done("Terminó"),
        _ if works => Telling::Working(match row.tool.as_deref() {
            Some(tool) => format!("{} · {}", word(row.state), clean(tool, MAX_FIELD)),
            None => word(row.state).to_owned(),
        }),
        _ => Telling::Resting,
    }
}

/// The stage the board noted for a session (`Content::stages`).
pub(super) fn stage_of(stages: &[(String, Stage)], id: &str) -> Option<Stage> {
    stages.iter().find(|(of, _)| of == id).map(|(_, stage)| *stage)
}

/// The one name a design calls a session by: the one this computer gave its terminal, what it was seen to be at, or
/// its program's. Its icon says the program already.
pub(super) fn called(row: &RadarRow) -> String {
    row.alias.as_deref().or(row.nick.as_deref()).map(|name| clean(name, MAX_FIELD)).filter(|name| !name.is_empty())
        .unwrap_or_else(|| clean(theme::display_name(&row.agent, row.source.as_deref()), MAX_FIELD))
}

/// Every root session of `tree` with the lines it takes, in the tree's order, the finished ones included.
pub(super) fn roots(tree: &[TreeLine]) -> impl Iterator<Item = (&RadarRow, Range<usize>)> {
    session_families(tree)
}

/// Cells of the bar of a mission's stages.
const STAGE_BAR: usize = 12;

/// The list of the designs: two rows per active session and per Órbita portrait, even at rest.
/// Other resting sessions share an icon strip. The same tree lines as `rail` drive the keys,
/// scroll and clicks. The selected family opens in place. `airy` parts the sessions with a blank row.
pub(super) fn brief(tree: &[TreeLine], selected: Option<usize>, stages: &[(String, Stage)], width: usize, airy: bool) -> Roster {
    let mut out = Roster::default();
    let mut y = 0;
    let air = usize::from(airy);
    let place = |out: &mut Roster, x: usize, y: usize, spans: Vec<Span<'static>>, line: Option<usize>| {
        if line.is_some() && line == selected {
            let start = out.selected.as_ref().map_or(y, |rows| rows.start);
            out.selected = Some(start..y + 1);
        }
        out.height = out.height.max(y + 1);
        out.marks.push(Mark { x, y, spans, line });
    };
    for group in projects(tree, selected) {
        if let Some((at, (name, collapsed, sessions))) = group.header.and_then(|(at, line)| Some((at, heading(line)?))) {
            let picked = selected == Some(at);
            let suffix = if collapsed { format!(" · {sessions}") } else { String::new() };
            let mark = if collapsed { "▸ " } else { "" };
            let style = if picked { Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD) } else { quiet(false) };
            let name = cut(name, width.saturating_sub(wide(mark) + wide(&suffix) + END));
            place(&mut out, 0, y, pane(vec![Span::styled(format!("{mark}{name}{suffix}"), style)], picked, width), Some(at));
            y += 1;
            if collapsed || group.families.is_empty() {
                y += air;
                continue;
            }
        }
        let mut resting = Vec::new();
        for family in &group.families {
            let stage = stage_of(stages, &family.row.id);
            let telling = telling(family.row, stage);
            let portrait = orbit_portrait(family.row);
            if telling == Telling::Resting && portrait.is_none() {
                resting.push(family);
                continue;
            }
            let picked = selected == Some(family.at);
            out.margin_cursor |= picked;
            let [first, second] = brief_card(family, &telling, stage, portrait, picked, width);
            place(&mut out, 0, y, first, Some(family.at));
            place(&mut out, 0, y + 1, second, Some(family.at));
            y += 2;
            if family.open {
                for (at, kid, last) in &family.kids {
                    place(&mut out, 0, y, rail_kid(kid, *last, selected == Some(*at), width), Some(*at));
                    y += 1;
                }
            }
            y += air;
        }
        if resting.is_empty() { continue; }
        // The count, or the one the cursor is on: moving over the icons names them one by one in the same row.
        let on = resting.iter().find(|family| family.open);
        let picked = on.is_some_and(|family| selected == Some(family.at));
        let named = on.copied().or_else(|| (resting.len() == 1).then_some(resting[0]));
        let age = named.map(|family| family.age.clone()).unwrap_or_default();
        let ink = if picked { Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD) } else { quiet(false) };
        let room = width.saturating_sub(wide(&age) + GAP + END);
        let title = match named {
            Some(family) => family.compact_title(room, ink, picked),
            None => vec![Span::styled(cut(&format!("{} en reposo", resting.len()), room), ink)],
        };
        let row = joined(title, vec![Span::styled(age, quiet(picked)), blank(END)], width, false);
        place(&mut out, 0, y, pane(row, picked, width), on.map(|family| family.at));
        y += 1;
        let across = (width / 2).max(1);
        for (n, family) in resting.iter().enumerate() {
            let who = theme::identity_of(&family.row.agent, family.row.source.as_deref());
            let lit = family.open || family.row.unread;
            let style = Style::new().fg(if lit { who.color } else { theme::mix(NIGHT, who.color, 0.55) });
            let style = if family.open { style.bg(theme::SELECTED_BG).add_modifier(Modifier::BOLD) } else { style };
            place(&mut out, n % across * 2, y + n / across, vec![Span::styled(who.icon, style)], Some(family.at));
        }
        y += resting.len().div_ceil(across);
        for (at, kid, last) in on.iter().flat_map(|family| &family.kids) {
            place(&mut out, 0, y, rail_kid(kid, *last, selected == Some(*at), width), Some(*at));
            y += 1;
        }
        y += air;
    }
    out
}

/// Órbita's little portraits: ten by eight dots fit in the five cells at the start of each
/// of the two existing rows. A single ink leaves the eyes transparent.
fn orbit_portrait(row: &RadarRow) -> Option<[&'static str; 2]> {
    if super::interface::current() != super::interface::Interface::Orbit { return None; }
    super::sprite::miniature(theme::display_name(&row.agent, row.source.as_deref()))
}

/// The two rows of a named session in `brief`.
fn brief_card(family: &Family, telling: &Telling, stage: Option<Stage>, portrait: Option<[&'static str; 2]>, picked: bool, width: usize) -> [Vec<Span<'static>>; 2] {
    let who = theme::identity_of(&family.row.agent, family.row.source.as_deref());
    let mut marks = Vec::new();
    if family.row.unread { marks.extend([Span::raw(" "), unread()]); }
    if !family.open && !family.kids.is_empty() {
        let rows: Vec<&RadarRow> = family.kids.iter().map(|(_, kid, _)| *kid).collect();
        marks.extend([Span::raw(" "), kids(&rows, picked)]);
    }
    let age = vec![Span::styled(family.age.clone(), quiet(picked)), blank(END)];
    // Keep the parent's silhouette stable as the child count gives way to the open
    // branch. The label and status can shorten; never overwrite the marks or age.
    let portrait = portrait.filter(|[head, _]| {
        let indent = wide(head) + 1;
        if !family.kids.is_empty() || matches!(telling, Telling::Resting) {
            return width >= indent + 3 + (cells(&marks) + END).max(GAP + cells(&age));
        }
        let status = match telling {
            Telling::Alert(label, _) | Telling::Done(label) => wide(label),
            Telling::Mission(_) => STAGE_BAR,
            _ => wide(word(family.row.state)),
        };
        width >= indent + (status + GAP + cells(&age)).max(NAME_MIN + cells(&marks) + END)
    });
    let [head, feet] = portrait.unwrap_or([who.icon, " "]);
    let indent = wide(head) + 1;
    let room = width.saturating_sub(indent + cells(&marks) + END);
    let ink = if picked { theme::CYAN } else { theme::TEXT };
    let brand = Style::new().fg(who.color);
    let mut first = vec![Span::styled(head, brand), blank(1)];
    let name = Style::new().fg(ink).add_modifier(Modifier::BOLD);
    first.extend(family.compact_title(room, name, picked));
    first.extend(marks);
    // Keep the selected name's full click target even without the pane. The age already
    // anchors the second row at the far edge.
    if picked {
        first.push(blank(width.saturating_sub(cells(&first))));
    }
    let room = width.saturating_sub(indent + GAP + cells(&age));
    let mut second = if portrait.is_some() { vec![Span::styled(feet, brand), blank(1)] } else { vec![blank(2)] };
    let draw_stage = |spans: &mut Vec<Span<'static>>, stage: Stage, room: usize| {
        let bar = STAGE_BAR.min(room);
        if bar == 0 { return; }
        let filled = ((bar as f64 * stage.share()).round() as usize).clamp(usize::from(stage.reached > 0), bar);
        spans.push(Span::styled("━".repeat(filled), Style::new().fg(who.color)));
        spans.push(Span::styled("━".repeat(bar - filled), Style::new().fg(theme::TRACK)));
        let count = format!(" {}/{} ", stage.reached, stage.all);
        if room >= bar + 1 + count.len() {
            spans.push(blank(1));
            spans.push(Span::styled(count, Style::new().fg(theme::NEUTRAL).bg(theme::tint(theme::CYAN)).add_modifier(Modifier::BOLD)));
        }
    };
    match telling {
        Telling::Alert(word, colour) => {
            second.push(Span::styled(cut(word, room), Style::new().fg(*colour).add_modifier(Modifier::BOLD)));
            let left = room.saturating_sub(wide(word) + 1);
            if let Some(stage) = stage.filter(|s| left >= 5 && (s.recovered || matches!(family.row.state, "waiting-permission" | "waiting-answer"))) {
                second.push(blank(1));
                draw_stage(&mut second, stage, left);
            }
        }
        Telling::Done(word) => second.push(Span::styled(cut(word, room), Style::new().fg(theme::EMERALD))),
        Telling::Working(what) => second.push(Span::styled(cut(what, room), quiet(picked))),
        Telling::Resting => second.push(Span::styled(cut(word(family.row.state), room), quiet(picked))),
        Telling::Mission(stage) => draw_stage(&mut second, *stage, room),
    }
    [first, joined(second, age, width, false)]
}

/// The list of «Riel · Órbita» (bandeja-riel-orbita S9) for an inner width of `width`: one list, the projects as quiet
/// headings and every root session as one row with its state mark, its brand icon, its name and, while its
/// sub-agents are not listed under it, one dot per sub-agent at the right (ruby for one that failed). The same tree
/// lines as `roster`, each carried by exactly one row, so the keys, the scroll and a click work on it the same way;
/// the selected row has the cursor in its agent's colour and the pane of light (`pane`). A project's name is followed
/// by a hairline that fades out (`hairline`), where the row has room for one. No model, no state word, no age:
/// standing on a session says them (`tui::render_peek`).
pub(super) fn rail(tree: &[TreeLine], selected: Option<usize>, width: usize) -> Roster {
    let mut out = Roster::default();
    let mut y = 0;
    for group in projects(tree, selected) {
        let mut rows: Vec<(Vec<Span<'static>>, usize)> = Vec::new();
        if let Some((at, line)) = group.header {
            if let Some((name, collapsed, sessions)) = heading(line) {
            let picked = selected == Some(at);
            let style = Style::new().fg(if group.inside || picked { theme::NEUTRAL } else { theme::MUTED });
            let disclosure = if collapsed { "▸ " } else { "▾ " };
            let suffix = if collapsed { format!(" · {sessions}") } else { String::new() };
            let mark = Span::styled(disclosure, if picked { Style::new().fg(theme::CYAN) } else { style });
            let mut spans = if picked { vec![gutter(true), mark] } else { vec![mark] };
            spans.push(Span::styled(cut(name, width.saturating_sub(cells(&spans) + wide(&suffix))), style));
            if collapsed { spans.push(Span::styled(suffix, quiet(picked))); }
            // The hairline after the name: a cell of air, at least two of line, and the row's free last cell.
            let line = width.saturating_sub(cells(&spans) + 1 + END);
            if line >= 2 {
                spans.push(blank(1));
                spans.extend(hairline(line));
                spans.push(blank(END));
            }
            rows.push((pane(spans, picked, width), at));
            }
        }
        for family in &group.families {
            let row = family.row;
            let picked = selected == Some(family.at);
            let dots: Vec<Span<'static>> = if family.open { Vec::new() } else { family.kids.iter().map(|(_, kid, _)| dot(kid)).collect() };
            let mut marks = Vec::new();
            if row.unread {
                marks.extend([Span::raw(" "), unread()]);
            }
            let reserved = cells(&marks) + dots.len() + usize::from(!dots.is_empty());
            let (top, title, status) = rail_card(family, width, reserved, picked);
            let mut top = top;
            let dots_room = width.saturating_sub(cells(&top) + cells(&marks) + END).min(dots.len());
            top.extend(marks);
            if dots_room > 0 { top.push(Span::raw(" ")); }
            top.extend(dots.into_iter().take(dots_room));
            rows.push((pane(top, picked, width), family.at));
            rows.extend(title.map(|title| (title, family.at)));
            rows.push((status, family.at));
            if family.open {
                for (at, kid, last) in &family.kids {
                    rows.push((rail_kid(kid, *last, selected == Some(*at), width), *at));
                }
            }
        }
        for (row, (spans, line)) in rows.into_iter().enumerate() {
            // A card is as many rows as it has something to say: every one of them is the selected line.
            if selected == Some(line) {
                let start = out.selected.as_ref().map_or(y + row, |rows| rows.start);
                out.selected = Some(start..y + row + 1);
            }
            out.marks.push(Mark { x: 0, y: y + row, spans, line: Some(line) });
        }
        let taken = out.marks.iter().filter(|mark| mark.y >= y).count();
        out.height = y + taken;
        y += taken + GAP_Y;
    }
    out
}
