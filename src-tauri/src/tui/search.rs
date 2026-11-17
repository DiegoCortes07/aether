//! The chat search of `Ctrl+F` (aether-tui-terminal-manager S14): the matches of a query in the rows the conversation
//! draws, and the highlight a drawn row gets for them. Pure: no panel, no terminal.
//!
//! What is searched is what the log draws (`Panel::rendered_rows`): the rows after Markdown, wrapping and the cleaning of
//! every entry, never the raw text behind them. Nothing hidden from the screen can be matched or revealed: the escape
//! sequences and control characters the log drops, the marks of the Markdown it draws (`**`, the fences), and anything
//! that never enters the log (the DeepSeek key of the secret entry) are not in those rows. A match lies inside one row:
//! a word cut by the wrapping is two rows. Case is ignored one character at a time, so offsets stay offsets of the row.
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use super::theme;

#[cfg(test)]
mod tests;

/// One match: the row of the drawn conversation (from its first row), and where it starts in that row's text and how
/// long it is, in characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Hit {
    pub(crate) row: usize,
    pub(crate) start: usize,
    pub(crate) len: usize,
}

/// `c` as a comparison that ignores case sees it: its lowercase when that is one character, else `c` itself.
fn fold(c: char) -> char {
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(l), None) => l,
        _ => c,
    }
}

/// The text a row draws, span after span.
pub(crate) fn row_text(line: &Line) -> String {
    line.spans.iter().map(|span| span.content.as_ref()).collect()
}

/// Every match of `query` in `rows`, the oldest (top) first, left to right in a row; matches never overlap. A query of
/// blanks only matches nothing: it would light every gap of the conversation.
pub(crate) fn hits(rows: &[Line], query: &str) -> Vec<Hit> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let needle: Vec<char> = query.chars().map(fold).collect();
    let mut out = Vec::new();
    for (row, line) in rows.iter().enumerate() {
        let hay: Vec<char> = row_text(line).chars().map(fold).collect();
        let mut at = 0;
        while at + needle.len() <= hay.len() {
            if hay[at..at + needle.len()] == needle[..] {
                out.push(Hit { row, start: at, len: needle.len() });
                at += needle.len();
            } else {
                at += 1;
            }
        }
    }
    out
}

/// A match on screen: amber, and the one the view is on in cyan, both in the dark of the canvas so the text stays read.
fn mark_style(current: bool) -> Style {
    let style = Style::new().fg(theme::CANVAS).add_modifier(Modifier::BOLD);
    if current { style.bg(theme::CYAN) } else { style.bg(theme::AMBER) }
}

/// `line` with the characters of every mark (`start`, `len`, whether it is the current match) in the colours of a match;
/// every other character keeps its own style and the row its text. Marks are sorted and do not overlap (`hits`).
pub(crate) fn highlight(mut line: Line<'static>, marks: &[(usize, usize, bool)]) -> Line<'static> {
    if marks.is_empty() {
        return line;
    }
    // The mark a character offset falls in, if any.
    let mark_at = |at: usize| marks.iter().find(|(start, len, _)| (*start..start + len).contains(&at)).map(|(_, _, current)| *current);
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut at = 0;
    for span in std::mem::take(&mut line.spans) {
        let mut run = String::new();
        let mut run_mark: Option<bool> = None;
        for c in span.content.chars() {
            let mark = mark_at(at);
            if mark != run_mark && !run.is_empty() {
                let style = run_mark.map_or(span.style, |current| span.style.patch(mark_style(current)));
                spans.push(Span::styled(std::mem::take(&mut run), style));
            }
            run_mark = mark;
            run.push(c);
            at += 1;
        }
        if !run.is_empty() {
            let style = run_mark.map_or(span.style, |current| span.style.patch(mark_style(current)));
            spans.push(Span::styled(run, style));
        }
    }
    line.spans = spans;
    line
}
