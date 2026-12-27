//! The long documents of a confirmation card (`PartKind::Document`): the brief of a mission, the user's own request, the
//! handoff with its history. Read whole they push the decision off the screen, so a card draws each as its outline, one
//! row a section with its title and first words, over a row that opens it (Alt+U or a click, as a long message of the
//! user's). Open, every line is there as it will be sent: the words are never rewritten, only the headings AETHER itself
//! writes are said in the user's language.
//!
//! What is left out of the open text is nothing that says something: a section with no body, the second blank row of a
//! run, and a section whose words an earlier block of the same card already shows whole. A dangerous card never folds:
//! what makes it dangerous may be in the text.
//!
//! A card that starts an agent folds more (chat-mejoras S7): the task it types and every document it hands over are one
//! row, `▸ Lo que recibirá el agente`, so the decision and its keys stay in view; open, each is there whole and one row
//! folds them again (`handed_fold`, `handed_close`; `chat::part_rows` decides which).
//!
//! Here too is what such a card decides (`action`): the agent by its mascot and name, and its facts in two columns.
use super::{cells, last, theme, tool_cell_clip, wrap_keeping_spaces, ConfirmPart, Line, Modifier, PartKind, Span, Style};

/// Rows a document may take before it is folded.
pub(super) const SHORT: usize = 8;
/// Rows of a folded document that has no sections: its beginning.
const OPENING: usize = 3;
/// Narrowest room for the first words of a section beside its title.
const WORDS_MIN: usize = 16;
const OPEN: &str = "▸ Leer completo";
const CLOSE: &str = "▾ Plegar";
const KEY: &str = "Alt+U";
/// What stands for everything a start hands its agent while its card is folded (chat-mejoras S7).
const HANDED: &str = "▸ Lo que recibirá el agente";

/// The headings AETHER writes in a handoff (`aether::edit::handoff`), as the card says them.
const SECTIONS: [(&str, &str); 13] = [
    ("objective", "Objetivo"), ("context", "Contexto"), ("constraints", "Condiciones"), ("format", "Formato"), ("plan", "Plan"),
    ("acceptance", "Aceptación"), ("project", "Proyecto"), ("related_agents", "Otros agentes"), ("conversation", "Conversación"),
    ("finish", "Cierre"),
    ("files_read", "Archivos leídos"), ("partial_diff", "Diff parcial"), ("user_request", "Tu petición"),
];

/// The facts the engine says of a start, one `Name: value` a line (`launch::card_lines`, `MissionRequest::card_text`). Any
/// other line is a sentence, whatever it has before a colon.
const FACTS: [&str; 9] = ["Modelo", "Esfuerzo", "Perfil", "Motivo", "Recomendación", PLACE, "Rama", "Base", "Tarea"];
/// The ones the user chose, and the ones that only explain them.
const CHOICES: [&str; 3] = ["Modelo", "Esfuerzo", "Perfil"];
const REASONS: [&str; 2] = ["Motivo", "Recomendación"];
/// The first fact of where the agent will work: a blank row sets it apart from what it runs.
const PLACE: &str = "Carpeta";
/// What the agent is for, as the card heads it.
pub(super) const PURPOSE: &str = "Para qué";
/// Blank cells between a choice and what was recommended.
const GAP: usize = 3;
/// How a start names each agent (`launch::label`), and its key in the theme.
const AGENTS: [(&str, &str); 5] = [("Gentle Shell", "gentle-shell"), ("Claude Code", "claude"), ("Codex", "codex"), ("OpenCode", "opencode"), ("Antigravity CLI", "agy")];

struct Section<'a> {
    title: Option<&'static str>,
    lines: Vec<&'a str>,
}

fn fence_open(line: &str) -> Option<(char, usize)> {
    let ch = line.chars().next()?;
    if ch != '~' && ch != '`' { return None; }
    let len = line.chars().take_while(|c| *c == ch).count();
    (len >= 3 && (ch == '~' || !line[len..].contains('`'))).then_some((ch, len))
}

fn fence_closes(line: &str, ch: char, min: usize) -> bool {
    let len = line.chars().take_while(|c| *c == ch).count();
    len >= min && line[len..].trim().is_empty()
}

/// The sections of `text` that say something, with at most one blank line between two lines of one. Headings inside a
/// fenced block (the attached chat's own turns or a code sample) stay in the section they were written in.
fn sections(text: &str) -> Vec<Section<'_>> {
    let mut all = vec![Section { title: None, lines: Vec::new() }];
    let mut fence: Option<(char, usize)> = None;
    for line in text.split('\n') {
        if let Some((ch, min)) = fence {
            if fence_closes(line, ch, min) { fence = None; }
            let current = all.last_mut().expect("there is always a section");
            current.lines.push(if line.trim().is_empty() { "" } else { line });
            continue;
        }
        if let Some((ch, min)) = fence_open(line) {
            fence = Some((ch, min));
            let current = all.last_mut().expect("there is always a section");
            current.lines.push(line);
            continue;
        }
        let title = line.strip_prefix("## ").and_then(|name| SECTIONS.iter().find(|(key, _)| *key == name.trim_end()));
        if let Some((_, title)) = title {
            all.push(Section { title: Some(title), lines: Vec::new() });
            continue;
        }
        let current = all.last_mut().expect("there is always a section");
        if !(line.trim().is_empty() && current.lines.last().is_none_or(|last| last.is_empty())) {
            current.lines.push(if line.trim().is_empty() { "" } else { line });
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

/// The one row a folded card that starts an agent has in place of the task it types and of every document it hands
/// over (`parts`), which took `count` rows: what is behind it, how much, and the key that opens it. A fold row as any
/// other (`folds`): a click on it opens the card too.
pub(super) fn handed_fold(parts: &[ConfirmPart], count: usize, room: usize, on: Style) -> Vec<Span<'static>> {
    let documents = parts.iter().filter(|part| part.kind == PartKind::Document).count();
    let what = match (parts.iter().any(|part| part.kind == PartKind::Prompt), documents) {
        (true, 0) => "tarea".to_owned(),
        (true, 1) => "tarea y 1 documento".to_owned(),
        (true, n) => format!("tarea y {n} documentos"),
        (false, 1) => "1 documento".to_owned(),
        (false, n) => format!("{n} documentos"),
    };
    vec![Span::styled(tool_cell_clip(&format!("{HANDED} · {what} · {count} líneas · {KEY}"), room), fold_style(on))]
}

/// The row that folds it again, under the last thing handed over.
pub(super) fn handed_close(room: usize, on: Style) -> Vec<Span<'static>> {
    vec![Span::styled(tool_cell_clip(&format!("{CLOSE} · {KEY}"), room), fold_style(on))]
}

/// Where the rows that open or close a document are in the drawn rows of a card: the row, its first cell and its width.
/// Told by their style too, so a line of the document that says the same is not one.
pub(super) fn folds(lines: &[Line<'_>]) -> Vec<(usize, usize, usize)> {
    lines.iter().enumerate().filter_map(|(row, line)| {
        let at = line.spans.iter().position(|span| span.style.fg == Some(theme::CYAN) && span.style.add_modifier.contains(Modifier::BOLD)
            && (span.content.starts_with('▸') || span.content.starts_with('▾')))?;
        Some((row, line.spans[..at].iter().map(Span::width).sum(), line.spans[at].width()))
    }).collect()
}

fn fact(line: &str) -> Option<(&str, &str)> {
    line.split_once(": ").filter(|(name, _)| FACTS.contains(name))
}

/// Whether an action says its facts apart, one a line under the decision.
pub(super) fn has_facts(text: &str) -> bool {
    text.split('\n').skip(1).any(|line| fact(line).is_some())
}

/// A choice and how it stands against the recommended one: its value, the mark beside it and whether they are the same.
fn choice(name: &str, text: &str) -> (String, Option<String>, bool) {
    let said = |value: &str| if name == "Esfuerzo" { super::effort_words(value).to_owned() } else { value.to_owned() };
    if let Some(value) = text.strip_suffix(" (recomendado)") { return (said(value), Some("✓ recomendado".to_owned()), true); }
    match text.strip_suffix(')').and_then(|text| text.rsplit_once(" (recomendado: ")) {
        Some((value, other)) => (said(value), Some(format!("recomendado: {}", said(other))), false),
        None => (said(text), None, false),
    }
}

/// The decision: the mascot of the agent it starts and its name in its own colour, the rest in bold. A name the theme does
/// not know, or a sentence that takes more than a row, is bold alone. `live`: the card still waits.
fn headline(text: &str, room: usize, on: Style, live: bool) -> Vec<Vec<Span<'static>>> {
    let strong = on.add_modifier(Modifier::BOLD);
    let named = ["anzar ", "niciar "].iter().find_map(|verb| text.split_once(verb)).and_then(|(_, rest)| {
        AGENTS.iter().find(|(name, _)| rest.starts_with(name)).map(|(name, key)| (text.len() - rest.len(), *name, *key))
    });
    let Some((at, name, key)) = named else { return last::wrap(text, room).into_iter().map(|row| vec![Span::styled(row, strong)]).collect() };
    let icon = theme::identity(key).icon;
    let whole = format!("{icon} {text}");
    if cells(&whole) > room { return last::wrap(&whole, room).into_iter().map(|row| vec![Span::styled(row, strong)]).collect(); }
    let own = if live { strong.fg(theme::identity_ink(key)) } else { strong };
    vec![vec![
        Span::styled(format!("{icon} "), own), Span::styled(text[..at].to_owned(), strong),
        Span::styled(name.to_owned(), own), Span::styled(text[at + name.len()..].to_owned(), strong),
    ]]
}

/// What will be done, as a card that starts an agent says it: the decision, what the agent is for (`purpose`) and the
/// facts, their names in one column and their values in another, so the eye goes down the values. What was chosen is in
/// bold with the recommendation beside it, or under it where a row does not hold both. With no room for two columns each
/// fact is the sentence the engine wrote. Every word of `text` is drawn; only the effort levels are said in Spanish.
pub(super) fn action(text: &str, purpose: Option<&str>, room: usize, on: Style) -> Vec<Vec<Span<'static>>> {
    // A card that no longer waits has its words in the neutral tone: no colour of its own there.
    let live = on.fg == Some(theme::TEXT);
    let (quiet, strong) = (on.fg(theme::NEUTRAL), on.add_modifier(Modifier::BOLD));
    let (decision, facts) = text.split_once('\n').unwrap_or((text, ""));
    let facts: Vec<&str> = facts.split('\n').filter(|line| !line.is_empty()).collect();
    let names = facts.iter().filter_map(|line| fact(line)).map(|(name, _)| name).chain(purpose.map(|_| PURPOSE));
    let column = names.map(cells).max().unwrap_or(0) + 2;
    let wide = room >= column + WORDS_MIN;
    let value_room = room.saturating_sub(column).max(1);
    let head = |name: &str| Span::styled(format!("{name}{}", " ".repeat(column.saturating_sub(cells(name)))), quiet);
    let put = |name: &str, words: &str, ink: Style| -> Vec<Vec<Span<'static>>> {
        if !wide { return last::wrap(&format!("{name}: {words}"), room).into_iter().map(|row| vec![Span::styled(row, ink)]).collect(); }
        last::wrap(words, value_room).into_iter().enumerate().map(|(i, row)| vec![head(if i == 0 { name } else { "" }), Span::styled(row, ink)]).collect()
    };
    let choices: Vec<(String, Option<String>, bool)> = facts.iter().filter_map(|line| fact(line)).filter(|(name, _)| CHOICES.contains(name)).map(|(name, value)| choice(name, value)).collect();
    // The marks share a column of their own when every one of them fits beside its value.
    let own = choices.iter().map(|(value, ..)| cells(value)).max().unwrap_or(0);
    let beside = choices.iter().all(|(_, mark, _)| own + mark.as_deref().map_or(0, |mark| GAP + cells(mark)) <= value_room);

    let gap = |rows: &mut Vec<Vec<Span<'static>>>| if rows.last().is_some_and(|row| !row.is_empty()) { rows.push(Vec::new()); };
    let mut rows = headline(decision, room, on, live);
    gap(&mut rows);
    if let Some(purpose) = purpose {
        rows.extend(put(PURPOSE, purpose, on));
        gap(&mut rows);
    }
    for line in facts {
        let Some((name, value)) = fact(line) else {
            rows.extend(last::wrap(line, room).into_iter().map(|row| vec![Span::styled(row, quiet)]));
            continue;
        };
        if name == PLACE { gap(&mut rows); }
        if !wide || !CHOICES.contains(&name) {
            rows.extend(put(name, value, if REASONS.contains(&name) { quiet } else { on }));
            continue;
        }
        let (value, mark, same) = choice(name, value);
        let mark_ink = if same && live { on.fg(theme::EMERALD) } else { quiet };
        if beside {
            let mut row = vec![head(name), Span::styled(value.clone(), strong)];
            if let Some(mark) = mark { row.extend([Span::styled(" ".repeat(own - cells(&value) + GAP), on), Span::styled(mark, mark_ink)]); }
            rows.push(row);
        } else {
            rows.extend(put(name, &value, strong));
            rows.extend(mark.iter().flat_map(|mark| put("", mark, mark_ink)));
        }
    }
    rows
}

#[cfg(test)]
#[test]
fn labelled_fences_do_not_turn_their_contents_into_handoff_cards() {
    let parsed = sections("## context\n\n```rust\n## project\n```\n\n## project\n\nActual project\n\n## finish\n\nDone\n");
    assert_eq!(parsed.iter().filter_map(|section| section.title).collect::<Vec<_>>(), ["Contexto", "Proyecto", "Cierre"]);
    let context = parsed.iter().find(|section| section.title == Some("Contexto")).unwrap();
    assert!(context.lines.contains(&"## project"));
    let project = parsed.iter().find(|section| section.title == Some("Proyecto")).unwrap();
    assert!(project.lines.contains(&"Actual project"));
}
