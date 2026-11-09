//! Project cards of the radar (T15b; S21): an expanded project is a rounded card with the mascot of its newest
//! orchestrator on the left and its header and sessions on the right; a collapsed project stays one line.
//!
//! ```text
//! ╭──────────────────────────────────────────────╮
//! │ ▄▀▀▀▀▄▄▀▀▀▀▄  ❯ ▼ agent-radar (2 activos)     │
//! │ █◕  ◕██◕  ◕█      🌹 gentle-shell · [✳ opus]  │
//! │ █ ▀▀ ██ ▀▀ █      └─ ✳ subagente · ● 18 min   │
//! │ ▀▄▄▄▄▀▀▄▄▄▄▀                                  │
//! ╰──────────────────────────────────────────────╯
//!   ▶ hackamine2026 (1 en reposo)
//! ```
//!
//! Render layer only: each row is `TreeLine::spans` (the model text of `TreeLine::line` behind its gutter), cut to the
//! room the card leaves. The card's border wears the mascot's brand colour while the selection is inside it, the
//! subtle `theme::BORDER` otherwise. Narrower than `MIN_WIDTH` the radar keeps the plain tree lines (no mascot).
use super::sprite;
use super::theme;
use super::tree::TreeLine;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

#[cfg(test)]
mod tests;

/// Narrowest inner radar width that draws cards: border and padding (4), the mascot (12), its gap (2) and 22 cells of text.
pub(super) const MIN_WIDTH: usize = 40;
const GAP: usize = 2;
/// Cells a card spends outside its text: `│ `, the mascot, the gap and ` │`.
const FRAME: usize = 4 + sprite::COLS + GAP;
/// Where the text of a card row starts: after `│ `, the mascot and the gap.
const TEXT_FROM: usize = 2 + sprite::COLS + GAP;

/// What a drawn row belongs to, for the mouse (S25): the tree line whose text it carries, the header of its card (a click on
/// a border or a mascot cell picks that) and the columns, counted from the radar's inner left edge, where the text is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Owner {
    pub(super) line: usize,
    pub(super) header: usize,
    pub(super) text: std::ops::Range<usize>,
}

/// The radar rows as drawn and the row that holds the selection (for scrolling).
pub(super) struct Rows {
    pub(super) lines: Vec<Line<'static>>,
    pub(super) selected: Option<usize>,
    /// One per entry of `lines`.
    pub(super) owners: Vec<Owner>,
}

/// The visual rows of `tree` for an inner width of `width` cells, `selected` being the selected tree line.
pub(super) fn rows(tree: &[TreeLine], selected: Option<usize>, width: usize) -> Rows {
    let mut out = Rows { lines: Vec::new(), selected: None, owners: Vec::new() };
    let mut i = 0;
    while i < tree.len() {
        let end = (i + 1..tree.len()).find(|&j| tree[j].is_header()).unwrap_or(tree.len());
        let mascot = (width >= MIN_WIDTH && tree[i].is_header() && end > i + 1).then(|| orchestrator(&tree[i + 1..end])).flatten();
        match mascot {
            Some((agent, source)) => card(&mut out, tree, i..end, selected, width, &agent, source.as_deref()),
            None => {
                for at in i..end {
                    if selected == Some(at) {
                        out.selected = Some(out.lines.len());
                    }
                    out.lines.push(plain(&tree[at], selected == Some(at), width));
                    out.owners.push(Owner { line: at, header: at, text: 0..width });
                }
            }
        }
        i = end;
    }
    out
}

/// A tree line on its own, the selected one padded so its background spans the panel.
fn plain(line: &TreeLine, selected: bool, width: usize) -> Line<'static> {
    let mut line = line.spans(selected);
    if selected {
        line.spans.push(Span::raw(" ".repeat(width.saturating_sub(line.width()))));
    }
    line
}

/// The agent and source whose mascot a project wears: its newest root session (the first one, radar order).
fn orchestrator(sessions: &[TreeLine]) -> Option<(String, Option<String>)> {
    sessions.iter().find_map(|l| match l {
        TreeLine::Session { row, .. } if row.depth == 0 => Some((row.agent.clone(), row.source.clone())),
        _ => None,
    })
}

fn card(out: &mut Rows, tree: &[TreeLine], span: std::ops::Range<usize>, selected: Option<usize>, width: usize, agent: &str, source: Option<&str>) {
    let focused = selected.is_some_and(|s| span.contains(&s));
    let border = Style::new().fg(if focused { theme::identity_of(agent, source).color } else { theme::BORDER });
    let sprite = sprite::mascot(agent, source);
    let text = width - FRAME;
    let height = span.len().max(sprite.len());
    let own = |line: usize, text: std::ops::Range<usize>| Owner { line, header: span.start, text };
    out.owners.push(own(span.start, 0..0));
    out.lines.push(Line::from(Span::styled(format!("╭{}╮", "─".repeat(width - 2)), border)));
    for k in 0..height {
        let at = span.start + k;
        // The selected row is tinted from the mascot to the border, padding included, so the band has no cuts (S26).
        let band = if at < span.end && selected == Some(at) { Style::new().bg(theme::SELECTED_BG) } else { Style::new() };
        let mut spans = vec![Span::styled("│ ", border)];
        spans.extend(sprite.get(k).map_or_else(|| vec![Span::raw(" ".repeat(sprite::COLS))], |l| l.spans.clone()));
        spans.push(Span::styled(" ".repeat(GAP), band));
        // Only the text cells carry the line; the frame and the mascot belong to the card.
        out.owners.push(if at < span.end { own(at, TEXT_FROM..TEXT_FROM + text) } else { own(span.start, 0..0) });
        if at < span.end {
            if selected == Some(at) {
                out.selected = Some(out.lines.len());
            }
            spans.extend(fit(tree[at].spans(selected == Some(at)), text));
        } else {
            spans.push(Span::raw(" ".repeat(text)));
        }
        spans.push(Span::styled(" ", band));
        spans.push(Span::styled("│", border));
        out.lines.push(Line::from(spans));
    }
    out.owners.push(own(span.start, 0..0));
    out.lines.push(Line::from(Span::styled(format!("╰{}╯", "─".repeat(width - 2)), border)));
}

/// `line` as exactly `width` cells: cut with `…` when longer, padded when shorter. The line's own style (the selected
/// background) moves onto every span and the padding, since the row it lands in is not its own line.
fn fit(line: Line<'static>, width: usize) -> Vec<Span<'static>> {
    let base = line.style;
    let total = line.width();
    let room = if total > width { width.saturating_sub(1) } else { width };
    let mut used = 0;
    let mut spans = Vec::new();
    for span in line.spans {
        let style = base.patch(span.style);
        if used + span.width() <= room {
            used += span.width();
            spans.push(Span::styled(span.content, style));
            continue;
        }
        let mut cut = String::new();
        for ch in span.content.chars() {
            let w = Span::raw(ch.to_string()).width();
            if used + w > room {
                break;
            }
            used += w;
            cut.push(ch);
        }
        spans.push(Span::styled(cut, style));
        break;
    }
    if total > width {
        spans.push(Span::styled("…", base));
        used += 1;
    }
    spans.push(Span::styled(" ".repeat(width.saturating_sub(used)), base));
    spans
}

#[cfg(test)]
pub(super) fn border_color(line: &Line) -> Option<ratatui::style::Color> {
    line.spans.first().and_then(|s| s.style.fg)
}
