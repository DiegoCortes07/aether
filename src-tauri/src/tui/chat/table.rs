//! The tables of a Markdown message (chat-design-proposals, proposal 7). `read` takes one from the lines of a message: a
//! row of titles, a row of dashes (`:---`, `---:`, `:---:` align their column) and the rows after it. `rows` draws it:
//!
//! ```text
//! Archivo  │ Cambio  │ Riesgo            Archivo  theme.rs
//! ─────────┼─────────┼───────            Cambio   +1 color
//! theme.rs │ +1 color│ bajo              ───────────────
//! chat.rs  │ 3 ramas │ medio             Archivo  chat.rs
//! ```
//!
//! In columns when they fit in the width, measured in cells of what is drawn (`**bold**` and `` `code` `` lose their
//! marks). Long values wrap within their columns; if the grid itself is too narrow, show one record per row.
use super::{inline, pairs_of, Marks, Paper, LAVENDER, STRONG};
use crate::tui::{last, theme};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Align {
    Left,
    Centre,
    Right,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Table {
    titles: Vec<String>,
    align: Vec<Align>,
    /// Each as long as `titles`.
    rows: Vec<Vec<String>>,
}

/// One rule and a cell of breathing room on each side. Wrapped continuations have a lighter joint.
const GAP: usize = 3;
const DIVIDE: &str = " │ ";
const CONTINUE: &str = " ┊ ";
const CROSS: &str = "─┼─";
/// Fewest cells a value of a record needs beside its title; with less it goes under it.
const VALUE_MIN: usize = 12;
/// Cells of the line between two records.
const RULE: usize = 15;
/// Minimum useful width of a compact Markdown table column before falling back to records.
const COMPACT_MIN: usize = 14;

/// The cells of one line of a table: what its bars separate, without the ones at its ends. A `\|` is a bar of the text,
/// and so is one inside `` `code` `` that closes on the line.
fn split(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let (mut cells, mut cell, mut code) = (Vec::new(), String::new(), false);
    let mut rest = line.char_indices().peekable();
    while let Some((at, c)) = rest.next() {
        match c {
            '\\' if rest.peek().is_some_and(|(_, next)| *next == '|') => {
                rest.next();
                cell.push('|');
            }
            '`' => {
                code = !code && line[at + 1..].contains('`');
                cell.push(c);
            }
            '|' if !code => cells.push(std::mem::take(&mut cell).trim().to_owned()),
            _ => cell.push(c),
        }
    }
    // What follows the last bar is a cell only when it says something: a closing bar opens none.
    if !cell.trim().is_empty() || cells.is_empty() { cells.push(cell.trim().to_owned()); }
    cells
}

/// The alignment a cell of the second line gives its column; none when the line is not the one under the titles.
fn dashes(cell: &str) -> Option<Align> {
    let (left, right) = (cell.starts_with(':'), cell.ends_with(':'));
    let line = cell.strip_prefix(':').unwrap_or(cell);
    let line = line.strip_suffix(':').unwrap_or(line);
    if line.is_empty() || !line.chars().all(|c| c == '-') { return None; }
    Some(match (left, right) { (true, true) => Align::Centre, (false, true) => Align::Right, _ => Align::Left })
}

/// The table `lines` start with and how many of them it takes; none when they start with anything else. It ends at the
/// first line without a bar. A row with fewer cells than titles has the rest empty; one with more keeps them all, in its
/// last column.
pub(super) fn read(lines: &[&str]) -> Option<(Table, usize)> {
    let (head, under) = (lines.first()?, lines.get(1)?);
    if !head.contains('|') || !under.contains('|') { return None; }
    let align: Vec<Align> = split(under).iter().map(|cell| dashes(cell)).collect::<Option<_>>()?;
    let titles = split(head);
    if titles.len() != align.len() { return None; }
    let body = lines[2..].iter().take_while(|line| line.contains('|') && !line.trim_start().starts_with("```"));
    let rows: Vec<Vec<String>> = body.map(|line| {
        let mut cells = split(line);
        if cells.len() > titles.len() {
            let extra = cells.split_off(titles.len() - 1).join(" | ");
            cells.push(extra);
        }
        cells.resize(titles.len(), String::new());
        cells
    }).collect();
    let taken = 2 + rows.len();
    Some((Table { titles, align, rows }, taken))
}

/// `words` as the spans of one row, in `style`, its marks drawn and not shown.
fn drawn(words: &str, style: Style) -> Vec<Span<'static>> {
    inline(words, style, style.fg(STRONG).add_modifier(Modifier::BOLD), pairs_of(words), &mut Marks::default())
}

fn width(spans: &[Span]) -> usize {
    spans.iter().map(Span::width).sum()
}

/// Only joints we drew, not literal bars in prose, shell pipelines or an example in a code block.
fn joint(span: &Span) -> bool {
    span.style.fg == Some(theme::FAINT) && matches!(span.content.as_ref(), DIVIDE | CONTINUE | CROSS | " │" | " ┊")
}

/// A complete grid row is one Markdown line, even when it wrapped on screen. A drag that cuts
/// through a value falls back to the normal cell selection; never copy a hidden or unselected value.
/// `to` is inclusive and applies to the last selected line only. Look one line ahead for an
/// unselected continuation: even a full-width drag over half a record is a partial selection.
pub(in crate::tui) fn copy_grid_row(lines: &[Line], selected: usize, from: u16, to: u16, width: u16) -> Option<(String, usize)> {
    let first = lines.first()?;
    let divider = first.spans.iter().find(|s| joint(s))?;
    if divider.content.contains('┊') { return None; }
    let rule = divider.content == CROSS;
    let mut columns = Vec::<String>::new();
    let mut used = 0;
    for (at, line) in lines.iter().enumerate() {
        if at != 0 && (rule || !line.spans.iter().any(|s| joint(s) && s.content.contains('┊'))) { break; }
        if at >= selected { return None; }
        let left = line.spans.iter().take_while(|s| s.content.trim().is_empty()).map(Span::width).sum::<usize>();
        let right = if at + 1 == selected { usize::from(to) + 1 } else { usize::from(width) };
        if (at == 0 && usize::from(from) > left) || right < line.width() { return None; }
        let mut count = 0;
        for (i, spans) in line.spans.split(joint).enumerate() {
            if at == 0 { columns.push(String::new()); }
            let column = columns.get_mut(i)?;
            count += 1;
            if rule {
                let bar = spans.iter().find(|s| s.content.starts_with('─'))?;
                column.push_str(if bar.style.fg == Some(theme::CALM) { ":---:" }
                    else if bar.style.add_modifier.contains(Modifier::BOLD) { "---:" } else { "---" });
                continue;
            }
            let mut cell = String::new();
            for span in spans {
                let mark = match span.style.fg {
                    Some(super::INLINE_CODE) => "`",
                    Some(STRONG) => "**",
                    _ => "",
                };
                cell.push_str(mark);
                cell.push_str(&span.content.replace('|', "\\|"));
                cell.push_str(mark);
            }
            let mut part = cell.trim();
            if part.is_empty() { continue; }
            if !column.is_empty() {
                // A code or bold span crossing the break gets one pair of delimiters, not two.
                for mark in ["`", "**"] {
                    if column.ends_with(mark) && part.starts_with(mark) {
                        column.truncate(column.len() - mark.len());
                        part = &part[mark.len()..];
                        break;
                    }
                }
                if !spans.iter().any(|s| s.content.is_empty()) { column.push(' '); }
            }
            column.push_str(part);
        }
        if count != columns.len() { return None; }
        used += 1;
    }
    Some((format!("| {} |", columns.join(" | ")), used))
}

/// The spans of a cell in rows of `room` cells, broken as every other text of the chat (`last::wrap`): the blank at a
/// break is on neither row, and only a word wider than the column is cut.
fn wrapped(spans: &[Span], room: usize) -> Vec<Vec<Span<'static>>> {
    let words: String = spans.iter().map(|span| span.content.as_ref()).collect();
    let mut inks = spans.iter().flat_map(|span| span.content.chars().map(|c| (c, span.style))).peekable();
    last::wrap(&words, room).iter().enumerate().map(|(i, row)| {
        let inside_word = i > 0 && inks.peek().is_some_and(|(c, _)| *c != ' ');
        let mut out: Vec<Span<'static>> = Vec::new();
        for c in row.chars() {
            // What the wrap left out (the blank of a break) is passed over.
            let Some((_, style)) = inks.find(|(was, _)| *was == c) else { break };
            match out.last_mut().filter(|span| span.style == style) {
                Some(span) => span.content.to_mut().push(c),
                None => out.push(Span::styled(c.to_string(), style)),
            }
        }
        // A zero-cell boundary in the logical transcript tells copy not to insert a space.
        // No invisible characters reach the terminal or clipboard.
        if inside_word { out.insert(0, Span::raw("")); }
        out
    }).collect()
}

impl Table {
    /// The table in `room` cells after the lead of `paper`.
    pub(super) fn rows(&self, room: usize, paper: Paper) -> Vec<Line<'static>> {
        let title = paper.base().fg(LAVENDER).bg(theme::PILL_BG).add_modifier(Modifier::BOLD);
        if let Some(rows) = self.agent_rows(room, paper) { return rows; }
        let titles: Vec<Vec<Span>> = self.titles.iter().map(|cell| drawn(cell, title)).collect();
        let body: Vec<Vec<Vec<Span>>> = self.rows.iter().map(|row| row.iter().map(|cell| drawn(cell, paper.base())).collect()).collect();
        let mut widths: Vec<usize> = (0..titles.len()).map(|n| body.iter().map(|row| width(&row[n])).chain([width(&titles[n]), 1]).max().unwrap_or(1)).collect();
        let available = room.saturating_sub(GAP * (widths.len() - 1));
        let compact = widths.iter().sum::<usize>() > available;
        if compact {
            if available / widths.len() < COMPACT_MIN { return self.records(room, paper, title); }
            // Leave short fields at their natural width, then share the rest among longer ones.
            let mut columns: Vec<_> = widths.iter_mut().collect();
            columns.sort_by_key(|w| **w);
            let mut remaining = available;
            let count = columns.len();
            for (i, w) in columns.into_iter().enumerate() {
                *w = (*w).min(remaining / (count - i));
                remaining -= *w;
            }
        }
        let line = |cells: Vec<Vec<Span<'static>>>, joint: &'static str, base: Style| {
            let mut spans = paper.lead();
            let last = cells.len() - 1;
            for (n, cell) in cells.into_iter().enumerate() {
                if n > 0 { spans.push(Span::styled(joint, base.fg(theme::FAINT))); }
                let free = widths[n].saturating_sub(width(&cell));
                let before = match self.align[n] { Align::Left => 0, Align::Centre => free / 2, Align::Right => free };
                if before > 0 && (n != last || !cell.is_empty()) {
                    spans.push(Span::styled(" ".repeat(before), base));
                }
                spans.extend(cell);
                if n != last && free > before { spans.push(Span::styled(" ".repeat(free - before), base)); }
            }
            if let Some(span) = spans.last_mut().filter(|s| s.style.fg == Some(theme::FAINT) && s.content == joint) {
                span.content = joint.trim_end().into();
            }
            Line::from(spans)
        };
        // Wrap rendered spans, not raw Markdown: a break must not cut a delimiter or lose a style.
        let row = |cells: Vec<Vec<Span<'static>>>, base: Style| {
            if !compact { return vec![line(cells, DIVIDE, base)]; }
            let mut columns: Vec<_> = cells.into_iter().zip(&widths).map(|(spans, &w)| wrapped(&spans, w).into_iter()).collect();
            let height = columns.iter().map(|column| column.len()).max().unwrap_or(0).max(1);
            (0..height).map(|i| {
                let cells = columns.iter_mut().map(|column| column.next().unwrap_or_default()).collect();
                line(cells, if i == 0 { DIVIDE } else { CONTINUE }, base)
            }).collect()
        };
        let rule = widths.iter().zip(&self.align).map(|(w, align)| {
            let mut style = paper.base().fg(theme::FAINT);
            if *align != Align::Left { style = style.add_modifier(Modifier::BOLD); }
            if *align == Align::Centre { style = style.fg(theme::CALM); }
            vec![Span::styled("─".repeat(*w), style)]
        }).collect();
        let mut out = row(titles, title);
        out.push(line(rule, CROSS, paper.base()));
        out.extend(body.into_iter().flat_map(|cells| row(cells, paper.base())));
        out
    }

    /// A Markdown agent table is a compact group rather than a general-purpose grid. It keeps each supplied value intact,
    /// puts the agent's identity colour on its name, and uses the state colour only for the supplied status value.
    /// Overlong rows return to the ordinary table/record renderer below, which already wraps them safely.
    fn agent_rows(&self, room: usize, paper: Paper) -> Option<Vec<Line<'static>>> {
        if self.rows.is_empty() { return None; }
        let column = |names: &[&str]| self.titles.iter().position(|title| names.iter().any(|name| title.trim().eq_ignore_ascii_case(name)));
        let (agent, task, status) = (column(&["agent", "agente"])?, column(&["task", "tarea"])?, column(&["status", "estado"])?);
        if agent == task || agent == status || task == status { return None; }
        let next = column(&["next", "next step", "follow-up", "followup", "acción", "accion", "siguiente paso"]);
        // Do not hide any other supplied columns in the compact projection.
        if self.titles.len() != 3 && (self.titles.len() != 4 || next.is_none()) { return None; }
        if self.rows.is_empty() || self.rows.iter().flatten().any(|s| s.contains("**") || s.contains('`')) { return None; }
        let widest = |index: usize| self.rows.iter().map(|row| super::cells(&row[index])).max().unwrap_or(0);
        let (names, tasks) = (widest(agent), widest(task));
        if names + tasks + 8 > room { return None; }
        let lines: Vec<Line<'static>> = self.rows.iter().map(|row| {
            let name = row[agent].clone();
            let task_text = row[task].clone();
            let state = row[status].clone();
            let key = name.to_lowercase();
            let identity = theme::identity_ink(&key);
            let state_ink = status_ink(&state);
            let mut spans = vec![
                Span::styled("▎ ", paper.base().fg(identity)),
                Span::styled(name, paper.base().fg(identity).add_modifier(Modifier::BOLD)),
                Span::styled(format!("{} · ", " ".repeat(names - super::cells(&row[agent]))), paper.base().fg(theme::MUTED)),
                Span::styled(task_text, paper.base()),
                Span::styled(format!("{} · ", " ".repeat(tasks - super::cells(&row[task]))), paper.base().fg(theme::MUTED)),
                Span::styled(state, paper.base().fg(state_ink).add_modifier(Modifier::BOLD)),
            ];
            if let Some(next) = next {
                spans.extend([Span::styled(" · ", paper.base().fg(theme::FAINT)), Span::styled(row[next].clone(), paper.base().fg(theme::NEUTRAL))]);
            }
            Line::from(spans)
        }).collect();
        lines.iter().all(|line| width(&line.spans) <= room).then(|| lines.into_iter().map(|line| {
            let mut spans = paper.lead();
            spans.extend(line.spans);
            Line::from(spans)
        }).collect())
    }

    /// The table as one record per row: its titles down the left, their values beside them, or under them when there is
    /// no room beside, and a short line between two records.
    fn records(&self, room: usize, paper: Paper, title: Style) -> Vec<Line<'static>> {
        let label = self.titles.iter().map(|cell| width(&drawn(cell, title))).max().unwrap_or(0) + 2;
        let beside = label + VALUE_MIN <= room;
        let mut out = Vec::new();
        let mut push = |spans: Vec<Span<'static>>| {
            let mut row = paper.lead();
            row.extend(spans);
            out.push(Line::from(row));
        };
        // A table that has no row yet still says its titles.
        let none = vec![vec![String::new(); self.titles.len()]];
        for (n, row) in if self.rows.is_empty() { &none } else { &self.rows }.iter().enumerate() {
            if n > 0 { push(vec![Span::styled("─".repeat(RULE.min(room)), paper.base().fg(theme::FAINT))]); }
            for (name, value) in self.titles.iter().zip(row) {
                let indent = if beside { label } else { 2.min(room - 1) };
                let (pairs, mut open) = (pairs_of(value), Marks::default());
                let mut values = last::wrap(value, room - indent).into_iter()
                    .map(|text| inline(&text, paper.base(), paper.base().fg(STRONG).add_modifier(Modifier::BOLD), pairs, &mut open)).collect::<Vec<_>>().into_iter();
                if beside {
                    let mut head = drawn(name, title);
                    if let Some(first) = values.next() {
                        head.push(Span::styled(" ".repeat(label - width(&head)), paper.base()));
                        head.extend(first);
                    }
                    push(head);
                } else {
                    let (pairs, mut open) = (pairs_of(name), Marks::default());
                    for text in last::wrap(name, room) { push(inline(&text, title, title, pairs, &mut open)); }
                }
                for value in values {
                    push([Span::styled(" ".repeat(indent), paper.base())].into_iter().chain(value).collect());
                }
            }
        }
        out
    }
}

/// Known state words get an accent; unknown words remain neutral rather than being guessed into a status.
fn status_ink(state: &str) -> ratatui::style::Color {
    let state = state.trim().to_lowercase();
    if ["activo", "activa", "active", "working", "running", "ejecutando"].contains(&state.as_str()) { theme::EMERALD }
    else if ["espera", "esperando", "waiting", "pending", "pendiente"].contains(&state.as_str()) { theme::AMBER }
    else if ["error", "fallido", "failed"].contains(&state.as_str()) { theme::RUBY }
    else { theme::NEUTRAL }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_tables_become_compact_identity_coloured_rows_without_changing_values() {
        let (table, taken) = read(&[
            "| Agente | Tarea | Estado |",
            "| --- | --- | --- |",
            "| Codex | Refactorización | Activo |",
            "| Claude | Diseño | Espera |",
            "| Gemini | Pruebas | Activo |",
        ]).unwrap();
        assert_eq!(taken, 5);
        let rows = table.rows(60, Paper::flush(theme::CANVAS));
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].spans.iter().map(|span| span.content.as_ref()).collect::<String>(), "▎ Codex  · Refactorización · Activo");
        let agent_inks: Vec<_> = rows.iter().map(|row| row.spans[1].style.fg).collect();
        assert_eq!(agent_inks, [Some(theme::identity_ink("codex")), Some(theme::identity_ink("claude")), Some(theme::identity_ink("gemini"))]);
        assert_ne!(agent_inks[0], agent_inks[1]);
        assert_ne!(agent_inks[1], agent_inks[2]);
        assert_eq!(rows[1].spans.last().unwrap().content, "Espera");
    }

    #[test]
    fn narrow_agent_tables_keep_the_existing_wrapping_fallback() {
        let (table, _) = read(&["| Agent | Task | Status |", "| --- | --- | --- |", "| Codex | Refactoring a very long task | Active |"]).unwrap();
        let rows = table.rows(14, Paper::flush(theme::CANVAS));
        assert!(rows.iter().any(|line| line.spans.iter().any(|span| span.content.contains("Agent"))));
        assert!(rows.iter().any(|line| line.spans.iter().any(|span| span.content.contains("Codex"))));
    }

    #[test]
    fn agent_rows_keep_a_supplied_follow_up_column() {
        let (table, _) = read(&["| Agent | Task | Status | Next step |", "| --- | --- | --- | --- |", "| Codex | Refactor | Active | Review diff |"]).unwrap();
        let rows = table.rows(60, Paper::flush(theme::CANVAS));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].spans.iter().map(|span| span.content.as_ref()).collect::<String>(), "▎ Codex · Refactor · Active · Review diff");
    }

    #[test]
    fn long_markdown_cells_wrap_inside_compact_columns_before_records_fallback() {
        let (table, _) = read(&[
            "| Archivo | Descripción |",
            "| --- | --- |",
            "| src | una **explicación bastante larga** para una terminal mediana |",
            "| docs | breve |",
        ]).unwrap();
        let rows = table.rows(32, Paper::flush(theme::CANVAS));
        let text: Vec<String> = rows.iter().map(|line| line.spans.iter().map(|span| span.content.as_ref()).collect()).collect();
        assert_eq!(text[0], "Archivo │ Descripción");
        assert!(text[2].starts_with("src     │ una explicación"));
        assert!(text.last().unwrap().starts_with("docs    │ breve"));
        assert!(text.iter().any(|line| line.contains("mediana")));
        for word in ["explicación", "bastante"] {
            assert!(rows.iter().flat_map(|line| &line.spans).any(|s| s.content.contains(word)
                && s.style.fg == Some(STRONG) && s.style.add_modifier.contains(Modifier::BOLD)));
        }
        assert!(rows.iter().all(|line| line.width() <= 32));
        assert!(rows.len() < 8, "compact columns should avoid one label/value record per field: {text:?}");
    }

    /// Two words as wide as their column: neither is cut, and no row starts with the blank between them.
    #[test]
    fn a_word_that_fills_its_column_is_neither_cut_nor_pushed_off_its_edge() {
        let (table, _) = read(&[
            "| Nombre | Detalle |",
            "| --- | --- |",
            "| exactamentecat **otramedidaigua** | algo mucho más largo que la columna |",
            "| | |",
        ]).unwrap();
        let rows = table.rows(31, Paper::flush(theme::CANVAS));
        let text: Vec<String> = rows.iter().map(|line| line.spans.iter().map(|span| span.content.as_ref()).collect()).collect();
        assert_eq!(text[2..], ["exactamentecat │ algo mucho más", "otramedidaigua ┊ largo que la", "               ┊ columna", "               │"], "{text:#?}");
        assert!(rows[3].spans.iter().any(|s| s.content == "otramedidaigua" && s.style.fg == Some(STRONG)));
    }

    #[test]
    fn markdown_tables_keep_alignment_and_pipe_literals_in_cells() {
        let (table, taken) = read(&[
            "Name | Value",
            ":--- | ---:",
            "left | `x|y`",
            "right | a\\|b",
        ]).unwrap();
        assert_eq!(taken, 4);
        assert_eq!(table.align, [Align::Left, Align::Right]);
        assert_eq!(table.rows, [["left", "`x|y`"], ["right", "a|b"]]);
    }

    #[test]
    fn shell_like_pipe_prose_is_not_a_table_without_a_valid_separator_row() {
        assert!(read(&["echo a | b", "next | command"]).is_none());
        assert!(read(&["a | b", "::-- | ---", "c | d"]).is_none());
        assert!(read(&["a | b", "- | ---", "c | d"]).is_some());
        assert!(read(&["a | b", "--- | --- trailing", "c | d"]).is_none());
    }
}
