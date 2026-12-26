//! Only the projection is folded. The cache still owns the complete Markdown rows;
//! identical answers share those rows but do not share their open sections.
use super::{base, Line, Modifier, Span, LAVENDER};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Default, Debug)]
pub(super) struct Details {
    pub replies: VecDeque<Expansion>,
    pub focus: Option<(usize, usize)>,
    pub searching: bool,
    /// Presentation-only answer annotations keyed by their current log entry index.
    pub answer_meta: HashMap<usize, AnswerMeta>,
    /// Long user entries expanded by the existing detail-toggle input path.
    pub user_expanded: HashSet<usize>,
    /// The message chosen to act on (`panel::pick`), by its current log entry index.
    pub picked: Option<usize>,
    /// Entry under the pointer and its row from the viewport bottom. Not a keyboard selection.
    pub hovered: Option<(usize, usize)>,
    /// The block of code last copied from its header: its entry and which of its blocks (`CodeSpot`).
    pub copied: Option<(usize, usize)>,
}

impl Details {
    /// Metadata follows its entry when an earlier divider or temporary row moves.
    pub(super) fn entry_shift(&mut self, at: usize, inserted: bool) {
        let remap = |index: usize| {
            if index < at { Some(index) }
            else if inserted { Some(index + 1) }
            else if index == at { None }
            else { Some(index - 1) }
        };
        self.answer_meta = std::mem::take(&mut self.answer_meta).into_iter()
            .filter_map(|(index, meta)| remap(index).map(|i| (i, meta))).collect();
        self.user_expanded = std::mem::take(&mut self.user_expanded).into_iter()
            .filter_map(remap).collect();
        self.picked = self.picked.and_then(remap);
        self.hovered = None;
        self.copied = self.copied.and_then(|(index, block)| remap(index).map(|index| (index, block)));
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct AnswerMeta {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub elapsed_ms: Option<u64>,
}

#[derive(Default, Debug)]
pub(super) struct Expansion {
    pub keep_reading: bool,
    pub toggles: HashSet<usize>,
}

/// Rows of an answer that are always read whole. Only a section that starts past them folds behind its title, which
/// says how much it holds: an answer that fits here has no mark at all, and no section is cut in the middle.
pub(super) const ANSWER_ROWS: usize = 40;

#[derive(Debug)]
pub(super) struct Heading {
    pub source: usize,
    pub first: usize,
    pub body: usize,
    pub end: usize,
    /// Number of citation links in a source footer; `None` when the body has no countable references.
    pub source_count: Option<usize>,
}

// Errors and confirmation cards never enter this projection. In free-form replies,
// keep the whole section visible for failure prose as well as explicit warning labels.
fn needs_attention(line: &str) -> bool {
    let lower = line.to_lowercase().replace(['*', '`', '_'], "");
    [
        "?", "¿", "⚠", "error", "fall", "fracaso", "sin éxito", "no se pudo", "no se puede",
        "no pud", "no pued", "no fue posible", "no se logró", "no logré", "imposible", "denegad",
        "sin permiso", "no autorizado", "failed", "failure", "could not", "cannot", "unable to",
        "peligro", "riesgo", "aviso", "atención", "atencion", "advertencia", "precaución",
        "cuidado", "alerta", "danger", "warning", "caution", "attention", "confirm", "aproba",
        "autoriza", "necesito tu", "requiere tu", "irreversible", "destructiv", "truncad",
        "elimina", "borra", "perderás", "se perder", "delete ",
    ].iter().any(|word| lower.contains(word))
}

// Called only for final answers, after the Markdown parser ruled out code and tables.
pub(super) fn eligible(text: &str, rows: usize, headings: &mut Vec<Heading>) {
    if headings.is_empty() { return; }
    let source: Vec<_> = text.split('\n').collect();
    let (mut next, mut end) = (source.len(), rows);
    for heading in headings.iter_mut().rev() {
        let lines = &source[heading.source..next];
        let title = lines[0].trim_start_matches([' ', '\t', '#', '*', '_', '`']).to_lowercase();
        let protected = ["conclusi", "resumen", "conclusion", "summary", "respuesta", "fuentes", "resultado"]
            .iter().any(|word| title.starts_with(word) && *word != "fuentes");
        let urgent = lines.iter().any(|line| needs_attention(line));
        let sources = title.starts_with("fuentes").then(|| count_sources(&lines[1..])).flatten();
        heading.source_count = sources;
        // The sources of a turn are a footnote: always a fold of their own, whatever their rows say.
        let source_footer = sources.is_some_and(|count| count > 0);
        if (source_footer || (heading.first >= ANSWER_ROWS && !protected && !urgent)) && !title.is_empty() && lines[1..].iter().any(|s| !s.trim().is_empty()) {
            heading.end = end;
        }
        next = heading.source;
        end = heading.first;
    }
    if let Some(first) = headings.first_mut() {
        if source[..first.source].iter().all(|line| line.trim().is_empty()) { first.end = 0; }
    }
    headings.retain(|h| h.first > 0 && h.body < h.end);
}

fn count_sources(lines: &[&str]) -> Option<usize> {
    let links: usize = lines.iter().map(|line| line.match_indices("](").count()).sum();
    if links > 0 { return Some(links); }
    let items = lines.iter().filter(|line| {
        let line = line.trim();
        line.starts_with("- ") || line.starts_with("* ") || line.starts_with("+ ")
            || line.starts_with("[1]") || line.starts_with("[2]") || line.starts_with("[3]")
    }).count();
    (items > 0).then_some(items)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Title {
    pub id: (usize, usize),
    pub up: usize,
    pub height: usize,
}

pub(super) struct View<'a> {
    pub reply: usize,
    pub state: &'a Details,
    pub titles: Vec<Title>,
    /// The sources of the answer, taken out of its rows: the line of the turn counts them and opens them (`lay`).
    pub sources: Option<Sources>,
}

/// The sources an answer ends with.
pub(super) struct Sources {
    /// The fold they are, as a `Title` has it.
    pub id: (usize, usize),
    pub count: usize,
    pub open: bool,
    /// Every row of them, without their heading.
    pub rows: Vec<Line<'static>>,
}

/// How the engine says whether a source could be read (`aether::response`), the last word inside the parentheses that
/// follow its kind.
const SOURCE_STATES: [&str; 4] = ["disponible", "parcial", "rechazada", "no disponible"];

/// One source as the engine wrote it, `Kind (state): what` or `Kind (scope, state): what`: its kind (with its scope),
/// what was read, and its state when it is not the usual one.
fn source(item: &str) -> Option<(String, String)> {
    let (head, what) = item.split_once("): ")?;
    let (kind, inside) = head.rsplit_once(" (")?;
    let (scope, state) = inside.rsplit_once(", ").map_or((None, inside), |(scope, state)| (Some(scope), state));
    if !SOURCE_STATES.contains(&state) || kind.trim().is_empty() { return None; }
    let kind = scope.map_or_else(|| kind.to_owned(), |scope| format!("{kind} ({scope})"));
    Some((kind, if state == SOURCE_STATES[0] { what.to_owned() } else { format!("{what} ({state})") }))
}

/// The sources of a turn by kind (chat-mejoras S8), from the rows of their list: a row a kind, with how many of it were
/// read and what each was, in the order each kind was first read; «disponible» is said of none, since it is the usual
/// state, and any other state stays beside what it is of. What is not a source (a limit the engine notes) keeps a row
/// of its own after them. `None` when the rows are not that list: they are drawn as they came. `room`: the cells of a
/// row after the margin.
pub(super) fn by_kind(rows: &[Line<'static>], room: usize) -> Option<Vec<Line<'static>>> {
    let mut items: Vec<String> = Vec::new();
    for row in rows {
        let text: String = row.spans.iter().map(|span| span.content.as_ref()).collect();
        let text = text.trim();
        if let Some(item) = text.strip_prefix("• ") {
            items.push(item.to_owned());
            continue;
        }
        if text.is_empty() { continue; }
        // A row a source wrapped to; a row before the first of them makes this something else than their list.
        let item = items.last_mut()?;
        item.push(' ');
        item.push_str(text);
    }
    let mut kinds: Vec<(String, Vec<String>)> = Vec::new();
    let mut other = Vec::new();
    for item in &items {
        match source(item) {
            Some((kind, what)) => match kinds.iter_mut().find(|(known, _)| *known == kind) {
                Some((_, whats)) => whats.push(what),
                None => kinds.push((kind, vec![what])),
            },
            None => other.push(item.as_str()),
        }
    }
    if kinds.is_empty() { return None; }
    let indent = super::INDENT;
    let lead = || vec![super::margin(), Span::styled(" ".repeat(indent), base())];
    let quiet = base().fg(super::theme::MUTED);
    let names = kinds.iter().map(|(kind, _)| super::cells(kind)).max().unwrap_or(0) + 2;
    // The kind, how many (two cells) and three blanks before what was read; narrower than that, what was read goes under.
    let column = names + 2 + 3;
    let beside = room.saturating_sub(indent) >= column + 16;
    let mut out = Vec::new();
    for (kind, whats) in &kinds {
        let mut head = lead();
        let count = whats.len().to_string();
        // In a column each where there is room for what was read beside them; else the kind, cut to its row, and its count.
        let (name, count) = if beside { (format!("{kind}{}", " ".repeat(names - super::cells(kind))), format!("{count:>2}")) }
            else { (super::tool_cell_clip(kind, room.saturating_sub(indent + 2 + count.len()).max(1)), format!("  {count}")) };
        head.extend([Span::styled(name, base().fg(super::theme::NEUTRAL)), Span::styled(count, quiet)]);
        let text_room = room.saturating_sub(indent + if beside { column } else { 2 }).max(1);
        let mut wrapped = super::last::wrap(&whats.join(" · "), text_room).into_iter();
        if beside {
            head.extend([Span::styled("   ", base()), Span::styled(wrapped.next().unwrap_or_default(), quiet)]);
        }
        out.push(Line::from(head));
        for part in wrapped {
            let mut row = lead();
            row.extend([Span::styled(" ".repeat(if beside { column } else { 2 }), base()), Span::styled(part, quiet)]);
            out.push(Line::from(row));
        }
    }
    for item in other {
        for (n, part) in super::last::wrap(item, room.saturating_sub(indent + 2).max(1)).into_iter().enumerate() {
            let mut row = lead();
            row.extend([Span::styled(if n == 0 { "• " } else { "  " }, quiet), Span::styled(part, quiet)]);
            out.push(Line::from(row));
        }
    }
    Some(out)
}

/// Drops the blank rows `rows` ends with.
fn trim_end(rows: &mut Vec<Line<'static>>) {
    while rows.last().is_some_and(|row| row.spans.iter().all(|span| span.content.trim().is_empty())) { rows.pop(); }
}

/// Says after a closed title, whose last row ends `out`, how many lines of `body` it keeps, when `room` allows it.
fn say_hidden(out: &mut [Line<'static>], body: &[Line<'static>], room: usize) {
    let count = body.iter().filter(|row| row.spans.iter().any(|span| !span.content.trim().is_empty())).count();
    let words = if count == 1 { "  · mostrar 1 línea más".to_owned() } else { format!("  · mostrar {count} líneas más") };
    if let Some(title) = out.last_mut().filter(|title| title.width() + super::cells(&words) <= room) {
        title.spans.push(Span::styled(words, base().fg(super::theme::MUTED)));
    }
}

impl View<'_> {
    /// `rows` with the closed sections left out; `room`: the cells a row may take.
    pub fn project(&mut self, rows: &[Line<'static>], headings: &[Heading], room: usize) -> Vec<Line<'static>> {
        let Some(open) = self.state.replies.get(self.reply) else { return rows.to_vec() };
        let mut out = Vec::new();
        let mut from = 0;
        for h in headings {
            let toggled = open.toggles.contains(&h.source);
            out.extend_from_slice(&rows[from..h.first]);
            let first = out.len();
            if let Some(count) = h.source_count {
                // Not a section of the answer: closed until asked for, even under a reply that was being read while it
                // arrived, and no row of it stays here.
                let mut sources = rows[h.body..h.end].to_vec();
                trim_end(&mut sources);
                trim_end(&mut out);
                self.sources = Some(Sources { id: (self.reply, h.source), count, open: toggled, rows: sources });
                from = h.end;
                continue;
            }
            let expanded = self.state.searching || (open.keep_reading ^ toggled);
            out.extend_from_slice(&rows[h.first..h.body]);
            if !expanded { say_hidden(&mut out, &rows[h.body..h.end], room); }
            // The mark replaces the two-cell indent, never the title's text.
            out[first].spans[1] = Span::styled(if expanded { "▾ " } else { "▸ " }, base().fg(LAVENDER).add_modifier(Modifier::BOLD));
            // Relative row here. The log converts it to a bottom-relative offset.
            self.titles.push(Title { id: (self.reply, h.source), up: first, height: out.len() - first });
            from = if expanded { h.body } else { h.end };
        }
        out.extend_from_slice(&rows[from..]);
        out
    }
}
