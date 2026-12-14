use super::{cells, theme, Sent, TEXT, USER_BG};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

pub(super) const VISIBLE_USER_ROWS: usize = 3;

pub(super) fn answer_header(model: Option<&str>, effort: Option<&str>) -> Line<'static> {
    let mut spans = vec![Span::styled("✦ AETHER", Style::new().fg(theme::LAVENDER).add_modifier(Modifier::BOLD))];
    for value in [model, effort].into_iter().flatten().filter(|v| !v.trim().is_empty()) {
        spans.push(Span::styled(" · ", Style::new().fg(theme::MUTED)));
        spans.push(Span::styled(value.to_owned(), Style::new().fg(theme::MUTED)));
    }
    Line::from(spans)
}

pub(super) fn response_time(elapsed_ms: u64) -> Line<'static> {
    let text = if elapsed_ms < 1_000 { format!("· {} ms", elapsed_ms) }
        else {
            // Round to the nearest tenth in integer space: formatting 1.25 as `f64`
            // can select the lower tenth because of binary representation.
            let tenths = elapsed_ms.saturating_add(50) / 100;
            format!("· {}.{} s", tenths / 10, tenths % 10)
        };
    Line::from(Span::styled(text, Style::new().fg(theme::MUTED)))
}

/// A user's message as a compact, right-aligned bubble. The returned hidden-row count drives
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
    let mut rows = Vec::new();

    let label = match sent.at {
        Some((hour, minute)) => format!("TÚ · {hour:02}:{minute:02}"),
        None => "TÚ".to_owned(),
    };
    rows.push(right_line(&label, inner, quiet));

    let edge = "╭".to_owned() + &"─".repeat(bubble_width.saturating_sub(2)) + "╮";
    rows.push(right_line(&edge, inner, Style::new().fg(theme::CYAN).bg(USER_BG)));
    for (index, (line, quoted)) in body.into_iter().enumerate() {
        let mut spans = Vec::new();
        spans.push(Span::styled(" ".repeat(inner.saturating_sub(bubble_width)), super::base()));
        let mark_span = if index == 0 { Span::styled(mark, accent) } else { Span::styled(" ".repeat(mark_width), block) };
        spans.push(mark_span);
        if quoted { spans.push(Span::styled("│ ", block.fg(theme::LAVENDER))); }
        spans.extend(line.spans.into_iter().map(|span| Span::styled(span.content.into_owned(), block)));
        let used = spans.iter().map(Span::width).sum::<usize>().saturating_sub(inner.saturating_sub(bubble_width));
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
