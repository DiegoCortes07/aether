//! Selecting text on the screen with the mouse (tui-five-adjustments S5). The TUI captures the mouse, so the host's own
//! drag-to-select never sees it; this does the same job inside the app.
//!
//! A left press anchors a selection at the cell under it and a drag moves its other end; the cells between them, in
//! reading order (the rest of the first row, every row between, the start of the last one), are the selection, as in a
//! terminal. Outside chat, text comes from the frame. Chat uses bounded rendered history with logical row/column
//! endpoints: the anchor can remain offscreen while the wheel moves the head, and copying includes offscreen rows.
//! Only visible transcript cells are painted. A drag from the chat's border or margins is the chat's too (`beside`), and
//! one from the input stays in the input; other origins remain terminal-wide.
//! A press and release on one cell selects nothing (it stays a click).

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::Modifier;
use ratatui::text::Span;

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Transcript {
    rows: std::rc::Rc<Vec<ratatui::text::Line<'static>>>,
    top: usize,
    anchor: (usize, u16),
    head: (usize, u16),
    valid: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Composer {
    layout: super::composer::Layout,
    anchor: (usize, usize),
    head: (usize, usize),
    dragged: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    anchor: Position,
    head: Position,
    bounds: Option<Rect>,
    logical: Option<Transcript>,
    composer: Option<Composer>,
    held: bool,
    /// The press was beside the transcript, on the chat's border or margins: a click there is on no message.
    beside: bool,
    /// What floats over the transcript: the rows go on under it, but its cells are not theirs.
    over: Option<Rect>,
}

fn line_text(line: &ratatui::text::Line<'_>) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

/// True when `anchor` still refers to the same logical transcript row after `rows` refreshed.
/// Tolerates style-only fades, unrelated row updates above the anchor (such as mission-age ticks),
/// and streaming tokens appended onto the tail anchor row; invalidates on truncation/eviction or
/// replaced anchor text.
fn anchor_intact(old: &[ratatui::text::Line<'static>], new: &[ratatui::text::Line<'static>], anchor: usize) -> bool {
    let (Some(prev), Some(curr)) = (old.get(anchor), new.get(anchor)) else {
        return false;
    };
    if old.get(..=anchor) == new.get(..=anchor) {
        return true;
    }
    if new.len() < old.len() {
        return false;
    }
    let prev_text = line_text(prev);
    let curr_text = line_text(curr);
    let prev_trim = prev_text.trim_end();
    let curr_trim = curr_text.trim_end();
    let tail_only_blank = old[anchor + 1..].iter().all(|l| line_text(l).trim().is_empty());
    let same_anchor = prev_trim == curr_trim
        || (!prev_trim.is_empty() && tail_only_blank && curr_trim.starts_with(prev_trim));
    if !same_anchor {
        return false;
    }
    if prev_trim.is_empty() {
        if let Some(ctx) = (0..anchor).rev().find(|&i| !line_text(&old[i]).trim().is_empty()) {
            return new.get(ctx).is_some_and(|l| line_text(l).trim_end() == line_text(&old[ctx]).trim_end());
        }
    }
    true
}

impl Selection {
    /// A selection anchored at `at`, still empty.
    pub(crate) fn new(at: Position) -> Self {
        Self { anchor: at, head: at, bounds: None, logical: None, composer: None, held: true, beside: false, over: None }
    }

    /// A selection anchored inside the chat composer's editable draft.
    pub(crate) fn in_composer(at: Position, layout: super::composer::Layout) -> Self {
        let pt = layout.point_at(at);
        let bounds = Some(layout.area);
        Self {
            anchor: at,
            head: at,
            bounds,
            logical: None,
            composer: Some(Composer { layout, anchor: pt, head: pt, dragged: false }),
            held: true,
            beside: false,
            over: None,
        }
    }

    /// Rebinds a composer selection after an in-place focus transition (e.g. badge removal in Rail),
    /// keeping the original anchor character and treating an unmoved release as a click.
    pub(crate) fn rebind_composer(&mut self, layout: super::composer::Layout, anchor_byte: usize) {
        if let Some(comp) = &mut self.composer {
            let pt = layout.point_for_byte(anchor_byte);
            self.bounds = Some(layout.area);
            comp.layout = layout;
            comp.anchor = pt;
            comp.head = pt;
            comp.dragged = false;
        }
    }

    /// A transcript-origin drag stays in that transcript; other origins keep terminal-wide selection.
    pub(crate) fn in_transcript(at: Position, transcript: Option<Rect>) -> Self {
        Self { bounds: transcript.filter(|area| area.contains(at)), ..Self::new(at) }
    }

    /// A press anywhere on the chat: one beside the transcript `area` (the chat's border, its margins, the sky) starts at
    /// the transcript's nearest cell, so no drag from the chat takes the cells of another column.
    pub(crate) fn beside(at: Position, area: Rect) -> Self {
        let nearest = Position::new(at.x.clamp(area.left(), area.right() - 1), at.y.clamp(area.top(), area.bottom() - 1));
        Self { beside: nearest != at, ..Self::in_transcript(nearest, Some(area)) }
    }

    pub(crate) fn bind(&mut self, rows: std::rc::Rc<Vec<ratatui::text::Line<'static>>>, top: usize) {
        if let Some(area) = self.bounds {
            let at = (top + usize::from(self.anchor.y - area.y), self.anchor.x - area.x);
            self.logical = Some(Transcript { rows, top, anchor: at, head: at, valid: true });
        }
    }

    /// Appends may extend the range, but changed/evicted anchor content must never become another message.
    pub(crate) fn refresh(&mut self, rows: std::rc::Rc<Vec<ratatui::text::Line<'static>>>) {
        if let Some(log) = &mut self.logical {
            if !std::rc::Rc::ptr_eq(&log.rows, &rows) {
                if !anchor_intact(&log.rows, &rows, log.anchor.0) {
                    log.valid = false;
                }
                log.rows = rows;
            }
        }
    }

    pub(crate) fn logical_bound(&self) -> bool { self.logical.is_some() }
    pub(crate) fn composer_bound(&self) -> bool { self.composer.is_some() }
    pub(crate) fn composer_scroll(&self) -> Option<(usize, u16)> {
        let comp = self.composer.as_ref()?;
        (self.held || !self.is_empty()).then(|| comp.layout.scroll())
    }
    pub(crate) fn dragging(&self) -> bool { self.held && self.logical.as_ref().is_some_and(|log| log.valid) }
    pub(crate) fn release(&mut self) { self.held = false; }
    /// The button that anchored it is still down: its drags and its release are this selection's.
    pub(crate) fn held(&self) -> bool { self.held }

    /// Reproject the logical range; only a wheel updates the drag head, never an incoming message. The wheel brings the
    /// cell it turned over (`wheel`): Windows Terminal sends no drag events, so the head last known may still be the
    /// press's cell, and the free end goes under the pointer (staff-dsml-tui-selection S8). True when the head moved.
    pub(crate) fn viewport(&mut self, area: Rect, top: usize, wheel: Option<Position>) -> bool {
        self.bounds = Some(area);
        if let Some(log) = &mut self.logical {
            log.top = top;
        }
        match wheel {
            Some(at) if self.held => self.extend(at),
            _ => false,
        }
    }

    /// `over` floats over the transcript in this frame: nothing is marked there. What is under it is copied all the same.
    pub(crate) fn covered(&mut self, over: Option<Rect>) { self.over = over; }

    /// Moves the free end to `to`; true when it moved.
    pub(crate) fn extend(&mut self, to: Position) -> bool {
        if let Some(comp) = &mut self.composer {
            if !comp.dragged && to == self.anchor {
                return false;
            }
            comp.dragged = true;
            let prev_scroll = comp.layout.scroll();
            if self.held {
                comp.layout.scroll_for_drag(to);
            }
            let next = comp.layout.point_at(to);
            let screen_moved = std::mem::replace(&mut self.head, to) != to;
            let logical_moved = std::mem::replace(&mut comp.head, next) != next;
            return screen_moved || logical_moved || comp.layout.scroll() != prev_scroll;
        }
        if self.logical.as_ref().is_some_and(|log| !log.valid) { return false; }
        let to = match self.bounds {
            Some(area) => Position::new(
                to.x.clamp(area.left(), area.right() - 1),
                to.y.clamp(area.top(), area.bottom() - 1),
            ),
            None => to,
        };
        let mut moved = std::mem::replace(&mut self.head, to) != to;
        if let (Some(log), Some(area)) = (&mut self.logical, self.bounds) {
            let next = ((log.top + usize::from(to.y - area.y)).min(log.rows.len().saturating_sub(1)), to.x - area.x);
            moved |= std::mem::replace(&mut log.head, next) != next;
        }
        moved
    }

    /// Nothing was dragged: the press and the release are on one cell.
    pub(crate) fn is_empty(&self) -> bool {
        if let Some(comp) = &self.composer {
            return comp.layout.is_empty() || !comp.dragged || comp.anchor == comp.head;
        }
        self.logical.as_ref().map_or(self.anchor == self.head, |log| !log.valid || log.anchor == log.head)
    }

    /// The row of the conversation a press and its release were both on: a click, which selects nothing.
    pub(crate) fn clicked_row(&self) -> Option<usize> {
        self.logical.as_ref().filter(|log| !self.beside && log.valid && log.anchor == log.head).map(|log| log.anchor.0)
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
        if let Some(comp) = &self.composer {
            let (start, end) = (comp.anchor.min(comp.head), comp.anchor.max(comp.head));
            return comp.layout.screen_cell_selected(p, start, end);
        }
        if self.bounds.is_some_and(|area| !area.contains(p)) {
            return false;
        }
        if let (Some(log), Some(area)) = (&self.logical, self.bounds) {
            let point = (log.top + usize::from(p.y - area.y), p.x - area.x);
            return point >= log.anchor.min(log.head) && point <= log.anchor.max(log.head)
                && point.0 < log.rows.len() && !self.over.is_some_and(|over| over.contains(p));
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

    /// Only a released, still-valid transcript range may become part of a message.
    pub(super) fn transcript_range(&self) -> Option<(usize, usize)> {
        let log = self.logical.as_ref()?;
        if self.held || self.is_empty() { return None; }
        Some((log.anchor.0.min(log.head.0), log.anchor.0.max(log.head.0)))
    }

    /// Reuse the exact copied cells; a quote need not materialize a multi-megabyte drag.
    pub(super) fn transcript_text(&self, max_bytes: usize) -> Option<String> {
        if let (Some(log), Some(area)) = (&self.logical, self.bounds) {
            let (start, end) = (log.anchor.min(log.head), log.anchor.max(log.head));
            let mut out = String::new();
            let mut y = start.0;
            let until = end.0.saturating_add(1).min(log.rows.len());
            while y < until {
                let from = if y == start.0 { start.1 } else { 0 };
                if y != start.0 { out.push('\n'); }
                if let Some((row, used)) = super::chat::copy_grid_row(&log.rows[y..], until - y, from, end.1, area.width) {
                    out.push_str(&row);
                    if out.len() >= max_bytes { break; }
                    y += used;
                    continue;
                }
                let mut row = Buffer::empty(Rect::new(0, 0, area.width, 1));
                row.set_line(0, 0, &log.rows[y], area.width);
                let to = if y == end.0 { end.1 } else { area.width.saturating_sub(1) };
                let mut text = String::new();
                let mut x = 0;
                while x < area.width {
                    let symbol = row[(x, 0)].symbol();
                    if (from..=to).contains(&x) { text.push_str(symbol); }
                    x = x.saturating_add(Span::raw(symbol).width().max(1) as u16);
                }
                out.push_str(text.trim_end());
                y += 1;
                if out.len() >= max_bytes { break; }
            }
            return Some(out);
        }
        None
    }

    /// Selected text when backed by a logical source (composer or chat transcript).
    pub(super) fn logical_text(&self) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        if let Some(comp) = &self.composer {
            let (start, end) = (comp.anchor.min(comp.head), comp.anchor.max(comp.head));
            return Some(comp.layout.extract_text(start, end));
        }
        self.transcript_text(usize::MAX)
    }

    /// The selected text of `buf`: each row's selected cells, the blank end of a row dropped, rows joined by `\n`. A wide
    /// character counts once (the cell after it only holds its second half).
    pub(crate) fn text(&self, buf: &Buffer) -> String {
        if self.is_empty() {
            return String::new();
        }
        if let Some(text) = self.logical_text() { return text; }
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

#[cfg(test)]
mod transcript_tests {
    use super::*;

    #[test]
    fn transcript_clamps_both_ends_and_clips_every_highlighted_row() {
        let area = Rect::new(2, 1, 4, 3);
        let mut original = Buffer::empty(Rect::new(0, 0, 8, 5));
        for (y, row) in ["stars!!!", "!!abcd!!", "!!efgh!!", "!!ijkl!!", "input!!!"].iter().enumerate() {
            original.set_string(0, y as u16, row, ratatui::style::Style::new());
        }
        for (from, to, expected, cells) in [
            ((3, 1), (7, 4), "bcd\nefgh\nijkl", 11),
            ((4, 3), (0, 0), "abcd\nefgh\nijk", 11),
            ((3, 1), (0, 3), "bcd\nefgh\ni", 8),
            ((4, 3), (7, 1), "d\nefgh\nijk", 8),
        ] {
            let mut selection = Selection::in_transcript(Position::from(from), Some(area));
            selection.extend(Position::from(to));
            assert_eq!(selection.text(&original), expected);
            let mut painted = original.clone();
            selection.paint(&mut painted);
            let mut count = 0;
            for y in 0..5 {
                for x in 0..8 {
                    let selected = painted[(x, y)].modifier.contains(Modifier::REVERSED);
                    assert_eq!(selected, selection.contains(Position::new(x, y)));
                    if selected {
                        assert!(area.contains(Position::new(x, y)));
                        count += 1;
                    }
                }
            }
            assert_eq!(count, cells);
        }
    }

    #[test]
    fn what_floats_over_the_transcript_is_not_marked_and_what_is_under_it_is_copied() {
        let area = Rect::new(2, 1, 4, 3);
        let rows = std::rc::Rc::new(["abcd", "efgh", "ijkl"].map(ratatui::text::Line::from).to_vec());
        let mut selection = Selection::beside(Position::new(2, 1), area);
        selection.bind(rows, 0);
        selection.extend(Position::new(5, 3));
        let marked = |selection: &Selection| {
            let mut painted = Buffer::empty(Rect::new(0, 0, 8, 5));
            selection.paint(&mut painted);
            (0..5u16).flat_map(|y| (0..8u16).map(move |x| (x, y))).filter(|at| painted[*at].modifier.contains(Modifier::REVERSED)).collect::<Vec<_>>()
        };
        assert_eq!(marked(&selection).len(), 12);
        selection.covered(Some(Rect::new(4, 1, 2, 2)));
        assert_eq!(marked(&selection), [(2, 1), (3, 1), (2, 2), (3, 2), (2, 3), (3, 3), (4, 3), (5, 3)]);
        assert_eq!(selection.transcript_text(usize::MAX).as_deref(), Some("abcd\nefgh\nijkl"));
        selection.covered(None);
        assert_eq!(marked(&selection).len(), 12, "once it goes away");
    }

    #[test]
    fn a_press_beside_the_transcript_starts_at_its_nearest_cell_and_a_click_there_is_on_no_message() {
        let area = Rect::new(2, 1, 4, 3);
        let rows = std::rc::Rc::new(["abcd", "efgh", "ijkl"].map(ratatui::text::Line::from).to_vec());
        for (at, row) in [((0, 0), None), ((7, 2), None), ((3, 2), Some(1))] {
            let mut selection = Selection::beside(Position::from(at), area);
            selection.bind(rows.clone(), 0);
            selection.extend(Position::from(at));
            assert!(selection.is_empty(), "{at:?}");
            assert_eq!(selection.clicked_row(), row, "{at:?}");
        }
        let mut selection = Selection::beside(Position::new(0, 2), area);
        selection.bind(rows, 0);
        selection.extend(Position::new(3, 3));
        assert_eq!(selection.transcript_text(usize::MAX).as_deref(), Some("efgh\nij"));
    }

    #[test]
    fn a_drag_originating_outside_the_transcript_keeps_terminal_selection() {
        let at = Position::new(0, 0);
        let mut bounded = Selection::in_transcript(at, Some(Rect::new(2, 1, 4, 3)));
        let mut old = Selection::new(at);
        bounded.extend(Position::new(7, 4));
        old.extend(Position::new(7, 4));
        assert_eq!(bounded, old);
    }

    fn copy_markdown(source: &str, width: u16, first: Position, last: Position) -> String {
        use crate::tui::{chat, theme};
        let rows = chat::markdown(source, usize::from(width), chat::Paper::flush(theme::CANVAS));
        let area = Rect::new(0, 0, width, rows.len() as u16);
        let mut selection = Selection::in_transcript(first, Some(area));
        selection.bind(std::rc::Rc::new(rows), 0);
        selection.extend(last);
        selection.text(&Buffer::empty(area))
    }

    #[test]
    fn a_grid_pastes_as_markdown_with_alignment_escaped_pipes_and_inline_styles() {
        let table = "Name | Value | 状態\n--- | :--: | --:\nleft | `a|b` | **ok**";
        let copied = copy_markdown(table, 48, Position::new(0, 0), Position::new(47, 2));
        assert_eq!(copied, "| Name | Value | 状態 |\n| --- | :---: | ---: |\n| left | `a\\|b` | **ok** |");
    }

    #[test]
    fn a_wrapped_grid_pastes_each_record_once_and_partial_drags_never_grow() {
        let table = "Name | Value\n--- | ---\nleft | one two three four five six seven eight";
        let copied = copy_markdown(table, 31, Position::new(0, 0), Position::new(30, 9));
        assert_eq!(copied, "| Name | Value |\n| --- | --- |\n| left | one two three four five six seven eight |");
        assert_eq!(copy_markdown(table, 31, Position::new(7, 2), Position::new(13, 2)), "one two");
        let plain = "echo a | grep x|y";
        assert_eq!(copy_markdown(plain, 31, Position::new(0, 0), Position::new(30, 0)), plain);
    }

    #[test]
    fn a_break_inside_a_path_is_not_a_space_or_a_new_code_span() {
        let table = "Name | Value\n--- | ---\nfile | `src/very-long-directory/filename.rs`";
        let copy = |start, end| copy_markdown(table, 31, Position::new(0, start), Position::new(30, end));
        assert_eq!(copy(2, 3), "| file | `src/very-long-directory/filename.rs` |");
        assert_eq!(copy(2, 2), "file │ src/very-long-directory/");
        assert_eq!(copy(3, 3), "     ┊ filename.rs");
    }

    #[test]
    fn composer_selection_joins_soft_wraps_preserves_newlines_expands_chips_and_excludes_prompt() {
        use crate::tui::composer::Layout;
        use crate::tui::keys::{Focus, State, SHELL_BANG};

        let mut state = State::default();
        state.focus = Focus::Input;
        state.input = "hello world\n\nfin".into();
        state.cursor = state.input.len();
        let badge = crate::tui::mode_cells(&state);
        // area.width = 9 -> inset 2 + wrap_room 6 + 1 caret => rows: "hello ", "world", "", "fin".
        let layout = Layout::build(&state, Rect::new(0, 0, badge + 9, 4), None).unwrap();
        let x0 = layout.area.x + layout.inset as u16;

        // Drag across soft wrap from 'l' (row 0, col 2) to 'r' (row 1, col 2): no bogus '\n' or indent.
        let mut sel = Selection::in_composer(Position::new(x0 + 2, 0), layout.clone());
        assert!(sel.is_empty(), "press without drag selects nothing");
        assert!(sel.extend(Position::new(x0 + 2, 1)));
        assert_eq!(sel.text(&Buffer::empty(Rect::new(0, 0, 20, 4))), "llo wor");
        // Prompt gutter (`❯ `) and wrap indent (`  `) are never highlighted.
        assert!(!sel.contains(Position::new(layout.area.x, 0)));
        assert!(!sel.contains(Position::new(layout.area.x + 1, 0)));
        assert!(!sel.contains(Position::new(layout.area.x, 1)));
        assert!(!sel.contains(Position::new(layout.area.x + 1, 1)));
        assert!(sel.contains(Position::new(x0 + 2, 0)));
        assert!(sel.contains(Position::new(x0, 1)));
        assert!(!sel.contains(Position::new(x0 + 3, 1)));

        // Drag across explicit "\n\n" preserves the blank line.
        let mut multi = Selection::in_composer(Position::new(x0, 1), layout.clone());
        multi.extend(Position::new(x0 + 2, 3));
        assert_eq!(multi.text(&Buffer::empty(Rect::new(0, 0, 20, 4))), "world\n\nfin");

        // Dragging right past the last char of a row selects that last char without grabbing empty cells.
        let mut tail = Selection::in_composer(Position::new(x0 + 2, 3), layout.clone());
        tail.extend(Position::new(x0 + 8, 3));
        assert_eq!(tail.text(&Buffer::empty(Rect::new(0, 0, 20, 4))), "n");
        assert!(tail.contains(Position::new(x0 + 2, 3)));
        assert!(!tail.contains(Position::new(x0 + 3, 3)));

        // Paste chip, tab, and SHELL_BANG expand to logical text even on partial chip drag.
        let mut special = State::default();
        special.focus = Focus::Input;
        special.input.push(SHELL_BANG);
        special.input.push('\t');
        special.cursor = special.input.len();
        let pasted = "p1\np2\np3\np4\np5\np6";
        special.paste(pasted);
        special.input.push('Z');
        special.cursor = special.input.len();
        let s_badge = crate::tui::mode_cells(&special);
        let s_layout = Layout::build(&special, Rect::new(0, 0, s_badge + 60, 2), None).unwrap();
        let sx0 = s_layout.area.x + s_layout.inset as u16;
        let mut chip_sel = Selection::in_composer(Position::new(sx0, 0), s_layout.clone());
        chip_sel.extend(Position::new(sx0 + 55, 0));
        assert_eq!(chip_sel.text(&Buffer::empty(Rect::new(0, 0, 80, 2))), format!("!\t{pasted}Z"));

        // Scrolled composer: dragging above top edge steps scroll_y up to select offscreen lines.
        let many = (0..8).map(|i| format!("row{i}")).collect::<Vec<_>>().join("\n");
        let mut scrolled = State::default();
        scrolled.focus = Focus::Input;
        scrolled.input = many;
        scrolled.cursor = scrolled.input.len();
        let sc_badge = crate::tui::mode_cells(&scrolled);
        let sc_layout = Layout::build(&scrolled, Rect::new(0, 5, sc_badge + 20, 4), None).unwrap();
        assert_eq!(sc_layout.scroll(), (4, 0));
        let sc_x0 = sc_layout.area.x + sc_layout.inset as u16;
        let mut sc_sel = Selection::in_composer(Position::new(sc_x0 + 3, 5), sc_layout);
        assert!(sc_sel.extend(Position::new(sc_x0, 4)), "dragging above top scrolls up to row3");
        assert_eq!(sc_sel.composer_scroll(), Some((3, 0)));
        assert_eq!(sc_sel.text(&Buffer::empty(Rect::new(0, 0, 40, 10))), "row3\nrow4");

        // Rebind after focus badge shift: unmoved release stays a click; actual drag selects from anchor.
        let mut parked = State::default();
        parked.focus = Focus::Navigation;
        parked.input = "hola mundo".into();
        parked.cursor = parked.input.len();
        let before = Layout::build(&parked, Rect::new(10, 20, 40, 1), None).unwrap();
        let click_at = Position::new(before.area.x + before.inset as u16 + 5, 20);
        let hit_byte = before.byte_offset_at(click_at);
        assert_eq!(hit_byte, 5);
        parked.focus = Focus::Input;
        let after = Layout::build(&parked, Rect::new(10, 20, 40, 1), None).unwrap();
        let mut click_only = Selection::in_composer(click_at, before.clone());
        click_only.rebind_composer(after.clone(), hit_byte);
        assert!(!click_only.extend(click_at), "unmoved release after rebind stays empty click");
        assert!(click_only.is_empty());

        let mut rebound_drag = Selection::in_composer(click_at, before);
        rebound_drag.rebind_composer(after.clone(), hit_byte);
        let end_x = after.area.x + after.inset as u16 + 9;
        assert!(rebound_drag.extend(Position::new(end_x, 20)));
        assert_eq!(rebound_drag.text(&Buffer::empty(Rect::new(0, 0, 60, 24))), "mundo");
    }

    #[test]
    fn transcript_refresh_survives_fades_mission_age_and_streaming_but_invalidates_eviction() {
        use ratatui::style::{Color, Style};
        use ratatui::text::Line;
        use std::rc::Rc;

        let area = Rect::new(0, 0, 40, 4);
        let base = Rc::new(vec![
            Line::from("misión · 1m"),
            Line::styled("respuesta fija", Style::new().fg(Color::DarkGray)),
            Line::from("Hola mun"),
            Line::from(""),
        ]);

        // Anchor on row 1 ("respuesta fija"): mission age tick on row 0 + fade color change on row 1 keep selection valid.
        let mut sel = Selection::in_transcript(Position::new(0, 1), Some(area));
        sel.bind(base.clone(), 0);
        sel.extend(Position::new(8, 1));
        assert_eq!(sel.text(&Buffer::empty(area)), "respuesta");

        let faded_and_ticked = Rc::new(vec![
            Line::from("misión · 2m"),
            Line::styled("respuesta fija", Style::new().fg(Color::White)),
            Line::from("Hola mundo!"),
            Line::from(""),
        ]);
        sel.refresh(faded_and_ticked);
        assert!(!sel.is_empty(), "style fade and mission age tick above anchor must not cut off selection");
        assert_eq!(sel.text(&Buffer::empty(area)), "respuesta");

        // Anchor on streaming tail row 2 (before trailing blank row 3): streaming append keeps selection valid.
        let mut streaming = Selection::in_transcript(Position::new(0, 2), Some(area));
        streaming.bind(base.clone(), 0);
        streaming.extend(Position::new(7, 2));
        assert_eq!(streaming.text(&Buffer::empty(area)), "Hola mun");
        let grown = Rc::new(vec![
            Line::from("misión · 2m"),
            Line::from("respuesta fija"),
            Line::from("Hola mundo completo"),
            Line::from("segunda línea"),
        ]);
        streaming.refresh(grown.clone());
        assert!(!streaming.is_empty(), "streaming append onto tail anchor row keeps selection valid");
        assert_eq!(streaming.text(&Buffer::empty(area)), "Hola mun");

        // Clearing/truncating the log invalidates the selection so it never becomes another message.
        let cleared = Rc::new(vec![Line::from("otra conversación")]);
        streaming.refresh(cleared);
        assert!(streaming.is_empty(), "evicted/cleared log must invalidate selection");

        // Replacing anchor text with unrelated content of the same length also invalidates.
        let mut replaced = Selection::in_transcript(Position::new(0, 1), Some(area));
        replaced.bind(base, 0);
        replaced.extend(Position::new(5, 1));
        let swapped = Rc::new(vec![
            Line::from("misión · 1m"),
            Line::from("mensaje distinto"),
            Line::from("Hola mun"),
            Line::from(""),
        ]);
        replaced.refresh(swapped);
        assert!(replaced.is_empty(), "replaced anchor text must invalidate selection");
    }
}
