//! The list of the orders («encargos») in the chat: a box that floats over the top right corner of the conversation while one
//! of them is not over. Closed, it says how far they got and what goes on now; open, every step, struck as it gets done.
//!
//! The steps of what Aether itself is doing for the user are in it too (`tell`), before the orders. Alone they are open from
//! the start, with the one in course lit and how far it got along the border under them.
//!
//! It is painted over the conversation, which keeps its rows and its width: only what moves the view knows of it (`covered`),
//! so that a jump or a page leaves what it brings below the box, and the oldest row can be brought there too. The keys are
//! never its own. `look` is where it is, what its rows say and what a press on each one does, for the drawing and for the mouse
//! alike.
//!
//! A thread of its own reads the orders, about once a second (`watch`), and leaves them for `poll` only when one changed: the
//! screen waits for no database and is not drawn again for nothing. Nothing in the box moves by itself.
use super::*;
use crate::aether::orders::{Order, State, Status, Step};
use crate::assistant::{actions::launch, norm};
use crate::collector::now_ms;
use crate::persistence::Memory;
use crate::tui::{radar::clean, settings};
use ratatui::layout::Position;
use ratatui::widgets::{Block, BorderType, Clear, Padding, Widget};
use std::ops::Range;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

#[cfg(test)]
pub(in crate::tui) mod tests;

/// How long an order stays once it is over, so that its last step is seen struck. What came out of it is told in the chat.
const STAYS_MS: u64 = 15_000;
/// Between two readings of the orders. A test does not wait for a whole one.
const EVERY: Duration = Duration::from_millis(if cfg!(test) { 10 } else { 1_000 });

/// How wide it is: so many columns, and no more than these hundredths of the conversation's.
const CLOSED: (u16, u16) = (40, 50);
const OPEN: (u16, u16) = (60, 62);
/// The same with only the steps of the chat in it, open.
const OWN: (u16, u16) = (52, 50);
/// The hundredths of the height of the conversation it may cover, and with only those steps, which come without being asked.
const TALL: u16 = 80;
const OWN_TALL: u16 = 45;
/// The id of the steps of the chat in the list. No order has an empty one.
const CHAT: &str = "";
/// With fewer columns or rows than these the conversation has no room for the open one.
const ROOMY: (u16, u16) = (44, 10);
/// What a title keeps before anything else of its row: «Te necesita» is never cut. And the narrowest box that holds that.
const TITLE_LEAST: usize = 11;
const LEAST: u16 = TITLE_LEAST as u16 + 6;
/// More letters than a row of it holds.
const WORDS: usize = 80;
/// The note of the step of the chat that waits for the user.
const WAITS: &str = "espera tu respuesta";
/// What the row of a cancelled order ends in, and the note that cancelling it leaves on every step it still had.
const CANCELLED: &str = "cancelado";
/// How many times the open one can be tightened (`Item::rows`).
const TIGHTEST: u8 = 5;

/// What a step is at, or an order, or all of them: the one that matters most comes last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum At { Out, Done, ToCome, Paused, Going, Stuck }

impl At {
    /// Its mark, one cell wide and still, in its colour.
    fn mark(self) -> Span<'static> {
        let (mark, ink) = match self {
            At::Out => ("✕ ", MUTED),
            At::Done => ("✓ ", theme::EMERALD),
            At::ToCome => ("○ ", MUTED),
            At::Paused => (PAUSED_MARK, theme::NEUTRAL),
            At::Going => ("◐ ", LAVENDER),
            At::Stuck => ("⊘ ", theme::AMBER),
        };
        Span::styled(mark, Style::new().fg(ink).add_modifier(if self < At::Paused { Modifier::empty() } else { Modifier::BOLD }))
    }

    /// How the title of a step or of an order is written. Only what was done is struck, not what was left out.
    fn title(self) -> Style {
        match self {
            At::Out => Style::new().fg(MUTED),
            At::Done => Style::new().fg(MUTED).add_modifier(Modifier::CROSSED_OUT),
            At::ToCome => Style::new().fg(theme::NEUTRAL),
            At::Paused | At::Going | At::Stuck => Style::new().fg(TEXT).add_modifier(Modifier::BOLD),
        }
    }

    /// «4 de 7», in the colour of what it is at. Nothing when nothing was left to count.
    fn tally(self, (done, of): (usize, usize)) -> Option<Span<'static>> {
        let ink = match self { At::Stuck => theme::AMBER, At::Done => theme::EMERALD, _ => theme::NEUTRAL };
        (of > 0).then(|| Span::styled(format!("{done} de {of}"), Style::new().fg(ink)))
    }
}

/// What the box says of a step. `who`: the program of the agent that works on it now.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Task { at: At, title: String, note: String, who: Option<String> }

impl Task {
    fn of(step: &Step, paused: bool) -> Self {
        let at = match step.state {
            State::Done => At::Done,
            State::Dropped => At::Out,
            State::Asking => At::Stuck,
            // Its agent asks in its own terminal, or there is something that only the user can do.
            _ if step.awaits().is_some() => At::Stuck,
            State::Working if paused => At::Paused,
            State::Working => At::Going,
            State::Pending => At::ToCome,
        };
        let note = match at {
            // What it was at is no news once it is done.
            At::Done => String::new(),
            // The row of its order says it once for all of them.
            At::Out if step.note == CANCELLED => String::new(),
            At::Stuck if step.note.is_empty() => asked(step),
            _ => clean(&step.note, WORDS),
        };
        Self { at, title: clean(&step.title, WORDS), note, who: step.run().map(|run| run.program.clone()) }
    }

    /// Its row of `width` cells: its mark, its title and, in what that one leaves, the agent, by its icon alone when the name
    /// does not fit.
    fn row(&self, width: usize) -> Row {
        let title = tool_cell_clip(&self.title, width - 2);
        let left = width.saturating_sub(4 + cells(&title));
        let who = self.who.as_ref().and_then(|program| {
            let icon = theme::identity(program).icon;
            let said = [format!("{icon} {}", called(program)), icon.to_owned()].into_iter().find(|said| cells(said) <= left)?;
            Some(Span::styled(format!("  {said}"), Style::new().fg(theme::identity_ink(program))))
        });
        Row::quiet([self.at.mark(), Span::styled(title, self.at.title())].into_iter().chain(who).collect())
    }
}

/// An agent next to its icon: «Claude» is enough there.
fn called(program: &str) -> &str {
    let name = launch::label(program);
    name.strip_suffix(" Code").or_else(|| name.strip_suffix(" CLI")).unwrap_or(name)
}

/// What a step without a note needs from the user: what stands out of its question, which the chat tells whole.
fn asked(step: &Step) -> String {
    let said = step.question.as_ref().map(|question| &question.text).or(step.waits.as_ref())
        .or_else(|| step.run().and_then(|run| run.asked.as_ref())).map_or("", String::as_str);
    let said = said.strip_prefix("**").and_then(|rest| rest.split_once("**")).map_or(said, |(head, _)| head);
    clean(&said.replace(['*', '`'], ""), WORDS)
}

/// What the box says of an order, made where it is read: a save that changes none of this does not draw the screen again.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Item {
    id: String,
    title: String,
    at: At,
    tally: (usize, usize),
    ended_ms: Option<u64>,
    tasks: Vec<Task>,
    /// Where its agents work.
    folders: Vec<String>,
}

impl Item {
    fn of(order: &Order) -> Self {
        let tasks: Vec<Task> = order.steps.iter().map(|step| Task::of(step, order.status == Status::Paused)).collect();
        let at = match order.status {
            Status::Done => At::Done,
            Status::Cancelled => At::Out,
            // The user stopped it: what it asks can wait until they go on.
            Status::Paused => At::Paused,
            Status::Working if tasks.iter().any(|task| task.at == At::Stuck) => At::Stuck,
            Status::Working => At::Going,
        };
        let folders = order.steps.iter().flat_map(|step| &step.runs).map(|run| norm(&run.tree.path)).collect();
        Self { id: order.id.clone(), title: clean(&order.title, WORDS), at, tally: order.tally(), ended_ms: order.ended_ms, tasks, folders }
    }

    /// The steps of the request in course. `asking`: it waits for the user. `working`: it goes on, by itself or with what it
    /// left running; without either, what is left waits for another message.
    fn of_chat(plan: &constellation::plan::Plan, asking: bool, working: bool) -> Self {
        use constellation::plan::Status;
        let mut tasks: Vec<Task> = plan.told().map(|(title, status)| {
            let (at, note) = match status {
                Status::Done | Status::Attended => (At::Done, ""),
                Status::Failed => (At::Out, "falló"),
                Status::Waiting => (At::Stuck, WAITS),
                Status::Running if working => (At::Going, ""),
                Status::Running => (At::Paused, ""),
                Status::Pending => (At::ToCome, ""),
            };
            Task { at, title: clean(&title, WORDS), note: note.to_owned(), who: None }
        }).collect();
        if let Some(next) = tasks.iter_mut().find(|task| task.at > At::Done).filter(|_| asking) { (next.at, next.note) = (At::Stuck, WAITS.to_owned()); }
        let at = match tasks.iter().map(|task| task.at).max() {
            Some(At::Stuck) => At::Stuck,
            Some(At::Out | At::Done) | None => At::Done,
            _ if working => At::Going,
            _ => At::Paused,
        };
        let tally = (tasks.iter().filter(|task| task.at == At::Done).count(), tasks.len());
        Self { id: CHAT.to_owned(), title: "Tareas de Aether".to_owned(), at, tally, ended_ms: None, tasks, folders: Vec::new() }
    }

    fn is_chat(&self) -> bool { self.id == CHAT }

    /// Whether it still has a place in the list.
    fn stays(&self, now: u64) -> bool { self.ended_ms.is_none_or(|ended| now < ended.saturating_add(STAYS_MS)) }

    /// What its row ends in: how far it got and, before that, why it does not go on.
    fn end(&self) -> Vec<Span<'static>> {
        let quiet = |text: &'static str| Span::styled(text, Style::new().fg(MUTED));
        let tally = self.at.tally(self.tally);
        match self.at {
            At::Out => vec![quiet(CANCELLED)],
            At::Paused => std::iter::once(quiet("en pausa")).chain(tally.map(|tally| Span::styled(format!(" · {}", tally.content), tally.style))).collect(),
            _ => tally.into_iter().collect(),
        }
    }

    /// Its steps in rows of `width` cells, each with what it is at under it. One step of `tight` after another they say less:
    /// what is done is only counted, the blank rows go (`List::opened`), what is to come and what was left out are counted
    /// too, only what waits for the user keeps its note, and last there is only what matters most of it now.
    fn rows(&self, tight: u8, width: usize) -> Vec<Row> {
        let most = self.tasks.iter().map(|task| task.at).max();
        let tasks = || self.tasks.iter().filter(move |task| tight < 5 || Some(task.at) == most);
        let counted = |at: At| {
            let (from, words) = match at { At::Done => (1, "hechas"), At::ToCome => (3, "por hacer"), At::Out => (3, "fuera"), _ => return None };
            let many = tasks().filter(|task| task.at == at).count();
            // One alone takes the same row with its title.
            (tight >= from && many > 1).then(|| Row::quiet(vec![at.mark(), Span::styled(format!("{many} {words}"), Style::new().fg(MUTED))]))
        };
        let mut rows: Vec<Row> = counted(At::Done).into_iter().collect();
        for task in tasks().filter(|task| counted(task.at).is_none()) {
            let row = task.row(width);
            rows.push(if self.is_chat() && task.at == At::Going { row.lit(width) } else { row });
            if !task.note.is_empty() && (tight < 4 || task.at == At::Stuck) {
                rows.push(Row::quiet(under(&task.note, if task.at == At::Stuck { theme::AMBER } else { MUTED }, width)));
            }
        }
        rows.extend(counted(At::ToCome));
        rows.extend(counted(At::Out));
        rows
    }
}

/// What a press on a row does.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Act { Fold, Open(String) }

struct Row { line: Line<'static>, act: Option<Act> }

impl Row {
    /// One that does nothing.
    fn quiet(spans: Vec<Span<'static>>) -> Self { Self { line: Line::from(spans), act: None } }

    /// The same on a ground of its own, all along its `width` cells.
    fn lit(mut self, width: usize) -> Self {
        let on = theme::mix(theme::SURFACE, LAVENDER, 0.14);
        for span in &mut self.line.spans { span.style = span.style.bg(on); }
        let air = width.saturating_sub(self.line.width());
        self.line.spans.push(Span::styled(" ".repeat(air), Style::new().bg(on)));
        self
    }
}

/// A row of `width` cells: a mark and a title and, at the other end, `end` and the arrow. The title is cut, but no shorter
/// than `TITLE_LEAST`: before that goes `end`, its last word first.
fn headed(mark: Span<'static>, title: &str, style: Style, mut end: Vec<Span<'static>>, arrow: &'static str, width: usize) -> Line<'static> {
    let fixed = mark.width() + cells(arrow);
    let taken = |end: &[Span]| fixed + end.iter().map(Span::width).sum::<usize>();
    let room = |end: &[Span]| width.saturating_sub(taken(end) + if end.is_empty() { 0 } else { 2 });
    while !end.is_empty() && room(&end) < cells(title).min(TITLE_LEAST) { end.pop(); }
    let title = tool_cell_clip(title, room(&end));
    let air = " ".repeat(width.saturating_sub(taken(&end) + cells(&title)));
    Line::from([vec![mark, Span::styled(title, style), Span::raw(air)], end, vec![Span::styled(arrow, Style::new().fg(MUTED))]].concat())
}

/// `text` under a title, on the column where the title starts.
fn under(text: &str, ink: Color, width: usize) -> Vec<Span<'static>> {
    vec![Span::raw("  "), Span::styled(tool_cell_clip(text, width - 2), Style::new().fg(ink))]
}

/// As many of `rows` as `room`, with «…» where there were more. The ones in `main` are the last to be left out.
fn cut(mut rows: Vec<Row>, main: Range<usize>, room: usize) -> Vec<Row> {
    if rows.len() <= room { return rows; }
    let more = || Row::quiet(vec![Span::styled("…", Style::new().fg(MUTED))]);
    let from = if main.end < room { 0 } else { main.start.saturating_sub(1).min(rows.len() - room) };
    rows.drain(..from);
    if from > 0 { rows[0] = more(); }
    if rows.len() > room {
        rows.truncate(room);
        rows[room - 1] = more();
    }
    rows
}

/// The box as it is over a conversation.
pub(super) struct Look {
    frame: Rect,
    rows: Vec<Row>,
    ink: Color,
    /// How many of how many are done, along the border under the rows.
    done: Option<(usize, usize)>,
}

impl Look {
    /// What it covers: also a blank column before its frame, so that no word under it touches its border.
    fn covers(&self) -> Rect { Rect { x: self.frame.x - 1, width: self.frame.width + 1, ..self.frame } }

    /// Paints it over what is drawn.
    pub(super) fn render(self, buf: &mut Buffer) {
        let covers = self.covers().intersection(buf.area);
        // Also what the words under it are marked with.
        Clear.render(covers, buf);
        buf.set_style(covers, base());
        let plate = Block::bordered().border_type(BorderType::Rounded).border_style(Style::new().fg(self.ink))
            .style(Style::new().bg(theme::SURFACE)).padding(Padding::horizontal(1));
        let lines: Vec<Line> = self.rows.into_iter().map(|row| row.line).collect();
        Paragraph::new(lines).block(plate).render(self.frame, buf);
        // The border between its corners.
        let (room, y) = (self.frame.width.saturating_sub(2), self.frame.bottom() - 1);
        let filled = self.done.filter(|(_, of)| *of > 0).map_or(0, |(done, of)| (usize::from(room) * done / of) as u16);
        for x in self.frame.x + 1..self.frame.x + 1 + filled {
            if let Some(cell) = buf.cell_mut((x, y)) { cell.set_symbol("━").set_fg(theme::EMERALD); }
        }
    }
}

fn part(of: u16, hundredths: u16) -> u16 { (u32::from(of) * u32::from(hundredths) / 100) as u16 }

/// What the box over the cells `covers` leaves of `row`, which is one row high. It hangs from the right: what is left is before it.
pub(in crate::tui) fn beside(row: Rect, covers: Option<Rect>) -> Rect {
    match covers {
        Some(covers) if (covers.top()..covers.bottom()).contains(&row.y) => Rect { width: covers.x.saturating_sub(row.x).min(row.width), ..row },
        _ => row,
    }
}

#[derive(Default)]
pub(in crate::tui) struct List {
    /// The orders in it, the oldest first.
    items: Vec<Item>,
    open: bool,
    /// The user closed it with only the steps of the chat in it, which are open unless they do. It is for this window alone.
    folded: bool,
    /// The steps of the chat that were over and had their time here.
    past: Option<Vec<Task>>,
    /// The one the user opened: until it goes, or another one comes to need them.
    chosen: Option<String>,
    /// As the last frame was: the columns at the right of the conversation under the list of agents, which this box hangs beside,
    /// the rows that this box covers, and whether there was no room for the open one.
    taken: std::cell::Cell<u16>,
    covered: std::cell::Cell<u16>,
    cramped: std::cell::Cell<bool>,
    /// What the thread read and nobody took yet.
    read: Arc<Mutex<Option<Vec<Item>>>>,
    /// The thread ends when this goes.
    _alive: Option<Sender<()>>,
}

impl List {
    /// The list of the orders of `memory`, open or closed as the user left it. `tick` is called on every look, from the thread
    /// that reads and never from the one that draws.
    pub(super) fn watch(memory: &Arc<Memory>, tick: impl Fn() + Send + 'static) -> Self {
        let (alive, gone) = channel();
        let read: Arc<Mutex<Option<Vec<Item>>>> = Arc::default();
        let (memory, left) = (Arc::downgrade(memory), Arc::clone(&read));
        // Without the thread there is no list, and the chat is as it was.
        let _ = std::thread::Builder::new().name("aether-orders".into()).spawn(move || look_after(&memory, tick, &left, &gone));
        Self { open: settings::saved_orders_open(), read, _alive: Some(alive), ..Self::default() }
    }

    /// The list of these orders, closed, with nobody reading them.
    #[cfg(test)]
    pub(super) fn of(orders: &[Order]) -> Self { Self { items: orders.iter().map(Item::of).collect(), ..Self::default() } }

    /// Whether an agent of one of them works in `folder`.
    pub(super) fn works_in(&self, folder: &str) -> bool {
        let folder = norm(folder);
        self.items.iter().any(|item| item.folders.contains(&folder))
    }

    /// Takes what was read and lets go of what ended a while ago. True when the box says something else.
    pub(super) fn poll(&mut self, now: u64) -> bool {
        let read = self.read.lock().unwrap_or_else(PoisonError::into_inner).take();
        if read.is_none() && self.items.iter().all(|item| item.stays(now)) { return false; }
        // The steps of the chat are not among what was read.
        let items: Vec<Item> = match read {
            Some(read) => self.items.iter().filter(|item| item.is_chat()).cloned().chain(read).collect(),
            None => self.items.clone(),
        };
        self.take(items, now)
    }

    /// The steps of the request the chat is at, of the `plan` its conversation has open; see `Item::of_chat`. True when the
    /// box says something else.
    pub(super) fn tell(&mut self, plan: Option<&constellation::plan::Plan>, asking: bool, working: bool, now: u64) -> bool {
        let mut own = plan.filter(|plan| plan.shown()).map(|plan| Item::of_chat(plan, asking, working));
        if let Some(item) = own.as_mut().filter(|item| item.at == At::Done && !working) {
            let was = self.items.iter().find(|old| old.is_chat()).and_then(|old| old.ended_ms);
            item.ended_ms = was.or(Some(now));
        }
        if own.as_ref().is_some_and(|item| item.ended_ms.is_some() && self.past.as_ref() == Some(&item.tasks)) { return false; }
        self.past = None;
        if own.as_ref() == self.items.iter().find(|item| item.is_chat()) { return false; }
        let items = own.into_iter().chain(self.items.iter().filter(|item| !item.is_chat()).cloned()).collect();
        self.take(items, now)
    }

    fn take(&mut self, mut items: Vec<Item>, now: u64) -> bool {
        if let Some(over) = items.iter().find(|item| item.is_chat() && !item.stays(now)) { self.past = Some(over.tasks.clone()); }
        items.retain(|item| item.stays(now));
        if items == self.items { return false; }
        let called = items.iter().any(|item| item.at == At::Stuck && !self.items.iter().any(|was| was.id == item.id && was.at == At::Stuck));
        let holds = |item: &Item| item.at == At::Stuck || !called;
        self.chosen = self.chosen.take().filter(|id| items.iter().any(|item| item.id == *id && holds(item)));
        self.items = items;
        true
    }

    /// Ctrl+T, or a press on its header. It stays as the user leaves it, also the next time they open the program. Without room
    /// for the open one the key does nothing, like the press: they would find it changed later and not know why.
    pub(in crate::tui) fn toggle(&mut self) {
        if self.items.is_empty() || self.cramped.get() { return; }
        if self.only_chat() { self.folded = !self.folded; return; }
        self.open = !self.open;
        let _ = settings::save_orders_open(self.open);
    }

    /// Whether there is nothing in it but the steps of the chat.
    fn only_chat(&self) -> bool { matches!(&self.items[..], [only] if only.is_chat()) }

    /// Whether the steps of the chat are in the box that a conversation in `body` has.
    pub(super) fn tells_plan(&self, body: Rect) -> bool { self.items.iter().any(Item::is_chat) && self.room(body).1 }

    /// The order with its steps on screen: the one the user opened, else the one that needs them, else the oldest that is
    /// not over. With all of them over, the last one to end: its last step is still to be seen struck.
    fn main(&self) -> Option<&Item> {
        let first = |wanted: fn(&Item) -> bool| self.items.iter().find(|item| wanted(item));
        self.items.iter().find(|item| Some(&item.id) == self.chosen.as_ref())
            .or_else(|| first(|item| item.at == At::Stuck)).or_else(|| first(|item| item.at > At::Done))
            .or_else(|| self.items.iter().max_by_key(|item| item.ended_ms))
    }

    /// Its first row: what there is, how far it got and, when it can be opened or closed, the arrow that says so.
    fn header(&self, at: At, open: bool, arrow: &'static str, width: usize) -> Line<'static> {
        let (title, ink) = match &self.items[..] {
            _ if at == At::Stuck => ("Te necesita".to_owned(), theme::AMBER),
            [only] => (only.title.clone(), TEXT),
            [chat, _] if chat.is_chat() => ("Tareas y 1 encargo".to_owned(), TEXT),
            [chat, orders @ ..] if chat.is_chat() => (format!("Tareas y {} encargos", orders.len()), TEXT),
            all => (format!("{} encargos", all.len()), TEXT),
        };
        let end = match &self.items[..] {
            // It has no row of its own.
            [only] if open => only.end(),
            // What was cancelled is not part of how far the rest got.
            all => {
                let rest = all.iter().filter(|item| item.at != At::Out);
                at.tally(rest.fold((0, 0), |(done, of), item| (done + item.tally.0, of + item.tally.1))).into_iter().collect()
            }
        };
        headed(at.mark(), &title, Style::new().fg(ink).add_modifier(Modifier::BOLD), end, arrow, width)
    }

    /// What the closed box says under its header: the step that goes on now or, of the order that needs the user, what for.
    fn now(&self, at: At) -> &str {
        let task = |wanted: At| self.items.iter().filter(|item| item.at == at).flat_map(|item| &item.tasks).find(|task| task.at == wanted);
        match at {
            At::Stuck => task(At::Stuck).map_or("", |task| if task.note.is_empty() { &task.title } else { &task.note }),
            // Between two steps, the next one. Without any left, it is about to end.
            At::Going | At::ToCome => match task(At::Going).or_else(|| task(At::ToCome)) {
                None => "Terminado",
                // The header already says its title.
                Some(task) if matches!(&self.items[..], [only] if only.title == task.title) => if task.note.is_empty() { "En curso" } else { &task.note },
                Some(task) => &task.title,
            },
            At::Paused => "En pausa",
            At::Done => "Terminado",
            At::Out => "Cancelado",
        }
    }

    /// What the open box says under its header, and which of those rows are of the order that shows its steps.
    fn opened(&self, tight: u8, width: usize) -> (Vec<Row>, Range<usize>) {
        let main = self.main().map(|item| &item.id);
        let (mut rows, mut shown) = (Vec::new(), 0..0);
        for item in &self.items {
            let (open, from) = (Some(&item.id) == main, rows.len());
            // One alone is already in the header of the box.
            if self.items.len() > 1 {
                if tight < 2 { rows.push(Row::quiet(Vec::new())); }
                let mark = Span::styled(if open { "▾ " } else { "▸ " }, Style::new().fg(MUTED));
                rows.push(Row { line: headed(mark, &item.title, item.at.title(), item.end(), "", width), act: Some(Act::Open(item.id.clone())) });
            }
            if open {
                rows.extend(item.rows(tight, width));
                shown = from..rows.len();
            }
        }
        (rows, shown)
    }

    /// What the list of agents leaves of the conversation in `body`, and whether the open box has room there.
    fn room(&self, body: Rect) -> (Rect, bool) {
        let body = Rect { width: body.width.saturating_sub(self.taken.get()), ..body };
        (body, body.width >= ROOMY.0 && body.height >= ROOMY.1)
    }

    /// The box over a conversation in `body`; `None` without orders or without room for it.
    fn look(&self, body: Rect) -> Option<Look> {
        let at = self.items.iter().map(|item| item.at).max()?;
        let (body, roomy) = self.room(body);
        let chat = self.only_chat();
        let open = roomy && if chat { !self.folded } else { self.open };
        let (widest, share) = if !open { CLOSED } else if chat { OWN } else { OPEN };
        let (width, tallest) = (widest.min(part(body.width, share)), part(body.height, if chat && open { OWN_TALL } else { TALL }));
        if width < LEAST || tallest < 4 { return None; }
        // A blank cell and the border at each side, and the border over and under the rows.
        let (inner, room) = (usize::from(width) - 4, usize::from(tallest) - 2);
        let (act, arrow) = match (roomy, open) { (false, _) => (None, ""), (_, false) => (Some(Act::Fold), " ▾"), (_, true) => (Some(Act::Fold), " ▴") };
        let mut rows = vec![Row { line: self.header(at, open, arrow, inner), act: act.clone() }];
        if open {
            let (rest, main) = (0..TIGHTEST).map(|tight| self.opened(tight, inner)).find(|(rest, _)| rest.len() < room)
                .unwrap_or_else(|| self.opened(TIGHTEST, inner));
            rows.extend(cut(rest, main, room - 1));
        } else {
            rows.push(Row { line: Line::from(under(self.now(at), MUTED, inner)), act });
        }
        let frame = Rect::new(body.right() - width, body.y, width, rows.len() as u16 + 2);
        let ink = if at == At::Stuck { theme::AMBER } else { theme::mix(theme::SURFACE, LAVENDER, 0.45) };
        Some(Look { frame, rows, ink, done: chat.then(|| self.items[0].tally) })
    }

    /// The cells it covers of the conversation in `body`: what is under them takes no click and is not marked.
    pub(super) fn area(&self, body: Rect) -> Option<Rect> { self.look(body).map(|look| look.covers()) }

    /// The last `taken` columns of the conversation are under the list of agents, in the frame that begins.
    pub(super) fn beside(&self, taken: u16) { self.taken.set(taken); }

    /// A frame without the conversation has no room for the open one either.
    pub(super) fn unseen(&self) { self.cramped.set(true); }

    /// How many of the first rows of the conversation it covered in the last frame.
    pub(super) fn covered(&self) -> usize { self.covered.get().into() }

    /// The box of a frame, over the conversation in `body`, the last `taken` columns of which are under the list of agents.
    pub(super) fn place(&self, body: Rect, taken: u16) -> Option<Look> {
        self.taken.set(taken);
        self.cramped.set(!self.room(body).1);
        let look = self.look(body);
        self.covered.set(look.as_ref().map_or(0, |look| look.frame.height));
        look
    }

    /// A press at `at`. False when it is not on the box; whatever else it is on, it does not go through to the conversation.
    pub(super) fn click(&mut self, body: Rect, at: Position) -> bool {
        let Some(look) = self.look(body).filter(|look| look.covers().contains(at)) else { return false };
        // Its border is part of the row beside it.
        let row = usize::from(at.y - look.frame.y).saturating_sub(1).min(look.rows.len() - 1);
        match look.rows.into_iter().nth(row).and_then(|row| row.act) {
            Some(Act::Fold) => self.toggle(),
            Some(Act::Open(id)) => self.chosen = Some(id),
            None => {}
        }
        true
    }
}

/// Reads the orders until the list or the database goes, and leaves in `left` what the box says of them when one changed.
fn look_after(memory: &Weak<Memory>, tick: impl Fn(), left: &Mutex<Option<Vec<Item>>>, gone: &Receiver<()>) {
    let mut seen: Vec<(String, i64)> = Vec::new();
    loop {
        let Some(read) = memory.upgrade().map(|memory| memory.orders_seen(now_ms().saturating_sub(STAYS_MS))) else { return };
        // One that fails is made again in a moment; until then the box keeps what it says.
        tick();
        if let Ok(orders) = read {
            let now: Vec<_> = orders.iter().map(|order| (order.id.clone(), order.revision)).collect();
            if now != seen {
                *left.lock().unwrap_or_else(PoisonError::into_inner) = Some(orders.iter().map(Item::of).collect());
                seen = now;
            }
        }
        if gone.recv_timeout(EVERY) != Err(RecvTimeoutError::Timeout) { return; }
    }
}
