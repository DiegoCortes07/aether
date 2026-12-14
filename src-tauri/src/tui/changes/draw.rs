//! How «Cambios» looks: the strip of the full-screen views on top, the files at the left and the diff or the text at the
//! right, each in its frame (the lit one has the keys), the keys at the bottom. The files are a table: what happened to
//! each, its name and folder, the weight of what was added and removed. The right border of a file is a map of its
//! changes. Drawing and clicking read the same `geometry` and the same `hints`.
use super::editor::{self, Editor};
use super::{Ask, By, Changes, DiffRow, Item, Pane, Shown, Target, View};
use crate::aether::changes::{Author, Evidence, Head, Row, State, Who};
use crate::tui::{chat, theme, universe};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};
use ratatui::Frame;
use std::path::Path;

/// Under this width the list has no file beside it.
const SPLIT: u16 = 90;
/// A line longer than this is drawn without colours: no one reads them there, and colouring it on every frame costs.
const COLOURED: usize = 2_000;

/// Where each part is drawn, and where a click finds it. A part that is not on screen is empty.
pub(super) struct Geometry {
    /// The frame of the list, and its lines inside.
    side: Rect,
    pub(super) list: Rect,
    /// The frame of the file, and its lines inside.
    pub(super) file: Rect,
    pub(super) text: Rect,
    /// The question that waits, under the lines.
    pub(super) ask: Rect,
    pub(super) hints: Rect,
}

pub(super) fn geometry(area: Rect, view: &View) -> Geometry {
    let body = Rect::new(area.x + 1, area.y + 2, area.width.saturating_sub(2), area.height.saturating_sub(4));
    let hints = Rect::new(area.x + 2, area.bottom().saturating_sub(1), area.width.saturating_sub(4), area.height.min(1));
    let none = Rect::new(body.x, body.y, 0, 0);
    // The file the user went into has the whole width: it is what they came for.
    let (side, file) = if view.editor.is_some() || view.pane == Pane::File {
        (none, body)
    } else if area.width >= SPLIT {
        let w = (body.width * 2 / 5).min(60);
        (Rect { width: w, ..body }, Rect::new(body.x + w + 1, body.y, body.width - w - 1, body.height))
    } else {
        (body, none)
    };
    let list = if side.width < 4 || side.height < 3 { side } else { Rect::new(side.x + 1, side.y + 1, side.width - 2, side.height - 2) };
    // Inside the frame: a row that says whose the file is, a rule, the lines.
    let mut text = if file.width < 4 || file.height < 5 { none } else { Rect::new(file.x + 2, file.y + 3, file.width - 4, file.height - 4) };
    let ask = match view.ask {
        Some(_) if file.width >= 4 && file.height >= 6 => Rect::new(file.x + 1, file.bottom() - 4, file.width - 2, 3),
        _ => none,
    };
    // The caret is never under the question: a conflict leaves the text alive.
    text.height = text.height.saturating_sub(ask.height);
    Geometry { side, list, file, text, ask, hints }
}

/// Cells of the line numbers of a file of `lines` lines and the gap after them.
pub(super) fn gutter(lines: usize) -> usize {
    lines.max(1).ilog10() as usize + 1 + 3
}

/// A key as it is written, what it does, and the key a click on it presses.
type Hint = (&'static str, &'static str, Option<KeyEvent>);

fn press(code: KeyCode) -> Option<KeyEvent> {
    Some(KeyEvent::new(code, KeyModifiers::NONE))
}

fn ctrl(c: char) -> Option<KeyEvent> {
    Some(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
}

fn hints(view: &View) -> Vec<Hint> {
    if view.editor.is_some() {
        return vec![("Ctrl+S", "guardar", ctrl('s')), ("Ctrl+Z", "deshacer", ctrl('z')), ("Ctrl+K", "quitar línea", ctrl('k')), ("Esc", "volver", press(KeyCode::Esc))];
    }
    let other = if view.by == By::Agent { "por proyecto" } else { "por agente" };
    match (view.selected(), view.pane) {
        (None, _) => vec![("r", "releer", press(KeyCode::Char('r')))],
        (_, Pane::List) => vec![
            ("j k", "moverte", None),
            ("Enter", "abrir", press(KeyCode::Enter)),
            ("e", "editar", press(KeyCode::Char('e'))),
            ("Tab", other, press(KeyCode::Tab)),
            ("r", "releer", press(KeyCode::Char('r'))),
        ],
        (_, Pane::File) => vec![("j k", "línea", None), ("n", "siguiente cambio", press(KeyCode::Char('n'))), ("e", "editar aquí", press(KeyCode::Char('e'))), ("Esc", "lista", press(KeyCode::Esc))],
    }
}

/// The question that waits: what happened, what it means, and the answers.
fn question(ask: &Ask) -> (String, &'static str, Vec<Hint>) {
    match ask {
        Ask::Live(name, editing) => (
            if *editing { format!("{name} está editando este archivo ahora") } else { format!("{name} sigue trabajando y ya editó este archivo") },
            "Puede volver a escribirlo y perder de vista lo tuyo.",
            vec![("Ctrl+S", "guardar igual", ctrl('s')), ("Esc", "seguir editando", press(KeyCode::Esc))],
        ),
        Ask::Conflict(_) => (
            "El archivo cambió en disco desde que lo abriste".into(),
            "No se guardó nada.",
            vec![("Ctrl+R", "cargar la del disco", ctrl('r')), ("Ctrl+O", "guardar la mía encima", ctrl('o')), ("Esc", "seguir editando", press(KeyCode::Esc))],
        ),
        Ask::Discard => ("Hay cambios sin guardar".into(), "", vec![("Ctrl+D", "descartarlos", ctrl('d')), ("Esc", "seguir editando", press(KeyCode::Esc))]),
    }
}

const GAP: u16 = 2;

/// `pad`: the cells a key cap has at each side of its key.
fn hint_under(hints: Vec<Hint>, pad: usize, row: Rect, at: Position) -> Option<KeyEvent> {
    let mut x = row.x;
    for (key, word, press) in hints {
        let w = (key.chars().count() + 2 * pad + 1 + word.chars().count()) as u16;
        if row.contains(at) && (x..x + w).contains(&at.x) {
            return press;
        }
        x += w + GAP;
    }
    None
}

pub(super) fn hint_at(view: &View, g: &Geometry, at: Position) -> Option<KeyEvent> {
    match &view.ask {
        Some(ask) => hint_under(question(ask).2, 0, Rect::new(g.ask.x + 1, g.ask.bottom().saturating_sub(1), g.ask.width.saturating_sub(1), g.ask.height.min(1)), at),
        None => hint_under(hints(view), 1, g.hints, at),
    }
}

/// The hints with their keys in caps, as the key bar of the other screens; on the ground of a question, which is the
/// one of the caps, as bare words.
fn hint_spans(hints: &[Hint], caps: bool) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    for (i, (key, about, _)) in hints.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw(" ".repeat(usize::from(GAP))));
        }
        spans.push(if caps { theme::key(*key) } else { Span::styled(*key, Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)) });
        spans.push(Span::styled(format!(" {about}"), Style::new().fg(if caps { theme::MUTED } else { theme::TEXT })));
    }
    spans
}

const NAME: &str = " ± cambios ";
const TABS: [(By, &str); 2] = [(By::Agent, " por agente "), (By::Project, " por proyecto ")];

/// Where each grouping is on the strip.
fn tabs(area: Rect) -> impl Iterator<Item = (By, &'static str, Rect)> {
    let mut x = area.x + 1 + NAME.chars().count() as u16 + 2;
    TABS.into_iter().map(move |(by, label)| {
        let w = label.chars().count() as u16;
        let rect = Rect::new(x, area.y, w, 1);
        x += w + 1;
        (by, label, rect)
    })
}

pub(super) fn tab_at(area: Rect, at: Position) -> Option<By> {
    tabs(area).find(|(_, _, rect)| rect.contains(at)).map(|(by, _, _)| by)
}

/// Text from a file name or a tool, safe to put on the screen.
fn clean(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { '·' } else { c }).collect()
}

fn width(text: &str) -> usize {
    Span::raw(text).width()
}

/// `text` in at most `room` cells, its end kept: the end of a path says more than its start.
fn tail(text: &str, room: usize) -> String {
    if width(text) <= room {
        return text.to_owned();
    }
    let mut kept = text;
    while !kept.is_empty() && width(kept) + 1 > room {
        kept = &kept[kept.chars().next().map_or(0, char::len_utf8)..];
    }
    if room == 0 { String::new() } else { format!("…{kept}") }
}

/// `text` in at most `room` cells, its start kept.
fn head(text: &str, room: usize) -> String {
    if width(text) <= room {
        return text.to_owned();
    }
    let mut kept = text;
    while !kept.is_empty() && width(kept) + 1 > room {
        kept = &kept[..kept.len() - kept.chars().next_back().map_or(0, char::len_utf8)];
    }
    if room == 0 { String::new() } else { format!("{kept}…") }
}

fn put(buf: &mut Buffer, x: u16, y: u16, right: u16, spans: Vec<Span>) -> u16 {
    if y >= buf.area.bottom() || x >= right {
        return x;
    }
    buf.set_line(x, y, &Line::from(spans), right - x).0
}

/// `spans` against the right edge of the row; where they start.
fn put_right(buf: &mut Buffer, left: u16, y: u16, right: u16, spans: Vec<Span>) -> u16 {
    let w = spans.iter().map(Span::width).sum::<usize>() as u16;
    let x = right.saturating_sub(w).max(left);
    put(buf, x, y, right, spans);
    x
}

fn counts(added: Option<u32>, removed: Option<u32>) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    if let Some(n) = added.filter(|n| *n > 0) {
        spans.push(Span::styled(format!("+{n}"), Style::new().fg(theme::EMERALD)));
    }
    if let Some(n) = removed.filter(|n| *n > 0) {
        if !spans.is_empty() {
            spans.push(Span::raw(" "));
        }
        spans.push(Span::styled(format!("−{n}"), Style::new().fg(theme::RUBY)));
    }
    spans
}

/// The most cells the bar of a file takes.
const BAR: usize = 5;

/// What was added and removed as a bar of up to `BAR` cells, its share of each in its colour: a line or two are a short
/// one, and neither side is ever left out.
fn bar(added: Option<u32>, removed: Option<u32>) -> Vec<Span<'static>> {
    let (a, r) = (added.unwrap_or(0) as usize, removed.unwrap_or(0) as usize);
    let full = (a + r).min(BAR);
    let green = match (a, r) {
        (_, 0) => full,
        (0, _) => 0,
        _ => (full * a).div_ceil(a + r).clamp(1, full - 1),
    };
    let run = |n: usize, colour| Span::styled("━".repeat(n), Style::new().fg(colour));
    vec![run(green, theme::EMERALD), run(full - green, theme::RUBY), run(BAR - full, theme::FAINT)]
}

fn digits(n: Option<u32>) -> usize {
    n.filter(|n| *n > 0).map_or(0, |n| n.ilog10() as usize + 2)
}

/// `counts` in two columns of `wide` cells, so the files of a list line up.
fn counts_in(added: Option<u32>, removed: Option<u32>, wide: (usize, usize)) -> Vec<Span<'static>> {
    let cell = |sign: &str, n: Option<u32>, w: usize, colour| Span::styled(format!("{:>w$}", n.filter(|n| *n > 0).map_or(String::new(), |n| format!("{sign}{n}"))), Style::new().fg(colour));
    let gap = if wide.0 > 0 && wide.1 > 0 { " " } else { "" };
    vec![cell("+", added, wide.0, theme::EMERALD), Span::raw(gap), cell("−", removed, wide.1, theme::RUBY)]
}

fn mark(state: State) -> (&'static str, Color) {
    match state {
        State::Modified => ("~", theme::AMBER),
        State::Added | State::Untracked => ("+", theme::EMERALD),
        State::Deleted => ("−", theme::RUBY),
        State::Clean | State::Unknown => ("·", theme::MUTED),
    }
}

fn folder_name(path: &Path) -> String {
    clean(&path.file_name().unwrap_or(path.as_os_str()).to_string_lossy())
}

fn name_of(author: &Author) -> &str {
    theme::display_name(&author.agent, author.source.as_deref())
}

/// The icon of an agent: in its colour when it was seen editing, faded when only its folder says so.
fn icon(view: &View, who: &Who) -> Span<'static> {
    let author = &view.snapshot.authors[who.author];
    let id = theme::identity_of(&author.agent, author.source.as_deref());
    let colour = if who.evidence == Evidence::Observed { id.color } else { theme::mix(universe::NIGHT, id.color, 0.5) };
    Span::styled(id.icon.to_owned(), Style::new().fg(colour))
}

/// Draws the open view on the whole screen. `quit` is what an armed quit says.
pub(in crate::tui) fn render(frame: &mut Frame, changes: &Changes, quit: Option<&str>) {
    let Some(view) = &changes.view else { return };
    let area = frame.area();
    let g = geometry(area, view);
    frame.render_widget(Clear, area);
    frame.render_widget(Block::new().style(Style::new().fg(theme::TEXT).bg(universe::NIGHT)), area);
    strip(frame, area, view);
    if view.trees.is_none() {
        centred(frame, area, vec![Line::from(Span::styled("Leyendo los cambios…", Style::new().fg(theme::MUTED)))]);
    } else if view.items.is_empty() {
        let mut lines = universe::quiet_planet();
        lines.push(Line::default());
        lines.push(Line::from(Span::styled("Ningún archivo modificado", Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD))));
        lines.push(Line::from(Span::styled("Lo que cambien tus agentes aparece aquí.", Style::new().fg(theme::MUTED))));
        centred(frame, area, lines);
    } else {
        listed(frame, &g, view);
        match &view.editor {
            Some((target, editor)) => edited(frame, &g, view, target, editor),
            None if g.file.width > 0 => shown(frame, &g, view),
            None => {}
        }
        asked(frame, &g, view);
    }
    bottom(frame, &g, view, quit);
}

fn centred(frame: &mut Frame, area: Rect, lines: Vec<Line<'static>>) {
    let h = (lines.len() as u16).min(area.height.saturating_sub(3));
    let at = Rect::new(area.x, area.y + (area.height.saturating_sub(h)) / 2, area.width, h);
    frame.render_widget(Paragraph::new(lines).centered(), at);
}

fn strip(frame: &mut Frame, area: Rect, view: &View) {
    let row = Rect { height: area.height.min(1), ..area };
    frame.render_widget(Block::new().style(Style::new().bg(theme::SURFACE)), row);
    let back = if view.editor.is_some() || view.pane == Pane::File { " vuelve   " } else { " cierra   " };
    let buf = frame.buffer_mut();
    let right = put_right(
        buf,
        area.x,
        area.y,
        area.right(),
        // A narrow strip keeps the two groupings whole and lets the name go.
        vec![
            Span::styled("Esc", Style::new().fg(theme::NEUTRAL)),
            Span::styled(back, Style::new().fg(theme::MUTED)),
            Span::styled(if area.width < 66 { "" } else { "✦ AETHER " }, Style::new().fg(theme::LAVENDER).add_modifier(Modifier::BOLD)),
        ],
    );
    put(buf, area.x + 1, area.y, right, vec![Span::styled(NAME, Style::new().fg(theme::CYAN).bg(universe::NIGHT).add_modifier(Modifier::BOLD))]);
    if view.editor.is_some() {
        return;
    }
    for (by, label, rect) in tabs(area) {
        let style = if by == view.by { Style::new().fg(theme::TEXT).bg(theme::SELECTED_BG).add_modifier(Modifier::BOLD) } else { Style::new().fg(theme::MUTED) };
        put(buf, rect.x, rect.y, right.saturating_sub(1), vec![Span::styled(label, style)]);
    }
}

fn bottom(frame: &mut Frame, g: &Geometry, view: &View, quit: Option<&str>) {
    let buf = frame.buffer_mut();
    let note = match &view.note {
        _ if quit.is_some() => quit.map(|text| (text, theme::AMBER)),
        Some((text, wrong)) => Some((text.as_str(), if *wrong { theme::RUBY } else { theme::EMERALD })),
        None if view.saving => Some(("Guardando…", theme::MUTED)),
        None if view.opening => Some(("Abriendo…", theme::MUTED)),
        None => None,
    };
    // While a question waits its answers are the only keys.
    let keys = if view.ask.is_some() { Vec::new() } else { hint_spans(&hints(view), true) };
    let end = put(buf, g.hints.x, g.hints.y, g.hints.right(), keys);
    if let Some((text, colour)) = note {
        // A sentence the keys leave no room for takes their place: it says what just happened.
        let room = usize::from(g.hints.right().saturating_sub(end + GAP));
        let left = if width(text) <= room { end + GAP } else { g.hints.x };
        if left == g.hints.x {
            buf.set_style(g.hints, Style::new().bg(universe::NIGHT));
            put(buf, g.hints.x, g.hints.y, g.hints.right(), vec![Span::raw(" ".repeat(usize::from(g.hints.width)))]);
        }
        put_right(buf, left, g.hints.y, g.hints.right(), vec![Span::styled(head(&clean(text), usize::from(g.hints.right() - left)), Style::new().fg(colour))]);
    }
}

/// The list in its frame, whose title says how much there is.
fn listed(frame: &mut Frame, g: &Geometry, view: &View) {
    if g.list.width == 0 || g.list.height == 0 {
        return;
    }
    if g.list != g.side {
        let rows = &view.snapshot.rows;
        let sum = |of: fn(&Row) -> Option<u32>| Some(rows.iter().filter_map(of).fold(0u32, u32::saturating_add));
        let n = rows.len();
        let mut block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(theme::FOCUS))
            .title_top(Line::from(Span::styled(if n == 1 { " 1 archivo ".into() } else { format!(" {n} archivos ") }, Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD))));
        let total = counts(sum(|row| row.added), sum(|row| row.removed));
        if !total.is_empty() {
            block = block.title_top(Line::from([vec![Span::raw(" ")], total, vec![Span::raw(" ")]].concat()).right_aligned());
        }
        frame.render_widget(block, g.side);
        map(frame.buffer_mut(), Rect { x: g.side.right() - 1, width: 1, ..g.list }, view.items.len(), view.top, |_| None);
    }
    list(frame.buffer_mut(), g.list, view);
}

/// The border at `column` as a map of `rows` rows seen from `top` on: the colour `of` gives some of them, and where the
/// view is. Nothing when they all fit.
fn map(buf: &mut Buffer, column: Rect, rows: usize, top: usize, of: impl Fn(std::ops::Range<usize>) -> Option<Color>) {
    let height = usize::from(column.height);
    if height == 0 || rows <= height {
        return;
    }
    for y in 0..height {
        let part = y * rows / height..((y + 1) * rows / height).max(y * rows / height + 1);
        let seen = part.start < top + height && part.end > top;
        if let Some(colour) = of(part).or(seen.then_some(theme::NEUTRAL)) {
            buf[(column.x, column.y + y as u16)].set_symbol("┃").set_fg(colour);
        }
    }
}

fn list(buf: &mut Buffer, area: Rect, view: &View) {
    let most = |of: fn(&Row) -> Option<u32>| view.snapshot.rows.iter().map(|row| digits(of(row))).max().unwrap_or(0);
    let wide = (most(|row| row.added), most(|row| row.removed));
    for (i, item) in view.items.iter().enumerate().skip(view.top).take(usize::from(area.height)) {
        let row = Rect::new(area.x, area.y + (i - view.top) as u16, area.width, 1);
        match item {
            Item::Blank => {}
            Item::Head(heading) => list_head(buf, row, view, *heading, i),
            Item::Note(tree) => {
                let tree = &view.snapshot.trees[*tree];
                let note = tree.note.as_deref().unwrap_or_default();
                // By agent it is under no folder: it says which one it is about.
                let (x, note) = if view.by == By::Agent { (row.x + 1, format!("{}: {note}", folder_name(&tree.root))) } else { (row.x + 4, note.to_owned()) };
                put(buf, x, row.y, row.right(), vec![Span::styled(head(&note, usize::from(row.right().saturating_sub(x))), Style::new().fg(theme::MUTED))]);
            }
            Item::File(file) => list_file(buf, row, view, &view.snapshot.rows[*file], i == view.at, wide),
        }
    }
}

fn list_head(buf: &mut Buffer, row: Rect, view: &View, heading: Head, at: usize) {
    let files = view.items[at + 1..].iter().take_while(|item| matches!(item, Item::File(_))).count();
    let bold = |colour| Style::new().fg(colour).add_modifier(Modifier::BOLD);
    // A heading has a ground of its own: the files under it are its.
    buf.set_style(row, Style::new().bg(theme::PILL_BG));
    let quiet = Style::new().fg(theme::NEUTRAL);
    let mut right = vec![Span::styled(format!("{files} "), quiet)];
    let spans = match heading {
        Head::Author(a) => {
            let author = &view.snapshot.authors[a];
            let id = theme::identity_of(&author.agent, author.source.as_deref());
            if author.live {
                right.splice(0..0, [Span::styled("● trabajando", Style::new().fg(theme::CYAN)), Span::raw("  ")]);
            }
            let mut spans = vec![Span::styled(format!("{} ", id.icon), Style::new().fg(id.color)), Span::styled(name_of(author).to_owned(), bold(id.color))];
            if let Some(project) = &author.project {
                spans.push(Span::styled(format!("  {}", folder_name(Path::new(project))), quiet));
            }
            spans
        }
        Head::Nobody => vec![Span::styled("sin agente atribuible", bold(theme::NEUTRAL))],
        Head::Outside => vec![Span::styled("fuera de los proyectos", bold(theme::NEUTRAL))],
        Head::Tree { tree, first } => {
            let tree = &view.snapshot.trees[tree];
            let branch = tree.branch.as_deref().map(clean).unwrap_or_else(|| if tree.git { "sin rama".into() } else { "sin git".into() });
            let mut spans = Vec::new();
            if first || !tree.linked {
                spans.push(Span::styled(folder_name(&tree.project), bold(theme::CYAN)));
                spans.push(Span::raw("  "));
            } else {
                spans.push(Span::styled("└ ", quiet));
            }
            spans.push(Span::styled(branch, quiet));
            spans
        }
    };
    let edge = put_right(buf, row.x, row.y, row.right(), right);
    put(buf, row.x + 1, row.y, edge.saturating_sub(1), spans);
}

/// Under this width a file of the list has no bar.
const BARRED: u16 = 40;

fn list_file(buf: &mut Buffer, row: Rect, view: &View, file: &Row, selected: bool, wide: (usize, usize)) {
    if selected {
        buf.set_style(row, Style::new().bg(theme::SELECTED_BG));
        let lit = if view.pane == Pane::List { theme::FOCUS } else { theme::MUTED };
        put(buf, row.x, row.y, row.right(), vec![Span::styled("❯", Style::new().fg(lit))]);
    }
    let mut right = Vec::new();
    if view.by == By::Project {
        for who in file.who.iter().take(3) {
            right.push(icon(view, who));
            right.push(Span::raw(" "));
        }
    }
    if wide != (0, 0) {
        if row.width >= BARRED {
            // What git could not count has no bar either.
            right.extend(if digits(file.added) + digits(file.removed) > 0 { bar(file.added, file.removed) } else { vec![Span::raw(" ".repeat(BAR))] });
            right.push(Span::raw("  "));
        }
        right.extend(counts_in(file.added, file.removed, wide));
    }
    let edge = put_right(buf, row.x, row.y, row.right().saturating_sub(1), right);
    let (glyph, colour) = mark(file.state);
    let live = view.snapshot.live_on(file).first().is_some_and(|(_, editing)| *editing);
    let (dir, name) = file.rel.rsplit_once('/').unwrap_or(("", &file.rel));
    let name_style = match file.state {
        State::Clean | State::Unknown => Style::new().fg(theme::NEUTRAL),
        State::Deleted => Style::new().fg(theme::NEUTRAL).add_modifier(Modifier::CROSSED_OUT),
        _ => Style::new().fg(theme::TEXT),
    };
    let right = edge.saturating_sub(1);
    let mut x = put(buf, row.x + 2, row.y, right, vec![Span::styled(glyph, Style::new().fg(colour)), Span::raw(" ")]);
    if live {
        x = put(buf, x, row.y, right, vec![Span::styled("● ", Style::new().fg(theme::AMBER))]);
    }
    let x = put(buf, x, row.y, right, vec![Span::styled(head(&clean(name), usize::from(right.saturating_sub(x))), name_style)]);
    let room = usize::from(right.saturating_sub(x + 2));
    if !dir.is_empty() && room >= 4 {
        let dim = if selected { theme::NEUTRAL } else { theme::MUTED };
        put(buf, x + 2, row.y, right, vec![Span::styled(tail(&clean(dir), room), Style::new().fg(dim))]);
    }
}

/// The frame of the file on screen: its path, what it adds and takes away, and under them whose it is.
fn frame_of(frame: &mut Frame, g: &Geometry, view: &View, target: &Target, lit: bool, right: Vec<Span<'static>>) {
    let w = right.iter().map(Span::width).sum::<usize>() + 8;
    let border = Style::new().fg(if lit { theme::FOCUS } else { theme::FAINT });
    let path = tail(&clean(&target.rel), usize::from(g.file.width).saturating_sub(w));
    let (dir, name) = path.split_at(path.rfind('/').map_or(0, |at| at + 1));
    let mut block = Block::bordered().border_type(BorderType::Rounded).border_style(border).title_top(Line::from(vec![
        Span::styled(format!(" {dir}"), Style::new().fg(theme::MUTED)),
        Span::styled(format!("{name} "), Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD)),
    ]));
    if !right.is_empty() {
        let mut spans = vec![Span::raw(" ")];
        spans.extend(right);
        spans.push(Span::raw(" "));
        block = block.title_top(Line::from(spans).right_aligned());
    }
    frame.render_widget(block, g.file);
    if g.text.height > 0 {
        let rule = format!("├{}┤", "─".repeat(usize::from(g.file.width - 2)));
        put(frame.buffer_mut(), g.file.x, g.file.y + 2, g.file.right(), vec![Span::styled(rule, border)]);
    }
    let Some(row) = view.row_of(target) else { return };
    let buf = frame.buffer_mut();
    let (x, y, edge) = (g.file.x + 2, g.file.y + 1, g.file.right().saturating_sub(2));
    let live = view.snapshot.live_on(row);
    let badge = live.first().map(|(author, editing)| {
        let text = if *editing { format!("● {} lo está editando", name_of(author)) } else { format!("● {} sigue activo", name_of(author)) };
        vec![Span::styled(text, Style::new().fg(if *editing { theme::AMBER } else { theme::CYAN }))]
    });
    let edge = badge.map_or(edge, |badge| put_right(buf, x, y, edge, badge).saturating_sub(2));
    let quiet = Style::new().fg(theme::MUTED);
    let mut spans = Vec::new();
    for who in &row.who {
        spans.push(icon(view, who));
        let by = if who.evidence == Evidence::Worktree { " por su worktree" } else { "" };
        spans.push(Span::styled(format!(" {}", name_of(&view.snapshot.authors[who.author])), Style::new().fg(theme::NEUTRAL)));
        spans.push(Span::styled(format!("{by}   "), quiet));
    }
    if row.who.is_empty() {
        spans.push(Span::styled("sin agente atribuible   ", quiet));
    }
    if let Some(tree) = row.tree.map(|t| &view.snapshot.trees[t]) {
        let against = match (&tree.base_name, tree.linked, tree.git) {
            (Some(name), _, _) => format!("desde {}", clean(name)),
            (None, true, _) => "desde su origen".into(),
            (None, false, true) => "sin confirmar".into(),
            _ => "sin git".into(),
        };
        let what = if row.state == State::Clean { "sin diferencias".into() } else { against };
        spans.push(Span::styled(what, quiet));
    }
    put(buf, x, y, edge, spans);
}

/// `text` from cell `left` on in `room` cells: tabs opened, control characters made visible, each run in its colour and
/// the characters of `hot` on its ground.
fn code(text: &str, left: usize, room: usize, plain: Style, comment: Color, hot: Option<((usize, usize), Color)>) -> Vec<Span<'static>> {
    let short = text.len() <= COLOURED;
    let colours = if short { chat::code_colours(text, plain, true) } else { Vec::new() };
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut run = String::new();
    let mut style = plain;
    let mut at = 0;
    for (i, c) in text.chars().enumerate() {
        let w = editor::width(c, at);
        let start = at;
        at += w;
        if start >= left + room {
            break;
        }
        if at <= left {
            continue;
        }
        let mut own = colours.get(i).copied().unwrap_or(plain);
        if own.fg == Some(theme::MUTED) {
            own = own.fg(comment);
        }
        if let Some((_, ground)) = hot.filter(|((from, to), _)| (*from..*to).contains(&i)) {
            own = own.bg(ground);
        }
        if own != style && !run.is_empty() {
            spans.push(Span::styled(std::mem::take(&mut run), style));
        }
        style = own;
        // A tab or a wide character cut by an edge leaves blanks.
        let seen = at.min(left + room) - start.max(left);
        match c {
            '\t' => run.push_str(&" ".repeat(seen)),
            _ if seen < w => run.push_str(&" ".repeat(seen)),
            c if c.is_control() => run.push('·'),
            c => run.push(c),
        }
    }
    if !run.is_empty() {
        spans.push(Span::styled(run, style));
    }
    spans
}

fn shown(frame: &mut Frame, g: &Geometry, view: &View) {
    let Some(row) = view.selected() else { return };
    let target = view.target(row);
    // The diff of the file selected before may still be here: it is not this one's.
    let shown = view.shown.as_ref().filter(|s| s.target == target);
    let of_row = &view.snapshot.rows[row];
    let (added, removed) = match shown.and_then(|s| s.answer.as_ref()) {
        Some(Ok(diff)) if !diff.hunks.is_empty() => (u32::try_from(diff.additions).ok(), u32::try_from(diff.deletions).ok()),
        _ => (of_row.added, of_row.removed),
    };
    let lit = view.pane == Pane::File;
    let mut weight = counts(added, removed);
    if !weight.is_empty() {
        weight.splice(0..0, bar(added, removed).into_iter().chain([Span::raw("  ")]));
    }
    frame_of(frame, g, view, &target, lit, weight);
    let buf = frame.buffer_mut();
    match shown {
        Some(shown) if shown.answer.is_some() => {
            diff(buf, g.text, shown, lit);
            map(buf, Rect { x: g.file.right() - 1, width: 1, ..g.text }, shown.rows.len(), shown.top, |part| change_in(&shown.rows[part]));
            if lit && g.text.height > 0 {
                let place = place(shown);
                put_right(buf, g.file.x + 2, g.file.bottom() - 1, g.file.right().saturating_sub(2), vec![Span::styled(place, Style::new().fg(theme::NEUTRAL))]);
            }
        }
        _ => {
            put(buf, g.text.x, g.text.y, g.text.right(), vec![Span::styled("Leyendo…", Style::new().fg(theme::MUTED))]);
        }
    }
}

/// The colour of what `rows` change: amber when they both add and remove.
fn change_in(rows: &[DiffRow]) -> Option<Color> {
    let has = |of: &str| rows.iter().any(|row| matches!(row, DiffRow::Line { kind, .. } if *kind == of));
    match (has("add"), has("del")) {
        (true, true) => Some(theme::AMBER),
        (true, false) => Some(theme::EMERALD),
        (false, true) => Some(theme::RUBY),
        (false, false) => None,
    }
}

/// Which change of the file the cursor is on, or was the last one above it; nothing in a file without changes.
fn place(shown: &Shown) -> String {
    let starts = |i: &usize| super::changes_something(&shown.rows[*i]) && (*i == 0 || !super::changes_something(&shown.rows[*i - 1]));
    let all: Vec<usize> = (0..shown.rows.len()).filter(starts).collect();
    let passed = all.iter().filter(|start| **start <= shown.at).count();
    match (passed, all.len()) {
        (_, 0) => String::new(),
        (0, 1) => " 1 cambio ".into(),
        (0, n) => format!(" {n} cambios "),
        (i, n) => format!(" cambio {i} de {n} "),
    }
}

fn diff(buf: &mut Buffer, area: Rect, shown: &Shown, lit: bool) {
    let last = shown.rows.iter().filter_map(|row| if let DiffRow::Line { old, new, .. } = row { (*new).max(*old) } else { None }).max().unwrap_or(1);
    let digits = gutter(last as usize) - 3;
    for (i, row) in shown.rows.iter().enumerate().skip(shown.top).take(usize::from(area.height)) {
        let y = area.y + (i - shown.top) as u16;
        let here = lit && i == shown.at;
        let line = Rect::new(area.x, y, area.width, 1);
        match row {
            DiffRow::Gap(inside) => {
                let label = if inside.is_empty() { "⋯".to_owned() } else { format!("⋯  {}", head(&clean(inside), usize::from(area.width).saturating_sub(digits + 4))) };
                put(buf, area.x + digits as u16, y, area.right(), vec![Span::styled(label, Style::new().fg(theme::CALM))]);
            }
            DiffRow::Note(text) => {
                put(buf, area.x, y, area.right(), vec![Span::styled(head(&clean(text), usize::from(area.width)), Style::new().fg(theme::MUTED))]);
            }
            DiffRow::Line { kind, old, new, text, hot } => {
                let (sign, colour) = match *kind {
                    "add" => ("+", theme::EMERALD),
                    "del" => ("−", theme::RUBY),
                    _ => (" ", theme::FAINT),
                };
                let changed = *kind != "ctx";
                let ground = if changed { theme::mix(universe::NIGHT, colour, 0.14) } else { universe::NIGHT };
                buf.set_style(line, Style::new().bg(ground));
                let number = new.or(*old).map(|n| n.to_string()).unwrap_or_default();
                // The numbers stand on a margin of their own, deeper where the line changed.
                let margin = if changed { theme::mix(universe::NIGHT, colour, 0.24) } else { theme::SURFACE };
                let of_number = if changed { theme::mix(universe::NIGHT, colour, 0.75) } else { theme::FAINT };
                let x = put(
                    buf,
                    area.x,
                    y,
                    area.right(),
                    vec![Span::styled(format!("{number:>digits$} "), Style::new().fg(of_number).bg(margin)), Span::styled(sign, Style::new().fg(colour).add_modifier(Modifier::BOLD)), Span::raw(" ")],
                );
                let plain = Style::new().fg(if changed { theme::TEXT } else { theme::NEUTRAL });
                let comment = if changed { theme::NEUTRAL } else { theme::MUTED };
                put(buf, x, y, area.right(), code(text, shown.left, usize::from(area.right().saturating_sub(x)), plain, comment, hot.map(|hot| (hot, theme::mix(universe::NIGHT, colour, 0.3)))));
            }
        }
        if here {
            buf.set_style(line, Style::new().bg(theme::SELECTED_BG));
            if area.x > 0 {
                buf[(area.x - 1, y)].set_symbol("❯").set_fg(theme::FOCUS);
            }
        }
    }
}

fn edited(frame: &mut Frame, g: &Geometry, view: &View, target: &Target, editor: &Editor) {
    let mut right = Vec::new();
    if editor.stale {
        right.push(Span::styled("cambió en disco", Style::new().fg(theme::AMBER)));
        right.push(Span::raw("   "));
    }
    if editor.dirty() {
        right.push(Span::styled("● sin guardar", Style::new().fg(theme::GOLD)));
        right.push(Span::raw("   "));
    }
    right.push(Span::styled(format!("{}:{}", editor.line + 1, editor.col + 1), Style::new().fg(theme::MUTED)));
    frame_of(frame, g, view, target, true, right);
    let area = g.text;
    let digits = gutter(editor.doc.lines.len()) - 3;
    let buf = frame.buffer_mut();
    for (i, line) in editor.doc.lines.iter().enumerate().skip(editor.top).take(usize::from(area.height)) {
        let y = area.y + (i - editor.top) as u16;
        let here = i == editor.line;
        if here {
            buf.set_style(Rect::new(area.x, y, area.width, 1), Style::new().bg(theme::SELECTED_BG));
        }
        let number = Style::new().fg(if here { theme::NEUTRAL } else { theme::FAINT });
        let x = put(buf, area.x, y, area.right(), vec![Span::styled(format!("{:>digits$} ", i + 1), if here { number } else { number.bg(theme::SURFACE) }), Span::raw("  ")]);
        let comment = if here { theme::NEUTRAL } else { theme::MUTED };
        put(buf, x, y, area.right(), code(&line.text, editor.left, usize::from(area.right().saturating_sub(x)), Style::new().fg(theme::TEXT), comment, None));
    }
    if matches!(view.ask, Some(Ask::Live(..) | Ask::Discard)) || area.width == 0 {
        return;
    }
    let cell = editor::cell_of(&editor.doc.lines[editor.line].text, editor.col).saturating_sub(editor.left) + digits + 3;
    let at = Position::new(area.x + (cell as u16).min(area.width - 1), area.y + editor.line.saturating_sub(editor.top) as u16);
    if area.contains(at) {
        frame.set_cursor_position(at);
    }
}

fn asked(frame: &mut Frame, g: &Geometry, view: &View) {
    let Some(ask) = view.ask.as_ref().filter(|_| g.ask.width > 0) else { return };
    let (what, so, answers) = question(ask);
    frame.render_widget(Clear, g.ask);
    frame.render_widget(Block::new().style(Style::new().fg(theme::TEXT).bg(theme::PILL_BG)), g.ask);
    let buf = frame.buffer_mut();
    let (x, right) = (g.ask.x + 1, g.ask.right());
    put(buf, x, g.ask.y, right, vec![Span::styled(what, Style::new().fg(theme::AMBER).add_modifier(Modifier::BOLD)), Span::styled(format!("  {so}"), Style::new().fg(theme::NEUTRAL))]);
    put(buf, x, g.ask.bottom() - 1, right, hint_spans(&answers, false));
}
