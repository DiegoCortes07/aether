//! The long documents of a confirmation card (`PartKind::Document`): the brief of a mission, the user's own request, the
//! handoff with its history. Read whole they push the decision off the screen, so a card draws each as its outline, one
//! row a section with its title and first words, over a row that opens it (Alt+U or a click, as a long message of the
//! user's). Open, every line is there as it will be sent: the words are never rewritten, only the headings AETHER itself
//! writes are said in the user's language.
//!
//! What is left out of the open text is nothing that says something: a section with no body, the second blank row of a
//! run, and a section whose words an earlier block of the same card already shows whole. A dangerous card never folds:
//! what makes it dangerous may be in the text.
use super::{cells, last, theme, tool_cell_clip, wrap_keeping_spaces, ConfirmPart, Line, Modifier, PartKind, Span, Style};

/// Rows a document may take before it is folded.
const SHORT: usize = 8;
/// Rows of a folded document that has no sections: its beginning.
const OPENING: usize = 3;
/// Narrowest room for the first words of a section beside its title.
const WORDS_MIN: usize = 16;
const OPEN: &str = "▸ Leer completo";
const CLOSE: &str = "▾ Plegar";
const KEY: &str = "Alt+U";

/// The headings AETHER writes in a handoff (`aether::edit::handoff`), as the card says them.
const SECTIONS: [(&str, &str); 12] = [
    ("objective", "Objetivo"), ("context", "Contexto"), ("constraints", "Condiciones"), ("format", "Formato"), ("plan", "Plan"),
    ("acceptance", "Aceptación"), ("project", "Proyecto"), ("related_agents", "Otros agentes"), ("finish", "Cierre"),
    ("files_read", "Archivos leídos"), ("partial_diff", "Diff parcial"), ("user_request", "Tu petición"),
];

struct Section<'a> {
    title: Option<&'static str>,
    lines: Vec<&'a str>,
}

/// The sections of `text` that say something, with at most one blank line between two lines of one.
fn sections(text: &str) -> Vec<Section<'_>> {
    let mut all = vec![Section { title: None, lines: Vec::new() }];
    for line in text.split('\n') {
        let title = line.strip_prefix("## ").and_then(|name| SECTIONS.iter().find(|(key, _)| *key == name.trim_end()));
        let current = all.last_mut().expect("there is always a section");
        match title {
            Some((_, title)) => all.push(Section { title: Some(title), lines: Vec::new() }),
            None if line.trim().is_empty() && current.lines.last().is_none_or(|last| last.is_empty()) => {}
            None => current.lines.push(if line.trim().is_empty() { "" } else { line }),
        }
    }
    for section in &mut all {
        while section.lines.last().is_some_and(|line| line.is_empty()) { section.lines.pop(); }
    }
    all.retain(|section| !section.lines.is_empty());
    all
}

/// `text` as one line, with the quotes `assistant::clean` writes: how two blocks of a card are compared.
fn one_line(text: &str) -> String {
    text.replace('"', "'").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The rows of the document `part` under its label, each behind `bar`. `before` are the blocks the card drew above it;
/// `open`: whether the user opened it, or `None` in a card that never folds.
pub(super) fn rows(part: &ConfirmPart, before: &[ConfirmPart], bar: &Span<'static>, room: usize, on: Style, open: Option<bool>) -> Vec<Vec<Span<'static>>> {
    let shown: Vec<String> = before.iter().filter(|part| part.kind == PartKind::Data).map(|part| one_line(&part.text)).collect();
    let mut sections = sections(&part.text);
    if sections.len() > 1 { sections.retain(|section| section.title.is_none() || !shown.contains(&one_line(&section.lines.join(" ")))); }
    let room = room.saturating_sub(bar.width()).max(1);
    let (ink, strong) = (on.fg(theme::NEUTRAL), on.add_modifier(Modifier::BOLD));
    let row = |spans: Vec<Span<'static>>| { let mut all = vec![bar.clone()]; all.extend(spans); all };

    let mut whole = Vec::new();
    for section in &sections {
        if !whole.is_empty() { whole.push(row(Vec::new())); }
        if let Some(title) = section.title { whole.push(row(vec![Span::styled(tool_cell_clip(title, room), strong)])); }
        for line in section.lines.iter().flat_map(|line| wrap_keeping_spaces(line, room)) { whole.push(row(vec![Span::styled(line, ink)])); }
    }
    let Some(open) = open.filter(|_| whole.len() > SHORT) else { return whole };
    let fold = |words: String| row(vec![Span::styled(tool_cell_clip(&words, room), fold_style(on))]);
    if open {
        whole.push(fold(format!("{CLOSE} · {KEY}")));
        return whole;
    }
    let count = whole.len();
    let mut outline: Vec<Vec<Span<'static>>> = if sections.iter().all(|section| section.title.is_none()) {
        whole.into_iter().take(OPENING).collect()
    } else {
        let column = sections.iter().filter_map(|section| section.title).map(cells).max().unwrap_or(0) + 2;
        sections.iter().map(|section| {
            let words = one_line_as_written(&section.lines);
            match section.title {
                Some(title) if room >= column + WORDS_MIN => row(vec![
                    Span::styled(format!("{title}{}", " ".repeat(column - cells(title))), strong),
                    Span::styled(tool_cell_clip(&words, room - column), ink),
                ]),
                Some(title) => row(vec![Span::styled(tool_cell_clip(title, room), strong)]),
                None => row(vec![Span::styled(tool_cell_clip(&words, room), ink)]),
            }
        }).collect()
    };
    outline.push(fold(format!("{OPEN} ({count} líneas) · {KEY}")));
    outline
}

fn one_line_as_written(lines: &[&str]) -> String {
    lines.iter().flat_map(|line| line.split_whitespace()).collect::<Vec<_>>().join(" ")
}

fn fold_style(on: Style) -> Style { on.fg(theme::CYAN).add_modifier(Modifier::BOLD) }

/// Where the rows that open or close a document are in the drawn rows of a card: the row, its first cell and its width.
/// Told by their style too, so a line of the document that says the same is not one.
pub(super) fn folds(lines: &[Line<'_>]) -> Vec<(usize, usize, usize)> {
    lines.iter().enumerate().filter_map(|(row, line)| {
        let at = line.spans.iter().position(|span| span.style.fg == Some(theme::CYAN) && span.style.add_modifier.contains(Modifier::BOLD)
            && (span.content.starts_with('▸') || span.content.starts_with('▾')))?;
        Some((row, line.spans[..at].iter().map(Span::width).sum(), line.spans[at].width()))
    }).collect()
}

/// What will be done, as a launch card says it: the first line is the decision, the ones under it are its facts.
pub(super) fn action(text: &str, room: usize, on: Style) -> Vec<Vec<Span<'static>>> {
    text.split('\n').enumerate().flat_map(|(at, line)| {
        let ink = if at == 0 { on } else { on.fg(theme::NEUTRAL) };
        last::wrap(line, room).into_iter().map(move |row| vec![Span::styled(row, ink)])
    }).collect()
}
