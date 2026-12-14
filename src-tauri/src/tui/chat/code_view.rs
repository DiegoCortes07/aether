use super::{cells, code_colours, theme, CODE, CODE_BG, LAVENDER, MUTED};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::{Block, BorderType, Borders, Clear, Widget};
use ratatui::Frame;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) struct CodeBlock {
    pub(in crate::tui) entry_index: usize,
    pub(in crate::tui) ordinal: usize,
    pub(in crate::tui) start_line: usize,
    pub(in crate::tui) language: Option<String>,
    /// Exact source bytes between the opening and closing fences, including its original final newline.
    pub(in crate::tui) source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) enum Event {
    Handled,
    Close,
    Copy(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct VisibleLine {
    pub line: usize,
    pub text: String,
    pub folded: usize,
}

/// Completed, named or unlabelled code fences in the final assistant responses, oldest first.
pub(in crate::tui) fn code_blocks(log: &super::Log) -> Vec<CodeBlock> {
    let mut blocks = Vec::new();
    for (entry_index, entry) in log.entries.iter().enumerate() {
        let super::Entry::Aether {
            text,
            is_final: true,
        } = entry
        else {
            continue;
        };
        blocks.extend(extract_blocks(text, entry_index, blocks.len()));
    }
    blocks
}

fn extract_blocks(text: &str, entry_index: usize, ordinal: usize) -> Vec<CodeBlock> {
    let mut result = Vec::new();
    let mut offset = 0usize;
    let mut line_no = 0usize;
    let mut open: Option<(usize, usize, Option<String>)> = None;
    for segment in text.split_inclusive('\n') {
        let line = segment
            .strip_suffix('\n')
            .unwrap_or(segment)
            .strip_suffix('\r')
            .unwrap_or(segment.strip_suffix('\n').unwrap_or(segment));
        if let Some(tag) = line.trim_start().strip_prefix("```") {
            if let Some((source_from, start_line, language)) = open.take() {
                result.push(CodeBlock {
                    entry_index,
                    ordinal: ordinal + result.len(),
                    start_line,
                    language,
                    source: text[source_from..offset].to_owned(),
                });
            } else {
                let tag = tag.trim();
                let language = (!tag.is_empty()).then(|| tag.to_owned());
                open = Some((offset + segment.len(), line_no + 1, language));
            }
        }
        offset += segment.len();
        line_no += 1;
    }
    result
}

#[derive(Debug)]
pub(in crate::tui) struct Viewer {
    blocks: Vec<CodeBlock>,
    current: usize,
    selected_line: usize,
    top: usize,
    left: usize,
    numbers: bool,
    fullscreen: bool,
    folds: std::collections::BTreeMap<usize, usize>,
    viewport_rows: usize,
    last_rows: Vec<Option<usize>>,
    content_area: Rect,
}

impl Viewer {
    pub(in crate::tui) fn new(block: CodeBlock) -> Self {
        Self::with_blocks(vec![block], 0).expect("one code block")
    }

    pub(in crate::tui) fn with_blocks(blocks: Vec<CodeBlock>, selected: usize) -> Option<Self> {
        if blocks.is_empty() {
            return None;
        }
        let current = selected.min(blocks.len() - 1);
        Some(Self {
            blocks,
            current,
            selected_line: 0,
            top: 0,
            left: 0,
            numbers: false,
            fullscreen: false,
            folds: Default::default(),
            viewport_rows: 1,
            last_rows: Vec::new(),
            content_area: Rect::default(),
        })
    }

    pub(in crate::tui) fn block(&self) -> &CodeBlock {
        &self.blocks[self.current]
    }
    pub(in crate::tui) fn is_fullscreen(&self) -> bool {
        self.fullscreen
    }
    pub(in crate::tui) fn line_numbers(&self) -> bool {
        self.numbers
    }
    pub(in crate::tui) fn toggle_fullscreen(&mut self) {
        self.fullscreen = !self.fullscreen;
    }
    pub(in crate::tui) fn toggle_line_numbers(&mut self) {
        self.numbers = !self.numbers;
    }

    pub(in crate::tui) fn handle_key(&mut self, key: KeyEvent, area: Rect) -> Event {
        if key.kind == crossterm::event::KeyEventKind::Release {
            return Event::Handled;
        }
        if key.code == KeyCode::Esc {
            return Event::Close;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('c' | 'C'))
        {
            return Event::Copy(self.block().source.clone());
        }
        match key.code {
            KeyCode::F(11) => self.toggle_fullscreen(),
            KeyCode::F(2) => self.toggle_line_numbers(),
            KeyCode::F(6) | KeyCode::Tab => self.next_block(1),
            KeyCode::BackTab => self.next_block(-1),
            KeyCode::Char('z') | KeyCode::Char('Z') => {
                self.toggle_fold(self.selected_line);
            }
            KeyCode::Up | KeyCode::Char('k') => self.scroll(-1),
            KeyCode::Down | KeyCode::Char('j') => self.scroll(1),
            KeyCode::PageUp => self.scroll(-(self.viewport_rows as isize)),
            KeyCode::PageDown => self.scroll(self.viewport_rows as isize),
            KeyCode::Home => {
                self.left = 0;
                self.move_to(0);
            }
            KeyCode::End => self.scroll(isize::MAX),
            KeyCode::Left | KeyCode::Char('h') => self.scroll_sideways(-4),
            KeyCode::Right | KeyCode::Char('l') => self.scroll_sideways(4),
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::ALT) => {
                return Event::Copy(self.block().source.clone())
            }
            _ => return Event::Handled,
        }
        self.ensure_selected_visible(area);
        Event::Handled
    }

    pub(in crate::tui) fn handle_mouse(&mut self, event: MouseEvent, area: Rect) -> Event {
        if event.modifiers.contains(KeyModifiers::SHIFT) {
            match event.kind {
                MouseEventKind::ScrollUp => self.scroll_sideways(-4),
                MouseEventKind::ScrollDown => self.scroll_sideways(4),
                _ => return Event::Handled,
            }
            return Event::Handled;
        }
        match event.kind {
            MouseEventKind::ScrollUp => {
                self.scroll(-3);
                Event::Handled
            }
            MouseEventKind::ScrollDown => {
                self.scroll(3);
                Event::Handled
            }
            MouseEventKind::Down(MouseButton::Left)
                if self
                    .content_area
                    .contains(ratatui::layout::Position::new(event.column, event.row)) =>
            {
                let row = usize::from(event.row.saturating_sub(self.content_area.y));
                if let Some(line) = self.last_rows.get(row).copied().flatten() {
                    self.move_to(line);
                }
                Event::Handled
            }
            MouseEventKind::Down(MouseButton::Right) => Event::Close,
            _ => {
                let _ = area;
                Event::Handled
            }
        }
    }

    pub(in crate::tui) fn toggle_fold(&mut self, line: usize) -> bool {
        // The summary is also a target for reopening its parent.
        if line > 0 && self.folds.remove(&(line - 1)).is_some() {
            self.selected_line = line - 1;
            return true;
        }
        if self.folds.remove(&line).is_some() {
            return true;
        }
        let lines = self.lines();
        let Some(end) = fold_end(&lines, line) else {
            return false;
        };
        self.folds.insert(line, end);
        true
    }

    pub(in crate::tui) fn scroll(&mut self, by: isize) {
        let rows = self.visible_rows();
        let current = rows.iter().position(|row| row.line == self.selected_line).unwrap_or(0);
        let target = current.saturating_add_signed(by).min(rows.len().saturating_sub(1));
        if let Some(row) = rows.get(target) {
            self.move_to(row.line);
        }
    }
    pub(in crate::tui) fn scroll_sideways(&mut self, by: isize) {
        self.left = self.left.saturating_add_signed(by);
    }
    pub(in crate::tui) fn next_block(&mut self, by: isize) {
        self.current = (self.current as isize + by).rem_euclid(self.blocks.len() as isize) as usize;
        self.selected_line = 0;
        self.top = 0;
        self.left = 0;
        self.folds.clear();
    }

    pub(super) fn visible_rows(&self) -> Vec<VisibleLine> {
        let lines = self.lines();
        let mut rows = Vec::new();
        let mut at = 0;
        while at < lines.len() {
            // Keep the opening declaration visible so a collapsed block is identifiable.
            rows.push(VisibleLine { line: at, text: lines[at].clone(), folded: 0 });
            if let Some(end) = self.folds.get(&at).copied() {
                let hidden = end - at;
                rows.push(VisibleLine {
                    line: at + 1,
                    text: format!("… {hidden} líneas plegadas …"),
                    folded: hidden,
                });
                at = end + 1;
            } else {
                at += 1;
            }
        }
        rows
    }

    pub(in crate::tui) fn render(&mut self, frame: &mut Frame, area: Rect) {
        let area = if self.fullscreen { frame.area() } else { area };
        if area.width < 3 || area.height < 3 {
            return;
        }
        Clear.render(area, frame.buffer_mut());
        let lang = self.block().language.as_deref().unwrap_or("código");
        let title = format!(
            " Lector · {lang} · {}/{} ",
            self.current + 1,
            self.blocks.len()
        );
        let border = Block::default().title(title).title_bottom(" F6/Tab bloque · F2 números · z plegar · F11 pantalla completa · Ctrl+C copiar · Esc volver ").borders(Borders::ALL).border_type(BorderType::Rounded).border_style(Style::new().fg(LAVENDER)).style(Style::new().bg(CODE_BG).fg(CODE));
        let content = border.inner(area);
        frame.render_widget(border, area);
        self.content_area = content;
        self.viewport_rows = usize::from(content.height).max(1);
        let rows = self.visible_rows();
        let selected_row = rows
            .iter()
            .position(|row| {
                if row.folded == 0 {
                    row.line == self.selected_line
                } else {
                    row.line <= self.selected_line && row.line + row.folded > self.selected_line
                }
            })
            .unwrap_or(0);
        self.top = self.top.min(rows.len().saturating_sub(1));
        if selected_row < self.top {
            self.top = selected_row;
        }
        if selected_row >= self.top + self.viewport_rows {
            self.top = selected_row + 1 - self.viewport_rows;
        }
        self.last_rows.clear();
        for y in 0..self.viewport_rows {
            let Some(row) = rows.get(self.top + y) else {
                break;
            };
            self.last_rows.push(Some(row.line));
            let rect = Rect::new(content.x, content.y + y as u16, content.width, 1);
            self.render_line(
                frame.buffer_mut(),
                rect,
                row,
                row.line == self.selected_line,
            );
        }
    }

    fn render_line(&self, buffer: &mut Buffer, area: Rect, row: &VisibleLine, selected: bool) {
        let ground = if selected {
            theme::mix(CODE_BG, LAVENDER, 0.22)
        } else {
            CODE_BG
        };
        let base = Style::new().fg(CODE).bg(ground);
        for x in area.x..area.right() {
            buffer[(x, area.y)].set_symbol(" ").set_style(base);
        }
        let line_number_width = if self.numbers {
            self.lines().len().to_string().len() + 2
        } else {
            0
        };
        let number = if self.numbers {
            format!(
                "{:>width$}  ",
                row.line + 1,
                width = line_number_width.saturating_sub(2)
            )
        } else {
            String::new()
        };
        let mut x = area.x;
        if !number.is_empty() {
            for ch in number.chars() {
                let style = Style::new().fg(MUTED).bg(ground);
                put_char(buffer, area, &mut x, ch, style);
            }
        }
        if row.folded > 0 {
            for ch in row.text.chars() {
                put_char(buffer, area, &mut x, ch, base.fg(LAVENDER));
            }
            return;
        }
        let source = &row.text;
        let styles = code_colours(
            source,
            base,
            self.block().language.as_deref().is_some_and(|lang| {
                ![
                    "text",
                    "txt",
                    "plain",
                    "plaintext",
                    "output",
                    "log",
                    "console",
                ]
                .contains(&lang.to_ascii_lowercase().as_str())
            }),
        );
        let mut column = 0usize;
        for (ch, style) in source.chars().zip(styles) {
            let width = cells(&ch.to_string());
            if column >= self.left
                && column + width
                    <= self.left + usize::from(area.width).saturating_sub(line_number_width)
            {
                put_char(
                    buffer,
                    area,
                    &mut x,
                    ch,
                    if selected { style.bg(ground) } else { style },
                );
            }
            column += width;
        }
    }

    fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .block()
            .source
            .split_terminator('\n')
            .map(str::to_owned)
            .collect();
        if lines.is_empty() {
            lines.push(String::new());
        }
        lines
    }

    fn move_to(&mut self, line: usize) {
        self.selected_line = line.min(self.lines().len().saturating_sub(1));
        if self.selected_line < self.top {
            self.top = self.selected_line;
        }
        if self.selected_line >= self.top + self.viewport_rows {
            self.top = self.selected_line + 1 - self.viewport_rows;
        }
    }

    fn ensure_selected_visible(&mut self, area: Rect) {
        self.viewport_rows = usize::from(area.height.saturating_sub(2)).max(1);
        let rows = self.visible_rows();
        let at = rows
            .iter()
            .position(|row| {
                if row.folded == 0 {
                    row.line == self.selected_line
                } else {
                    row.line <= self.selected_line && row.line + row.folded > self.selected_line
                }
            })
            .unwrap_or(0);
        if at < self.top {
            self.top = at;
        }
        if at >= self.top + self.viewport_rows {
            self.top = at + 1 - self.viewport_rows;
        }
    }
}

fn put_char(buffer: &mut Buffer, area: Rect, x: &mut u16, ch: char, style: Style) {
    let width = cells(&ch.to_string()).max(1);
    if *x + width as u16 <= area.right() {
        let text = ch.to_string();
        buffer[(*x, area.y)].set_symbol(&text).set_style(style);
        for pad in 1..width {
            if *x + (pad as u16) < area.right() {
                buffer[(*x + pad as u16, area.y)]
                    .set_symbol("")
                    .set_style(style);
            }
        }
    }
    *x = x.saturating_add(width as u16);
}

fn fold_end(lines: &[String], start: usize) -> Option<usize> {
    let line = lines.get(start)?;
    let opens: Vec<char> = line
        .chars()
        .filter(|ch| matches!(ch, '{' | '[' | '('))
        .collect();
    let closes: Vec<char> = line
        .chars()
        .filter(|ch| matches!(ch, '}' | ']' | ')'))
        .collect();
    let mut depth = opens.len().saturating_sub(closes.len());
    if depth > 0 {
        for (at, next) in lines.iter().enumerate().skip(start + 1) {
            depth = depth.saturating_add(
                next.chars()
                    .filter(|ch| matches!(ch, '{' | '[' | '('))
                    .count(),
            );
            depth = depth.saturating_sub(
                next.chars()
                    .filter(|ch| matches!(ch, '}' | ']' | ')'))
                    .count(),
            );
            if depth == 0 {
                return Some(at);
            }
        }
    }
    let indent = line
        .chars()
        .take_while(|ch| *ch == ' ' || *ch == '\t')
        .count();
    let mut end = start;
    for (at, next) in lines.iter().enumerate().skip(start + 1) {
        if next.trim().is_empty() {
            end = at;
            continue;
        }
        if next
            .chars()
            .take_while(|ch| *ch == ' ' || *ch == '\t')
            .count()
            <= indent
        {
            break;
        }
        end = at;
    }
    (end > start).then_some(end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::AetherTurn;
    use crate::tui::chat::Log;

    fn answer(text: &str) -> Log {
        Log::from_history(&[AetherTurn {
            id: 0,
            ts: 0,
            role: "aether".into(),
            text: text.into(),
        }])
    }

    #[test]
    fn code_block_extraction_preserves_exact_source_and_language() {
        let log = answer("before\n```rust\nfn main() {\n    println!(\"hi\");\n}\n```\nafter");
        let blocks = code_blocks(&log);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].language.as_deref(), Some("rust"));
        assert_eq!(blocks[0].source, "fn main() {\n    println!(\"hi\");\n}\n");
        assert_eq!(blocks[0].entry_index, 0);
    }

    #[test]
    fn unclosed_fences_are_not_offered_as_completed_reader_blocks() {
        let log = answer("```rust\nlet still_streaming = true;");
        assert!(code_blocks(&log).is_empty());
    }

    #[test]
    fn viewer_cycles_blocks_and_copy_returns_unmodified_source() {
        let blocks = code_blocks(&answer(
            "```rust\nfn one() {}\n```\n```python\nprint(2)\n```",
        ));
        let mut view = Viewer::with_blocks(blocks, 0).unwrap();
        assert_eq!(view.block().language.as_deref(), Some("rust"));
        assert_eq!(
            view.handle_key(
                KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE),
                Rect::new(0, 0, 80, 24)
            ),
            Event::Handled
        );
        assert_eq!(view.block().language.as_deref(), Some("python"));
        assert_eq!(
            view.handle_key(
                KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
                Rect::new(0, 0, 80, 24)
            ),
            Event::Copy("print(2)\n".into())
        );
    }

    #[test]
    fn folding_collapses_and_restores_nested_source_rows() {
        let block = CodeBlock {
            entry_index: 0,
            ordinal: 0,
            start_line: 0,
            language: Some("rust".into()),
            source: "fn main() {\n    let n = 1;\n    println!(\"{n}\");\n}\n".into(),
        };
        let mut view = Viewer::new(block);
        assert!(view.toggle_fold(0));
        assert_eq!(view.visible_rows().len(), 2);
        assert!(view.visible_rows()[1].folded > 0);
        assert!(view.toggle_fold(0));
        assert_eq!(view.visible_rows().len(), 4);
    }

    #[test]
    fn fullscreen_and_line_number_controls_are_reversible() {
        let mut view = Viewer::new(CodeBlock {
            entry_index: 0,
            ordinal: 0,
            start_line: 0,
            language: None,
            source: "x\n".into(),
        });
        let area = Rect::new(0, 0, 80, 24);
        assert_eq!(
            view.handle_key(KeyEvent::new(KeyCode::F(11), KeyModifiers::NONE), area),
            Event::Handled
        );
        assert!(view.is_fullscreen());
        assert_eq!(
            view.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE), area),
            Event::Handled
        );
        assert!(view.line_numbers());
        assert_eq!(
            view.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), area),
            Event::Close
        );
    }
}
