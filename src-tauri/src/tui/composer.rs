//! Shared composer geometry for click-to-cursor positioning and logical text selection.
//!
//! Mirrors `render_input` (`tui.rs`) cell-for-cell: quote and attachment rows, left mode badge,
//! prompt/indent inset, wrapped prose (`layout::wrap_editable`) vs scrolled command/parked lines,
//! chips, expanded tabs (`TAB_CELLS`), `SHELL_BANG`, and wide or combining Unicode graphemes.

use super::keys::{self, Focus, State};
use super::{attachments, input_spans, layout, mode_cells, over_the_draft, spans_width, wraps_draft, PROMPT, TAB_CELLS};
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use std::cell::Cell;

thread_local! {
    static PINNED_SCROLL: Cell<Option<(usize, u16)>> = const { Cell::new(None) };
}

/// Scoped scroll override for `render_input` while a composer drag or selection is displayed.
pub(super) struct PinScroll(Option<(usize, u16)>);

impl Drop for PinScroll {
    fn drop(&mut self) {
        PINNED_SCROLL.with(|slot| slot.set(self.0));
    }
}

pub(super) fn pin_scroll(scroll: Option<(usize, u16)>) -> PinScroll {
    let prev = PINNED_SCROLL.with(|slot| slot.replace(scroll));
    PinScroll(prev)
}

pub(super) fn pinned_scroll() -> Option<(usize, u16)> {
    PINNED_SCROLL.with(Cell::get)
}

/// One editable unit in a paragraph of `State::input`: a grapheme cluster, tab, `SHELL_BANG`, or chip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Atom {
    /// Byte range `[byte_start, byte_end)` in `State::input`, always on UTF-8 char boundaries.
    pub(super) byte_start: usize,
    pub(super) byte_end: usize,
    /// Display cell range `[col_start, col_end)` within the paragraph's unwrapped strip (excluding `inset`).
    pub(super) col_start: usize,
    pub(super) col_end: usize,
    /// Logical text copied when this atom is selected (expands chips, keeps `\t`, turns `SHELL_BANG` into `!`).
    pub(super) copied: String,
}

/// One `\n`-separated paragraph of `State::input`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Para {
    pub(super) byte_start: usize,
    pub(super) byte_end: usize,
    pub(super) atoms: Vec<Atom>,
}

/// One visual row drawn in the composer text viewport.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct VisualRow {
    pub(super) para: usize,
    /// Cell range `[col_start, col_end)` within `paras[para]`'s unwrapped strip (excluding `inset`).
    pub(super) col_start: usize,
    pub(super) col_end: usize,
    /// True iff the next visual row is a soft-wrap continuation of the same paragraph.
    pub(super) soft_wrapped: bool,
}

/// Resolved composer viewport geometry for one frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Layout {
    /// Editable text area after stripping quote, attachment rows, and left mode badge.
    pub(super) area: Rect,
    /// Width of the left mode badge stripped from `input_area`.
    pub(super) badge_width: u16,
    /// Prompt/indent width in cells (`2` for `"❯ "`, `1` for `'/'` or `':'`).
    pub(super) inset: usize,
    /// Whether prose soft-wrapping is active (`wraps_draft`).
    pub(super) wrapped: bool,
    /// First visible visual row (`top` / `scroll_y`).
    pub(super) scroll_y: usize,
    /// First visible column in non-wrapped mode (`0` when `wrapped` is true).
    pub(super) scroll_x: u16,
    /// Total length of `State::input` in bytes.
    pub(super) input_len: usize,
    pub(super) paras: Vec<Para>,
    pub(super) rows: Vec<VisualRow>,
}

impl Layout {
    /// Mirrors `render_input` for `state` inside `input_area` (`p.input`).
    /// Returns `None` when the input bar is currently rendering a non-editable mode (keybar, modal,
    /// quit hint, radar filter, chat search, secret entry, or Ctrl+R history search).
    pub(super) fn build(state: &State, input_area: Rect, pinned_scroll: Option<(usize, u16)>) -> Option<Self> {
        let mut area = input_area;
        if state.quote.is_some() && area.height > 1 && over_the_draft(state) {
            area.y += 1;
            area.height -= 1;
        }
        if over_the_draft(state) {
            let (_, rest) = attachments::split(state, area);
            area = rest;
        }
        let badge_width = mode_cells(state).min(area.width);
        let area = Rect::new(area.x + badge_width, area.y, area.width - badge_width, area.height);
        if area.width == 0 || area.height == 0 {
            return None;
        }
        if state.quit_hint().is_some()
            || (state.filter_query().is_some() && state.modal.is_none() && state.filter_typing())
            || (state.find_query().is_some() && state.modal.is_none())
            || state.modal.is_some()
            || (state.focus == Focus::Navigation && state.input.is_empty())
            || state.secret.is_some()
            || state.search_view().is_some()
        {
            return None;
        }

        let typing = state.focus == Focus::Input;
        let command = typing && state.command_mode;
        let inset = if command {
            Span::raw(state.command_prefix.to_string()).width()
        } else {
            Span::raw(PROMPT).width()
        };
        let wrapped = wraps_draft(state);
        let wrap_room = usize::from(area.width).saturating_sub(inset + 1);

        let mut paras = Vec::new();
        let mut rows = Vec::new();
        let mut para_start = 0usize;
        let mut cursor_row = 0usize;
        let mut cursor_before = inset;
        let mut image_index = 0usize;

        let flush_plain = |run_start: usize, run_end: usize, col: &mut usize, atoms: &mut Vec<Atom>| {
            if run_start >= run_end {
                return;
            }
            let slice = &state.input[run_start..run_end];
            let line = Line::from(slice);
            let mut byte_at = run_start;
            for g in line.styled_graphemes(Style::default()) {
                let len = g.symbol.len();
                if len == 0 {
                    continue;
                }
                let cells = Span::raw(g.symbol).width();
                atoms.push(Atom {
                    byte_start: byte_at,
                    byte_end: byte_at + len,
                    col_start: *col,
                    col_end: *col + cells,
                    copied: g.symbol.to_owned(),
                });
                *col += cells;
                byte_at += len;
            }
        };

        for text in state.input.split('\n') {
            let para_idx = paras.len();
            let para_end = para_start + text.len();
            let mut atoms = Vec::new();
            let mut col = 0usize;
            let mut plain_start: Option<usize> = None;

            for (rel, c) in text.char_indices() {
                let abs = para_start + rel;
                if let Some(label) = state.chip_label(c) {
                    if let Some(start) = plain_start.take() {
                        flush_plain(start, abs, &mut col, &mut atoms);
                    }
                    let cells = Span::raw(label.as_str()).width();
                    let copied = state.chip_copy(c, &mut image_index).unwrap_or_default();
                    atoms.push(Atom {
                        byte_start: abs,
                        byte_end: abs + c.len_utf8(),
                        col_start: col,
                        col_end: col + cells,
                        copied,
                    });
                    col += cells;
                } else if c == '\t' {
                    if let Some(start) = plain_start.take() {
                        flush_plain(start, abs, &mut col, &mut atoms);
                    }
                    atoms.push(Atom {
                        byte_start: abs,
                        byte_end: abs + c.len_utf8(),
                        col_start: col,
                        col_end: col + TAB_CELLS,
                        copied: "\t".to_owned(),
                    });
                    col += TAB_CELLS;
                } else if c == keys::SHELL_BANG {
                    if let Some(start) = plain_start.take() {
                        flush_plain(start, abs, &mut col, &mut atoms);
                    }
                    atoms.push(Atom {
                        byte_start: abs,
                        byte_end: abs + c.len_utf8(),
                        col_start: col,
                        col_end: col + 1,
                        copied: "!".to_owned(),
                    });
                    col += 1;
                } else if keys::chip_index(c).is_some() {
                    if let Some(start) = plain_start.take() {
                        flush_plain(start, abs, &mut col, &mut atoms);
                    }
                } else {
                    plain_start.get_or_insert(abs);
                }
            }
            if let Some(start) = plain_start.take() {
                flush_plain(start, para_end, &mut col, &mut atoms);
            }

            let total_cols = col;
            paras.push(Para { byte_start: para_start, byte_end: para_end, atoms });

            let caret_in_para = (para_start..=para_end).contains(&state.cursor).then(|| {
                usize::from(spans_width(&input_spans(state, &text[..state.cursor - para_start], Style::default())))
            });

            if wrapped {
                let line = Line::from(input_spans(state, text, Style::default()));
                let wrapped_rows = layout::wrap_editable(&line, wrap_room);
                for (idx, (offset, _)) in wrapped_rows.iter().enumerate() {
                    if caret_in_para.is_some_and(|caret| caret >= *offset) {
                        cursor_row = rows.len();
                    }
                    let col_end = wrapped_rows.get(idx + 1).map_or(total_cols, |(next, _)| *next);
                    rows.push(VisualRow {
                        para: para_idx,
                        col_start: *offset,
                        col_end,
                        soft_wrapped: idx + 1 < wrapped_rows.len(),
                    });
                }
            } else {
                if let Some(caret) = caret_in_para {
                    cursor_row = rows.len();
                    cursor_before = inset.saturating_add(caret);
                }
                rows.push(VisualRow {
                    para: para_idx,
                    col_start: 0,
                    col_end: total_cols,
                    soft_wrapped: false,
                });
            }

            para_start = para_end + 1;
        }

        let height = usize::from(area.height.max(1));
        let (scroll_y, scroll_x) = if wrapped {
            let default_y = (cursor_row + 1).saturating_sub(height);
            let y = pinned_scroll.map_or(default_y, |(py, _)| py.min(rows.len().saturating_sub(1)));
            (y, 0)
        } else {
            let default_y = (cursor_row + 1).saturating_sub(height);
            let default_x = u16::try_from(cursor_before + 1).unwrap_or(u16::MAX).saturating_sub(area.width);
            match pinned_scroll {
                Some((py, px)) => (py.min(rows.len().saturating_sub(1)), px),
                None => (default_y, default_x),
            }
        };

        Some(Self {
            area,
            badge_width,
            inset,
            wrapped,
            scroll_y,
            scroll_x,
            input_len: state.input.len(),
            paras,
            rows,
        })
    }

    /// Hit rect for clicks on the editable text rows (excludes quote/attachments/mode badge;
    /// in rail mode includes the 1-cell horizontal padding inside `input_box` when unobstructed).
    pub(super) fn click_rect(&self, rail: bool) -> Rect {
        if !rail {
            return self.area;
        }
        let left_pad = u16::from(self.badge_width == 0);
        Rect::new(
            self.area.x.saturating_sub(left_pad),
            self.area.y,
            self.area.width.saturating_add(left_pad).saturating_add(1),
            self.area.height,
        )
    }

    /// True when `pos` lands on the editable text rows of this composer.
    pub(super) fn contains_click(&self, pos: Position, rail: bool) -> bool {
        self.click_rect(rail).contains(pos)
    }

    /// Maps screen position `pos` to the nearest UTF-8 char-boundary byte offset in `State::input`.
    pub(super) fn byte_offset_at(&self, pos: Position) -> usize {
        if self.rows.is_empty() || self.input_len == 0 {
            return 0;
        }
        let vis_y = if pos.y < self.area.top() {
            self.scroll_y
        } else {
            self.scroll_y.saturating_add(usize::from(pos.y - self.area.y))
        };
        let Some(row) = self.rows.get(vis_y) else {
            return self.input_len;
        };
        let para = &self.paras[row.para];
        let screen_col = usize::from(pos.x.saturating_sub(self.area.x))
            .saturating_add(usize::from(self.scroll_x));
        let rel_col = screen_col.saturating_sub(self.inset);
        let target_col = row.col_start.saturating_add(rel_col);

        if target_col >= row.col_end {
            if !row.soft_wrapped {
                return para.byte_end;
            }
            // Keep the caret visually on the clicked soft-wrapped row (`col < row.col_end`).
            return para
                .atoms
                .iter()
                .rev()
                .find(|a| a.col_start < row.col_end)
                .map_or(para.byte_start, |a| a.byte_start);
        }

        for atom in &para.atoms {
            if target_col < atom.col_start {
                return atom.byte_start;
            }
            if target_col < atom.col_end {
                let width = atom.col_end - atom.col_start;
                if width > 1 && target_col >= atom.col_start + width / 2 {
                    if !row.soft_wrapped || atom.col_end < row.col_end {
                        return atom.byte_end;
                    }
                }
                return atom.byte_start;
            }
        }
        para.byte_end
    }

    pub(super) fn scroll(&self) -> (usize, u16) {
        (self.scroll_y, self.scroll_x)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.input_len == 0 || self.rows.is_empty()
    }

    fn row_len(&self, vis_row: usize) -> usize {
        self.rows.get(vis_row).map_or(0, |r| r.col_end.saturating_sub(r.col_start))
    }

    /// Maps screen position `pos` to logical `(vis_row, rel_col)` within `0..=row_len(vis_row)`.
    pub(super) fn point_at(&self, pos: Position) -> (usize, usize) {
        if self.rows.is_empty() {
            return (0, 0);
        }
        let max_y = self.area.bottom().saturating_sub(1);
        let clamped_y = pos.y.clamp(self.area.top(), max_y);
        let vis_row = self.scroll_y.saturating_add(usize::from(clamped_y - self.area.y)).min(self.rows.len() - 1);
        let row_len = self.row_len(vis_row);
        if pos.x < self.area.left() {
            let rel = usize::from(self.scroll_x).saturating_sub(self.inset).min(row_len);
            return (vis_row, rel);
        }
        let max_x = self.area.right().saturating_sub(1);
        let dx = usize::from(pos.x.min(max_x) - self.area.x);
        let line_col = dx.saturating_add(usize::from(self.scroll_x));
        let rel = if self.wrapped && pos.x >= self.area.right() {
            row_len
        } else if !self.wrapped && pos.x >= self.area.right() {
            usize::from(self.area.width)
                .saturating_add(usize::from(self.scroll_x))
                .saturating_sub(self.inset)
                .min(row_len)
        } else {
            line_col.saturating_sub(self.inset).min(row_len)
        };
        (vis_row, rel)
    }

    /// Advances scroll by one step when dragging past the viewport edge of a scrolled draft.
    pub(super) fn scroll_for_drag(&mut self, pos: Position) {
        let height = usize::from(self.area.height.max(1));
        let max_y = self.rows.len().saturating_sub(height);
        if pos.y < self.area.top() && self.scroll_y > 0 {
            self.scroll_y = self.scroll_y.saturating_sub(1);
        } else if pos.y >= self.area.bottom() && self.scroll_y < max_y {
            self.scroll_y = (self.scroll_y + 1).min(max_y);
        }
        if !self.wrapped {
            let max_cols = self.rows.iter().map(|r| r.col_end).max().unwrap_or(0);
            let max_x = u16::try_from(self.inset.saturating_add(max_cols).saturating_add(1))
                .unwrap_or(u16::MAX)
                .saturating_sub(self.area.width);
            if pos.x < self.area.left() && self.scroll_x > 0 {
                self.scroll_x = self.scroll_x.saturating_sub(1);
            } else if pos.x >= self.area.right() && self.scroll_x < max_x {
                self.scroll_x = self.scroll_x.saturating_add(1).min(max_x);
            }
        }
    }

    /// Maps a byte offset in `State::input` to its logical `(vis_row, rel_col)` on this layout.
    pub(super) fn point_for_byte(&self, byte_offset: usize) -> (usize, usize) {
        let byte_offset = byte_offset.min(self.input_len);
        for (para_idx, para) in self.paras.iter().enumerate() {
            if byte_offset <= para.byte_end {
                let col = para
                    .atoms
                    .iter()
                    .find(|a| byte_offset < a.byte_end)
                    .map_or_else(
                        || para.atoms.last().map_or(0, |a| a.col_end),
                        |a| a.col_start,
                    );
                let mut best = None;
                for (vis_idx, row) in self.rows.iter().enumerate() {
                    if row.para == para_idx {
                        if col >= row.col_start {
                            best = Some((
                                vis_idx,
                                col.saturating_sub(row.col_start).min(row.col_end.saturating_sub(row.col_start)),
                            ));
                        }
                        if col < row.col_end {
                            break;
                        }
                    }
                }
                if let Some(pt) = best {
                    return pt;
                }
            }
        }
        let last = self.rows.len().saturating_sub(1);
        (last, self.row_len(last))
    }

    /// True iff screen cell `pos` displays an editable text character inside `[start, end]`.
    /// Never matches the prompt (`❯ `, `/`, `:`), soft-wrap indent, quote/attachments, or keybar.
    pub(super) fn screen_cell_selected(&self, pos: Position, start: (usize, usize), end: (usize, usize)) -> bool {
        if !self.area.contains(pos) || self.is_empty() {
            return false;
        }
        let vis_row = self.scroll_y.saturating_add(usize::from(pos.y - self.area.y));
        let Some(row) = self.rows.get(vis_row) else {
            return false;
        };
        let line_col = usize::from(pos.x - self.area.x).saturating_add(usize::from(self.scroll_x));
        if line_col < self.inset {
            return false;
        }
        let rel_col = line_col - self.inset;
        let row_len = row.col_end.saturating_sub(row.col_start);
        if rel_col >= row_len {
            return false;
        }
        let pt = (vis_row, rel_col);
        pt >= start && pt <= end
    }

    /// Extracts logical text covered by inclusive visual range `[start, end]`: joins soft-wrapped
    /// lines seamlessly, preserves explicit `\n`, expands chips, keeps `\t`, and maps `SHELL_BANG` to `!`.
    pub(super) fn extract_text(&self, start: (usize, usize), end: (usize, usize)) -> String {
        if self.is_empty() || start == end {
            return String::new();
        }
        let last_vis = end.0.min(self.rows.len().saturating_sub(1));
        if start.0 > last_vis {
            return String::new();
        }

        let mut out = String::new();
        let mut prev_para: Option<usize> = None;
        let mut para_col_from: Option<usize> = None;
        let mut para_col_to: Option<usize> = None;

        let flush_para = |para_idx: usize, from: Option<usize>, to: Option<usize>, out: &mut String, prev_para: &mut Option<usize>| {
            if prev_para.is_some() {
                out.push('\n');
            }
            *prev_para = Some(para_idx);
            let (Some(lo), Some(hi)) = (from, to) else {
                return;
            };
            let para = &self.paras[para_idx];
            for atom in &para.atoms {
                if atom.col_end > atom.col_start {
                    let atom_last = atom.col_end - 1;
                    if atom.col_start <= hi && atom_last >= lo {
                        out.push_str(&atom.copied);
                    }
                }
            }
        };

        let mut cur_para: Option<usize> = None;
        for vis_idx in start.0..=last_vis {
            let row = &self.rows[vis_idx];
            let row_len = row.col_end.saturating_sub(row.col_start);
            let lo_rel = if vis_idx == start.0 { start.1 } else { 0 };
            let hi_rel = if vis_idx == last_vis { end.1 } else { row_len };

            let has_cells = row_len > 0 && lo_rel < row_len && (vis_idx < last_vis || hi_rel >= lo_rel);
            let empty_para_inside = row_len == 0 && start.0 < last_vis;

            if cur_para != Some(row.para) {
                if let Some(p) = cur_para.take() {
                    flush_para(p, para_col_from.take(), para_col_to.take(), &mut out, &mut prev_para);
                }
                if has_cells || empty_para_inside {
                    cur_para = Some(row.para);
                }
            }

            if has_cells {
                cur_para = Some(row.para);
                let abs_lo = row.col_start.saturating_add(lo_rel);
                let abs_hi = if vis_idx == last_vis {
                    if hi_rel >= row_len {
                        row.col_end.saturating_sub(1)
                    } else {
                        row.col_start.saturating_add(hi_rel).min(row.col_end.saturating_sub(1))
                    }
                } else {
                    row.col_end.saturating_sub(1)
                };
                para_col_from = Some(para_col_from.map_or(abs_lo, |f| f.min(abs_lo)));
                para_col_to = Some(para_col_to.map_or(abs_hi, |t| t.max(abs_hi)));
            }
        }
        if let Some(p) = cur_para {
            flush_para(p, para_col_from, para_col_to, &mut out, &mut prev_para);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typing_state(text: &str) -> State {
        let mut state = State::default();
        state.focus = Focus::Input;
        state.input = text.to_owned();
        state.cursor = state.input.len();
        state
    }

    #[test]
    fn click_places_cursor_across_ascii_utf8_wide_tabs_and_chips() {
        let state = typing_state("café 中\tz");
        let input_area = Rect::new(2, 10, 40, 2);
        let layout = Layout::build(&state, input_area, None).expect("editable layout");
        let x0 = layout.area.x + layout.inset as u16;
        let y = layout.area.y;

        // Gutter (`❯ `) clamps to byte 0.
        assert_eq!(layout.byte_offset_at(Position::new(layout.area.x, y)), 0);
        assert_eq!(layout.byte_offset_at(Position::new(x0 - 1, y)), 0);

        // "café ": 'c'=0, 'a'=1, 'f'=2, 'é'=3..5 (1 cell), ' '=5
        assert_eq!(layout.byte_offset_at(Position::new(x0, y)), 0);
        assert_eq!(layout.byte_offset_at(Position::new(x0 + 3, y)), 3);
        assert_eq!(layout.byte_offset_at(Position::new(x0 + 4, y)), 5);

        // '中' is 3 UTF-8 bytes (6..9) and 2 display cells (col 5..7): left half -> 6, right half -> 9.
        assert_eq!(layout.byte_offset_at(Position::new(x0 + 5, y)), 6);
        assert_eq!(layout.byte_offset_at(Position::new(x0 + 6, y)), 9);

        // '\t' is 1 byte (9..10) and 4 display cells (col 7..11): cols 7,8 -> before (9); cols 9,10 -> after (10).
        assert_eq!(layout.byte_offset_at(Position::new(x0 + 7, y)), 9);
        assert_eq!(layout.byte_offset_at(Position::new(x0 + 8, y)), 9);
        assert_eq!(layout.byte_offset_at(Position::new(x0 + 9, y)), 10);
        assert_eq!(layout.byte_offset_at(Position::new(x0 + 10, y)), 10);

        // 'z' is at col 11 (byte 10..11), clicking past end goes to input.len() (11).
        assert_eq!(layout.byte_offset_at(Position::new(x0 + 11, y)), 10);
        assert_eq!(layout.byte_offset_at(Position::new(x0 + 20, y)), state.input.len());

        // Paste chip: left half lands before chip, right half lands after chip.
        let mut with_chip = typing_state("a");
        with_chip.paste("l1\nl2\nl3\nl4\nl5\nl6");
        with_chip.input.push('b');
        with_chip.cursor = with_chip.input.len();
        let chip_char = with_chip.input.chars().nth(1).unwrap();
        let chip_len = chip_char.len_utf8();
        let chip_w = Span::raw(with_chip.chip_label(chip_char).unwrap()).width() as u16;
        let layout = Layout::build(&with_chip, Rect::new(0, 0, 80, 2), None).unwrap();
        let cx0 = layout.area.x + layout.inset as u16;
        assert_eq!(layout.byte_offset_at(Position::new(cx0 + 1, 0)), 1, "left half of chip");
        assert_eq!(layout.byte_offset_at(Position::new(cx0 + 1 + chip_w / 2, 0)), 1 + chip_len, "right half of chip");
        assert_eq!(layout.byte_offset_at(Position::new(cx0 + 1 + chip_w, 0)), 1 + chip_len, "char after chip");
    }

    #[test]
    fn click_in_soft_wrapped_prose_keeps_row_and_handles_explicit_newlines() {
        let state = typing_state("hello world\n\nfin");
        // Choose width so `area.width` gives wrap_room = 6 (`inset = 2`, `+1` caret cell => area.width = 9).
        let badge = mode_cells(&state);
        let input_area = Rect::new(0, 0, badge + 9, 5);
        let layout = Layout::build(&state, input_area, None).unwrap();
        assert_eq!(layout.rows.len(), 4, "hello / world / empty / fin: {:?}", layout.rows);
        let x0 = layout.area.x + layout.inset as u16;

        // Row 0 is "hello " (soft_wrapped): clicking past its end stays on Row 0 (byte 5, before trailing space).
        assert_eq!(layout.byte_offset_at(Position::new(x0 + 4, 0)), 4);
        assert_eq!(layout.byte_offset_at(Position::new(x0 + 8, 0)), 5);
        // Row 1 is "world" (end of para 0): col 0 -> 'w' (byte 6), past end -> byte 11.
        assert_eq!(layout.byte_offset_at(Position::new(x0, 1)), 6);
        assert_eq!(layout.byte_offset_at(Position::new(x0 + 8, 1)), 11);
        // Row 2 is empty line between "\n\n" -> byte 12.
        assert_eq!(layout.byte_offset_at(Position::new(x0, 2)), 12);
        // Row 3 is "fin" -> 'f'=13, 'i'=14, past end=16.
        assert_eq!(layout.byte_offset_at(Position::new(x0 + 1, 3)), 14);
        assert_eq!(layout.byte_offset_at(Position::new(x0 + 6, 3)), 16);
        // Below the last row -> end of input.
        assert_eq!(layout.byte_offset_at(Position::new(x0, 4)), state.input.len());
    }

    #[test]
    fn click_in_vertically_scrolled_composer_and_horizontally_scrolled_command() {
        // 8 explicit lines in a 4-row viewport with cursor at the end => scroll_y = 4 (visible: lines 4..8).
        let text = (0..8).map(|i| format!("row{i}")).collect::<Vec<_>>().join("\n");
        let state = typing_state(&text);
        let badge = mode_cells(&state);
        let layout = Layout::build(&state, Rect::new(0, 5, badge + 20, 4), None).unwrap();
        assert_eq!(layout.scroll_y, 4);
        let x0 = layout.area.x + layout.inset as u16;
        let expected_row4 = text.find("row4").unwrap();
        assert_eq!(layout.byte_offset_at(Position::new(x0, 5)), expected_row4);
        assert_eq!(layout.byte_offset_at(Position::new(x0 + 3, 5)), expected_row4 + 3);

        // Horizontally scrolled `/command`: 30 chars in a 10-cell editable width, cursor at end.
        let cmd = format!("/{}", "a".repeat(25));
        let cmd_state = typing_state(&cmd);
        let cmd_badge = mode_cells(&cmd_state);
        let cmd_layout = Layout::build(&cmd_state, Rect::new(0, 0, cmd_badge + 10, 1), None).unwrap();
        assert!(cmd_layout.scroll_x > 0);
        // Clicking the rightmost visible cell (before caret) maps to the end of the command.
        let end_x = cmd_layout.area.x + cmd_layout.area.width - 1;
        assert_eq!(cmd_layout.byte_offset_at(Position::new(end_x, 0)), cmd.len());
        let left_x = cmd_layout.area.x;
        let expected_left = usize::from(cmd_layout.scroll_x).saturating_sub(cmd_layout.inset);
        assert_eq!(cmd_layout.byte_offset_at(Position::new(left_x, 0)), expected_left);
    }

    #[test]
    fn click_accounts_for_quote_row_mode_badge_shell_bang_and_navigation_parked_draft() {
        // Quote row takes y = 0; editable text starts at y = 1.
        let mut quoted = typing_state("hola mundo");
        quoted.quote = Some("cita".into());
        let badge = mode_cells(&quoted);
        let layout = Layout::build(&quoted, Rect::new(0, 0, badge + 30, 3), None).unwrap();
        assert_eq!(layout.area.y, 1);
        assert!(!layout.contains_click(Position::new(layout.area.x + 2, 0), false), "quote row is not editable text");
        assert!(layout.contains_click(Position::new(layout.area.x + 2, 1), false));
        let x0 = layout.area.x + layout.inset as u16;
        assert_eq!(layout.byte_offset_at(Position::new(x0 + 5, 1)), 5);

        // SHELL_BANG takes 4 UTF-8 bytes and 1 cell ('!').
        let mut shell = typing_state("");
        shell.input.push(keys::SHELL_BANG);
        shell.input.push_str("ls");
        shell.cursor = shell.input.len();
        let s_badge = mode_cells(&shell);
        let s_layout = Layout::build(&shell, Rect::new(0, 0, s_badge + 20, 1), None).unwrap();
        let sx0 = s_layout.area.x + s_layout.inset as u16;
        assert_eq!(s_layout.byte_offset_at(Position::new(sx0, 0)), 0);
        assert_eq!(s_layout.byte_offset_at(Position::new(sx0 + 1, 0)), keys::SHELL_BANG.len_utf8());
        assert_eq!(s_layout.byte_offset_at(Position::new(sx0 + 2, 0)), keys::SHELL_BANG.len_utf8() + 1);

        // Parked draft in Focus::Navigation still resolves against its pre-focus badge and 1-row geometry.
        let mut parked = typing_state("hola mundo");
        parked.focus = Focus::Navigation;
        let p_badge = mode_cells(&parked);
        assert!(p_badge > 0, "NORMAL badge is present in Navigation");
        let p_layout = Layout::build(&parked, Rect::new(0, 29, p_badge + 30, 1), None).unwrap();
        assert_eq!(p_layout.area.x, p_badge);
        assert!(!p_layout.contains_click(Position::new(0, 29), false), "clicking the NORMAL badge is outside text");
        let px0 = p_layout.area.x + p_layout.inset as u16;
        assert_eq!(p_layout.byte_offset_at(Position::new(px0 + 5, 29)), 5);
    }
}
