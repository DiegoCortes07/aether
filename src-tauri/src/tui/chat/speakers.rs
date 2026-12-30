use super::{cells, last, theme, Sent, TEXT, USER_BG};
use crate::aether::questionnaire::BETWEEN;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

/// Rows of a message of the user's that are always read. Past them the rest folds, unless it is a single row: the label
/// would take the room of what it hides.
pub(super) const VISIBLE_USER_ROWS: usize = 15;
/// Cells of air between the edge of a user's message and its words.
const PAD: usize = 2;
/// Cells the time of a message takes at the left of its surface: `HH:MM` and two of air.
const SENT_AT: usize = 7;
/// Narrower than this a message is not given the column of its time: its words need the room.
const TIMED_FROM: usize = 24;

/// The label that opens or closes a long message of the user's, in the cells of its rows (`User::rows`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FoldLabel {
    pub(super) row: usize,
    pub(super) x: usize,
    pub(super) width: usize,
}

/// A user's message as it is drawn.
pub(super) struct User {
    pub(super) rows: Vec<Line<'static>>,
    pub(super) fold: Option<FoldLabel>,
}

/// A user's message: a surface of its own (`USER_BG`) at the right of the conversation, with no border, no mark and no
/// name, half a row of air over its words and under them. The time it was sent, when known, is quiet text beside its
/// first row, outside the surface: a message costs no row to say whose it is or when it was. Past `VISIBLE_USER_ROWS`
/// rows the rest folds behind a label (`User::fold`).
pub(super) fn user(sent: &Sent, inner: usize, expanded: bool) -> User {
    #[cfg(test)]
    crate::tui::perf::layout_user();
    let timed = sent.at.filter(|_| inner >= TIMED_FROM);
    let room = inner.saturating_sub(if timed.is_some() { SENT_AT } else { 0 });
    let max_width = (inner.saturating_mul(4) / 5).min(room).max(1);
    // Too narrow for the air too: the words go to the edges.
    let pad = if max_width >= 4 * PAD { PAD } else { 0 };
    let (body, label) = body(sent, max_width.saturating_sub(2 * pad), expanded);

    let words = body.iter().map(|(line, quoted)| line.width() + if *quoted { cells(QUOTE) } else { 0 }).chain(label.as_deref().map(cells)).max().unwrap_or(0);
    let width = (words + 2 * pad).clamp(1, max_width);
    // One cell of margin, then the empty room at the left: where the time goes.
    let lead = super::MARGIN + inner.saturating_sub(width);
    let surface = Style::new().fg(TEXT).bg(USER_BG);
    let edge = |glyph: &str| Line::from(vec![Span::styled(" ".repeat(lead), super::base()), Span::styled(glyph.repeat(width), Style::new().fg(USER_BG).bg(super::NIGHT))]);
    let row = |at: usize, spans: Vec<Span<'static>>| {
        let left = match timed.filter(|_| at == 0) {
            Some((hour, minute)) => {
                let said = format!("{hour:02}:{minute:02}");
                vec![Span::styled(" ".repeat(lead.saturating_sub(SENT_AT)), super::base()), Span::styled(said, super::base().fg(theme::MUTED)), Span::styled("  ", super::base())]
            }
            None => vec![Span::styled(" ".repeat(lead), super::base())],
        };
        let used: usize = pad + spans.iter().map(Span::width).sum::<usize>();
        let mut all = left;
        all.push(Span::styled(" ".repeat(pad), surface));
        all.extend(spans);
        all.push(Span::styled(" ".repeat(width.saturating_sub(used)), surface));
        Line::from(all)
    };

    let mut rows = vec![edge("▄")];
    for (at, (line, quoted)) in body.into_iter().enumerate() {
        let mut spans = Vec::new();
        if quoted { spans.push(Span::styled(QUOTE, surface.fg(theme::LAVENDER))); }
        let ink = if quoted { surface.fg(theme::NEUTRAL) } else { surface };
        spans.extend(line.spans.into_iter().map(|span| Span::styled(span.content.into_owned(), ink.patch(span.style))));
        rows.push(row(at, spans));
    }
    let fold = label.map(|label| {
        let width = cells(&label);
        rows.push(row(rows.len(), vec![Span::styled(label, surface.fg(theme::NEUTRAL))]));
        FoldLabel { row: rows.len() - 1, x: lead + pad, width }
    });
    rows.push(edge("▀"));
    User { rows, fold }
}

/// What heads a line the user quoted.
const QUOTE: &str = "│ ";

/// The words of a message in rows of `width` cells, each with whether it is quoted, and the label that folds or opens
/// the ones past `VISIBLE_USER_ROWS`.
fn body(sent: &Sent, width: usize, expanded: bool) -> (Vec<(Line<'static>, bool)>, Option<String>) {
    let mut body = answers(&sent.text, width).unwrap_or_else(|| words(&sent.text, width));
    if body.is_empty() { body.push((Line::default(), false)); }
    let hidden = Some(body.len().saturating_sub(VISIBLE_USER_ROWS)).filter(|rows| *rows > 1).unwrap_or(0);
    if hidden > 0 && !expanded { body.truncate(VISIBLE_USER_ROWS); }
    let label = (hidden > 0).then(|| {
        let words = if expanded { "▾ Mostrar menos".to_owned() } else { format!("▸ Mostrar {hidden} líneas más") };
        super::tool_cell_clip(&words, width)
    });
    (body, label)
}

/// The lines of `text`, wrapped, each row with whether it is quoted.
fn words(text: &str, width: usize) -> Vec<(Line<'static>, bool)> {
    let mut rows = Vec::new();
    for logical in text.split('\n') {
        let (text, quoted) = logical.strip_prefix("> ").map_or((logical, false), |text| (text, true));
        let quote = if quoted { QUOTE } else { "" };
        rows.extend(super::super::layout::wrap_editable(
            &Line::from(Span::raw(text.to_owned())),
            width.saturating_sub(cells(quote)).max(1),
        ).into_iter().map(|(_, row)| (row, quoted)));
    }
    rows
}

/// The answers to a form of AETHER's (`questionnaire::BETWEEN`) as rows of `width` cells: what each one is about in a
/// column of its own. `None` for any other message, or with no room for two columns.
fn answers(text: &str, width: usize) -> Option<Vec<(Line<'static>, bool)>> {
    let pairs = text.lines().map(|line| line.split_once(BETWEEN)).collect::<Option<Vec<_>>>()?;
    let name = pairs.iter().map(|(topic, _)| cells(topic)).max()? + 3;
    let room = width.checked_sub(name).filter(|room| *room >= 12)?;
    let mut rows = Vec::new();
    for (topic, answer) in pairs {
        for (at, words) in last::wrap(answer, room).into_iter().enumerate() {
            let topic = if at == 0 { topic } else { "" };
            let quiet = Span::styled(format!("{topic}{}", " ".repeat(name - cells(topic))), Style::new().fg(theme::NEUTRAL));
            rows.push((Line::from(vec![quiet, Span::styled(words, Style::new().add_modifier(Modifier::BOLD))]), false));
        }
    }
    (!rows.is_empty()).then_some(rows)
}

/// Cells before the words of a message headed by the prompt: the margin and the prompt itself, so they start where the
/// words of an answer do.
const PROMPTED: usize = super::MARGIN + super::INDENT;

/// A user's message as it was written, from the left and headed by the prompt, with its time at the right edge: on a
/// band as wide as the conversation (Colonia) or, with no `band`, on the bare night in the accent (Horizonte). It folds
/// as `user` does.
pub(super) fn prompted(sent: &Sent, inner: usize, expanded: bool, band: bool) -> User {
    let timed = sent.at.filter(|_| inner >= TIMED_FROM);
    // The band goes from the margin to a cell short of the edge, where the scroll's thumb is.
    let width = inner + super::MARGIN;
    let right = if timed.is_some() { SENT_AT } else { 0 } + usize::from(band);
    let (body, label) = body(sent, width.saturating_sub(PROMPTED + right).max(1), expanded);
    let ground = if band { Style::new().fg(TEXT).bg(USER_BG) } else { super::base().fg(theme::CYAN) };
    let accent = ground.fg(theme::CYAN).add_modifier(ratatui::style::Modifier::BOLD);
    let row = |first: bool, spans: Vec<Span<'static>>| {
        let mut all = vec![Span::styled(" ".repeat(super::MARGIN), ground), Span::styled(if first { "❯ " } else { "  " }, accent)];
        all.extend(spans);
        let time = timed.filter(|_| first).map(|(hour, minute)| format!("{hour:02}:{minute:02}")).unwrap_or_default();
        let used = all.iter().map(Span::width).sum::<usize>() + cells(&time) + usize::from(band);
        all.push(Span::styled(" ".repeat(width.saturating_sub(used)), ground));
        all.push(Span::styled(time, ground.fg(theme::MUTED)));
        if band { all.push(Span::styled(" ", ground)); }
        Line::from(all)
    };
    let mut rows = Vec::new();
    for (line, quoted) in body {
        let mut spans = Vec::new();
        if quoted { spans.push(Span::styled(QUOTE, ground.fg(theme::LAVENDER))); }
        let ink = if quoted { ground.fg(theme::NEUTRAL) } else { ground };
        spans.extend(line.spans.into_iter().map(|span| Span::styled(span.content.into_owned(), ink.patch(span.style))));
        rows.push(row(rows.is_empty(), spans));
    }
    let fold = label.map(|label| {
        let width = cells(&label);
        rows.push(row(false, vec![Span::styled(label, ground.fg(theme::NEUTRAL))]));
        FoldLabel { row: rows.len() - 1, x: PROMPTED, width }
    });
    User { rows, fold }
}
