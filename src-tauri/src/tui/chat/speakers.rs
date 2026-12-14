use super::{cells, theme, Sent, TEXT, USER_BG};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

pub(super) const VISIBLE_USER_ROWS: usize = 3;

/// What the engine reported about an answer, in the order it is read: the model, the effort and how long the answer
/// took (`deepseek-v4-flash · high · 8,4 s`). Only what was reported: nothing, when nothing was.
pub(super) fn answer_facts(meta: &super::details::AnswerMeta) -> Option<String> {
    let took = meta.elapsed_ms.map(|ms| super::spent(u128::from(ms)));
    let facts: Vec<&str> = [meta.model.as_deref(), meta.effort.as_deref(), took.as_deref()].into_iter().flatten()
        .map(str::trim).filter(|fact| !fact.is_empty()).collect();
    (!facts.is_empty()).then(|| facts.join(" · "))
}

/// Cells the time of a message takes in the upper edge of its bubble: a space each side of `HH:MM`.
const SENT_AT: usize = 7;

/// A user's message as a compact, right-aligned bubble; the time it was sent, when known, is part of the upper edge
/// (`╭──── 21:15 ─╮`), so a message costs no row to say whose it is. The returned hidden-row count drives
/// the exact fold label and is kept separate from the original message text.
pub(super) fn user_lines(sent: &Sent, inner: usize, expanded: bool) -> (Vec<Line<'static>>, usize) {
    let max_width = (inner.saturating_mul(4) / 5).max(1);
    let mark = "❯ ";
    let mark_width = cells(mark);
    let mut body = Vec::new();
    for logical in sent.text.split('\n') {
        let (text, quoted) = logical.strip_prefix("> ").map_or((logical, false), |text| (text, true));
        let quote = quoted.then_some("│ ").unwrap_or("");
        body.extend(super::super::layout::wrap_editable(
            &Line::from(Span::raw(text.to_owned())),
            max_width.saturating_sub(mark_width + cells(quote)).max(1),
        ).into_iter().map(|(_, row)| (row, quoted)));
    }
    if body.is_empty() { body.push((Line::default(), false)); }
    let hidden = body.len().saturating_sub(VISIBLE_USER_ROWS);
    if hidden > 0 && !expanded { body.truncate(VISIBLE_USER_ROWS); }

    let block = Style::new().fg(TEXT).bg(USER_BG);
    let accent = block.fg(theme::CYAN).add_modifier(Modifier::BOLD);
    let quiet = Style::new().fg(theme::MUTED).bg(super::universe::NIGHT);
    let mut bubble_width = body.iter().map(|(line, quoted)| line.width() + mark_width + if *quoted { cells("│ ") } else { 0 }).max().unwrap_or(1).min(max_width).max(1);
    if hidden > 0 { bubble_width = bubble_width.max(cells(&format!("▸ Mostrar {hidden} líneas más")).min(max_width)); }
    // The time needs a bubble wide enough to keep its corners and a stroke each side of it.
    let timed = sent.at.filter(|_| max_width >= SENT_AT + 4);
    if timed.is_some() { bubble_width = bubble_width.max(SENT_AT + 4); }
    let mut rows = Vec::new();

    let rim = Style::new().fg(theme::CYAN).bg(USER_BG);
    match timed {
        Some((hour, minute)) => {
            let lead = "╭".to_owned() + &"─".repeat(bubble_width - SENT_AT - 3);
            rows.push(Line::from(vec![
                Span::styled(" ", super::base()),
                Span::styled(" ".repeat(inner.saturating_sub(bubble_width)), super::base()),
                Span::styled(lead, rim),
                Span::styled(format!(" {hour:02}:{minute:02} "), rim.fg(theme::MUTED)),
                Span::styled("─╮", rim),
            ]));
        }
        None => {
            let edge = "╭".to_owned() + &"─".repeat(bubble_width.saturating_sub(2)) + "╮";
            rows.push(right_line(&edge, inner, rim));
        }
    }
    for (index, (line, quoted)) in body.into_iter().enumerate() {
        // The mark hangs a cell to the left of the edges, so the words end a cell inside the right corner.
        let lead = inner.saturating_sub(bubble_width);
        let mut spans = vec![Span::styled(" ".repeat(lead), super::base())];
        let mark_span = if index == 0 { Span::styled(mark, accent) } else { Span::styled(" ".repeat(mark_width), block) };
        spans.push(mark_span);
        if quoted { spans.push(Span::styled("│ ", block.fg(theme::LAVENDER))); }
        spans.extend(line.spans.into_iter().map(|span| Span::styled(span.content.into_owned(), block)));
        let used = spans.iter().map(Span::width).sum::<usize>().saturating_sub(lead);
        spans.push(Span::styled(" ".repeat(bubble_width.saturating_sub(used)), block));
        rows.push(Line::from(spans));
    }
    if hidden > 0 {
        let label = if expanded { "▾ Mostrar menos".to_owned() } else { format!("▸ Mostrar {hidden} líneas más") };
        rows.push(right_line(&label, inner, quiet.fg(theme::CYAN)));
    }
    let edge = "╰".to_owned() + &"─".repeat(bubble_width.saturating_sub(2)) + "╯";
    rows.push(right_line(&edge, inner, Style::new().fg(theme::CYAN).bg(USER_BG)));
    (rows, hidden)
}

fn right_line(text: &str, width: usize, style: Style) -> Line<'static> {
    let clipped = super::tool_cell_clip(text, width);
    let pad = width.saturating_sub(cells(&clipped));
    Line::from(vec![Span::styled(" ", super::base()), Span::styled(" ".repeat(pad), super::base()), Span::styled(clipped, style)])
}
