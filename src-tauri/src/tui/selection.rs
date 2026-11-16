//! Selecting text on the screen with the mouse (tui-five-adjustments S5). The TUI captures the mouse, so the host's own
//! drag-to-select never sees it; this does the same job inside the app.
//!
//! A left press anchors a selection at the cell under it and a drag moves its other end; the cells between them, in
//! reading order (the rest of the first row, every row between, the start of the last one), are the selection, as in a
//! terminal. It is painted reversed over the frame being drawn and its text is read from that same frame, so what is
//! copied is exactly what was highlighted. A press and release on one cell selects nothing (it stays a click).

use ratatui::buffer::Buffer;
use ratatui::layout::Position;
use ratatui::style::Modifier;
use ratatui::text::Span;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    anchor: Position,
    head: Position,
}

impl Selection {
    /// A selection anchored at `at`, still empty.
    pub(crate) fn new(at: Position) -> Self {
        Self { anchor: at, head: at }
    }

    /// Moves the free end to `to`; true when it moved.
    pub(crate) fn extend(&mut self, to: Position) -> bool {
        std::mem::replace(&mut self.head, to) != to
    }

    /// Nothing was dragged: the press and the release are on one cell.
    pub(crate) fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// The two ends in reading order (top to bottom, then left to right).
    fn ordered(&self) -> (Position, Position) {
        let key = |p: Position| (p.y, p.x);
        if key(self.anchor) <= key(self.head) { (self.anchor, self.head) } else { (self.head, self.anchor) }
    }

    /// Whether the cell at `p` is selected (both ends included).
    pub(crate) fn contains(&self, p: Position) -> bool {
        if self.is_empty() {
            return false;
        }
        let (start, end) = self.ordered();
        if p.y < start.y || p.y > end.y {
            return false;
        }
        let from = if p.y == start.y { start.x } else { 0 };
        let to = if p.y == end.y { end.x } else { u16::MAX };
        (from..=to).contains(&p.x)
    }

    /// Paints the selection reversed on `buf`, over whatever the frame drew there.
    pub(crate) fn paint(&self, buf: &mut Buffer) {
        if self.is_empty() {
            return;
        }
        let area = buf.area;
        for y in area.top()..area.bottom() {
            for x in area.left()..area.right() {
                if self.contains(Position::new(x, y)) {
                    let cell = &mut buf[(x, y)];
                    cell.modifier.toggle(Modifier::REVERSED);
                }
            }
        }
    }

    /// The selected text of `buf`: each row's selected cells, the blank end of a row dropped, rows joined by `\n`. A wide
    /// character counts once (the cell after it only holds its second half).
    pub(crate) fn text(&self, buf: &Buffer) -> String {
        if self.is_empty() {
            return String::new();
        }
        let area = buf.area;
        let (start, end) = self.ordered();
        let mut rows = Vec::new();
        for y in start.y.max(area.top())..=end.y.min(area.bottom().saturating_sub(1)) {
            let mut row = String::new();
            let mut x = area.left();
            while x < area.right() {
                let symbol = buf[(x, y)].symbol();
                let width = Span::raw(symbol).width().max(1) as u16;
                if self.contains(Position::new(x, y)) {
                    row.push_str(symbol);
                }
                x = x.saturating_add(width);
            }
            rows.push(row.trim_end().to_owned());
        }
        rows.join("\n")
    }
}
