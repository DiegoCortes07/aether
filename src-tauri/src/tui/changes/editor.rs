//! The line editor of «Cambios»: the text of one open file, the caret and the undo history. It touches neither the disk
//! nor the screen. Every change goes through `replace`, so undo, redo and «sin guardar» see all of them, and a line nobody
//! touches keeps its own line end.
use crate::aether::changes::file::{self, Document, End, TextLine};
use crate::tui::last::cells;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Cells a tab reaches to.
pub(super) const TAB: usize = 4;
/// Steps of undo kept.
const UNDO: usize = 500;

/// One change: the lines `new` took the place of `old` at line `at`.
struct Step {
    at: usize,
    old: Vec<TextLine>,
    new: Vec<TextLine>,
    before: (usize, usize),
    after: (usize, usize),
    /// Whether the file started with a BOM, before and after.
    bom: (bool, bool),
    /// Typed characters: the next one on the same line joins this step.
    typing: bool,
}

pub(super) struct Editor {
    pub(super) doc: Document,
    /// The caret: a line and a character of it.
    pub(super) line: usize,
    pub(super) col: usize,
    /// The cell the caret keeps while it moves up and down.
    want: Option<usize>,
    /// The first line and the first cell on screen.
    pub(super) top: usize,
    pub(super) left: usize,
    undo: Vec<Step>,
    redo: Vec<Step>,
    dirty: bool,
    /// The file on disk is no longer the one that was opened.
    pub(super) stale: bool,
}

/// What a key did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Did {
    Nothing,
    Moved,
    Edited,
}

/// The cells `c` takes when it starts at cell `at`.
pub(super) fn width(c: char, at: usize) -> usize {
    match c {
        '\t' => TAB - at % TAB,
        c if c.is_control() => 1,
        c => cells(c),
    }
}

/// The cell where character `col` of `text` starts.
pub(super) fn cell_of(text: &str, col: usize) -> usize {
    text.chars().take(col).fold(0, |at, c| at + width(c, at))
}

/// The character of `text` drawn at `cell` (its end when the line is shorter).
pub(super) fn col_at(text: &str, cell: usize) -> usize {
    let mut at = 0;
    for (i, c) in text.chars().enumerate() {
        at += width(c, at);
        if at > cell {
            return i;
        }
    }
    text.chars().count()
}

fn byte(text: &str, col: usize) -> usize {
    text.char_indices().nth(col).map_or(text.len(), |(at, _)| at)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Editor {
    /// `doc` with the caret on line `line` (counted from 1).
    pub(super) fn new(doc: Document, line: usize) -> Self {
        let line = line.saturating_sub(1).min(doc.lines.len() - 1);
        Self { doc, line, col: 0, want: None, top: line.saturating_sub(8), left: 0, undo: Vec::new(), redo: Vec::new(), dirty: false, stale: false }
    }

    pub(super) fn dirty(&self) -> bool {
        self.dirty
    }

    pub(super) fn bytes(&self) -> Vec<u8> {
        file::join(self.doc.bom, self.doc.lines.iter().map(|l| (l.text.as_str(), l.end)))
    }

    /// `bytes` are on disk now: what comes next is compared with them.
    pub(super) fn saved(&mut self, bytes: Vec<u8>) {
        self.doc.base = bytes;
        self.stale = false;
        self.dirty = self.bytes() != self.doc.base;
        self.seal();
    }

    /// Takes the version on disk in place of this one, the caret where it was. It is one more step: undo gives mine back.
    pub(super) fn take(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        let (bom, lines) = file::split(&bytes)?;
        let caret = (self.line, self.col);
        self.replace(0, self.doc.lines.len(), lines, caret, false);
        self.doc.bom = bom;
        if let Some(step) = self.undo.last_mut() {
            step.bom.1 = bom;
        }
        self.doc.base = bytes;
        self.stale = false;
        self.dirty = self.bytes() != self.doc.base;
        Ok(())
    }

    /// The version on disk in place of one with nothing unsaved. What the user had typed and saved comes back with undo.
    pub(super) fn reload(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        if !self.undo.is_empty() {
            return self.take(bytes);
        }
        let (bom, lines) = file::split(&bytes)?;
        (self.doc.bom, self.doc.lines, self.doc.base) = (bom, lines, bytes);
        self.redo.clear();
        (self.dirty, self.stale) = (false, false);
        self.place((self.line, self.col));
        Ok(())
    }

    /// The next typed character starts a step of its own.
    fn seal(&mut self) {
        if let Some(step) = self.undo.last_mut() {
            step.typing = false;
        }
    }

    fn text(&self) -> &str {
        &self.doc.lines[self.line].text
    }

    fn len(&self, line: usize) -> usize {
        self.doc.lines[line].text.chars().count()
    }

    fn place(&mut self, (line, col): (usize, usize)) {
        self.line = line.min(self.doc.lines.len() - 1);
        self.col = col.min(self.len(self.line));
        self.want = None;
    }

    fn replace(&mut self, at: usize, count: usize, new: Vec<TextLine>, after: (usize, usize), typing: bool) {
        let before = (self.line, self.col);
        let old: Vec<TextLine> = self.doc.lines.splice(at..at + count, new.iter().cloned()).collect();
        self.redo.clear();
        match self.undo.last_mut() {
            Some(last) if typing && last.typing && last.at == at && last.after == before => {
                last.new = new;
                last.after = after;
            }
            _ => {
                if self.undo.len() == UNDO {
                    self.undo.remove(0);
                }
                let bom = (self.doc.bom, self.doc.bom);
                self.undo.push(Step { at, old, new, before, after, bom, typing });
            }
        }
        self.place(after);
        self.dirty = self.bytes() != self.doc.base;
    }

    fn step_back(&mut self) -> Did {
        let Some(step) = self.undo.pop() else { return Did::Nothing };
        self.doc.lines.splice(step.at..step.at + step.new.len(), step.old.iter().cloned());
        self.doc.bom = step.bom.0;
        self.place(step.before);
        self.redo.push(step);
        self.dirty = self.bytes() != self.doc.base;
        Did::Edited
    }

    fn step_again(&mut self) -> Did {
        let Some(mut step) = self.redo.pop() else { return Did::Nothing };
        self.doc.lines.splice(step.at..step.at + step.old.len(), step.new.iter().cloned());
        self.doc.bom = step.bom.1;
        self.place(step.after);
        step.typing = false;
        self.undo.push(step);
        self.dirty = self.bytes() != self.doc.base;
        Did::Edited
    }

    /// The end a line break typed at `line` gets: that line's own, or for the last line the one the file uses.
    fn end_at(&self, line: usize) -> End {
        match self.doc.lines[line].end {
            End::None => self.doc.lines.first().map(|l| l.end).filter(|end| *end != End::None).unwrap_or(End::Lf),
            end => end,
        }
    }

    /// Puts `text` at the caret, its line breaks written the way this file does. Control characters stay out.
    pub(super) fn insert(&mut self, text: &str, typing: bool) -> Did {
        let text: String = text.replace("\r\n", "\n").replace('\r', "\n").chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect();
        if text.is_empty() {
            return Did::Nothing;
        }
        let (line, end) = (&self.doc.lines[self.line], self.end_at(self.line));
        let cut = byte(&line.text, self.col);
        let (head, tail) = line.text.split_at(cut);
        let mut parts: Vec<String> = text.split('\n').map(str::to_owned).collect();
        parts[0].insert_str(0, head);
        let last = parts.len() - 1;
        let col = parts[last].chars().count();
        parts[last].push_str(tail);
        let own = line.end;
        let new = parts.into_iter().enumerate().map(|(i, text)| TextLine { text, end: if i == last { own } else { end } }).collect();
        self.replace(self.line, 1, new, (self.line + last, col), typing && last == 0);
        Did::Edited
    }

    /// Enter: a new line with the indentation of this one.
    fn enter(&mut self) -> Did {
        let indent: String = self.text().chars().take(self.col).take_while(|c| matches!(c, ' ' | '\t')).collect();
        self.insert(&format!("\n{indent}"), false)
    }

    /// Takes out the characters from (`line`, `col`) to (`to_line`, `to_col`).
    fn cut(&mut self, from: (usize, usize), to: (usize, usize)) -> Did {
        if from == to {
            return Did::Nothing;
        }
        let (first, last) = (&self.doc.lines[from.0], &self.doc.lines[to.0]);
        let text = format!("{}{}", &first.text[..byte(&first.text, from.1)], &last.text[byte(&last.text, to.1)..]);
        let new = vec![TextLine { text, end: last.end }];
        self.replace(from.0, to.0 - from.0 + 1, new, from, false);
        Did::Edited
    }

    /// The position before or after the caret, across lines.
    fn beside(&self, forward: bool) -> (usize, usize) {
        match forward {
            true if self.col < self.len(self.line) => (self.line, self.col + 1),
            true if self.line + 1 < self.doc.lines.len() => (self.line + 1, 0),
            false if self.col > 0 => (self.line, self.col - 1),
            false if self.line > 0 => (self.line - 1, self.len(self.line - 1)),
            _ => (self.line, self.col),
        }
    }

    /// The edge of the word before or after the caret.
    fn word(&self, forward: bool) -> (usize, usize) {
        let chars: Vec<char> = self.text().chars().collect();
        let mut at = self.col;
        if forward {
            if at == chars.len() {
                return self.beside(true);
            }
            let kind = is_word(chars[at]);
            while at < chars.len() && is_word(chars[at]) == kind && !chars[at].is_whitespace() {
                at += 1;
            }
            while at < chars.len() && chars[at].is_whitespace() {
                at += 1;
            }
        } else {
            if at == 0 {
                return self.beside(false);
            }
            while at > 0 && chars[at - 1].is_whitespace() {
                at -= 1;
            }
            let kind = at > 0 && is_word(chars[at - 1]);
            while at > 0 && is_word(chars[at - 1]) == kind && !chars[at - 1].is_whitespace() {
                at -= 1;
            }
        }
        (self.line, at)
    }

    /// What one level of indentation is in this file.
    fn indent(&self) -> String {
        for line in self.doc.lines.iter().take(400) {
            let blanks = line.text.len() - line.text.trim_start_matches(' ').len();
            if line.text.starts_with('\t') {
                return "\t".into();
            }
            if matches!(blanks, 2 | 4) && line.text.len() > blanks {
                return " ".repeat(blanks);
            }
        }
        " ".repeat(TAB)
    }

    fn outdent(&mut self) -> Did {
        let text = self.text();
        let drop = if text.starts_with('\t') { 1 } else { text.chars().take_while(|c| *c == ' ').count().min(self.indent().len().max(2)) };
        if drop == 0 {
            return Did::Nothing;
        }
        let line = TextLine { text: text[drop..].to_owned(), end: self.doc.lines[self.line].end };
        self.replace(self.line, 1, vec![line], (self.line, self.col.saturating_sub(drop)), false);
        Did::Edited
    }

    /// Ctrl+K: this line out.
    fn drop_line(&mut self) -> Did {
        if self.line + 1 < self.doc.lines.len() {
            self.replace(self.line, 1, Vec::new(), (self.line, self.col), false);
            Did::Edited
        } else {
            // The last line has nothing after it: only its text goes.
            self.cut((self.line, 0), (self.line, self.len(self.line)))
        }
    }

    /// Moves the caret by lines, keeping its cell.
    pub(super) fn rows(&mut self, by: isize) -> Did {
        let to = self.line.saturating_add_signed(by).min(self.doc.lines.len() - 1);
        if to == self.line {
            return Did::Nothing;
        }
        let want = self.want.unwrap_or_else(|| cell_of(self.text(), self.col));
        self.line = to;
        self.col = col_at(self.text(), want);
        self.want = Some(want);
        self.seal();
        Did::Moved
    }

    pub(super) fn go(&mut self, to: (usize, usize)) -> Did {
        let was = (self.line, self.col);
        self.place(to);
        self.seal();
        if was == (self.line, self.col) { Did::Nothing } else { Did::Moved }
    }

    /// A key on the text; `page` is how many lines are on screen.
    pub(super) fn key(&mut self, key: KeyEvent, page: usize) -> Did {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let page = page.saturating_sub(2).max(1) as isize;
        match key.code {
            // AltGr is reported as Ctrl+Alt: what it types is text.
            KeyCode::Char(c) if ctrl == alt => self.insert(c.encode_utf8(&mut [0; 4]), true),
            KeyCode::Char(c) if ctrl => match c.to_ascii_lowercase() {
                'z' => self.step_back(),
                'y' => self.step_again(),
                'k' => self.drop_line(),
                'a' => self.go((self.line, 0)),
                'e' => self.go((self.line, usize::MAX)),
                _ => Did::Nothing,
            },
            KeyCode::Enter => self.enter(),
            KeyCode::Tab => {
                let indent = self.indent();
                self.insert(&indent, false)
            }
            KeyCode::BackTab => self.outdent(),
            KeyCode::Backspace => {
                let from = if ctrl { self.word(false) } else { self.beside(false) };
                self.cut(from, (self.line, self.col))
            }
            KeyCode::Delete => {
                let to = if ctrl { self.word(true) } else { self.beside(true) };
                self.cut((self.line, self.col), to)
            }
            KeyCode::Left => self.go(if ctrl { self.word(false) } else { self.beside(false) }),
            KeyCode::Right => self.go(if ctrl { self.word(true) } else { self.beside(true) }),
            KeyCode::Up => self.rows(-1),
            KeyCode::Down => self.rows(1),
            KeyCode::PageUp => self.rows(-page),
            KeyCode::PageDown => self.rows(page),
            KeyCode::Home if ctrl => self.go((0, 0)),
            KeyCode::End if ctrl => self.go((usize::MAX, usize::MAX)),
            // The first character of the line, and from it the first cell.
            KeyCode::Home => {
                let start = self.text().chars().take_while(|c| c.is_whitespace()).count();
                self.go((self.line, if self.col == start { 0 } else { start }))
            }
            KeyCode::End => self.go((self.line, usize::MAX)),
            _ => Did::Nothing,
        }
    }

    /// Scrolls so the caret is inside a window of `rows` by `cells`.
    pub(super) fn follow(&mut self, rows: usize, cells: usize) {
        let (rows, cells) = (rows.max(1), cells.max(1));
        self.top = self.top.min(self.doc.lines.len().saturating_sub(rows)).clamp((self.line + 1).saturating_sub(rows), self.line);
        let at = cell_of(self.text(), self.col);
        // A margin, so what follows the caret shows.
        let ahead = 4.min(cells / 4);
        self.left = self.left.clamp((at + 1 + ahead).saturating_sub(cells), at.saturating_sub(ahead).max((at + 1 + ahead).saturating_sub(cells)));
    }
}
