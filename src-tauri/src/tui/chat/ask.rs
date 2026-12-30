//! The form of the questions AETHER leaves under its answer (`aether::questionnaire`): what it remembers while it is
//! answered, what a key or a click does, and its drawing.
//!
//! It stands at the foot of the conversation, over the composer, and never covers it: the conversation gets the rows that
//! are left (`Ask::split`). One question is open at a time, on a path that ends in «Enviar»; a single question has no path
//! and Enter sends it. Hiding it (Esc) leaves one row that brings it back: it closes only when it is answered or the user
//! writes something else.
use super::universe::NIGHT;
use super::{base, cells, clear, last, theme, MARGIN};
use crate::aether::questionnaire::{Form, Question, Reply, OWN_CHARS};
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use std::cell::Cell;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

/// How long the form is on screen before it takes a key: what the user was typing was for the composer.
const SETTLE: Duration = Duration::from_millis(500);
/// Rows of the conversation the form leaves in view while it can still shrink, and the fewest it leaves where there is
/// room for them: before going under `LEAST_ROWS` it takes those too, which is what an 80x24 terminal has.
const TALK_ROWS: usize = 7;
const LEAST_TALK_ROWS: usize = 3;
/// The title, the question, the choice one is on with what it means, and the keys.
const LEAST_ROWS: usize = 5;
/// Smaller than this there is no room for a form.
const LEAST_WIDTH: u16 = 24;
const LEAST_HEIGHT: u16 = 6;
/// The hues of the choices, in order.
const HUES: [Color; 4] = [theme::LAVENDER, theme::CYAN, theme::EMERALD, theme::AMBER];
const RECOMMENDED: &str = "  recomendada";

/// Whether the form takes the keys of the input (`keys` rule 27).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::tui) enum Keys {
    /// There is no form on screen, or it has just appeared.
    #[default]
    None,
    /// Hidden: only Enter on an empty line, which brings it back.
    Hidden,
    /// Open: its keys, while nothing is written in the composer.
    Open,
    /// The user clicked on it: its keys, whatever the composer holds.
    Taken,
}

/// What a key or a click did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::tui) enum Step {
    Nothing,
    Redraw,
    /// Every question is answered and the user sends them.
    Send,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Row(usize),
    Open(usize),
    Enter,
    Mark,
    Wipe,
    Back,
    Hide,
    Reopen,
}

/// What one question remembers. Its rows are its choices, then «Otra respuesta», then «Decide tú».
#[derive(Clone, Debug, Default)]
struct Mark {
    row: usize,
    picked: BTreeSet<usize>,
    draft: String,
    done: bool,
}

pub(super) struct Ask {
    form: Form,
    /// The question open now; one past the last is «Enviar».
    at: usize,
    marks: Vec<Mark>,
    hidden: bool,
    /// A click gave it the keys (`Keys::Taken`).
    taken: Cell<bool>,
    /// When it was first drawn; `None` while it is not on screen.
    seen: Cell<Option<Instant>>,
}

/// The row of «Otra respuesta» and the one of «Decide tú».
fn own(question: &Question) -> usize { question.choices.len() }
fn leave(question: &Question) -> usize { question.choices.len() + 1 }

impl Ask {
    pub(super) fn new(form: Form) -> Self {
        let marks = vec![Mark::default(); form.questions.len()];
        Self { form, at: 0, marks, hidden: false, taken: Cell::new(false), seen: Cell::new(None) }
    }

    pub(super) fn id(&self) -> u64 { self.form.id }

    pub(super) fn form(&self) -> &Form { &self.form }

    pub(super) fn keys(&self) -> Keys {
        match self.seen.get() {
            None => Keys::None,
            Some(_) if self.hidden => Keys::Hidden,
            Some(_) if self.taken.get() => Keys::Taken,
            Some(since) if since.elapsed() < SETTLE => Keys::None,
            Some(_) => Keys::Open,
        }
    }

    /// The frame did not draw it: it takes no key until it is seen again, and a click before that counts no more.
    pub(super) fn unseen(&self) {
        self.seen.set(None);
        self.taken.set(false);
    }

    /// A click takes the keys back; one on the form gives them again (`click`).
    pub(super) fn released(&self) { self.taken.set(false); }

    /// Whether the last frame drew it.
    pub(super) fn drawn(&self) -> bool { self.seen.get().is_some() }

    #[cfg(test)]
    pub(super) fn settled(&self) { self.seen.set(Instant::now().checked_sub(SETTLE * 2)); }

    /// The answer of each question, in order; empty while one has none.
    pub(super) fn replies(&self) -> Vec<Reply> {
        if !self.marks.iter().all(|mark| mark.done) { return Vec::new(); }
        self.form.questions.iter().zip(&self.marks).map(|(question, mark)| Self::reply(question, mark)).collect()
    }

    fn reply(question: &Question, mark: &Mark) -> Reply {
        if mark.picked.contains(&own(question)) { return Reply::Own(mark.draft.trim().to_owned()); }
        if mark.picked.contains(&leave(question)) { return Reply::Leave; }
        Reply::Picked(mark.picked.iter().copied().collect())
    }

    /// On «Otra respuesta»: the keys write.
    fn writing(&self) -> bool {
        self.form.questions.get(self.at).is_some_and(|question| self.marks[self.at].row == own(question))
    }

    pub(super) fn key(&mut self, key: KeyEvent) -> Step {
        if self.hidden {
            return if key.code == KeyCode::Enter { self.act(Act::Reopen) } else { Step::Nothing };
        }
        if key.code == KeyCode::Enter { return self.enter(); }
        let Some(question) = self.form.questions.get(self.at) else {
            return match key.code {
                KeyCode::Esc => self.act(Act::Hide),
                KeyCode::Left | KeyCode::Up => self.act(Act::Back),
                _ => Step::Nothing,
            };
        };
        let (rows, own, choices) = (question.choices.len() + 2, own(question), question.choices.len());
        let writing = self.writing();
        let mark = &mut self.marks[self.at];
        let written = writing && !mark.draft.is_empty();
        match key.code {
            KeyCode::Esc => self.act(if written { Act::Wipe } else { Act::Hide }),
            KeyCode::Down => { mark.row = (mark.row + 1) % rows; Step::Redraw }
            KeyCode::Up => { mark.row = (mark.row + rows - 1) % rows; Step::Redraw }
            KeyCode::Left if !written => self.act(Act::Back),
            KeyCode::Right if !written => self.open(self.at + 1),
            KeyCode::Backspace if writing => { mark.draft.pop(); self.draft_changed() }
            KeyCode::Char(' ') if !writing => self.act(Act::Mark),
            KeyCode::Char(c) if !writing && c.to_digit(10).is_some_and(|n| (1..=choices).contains(&(n as usize))) => {
                self.pick(c.to_digit(10).map_or(0, |n| n as usize - 1))
            }
            // Any other letter starts an answer in the user's own words.
            KeyCode::Char(c) => { mark.row = own; self.write(c.encode_utf8(&mut [0; 4])) }
            _ => Step::Nothing,
        }
    }

    /// Text pasted while it has the keys: an answer in the user's own words, on one line.
    pub(super) fn paste(&mut self, text: &str) -> Step {
        let Some(question) = self.form.questions.get(self.at).filter(|_| !self.hidden) else { return Step::Nothing };
        self.marks[self.at].row = own(question);
        self.write(&text.split_whitespace().collect::<Vec<_>>().join(" "))
    }

    fn write(&mut self, text: &str) -> Step {
        let draft = &mut self.marks[self.at].draft;
        let room = OWN_CHARS.saturating_sub(draft.chars().count());
        draft.extend(text.chars().filter(|c| !c.is_control()).take(room));
        if draft.trim().is_empty() { draft.clear(); }
        self.draft_changed()
    }

    /// An own answer left blank answers nothing.
    fn draft_changed(&mut self) -> Step {
        let own = own(&self.form.questions[self.at]);
        let mark = &mut self.marks[self.at];
        if mark.draft.trim().is_empty() && mark.picked.remove(&own) { mark.done = false; }
        Step::Redraw
    }

    fn act(&mut self, act: Act) -> Step {
        match act {
            Act::Row(row) => return self.pick(row),
            Act::Open(at) => return self.open(at),
            Act::Enter => return self.enter(),
            Act::Mark => return self.pick(self.marks[self.at].row),
            Act::Wipe => { self.marks[self.at].draft.clear(); return self.draft_changed(); }
            Act::Back => return self.at.checked_sub(1).map_or(Step::Nothing, |at| self.open(at)),
            Act::Hide => {
                self.hidden = true;
                self.taken.set(false);
            }
            Act::Reopen => self.hidden = false,
        }
        Step::Redraw
    }

    /// Chooses `row` of the open question and goes on, or marks it where several are allowed.
    fn pick(&mut self, row: usize) -> Step {
        let Some(question) = self.form.questions.get(self.at) else { return Step::Nothing };
        let (own, several) = (own(question), question.several);
        let mark = &mut self.marks[self.at];
        mark.row = row;
        if row == own && mark.draft.trim().is_empty() { return Step::Redraw; }
        if several && row < own {
            mark.picked.retain(|other| *other < own);
            if !mark.picked.remove(&row) { mark.picked.insert(row); }
            // Marked again after it was answered: with nothing left it waits for an answer.
            mark.done &= !mark.picked.is_empty();
            return Step::Redraw;
        }
        mark.picked = BTreeSet::from([row]);
        self.forward()
    }

    fn enter(&mut self) -> Step {
        let Some(question) = self.form.questions.get(self.at) else { return self.send() };
        let (own, several, row) = (own(question), question.several, self.marks[self.at].row);
        if !several || row >= own { return self.pick(row); }
        // On a list of several it goes on with what is marked, or with the row it is on when nothing is.
        if !self.marks[self.at].picked.iter().any(|marked| *marked < own) { self.pick(row); }
        self.forward()
    }

    /// To the next question without an answer, or to «Enviar» when there is none left.
    fn forward(&mut self) -> Step {
        self.marks[self.at].done = true;
        if self.marks.len() == 1 { return Step::Send; }
        let left = |from: usize| self.marks.iter().enumerate().skip(from).find(|(_, mark)| !mark.done).map(|(at, _)| at);
        self.at = left(self.at + 1).or_else(|| left(0)).unwrap_or(self.marks.len());
        Step::Redraw
    }

    fn send(&mut self) -> Step {
        match self.marks.iter().position(|mark| !mark.done) {
            Some(at) => { self.at = at; Step::Redraw }
            None => Step::Send,
        }
    }

    /// Goes to question `at`, or to «Enviar» once every one is answered. One the user has not reached stays shut.
    fn open(&mut self, at: usize) -> Step {
        let reached = match self.marks.get(at) {
            Some(mark) => at <= self.at || mark.done || self.marks[..at].iter().all(|mark| mark.done),
            None => at == self.marks.len() && self.marks.len() > 1 && self.marks.iter().all(|mark| mark.done),
        };
        if !reached || at == self.at { return Step::Nothing; }
        self.at = at;
        Step::Redraw
    }

    /// `area` between the conversation and the form, which takes the last rows. No rows for it where it does not fit.
    pub(super) fn split(&self, area: Rect) -> (Rect, Rect) {
        let rows = self.rows(area).len() as u16;
        let talk = area.height - rows;
        (Rect { height: talk, ..area }, Rect { y: area.y + talk, height: rows, ..area })
    }

    /// Draws it in the rows `split` gave it, out of `area`, the whole.
    pub(super) fn render(&self, frame: &mut Frame, area: Rect) {
        let rows = self.rows(area);
        if rows.is_empty() { return self.unseen(); }
        if self.seen.get().is_none() { self.seen.set(Some(Instant::now())); }
        let own = self.split(area).1;
        clear(frame.buffer_mut(), own);
        frame.render_widget(Paragraph::new(rows.into_iter().map(|row| row.line).collect::<Vec<_>>()).style(base()), own);
    }

    /// A click at `at`; `None` when it is not on the form. Whatever it hits, the form has the keys from then on; a click
    /// anywhere else gives them back to a message being written.
    pub(super) fn click(&mut self, area: Rect, at: Position) -> Option<Step> {
        let own = self.split(area).1;
        if !own.contains(at) {
            self.taken.set(false);
            return None;
        }
        let x = usize::from(at.x - own.x);
        let act = self.rows(area).get(usize::from(at.y - own.y)).and_then(|row| row.act_at(x));
        self.taken.set(act != Some(Act::Hide));
        Some(match act.map(|act| self.act(act)) { None | Some(Step::Nothing) => Step::Redraw, Some(step) => step })
    }

    /// Its rows in `area`: without air first, then explaining only the row one is on, then with its path on one line, and
    /// last with only the part of the question around that row.
    fn rows(&self, area: Rect) -> Vec<Row> {
        if area.width < LEAST_WIDTH || area.height < LEAST_HEIGHT { return Vec::new(); }
        let (width, height) = (usize::from(area.width) - 2 * MARGIN, usize::from(area.height));
        if self.hidden { return vec![self.left(width)]; }
        for tight in 0..3 {
            let rows = Draw { ask: self, width, tight }.rows();
            if rows.len() + TALK_ROWS <= height { return rows; }
        }
        let rows = Draw { ask: self, width, tight: 3 }.rows();
        let most = height - LEAST_TALK_ROWS.min(height - LEAST_ROWS);
        if rows.len() <= most { return rows; }
        // The title and the keys stay, and the rows in between that hold the cursor.
        let last = rows.len() - 1;
        let from = rows.iter().position(|row| row.here).unwrap_or(1);
        let to = rows.iter().rposition(|row| row.here).unwrap_or(from);
        let window = most.saturating_sub(2).max(1);
        let start = (to + 1).saturating_sub(window).max(1).min(from.max(1)).min(last.saturating_sub(window).max(1));
        rows.into_iter().enumerate().filter(|(at, _)| *at == 0 || *at == last || (start..start + window).contains(at)).map(|(_, row)| row).collect()
    }

    /// The one row of a hidden form.
    fn left(&self, width: usize) -> Row {
        let said = match self.form.questions.len() { 1 => "Una pregunta sin responder".to_owned(), n => format!("{n} preguntas sin responder") };
        let mut spans = vec![Span::styled(" ".repeat(MARGIN), base()), ink("◆ ", theme::AMBER, NIGHT)];
        let key = [Span::styled("   ", base()), bold(" Enter ", theme::LAVENDER, theme::tint(theme::LAVENDER)), ink(" retomar", theme::NEUTRAL, NIGHT)];
        spans.push(ink(super::tool_cell_clip(&said, width.saturating_sub(2)), theme::AMBER, NIGHT));
        if spans_width(&spans) + spans_width(&key) <= width + MARGIN { spans.extend(key); }
        let width = spans_width(&spans);
        Row { line: Line::from(spans), acts: vec![(MARGIN, width, Act::Reopen)], here: true }
    }
}

/// A drawn row, with what its cells do: from a cell to another, the first that holds the pointer.
struct Row {
    line: Line<'static>,
    acts: Vec<(usize, usize, Act)>,
    /// The cursor is on it.
    here: bool,
}

impl Row {
    fn act_at(&self, x: usize) -> Option<Act> {
        self.acts.iter().find(|(from, to, _)| (*from..*to).contains(&x)).map(|(_, _, act)| *act)
    }
}

fn ink(text: impl Into<String>, fg: Color, bg: Color) -> Span<'static> { Span::styled(text.into(), Style::new().fg(fg).bg(bg)) }
fn bold(text: impl Into<String>, fg: Color, bg: Color) -> Span<'static> { Span::styled(text.into(), Style::new().fg(fg).bg(bg).add_modifier(Modifier::BOLD)) }
fn spans_width(spans: &[Span]) -> usize { spans.iter().map(Span::width).sum() }
fn padded(text: &str, width: usize) -> String { format!("{text}{}", " ".repeat(width.saturating_sub(cells(text)))) }

/// One drawing of the open form.
struct Draw<'a> {
    ask: &'a Ask,
    /// The cells of the card.
    width: usize,
    /// 0 with air, 1 without, 2 explaining only the row of the cursor, 3 with the path on one line.
    tight: usize,
}

/// The ground of the card, and of its title and its keys.
const PLATE: Color = theme::SURFACE;
fn band() -> Color { theme::mix(NIGHT, theme::LAVENDER, 0.14) }

impl Draw<'_> {
    fn many(&self) -> bool { self.ask.marks.len() > 1 }
    fn sending(&self) -> bool { self.ask.at == self.ask.marks.len() }
    /// The path is drawn down the card.
    fn path(&self) -> bool { self.many() && self.tight < 3 }
    /// Cells for the words of a row: the bar and its blank before them, one of air after.
    fn room(&self) -> usize { self.width.saturating_sub(3) }

    fn barred(&self, spans: Vec<Span<'static>>, bg: Color) -> Row {
        let used = spans_width(&spans);
        let mut all = vec![Span::styled(" ".repeat(MARGIN), base()), ink("▌ ", theme::LAVENDER, bg)];
        all.extend(spans);
        all.push(ink(" ".repeat((self.width - 2).saturating_sub(used)), theme::TEXT, bg));
        Row { line: Line::from(all), acts: Vec::new(), here: false }
    }

    /// A row that does one thing wherever it is clicked.
    fn button(&self, spans: Vec<Span<'static>>, act: Act) -> Row {
        Row { acts: vec![(MARGIN, MARGIN + self.width, act)], ..self.barred(spans, PLATE) }
    }

    /// Its buttons, side by side: where each one is counts from the edge of the row.
    fn buttons(&self, parts: Vec<(Vec<Span<'static>>, Option<Act>)>, bg: Color) -> Row {
        let (mut spans, mut acts) = (Vec::new(), Vec::new());
        for (part, act) in parts {
            let from = MARGIN + 2 + spans_width(&spans);
            if let Some(act) = act { acts.push((from, from + spans_width(&part), act)); }
            spans.extend(part);
        }
        Row { acts, ..self.barred(spans, bg) }
    }

    fn air(&self) -> Option<Row> {
        (self.tight < 1).then(|| self.barred(if self.path() { vec![ink("│", theme::FAINT, PLATE)] } else { Vec::new() }, PLATE))
    }

    fn star(&self, at: usize) -> Span<'static> {
        if at == self.ask.at { bold("◉ ", theme::LAVENDER, PLATE) }
        else if self.ask.marks.get(at).is_some_and(|mark| mark.done) { bold("✦ ", theme::GOLD, PLATE) }
        else { ink("○ ", theme::MUTED, PLATE) }
    }

    fn rows(&self) -> Vec<Row> {
        let questions = &self.ask.form.questions;
        let (at, last) = (self.ask.at, questions.len());
        let place = if !self.many() { String::new() } else if self.sending() { "listo para enviar".to_owned() } else { format!("{} de {last}", at + 1) };
        let title = super::tool_cell_clip("✦ Aether te pregunta", self.room());
        let gap = self.room().saturating_sub(cells(&title) + cells(&place));
        let mut head = vec![bold(title, theme::LAVENDER, band())];
        if gap > 0 { head.extend([ink(" ".repeat(gap), theme::TEXT, band()), ink(place, theme::NEUTRAL, band())]); }
        let mut rows = vec![self.barred(head, band())];
        let blank = || (self.tight < 1).then(|| self.barred(Vec::new(), PLATE));
        rows.extend(blank());
        if self.path() {
            for (i, question) in questions.iter().enumerate() {
                if i > 0 { rows.extend(self.air()); }
                if i == at { rows.extend(self.question(question)); } else { rows.push(self.passed(i, question)); }
            }
            rows.extend(self.air());
            rows.push(self.end());
        } else {
            if self.many() { rows.push(self.stops()); }
            match questions.get(at) {
                Some(question) => rows.extend(self.question(question)),
                None => {
                    rows.extend(questions.iter().enumerate().map(|(i, question)| self.passed(i, question)));
                    rows.push(self.end());
                }
            }
        }
        rows.extend(blank());
        rows.push(self.legend());
        rows
    }

    /// A question that is not the open one: its name and, once answered, what was answered.
    fn passed(&self, at: usize, question: &Question) -> Row {
        let name = (self.ask.form.questions.iter().map(|q| cells(&q.topic)).max().unwrap_or(0) + 3).min(self.room() / 2);
        let mark = &self.ask.marks[at];
        let topic = super::tool_cell_clip(&question.topic, name.saturating_sub(1));
        let mut spans = vec![self.star(at), ink(padded(&topic, name), theme::MUTED, PLATE)];
        if let Some(answer) = mark.done.then(|| question.answer(&Ask::reply(question, mark))).flatten() {
            spans.push(bold(super::tool_cell_clip(&answer, self.room().saturating_sub(name + 2)), theme::TEXT, PLATE));
        }
        self.button(spans, Act::Open(at))
    }

    /// The end of the path.
    fn end(&self) -> Row {
        let last = self.ask.marks.len();
        if !self.sending() { return self.button(vec![ink("○ Enviar", theme::MUTED, PLATE)], Act::Open(last)); }
        Row { here: true, ..self.button(vec![self.star(last), bold(super::tool_cell_clip("Enviar respuestas", self.room().saturating_sub(2)), theme::TEXT, PLATE)], Act::Enter) }
    }

    /// The path on one line; only the name of the open stop where they do not all fit.
    fn stops(&self) -> Row {
        let names: Vec<&str> = self.ask.form.questions.iter().map(|q| q.topic.as_str()).chain(["Enviar"]).collect();
        let whole = names.iter().map(|name| cells(name) + 6).sum::<usize>() <= self.room();
        // Without the other names, the cells of the open one: the line between the stops goes before half of it does.
        let bare = self.room().saturating_sub(4 * names.len());
        let (between, most) = if whole { (" ── ", usize::MAX) } else if bare >= 8 { ("─ ", bare) } else { ("", self.room().saturating_sub(2 * names.len())) };
        let mut parts = Vec::new();
        for (i, name) in names.into_iter().enumerate() {
            if i > 0 { parts.push((vec![ink(between, theme::FAINT, PLATE)], None)); }
            let mut stop = vec![self.star(i)];
            if i == self.ask.at { stop.push(bold(super::tool_cell_clip(name, most), theme::LAVENDER, PLATE)); }
            else if whole { stop.push(ink(name.to_owned(), if self.ask.marks.get(i).is_some_and(|mark| mark.done) { theme::TEXT } else { theme::MUTED }, PLATE)); }
            parts.push((stop, Some(Act::Open(i))));
        }
        self.buttons(parts, PLATE)
    }

    /// The open question, with its choices and the two rows that are always there.
    fn question(&self, question: &Question) -> Vec<Row> {
        let mark = &self.ask.marks[self.ask.at];
        let (path, own, leave) = (self.path(), own(question), leave(question));
        let left = if path { 2 } else { 0 };
        let room = self.room().saturating_sub(left);
        let hint = if question.several && room >= 48 { "puedes marcar varias" } else { "" };
        let mut rows = Vec::new();
        let words = last::wrap(&question.text, room.saturating_sub(if hint.is_empty() { 0 } else { cells(hint) + 2 }).max(1));
        for (i, text) in words.into_iter().enumerate() {
            let mut spans = Vec::new();
            if path { spans.push(if i == 0 { self.star(self.ask.at) } else { ink("│ ", theme::FAINT, PLATE) }); }
            let used = cells(&text);
            spans.push(bold(text, theme::TEXT, PLATE));
            if i == 0 && !hint.is_empty() {
                spans.push(ink(" ".repeat(room.saturating_sub(used + cells(hint))), theme::TEXT, PLATE));
                spans.push(ink(hint, theme::MUTED, PLATE));
            }
            rows.push(self.barred(spans, PLATE));
        }
        rows.extend(self.air());
        for row in 0..=leave {
            if row == own { rows.extend(self.air()); }
            let here = mark.row == row;
            let chosen = mark.picked.contains(&row) && (mark.done || question.several);
            let bg = if here { theme::mix(PLATE, theme::LAVENDER, 0.15) } else { PLATE };
            let hue = if row < own { HUES[row % HUES.len()] } else { theme::NEUTRAL };
            let quiet = if here { theme::NEUTRAL } else { theme::MUTED };
            let mut head = if here {
                let line = theme::mix(bg, hue, 0.6);
                vec![ink(" ─", line, bg), bold("●", hue, bg), ink("─ ", line, bg)]
            } else {
                vec![ink("  ·  ", theme::MUTED, bg)]
            };
            let cap = if row == own { " ✎ ".to_owned() } else if row == leave { " ✦ ".to_owned() } else { format!(" {} ", row + 1) };
            head.push(if chosen && !(question.several && row < own) { bold(cap, NIGHT, hue) }
                else { bold(cap, hue, if row < own { theme::mix(NIGHT, hue, if here { 0.32 } else { 0.2 }) } else { bg }) });
            head.push(ink(" ", theme::TEXT, bg));
            if question.several && row < own { head.push(if chosen { bold("✓ ", theme::EMERALD, bg) } else { ink("○ ", quiet, bg) }); }
            let indent = spans_width(&head);
            let wide = room.saturating_sub(indent).max(1);
            let strong = |text: String, fg: Color, yes: bool| if yes { bold(text, fg, bg) } else { ink(text, fg, bg) };
            let mut about = String::new();
            if row == own {
                if here {
                    // The end of a long answer: what is being written.
                    let mut shown = mark.draft.as_str();
                    while cells(shown) >= wide { shown = &shown[shown.chars().next().map_or(0, char::len_utf8)..]; }
                    if !shown.is_empty() { head.push(bold(shown.to_owned(), theme::TEXT, bg)); }
                    head.push(ink("▏", theme::LAVENDER, bg));
                    if mark.draft.is_empty() { head.push(ink(super::tool_cell_clip("escribe tu respuesta", wide.saturating_sub(1)), theme::NEUTRAL, bg)); }
                } else if mark.draft.is_empty() {
                    head.push(ink(super::tool_cell_clip("Otra respuesta", wide), theme::NEUTRAL, bg));
                } else {
                    head.push(strong(super::tool_cell_clip(&mark.draft, wide), theme::TEXT, chosen));
                }
            } else if row == leave {
                head.push(strong(super::tool_cell_clip("Decide tú", wide), if here { theme::TEXT } else { theme::NEUTRAL }, here || chosen));
                if here { about = question.choices.first().map(|best| format!("Sigo con lo que recomiendo: {}.", best.label)).unwrap_or_default(); }
            } else {
                let choice = &question.choices[row];
                head.push(strong(super::tool_cell_clip(&choice.label, wide), theme::TEXT, here || chosen));
                if row == 0 && cells(&choice.label) + cells(RECOMMENDED) <= wide { head.push(ink(RECOMMENDED, theme::GOLD, bg)); }
                if here || self.tight < 2 { about.clone_from(&choice.detail); }
            }
            let lead = || path.then(|| ink("│ ", theme::FAINT, PLATE));
            let filled = |spans: Vec<Span<'static>>| {
                let fill = ink(" ".repeat(room.saturating_sub(spans_width(&spans))), theme::TEXT, bg);
                Row { here, ..self.button(lead().into_iter().chain(spans).chain([fill]).collect(), Act::Row(row)) }
            };
            rows.push(filled(head));
            for text in last::wrap(&about, wide) {
                rows.push(filled(vec![ink(" ".repeat(indent), theme::TEXT, bg), ink(text, quiet, bg)]));
            }
        }
        rows
    }

    /// The keys, which are buttons too. Where they do not all fit, what goes is what one would try anyway, and then the
    /// words: never Enter nor Esc.
    fn legend(&self) -> Row {
        let mut keys: Vec<(&str, &str, Option<Act>)> = match self.ask.form.questions.get(self.ask.at) {
            None => vec![("Enter", "enviar", Some(Act::Enter)), ("←", "cambiar algo", Some(Act::Back)), ("Esc", "ahora no", Some(Act::Hide))],
            Some(question) => {
                let mark = &self.ask.marks[self.ask.at];
                let written = self.ask.writing() && !mark.draft.is_empty();
                let mut keys = Vec::new();
                if !written { keys.push(("↑↓", "elegir", None)); }
                if question.several && mark.row < own(question) { keys.push(("Espacio", "marcar", Some(Act::Mark))); }
                keys.push(("Enter", if self.many() { "seguir" } else { "responder" }, Some(Act::Enter)));
                if self.ask.at > 0 && !written { keys.push(("←", "anterior", Some(Act::Back))); }
                keys.push(if written { ("Esc", "borrar", Some(Act::Wipe)) } else { ("Esc", "ahora no", Some(Act::Hide)) });
                keys
            }
        };
        // Each key with its two blanks, its word with the one before it, and three cells between two keys.
        let wide = |keys: &[(&str, &str, Option<Act>)]| keys.iter().map(|(cap, word, _)| cells(cap) + 5 + if word.is_empty() { 0 } else { cells(word) + 1 }).sum::<usize>() > self.room() + 3;
        for spare in ["↑↓", "←", "Espacio"] {
            if wide(&keys) { keys.retain(|(cap, ..)| *cap != spare); }
        }
        for quiet in ["Esc", "Enter"] {
            if wide(&keys) { keys.iter_mut().filter(|(cap, ..)| *cap == quiet).for_each(|(_, word, _)| *word = ""); }
        }
        let mut parts = Vec::new();
        for (i, (cap, word, act)) in keys.into_iter().enumerate() {
            if i > 0 { parts.push((vec![ink("   ", theme::TEXT, band())], None)); }
            let mut key = vec![bold(format!(" {cap} "), theme::LAVENDER, theme::tint(theme::LAVENDER))];
            if !word.is_empty() { key.push(ink(format!(" {word}"), theme::NEUTRAL, band())); }
            parts.push((key, act));
        }
        self.buttons(parts, band())
    }
}

#[cfg(test)]
mod tests;
