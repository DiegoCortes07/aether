//! The contextual key bar (terminal-manager S10): the keys worth offering where the user is, from the bars of
//! `shortcuts.rs` (`BAR_*`, each hint a row of the shortcut table). Render pieces only: the loop picks the bar for the
//! context and the input row draws it (`tui::render_input`).
//!
//! The bar lives in the input row, which already was the hint row of navigation, the modals and an attached terminal: it
//! takes the whole row there, and while a line is typed it takes the free cells at the right of the draft, when there are
//! any. It never takes a row of its own, so no screen gives up a row of its panels for it and small screens keep their
//! body at every size. A row too narrow for every hint keeps the first ones whole and drops the rest: the bars list the
//! most useful key first, and a hint is never cut in the middle of its word.
use super::shortcuts::Hint;
use super::theme;
use ratatui::style::Style;
use ratatui::text::Span;

#[cfg(test)]
mod tests;

/// Cells between two hints.
const SEPARATOR: &str = "  ";

/// One hint as drawn: its key in a cap (`theme::key`), then its word, quiet like `theme::hint`.
fn hint(hint: &Hint) -> [Span<'static>; 2] {
    [theme::key(hint.cap), Span::styled(format!(" {}", hint.word), Style::new().fg(theme::MUTED))]
}

/// The hints of `bar` that fit in `width` cells, whole and in order, two cells between them.
pub(super) fn spans(bar: &[Hint], width: usize) -> Vec<Span<'static>> {
    let mut out: Vec<Span<'static>> = Vec::new();
    let mut used = 0;
    for item in bar {
        let pair = hint(item);
        let gap = if out.is_empty() { 0 } else { SEPARATOR.len() };
        let wide = gap + pair.iter().map(Span::width).sum::<usize>();
        if used + wide > width {
            break;
        }
        if gap > 0 {
            out.push(Span::raw(SEPARATOR));
        }
        out.extend(pair);
        used += wide;
    }
    out
}

/// Cells a run of spans takes.
pub(super) fn width(spans: &[Span]) -> usize {
    spans.iter().map(Span::width).sum()
}
