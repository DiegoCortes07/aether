//! One line at a time, with the user's own hand above ours: what the loop and the tools for other agents have in common.
use super::prompt::{clip, flat, LINE};
use super::Event;
use crate::control::{Control, Decision, Stop};
use crate::{geometry, grammar, Act, Desk, Fault, Frame, Grid, Hud, Line, Look, Point, Rect, Spot, Status, View};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// A long wait is made of short ones, so that a stop or a word of the user's is heard in the middle of it.
const SLICE: Duration = Duration::from_millis(150);
/// How often the words are looked at while a review waits.
const EAR: Duration = Duration::from_millis(25);
/// The same act this many times in a row is still progress; one more is a loop.
const REPEATS: u32 = 5;
/// The same act this many times in one reply is a model that got stuck writing, not a button to press many times.
const STUCK: u32 = 8;
/// Two points this close, in physical pixels, are the same control.
const NEAR: u32 = 12;

type Resolve = fn(&Act<Spot>, Grid, &View) -> Result<Act<Point>, String>;

/// What other modules do for this one. The tests bring simple ones.
#[derive(Clone, Copy)]
pub(crate) struct Parts {
    pub line: fn(&str) -> Result<Option<Line>, String>,
    pub help: fn() -> String,
    pub describe: fn(&Act<Spot>) -> String,
    pub act: Resolve,
    pub region: fn(Spot, Spot, Grid, &View) -> Result<Rect, String>,
}

pub(crate) const REAL: Parts =
    Parts { line: grammar::line, help: grammar::help, describe: grammar::describe::<Spot>, act: geometry::act, region: geometry::region };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Limit { Time, Acts, Requests }

/// Why the lines after this one must not run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Break {
    /// It failed, was refused or was not approved: what follows was written counting on it.
    Broken,
    /// The user spoke, paused, or has their hand on the mouse or the keyboard.
    User,
    Stopped(Stop),
    /// This line did not run either.
    Limit(Limit),
}

pub(super) type Target = (isize, u32);

/// A review may concern a control without a known foreground window. That still needs an explicit decision.
struct Approval { target: Option<Target> }

/// Only the most recent successful act, separate from the whole reply's progress.
#[derive(Clone, Copy, Default)]
pub(super) struct Receipt { pub changed: bool, pub console: Option<Target> }

/// What the lines have done.
#[derive(Default)]
pub(crate) struct Tally {
    /// For the model, in order: what became of each line of this reply.
    pub news: Vec<String>,
    /// An act of this reply was tried, and one of them changed the screen.
    pub tried: bool,
    pub moved: bool,
    /// Acts of this reply that were the same as the one before.
    row: u32,
    /// The monitor this reply asked to see.
    pub monitor: Option<u8>,
    /// Acts sent since the task began.
    pub acts: u32,
    pub(super) last: Option<Act<Point>>,
    repeats: u32,
    previous_target: Option<Act<Point>>,
    alternations: u32,
    /// Set by the driver between replies; never changes a tool caller's deliberate list of acts.
    pub(super) change_route: bool,
    /// A refusal or denial is not a transient failure.
    pub(super) blocked: bool,
    pub(super) receipt: Receipt,
}

impl Tally {
    /// For a caller that keeps only the count of acts between one piece of work and the next.
    pub fn after(acts: u32) -> Self { Self { acts, ..Self::default() } }
    /// Before a new reply.
    pub fn renew(&mut self) { (self.tried, self.moved, self.monitor, self.row) = (false, false, None, 0); self.news.clear(); }
    /// The user said something new: doing the same again may be just what they want.
    pub fn forget_repeats(&mut self) {
        self.last = None;
        self.previous_target = None;
        self.repeats = 0;
        self.alternations = 0;
        self.blocked = false;
    }

    pub fn error(&mut self, line: &str, why: &str) -> Option<Break> {
        self.news.push(format!("error: {}: {}", clip(line, LINE), clip(why, 240)));
        Some(Break::Broken)
    }

    fn alternates(&self, act: &Act<Point>) -> bool {
        self.previous_target.as_ref().is_some_and(|a| same(a, act))
            && self.last.as_ref().is_some_and(|b| matches!(b, Act::Click { .. } | Act::Open { .. } | Act::Focus { .. }) && !same(b, act))
    }

    fn done(&mut self, line: &str, act: Act<Point>, changed: bool, settled: bool) {
        self.repeats = if self.last.as_ref().is_some_and(|last| same(last, &act)) { self.repeats + 1 } else { 1 };
        self.alternations = if self.alternates(&act) { self.alternations + 1 } else { 0 };
        self.previous_target = self.last.replace(act).filter(|a| matches!(a, Act::Click { .. } | Act::Open { .. } | Act::Focus { .. }));
        // Spinners and switching back and forth between two windows can keep changing pixels indefinitely.
        self.moved |= changed && self.repeats.max(self.alternations) <= REPEATS;
        let line = clip(line, LINE);
        self.news.push(match (changed, settled) {
            (false, _) => format!("no visible change after: {line}"),
            (true, true) => format!("did: {line}"),
            (true, false) => format!("did: {line} (the screen is still changing)"),
        });
    }
}

fn same(a: &Act<Point>, b: &Act<Point>) -> bool {
    let near = |p: &Point, q: &Point| p.x.abs_diff(q.x) <= NEAR && p.y.abs_diff(q.y) <= NEAR;
    match (a, b) {
        (Act::Click { at: p, button: x, count: m }, Act::Click { at: q, button: y, count: n }) => near(p, q) && (x, m) == (y, n),
        (Act::Move { at: p }, Act::Move { at: q }) => near(p, q),
        (Act::Scroll { at: Some(p), down: a, right: b }, Act::Scroll { at: Some(q), down: c, right: d }) => near(p, q) && (a, b) == (c, d),
        (Act::Drag { path: p }, Act::Drag { path: q }) => p.len() == q.len() && p.iter().zip(q).all(|(p, q)| near(p, q)),
        _ => a == b,
    }
}

/// Whether the act names a point of the image.
fn points<P>(act: &Act<P>) -> bool {
    matches!(act, Act::Click { .. } | Act::Move { .. } | Act::Drag { .. } | Act::Scroll { at: Some(_), .. })
}

/// What became of an act given to the desktop.
enum Sent {
    Did { receipt: Receipt, settled: bool },
    Blocked(String),
    /// Waits for the user's approval of this.
    Review(String),
    /// Not done, and why, for the model.
    Not(String),
    Break(Break),
}

pub(crate) struct Hands<'a> {
    pub parts: Parts,
    pub grid: Grid,
    pub desk: &'a dyn Desk,
    pub control: &'a Control,
    pub on_event: &'a (dyn Fn(Event) + Sync),
    /// No act after this moment.
    pub until: Instant,
    pub acts: u32,
    pub review: Duration,
    /// How long the user's own hand may hold everything.
    pub hold: Duration,
    /// The user's words that were read while something waited, for whoever writes the next answer.
    heard: Mutex<Vec<String>>,
    /// The screen changed in a look that nobody was shown.
    unseen: AtomicBool,
}

impl<'a> Hands<'a> {
    #[allow(clippy::too_many_arguments)] // one place builds it for the loop and one for the tools
    pub fn new(
        parts: Parts, grid: Grid, desk: &'a dyn Desk, control: &'a Control, on_event: &'a (dyn Fn(Event) + Sync),
        until: Instant, acts: u32, review: Duration, hold: Duration,
    ) -> Self {
        Self { parts, grid, desk, control, on_event, until, acts, review, hold, heard: Mutex::default(), unseen: AtomicBool::new(false) }
    }

    pub fn left(&self) -> Duration { self.until.saturating_duration_since(Instant::now()) }

    /// Whether the user wants the hands still, or the reply in flight is already out of date.
    pub fn check(&self) -> Option<Break> {
        if let Some(stop) = self.control.stopped() { return Some(Break::Stopped(stop)); }
        (self.control.is_cut() || self.control.held()).then_some(Break::User)
    }

    fn heard(&self) -> MutexGuard<'_, Vec<String>> { self.heard.lock().unwrap_or_else(|e| e.into_inner()) }
    pub fn keep(&self, words: Vec<String>) { self.heard().extend(words); }
    /// Whether the user has said anything that nobody has answered yet.
    pub fn spoken(&self) -> bool { self.keep(self.control.take_words()); !self.heard().is_empty() }
    pub fn words(&self) -> Vec<String> { self.keep(self.control.take_words()); std::mem::take(&mut *self.heard()) }
    /// Whether the screen changed in a look nobody was shown, since the last time this was asked.
    pub fn unseen(&self) -> bool { self.unseen.swap(false, Ordering::SeqCst) }

    /// Reading twice does no harm, and the process with the eyes may just have been started again.
    pub fn look(&self, ask: &Look) -> Result<Frame, Fault> {
        self.desk.look(ask).or_else(|fault| if self.control.stopped().is_some() { Err(fault) } else { self.desk.look(ask) })
    }
    /// A look that shows nobody the whole screen: if it had changed, that is still to be told.
    pub fn aside(&self, ask: &Look) -> Result<Frame, Fault> {
        let frame = self.look(ask)?;
        if frame.changed { self.unseen.store(true, Ordering::SeqCst); }
        Ok(frame)
    }
    /// A picture too small for anyone, to know what is in front and how the monitors are.
    pub fn glance(&self, monitor: Option<u8>) -> Result<Frame, Fault> {
        self.aside(&Look { monitor, region: None, max_width: 160, max_height: 90, quality: 30 })
    }

    /// The user's hand goes first. False when it did not let go in time or the task was stopped.
    pub fn give_way(&self) -> bool {
        self.desk.hud(&Hud::Paused);
        (self.on_event)(Event::Held);
        let free = self.control.wait_free(self.hold.min(self.left()));
        if free { (self.on_event)(Event::Freed); }
        free
    }

    /// Does a line that touches the desktop. `None`: go on with the next one.
    pub fn line(&self, text: &str, line: &Line, view: &View, tally: &mut Tally) -> Option<Break> {
        match line {
            Line::Act(act) => self.act(text, act, view, tally),
            Line::Wait { ms } => self.wait(text, *ms, tally),
            Line::Monitor { index } => match self.desk.monitors() {
                Ok(all) if all.iter().any(|m| m.index == *index) => {
                    tally.monitor = Some(*index);
                    tally.news.push(format!("did: {}", clip(text, LINE)));
                    None
                }
                Ok(all) => {
                    let there: Vec<_> = all.iter().map(|m| m.index.to_string()).collect();
                    tally.error(text, &format!("there is no such monitor, only {}", there.join(", ")))
                }
                Err(fault) => self.fault(text, &fault, tally),
            },
            _ => None,
        }
    }

    /// Whether the image where this line's points were read is no longer the one the reply is about.
    pub fn blind(&self, view: &View, tally: &Tally) -> bool { tally.monitor.is_some_and(|m| m != view.monitor) }

    fn act(&self, text: &str, act: &Act<Spot>, view: &View, tally: &mut Tally) -> Option<Break> {
        if self.left().is_zero() { return Some(Break::Limit(Limit::Time)); }
        if tally.acts >= self.acts { return Some(Break::Limit(Limit::Acts)); }
        tally.tried = true;
        if points(act) && self.blind(view, tally) { return tally.error(text, "the image of the other monitor comes next: read the point there"); }
        let resolved = match (self.parts.act)(act, self.grid, view) {
            Ok(resolved) => resolved,
            Err(why) => return tally.error(text, &why),
        };
        let repeated = tally.last.as_ref().is_some_and(|last| same(last, &resolved));
        let stuck = repeated || tally.alternations > REPEATS && tally.alternates(&resolved);
        if stuck && tally.row == 0 && (tally.change_route || tally.blocked) {
            return tally.error(text, if tally.blocked { "not repeated: do not bypass a refusal or a missing approval" }
                else { "not repeated: the same action already stalled. Look at the result and choose a different approach" });
        }
        tally.row = if repeated { tally.row + 1 } else { 1 };
        if tally.row > STUCK { return tally.error(text, &format!("you already did the same {STUCK} times in a row: look at the screen before going on")); }
        tally.acts += 1;
        let sent = self.send(&resolved, view, &(self.parts.describe)(act));
        tally.blocked = matches!(sent, Sent::Blocked(_) | Sent::Review(_));
        match sent {
            Sent::Did { receipt, settled } => {
                tally.receipt = receipt;
                tally.done(text, resolved, receipt.changed, settled);
                None
            }
            Sent::Blocked(why) | Sent::Not(why) => {
                tally.last = Some(resolved);
                tally.repeats = 0;
                tally.previous_target = None;
                tally.alternations = 0;
                tally.error(text, &why)
            }
            Sent::Review(_) => {
                tally.last = Some(resolved);
                tally.error(text, "it asks for the user's approval again: look at the screen first")
            }
            Sent::Break(why) => { tally.news.push(format!("not finished: {}", clip(text, LINE))); Some(why) }
        }
    }

    fn send(&self, act: &Act<Point>, view: &View, what: &str) -> Sent {
        self.desk.hud(&Hud::Acting(what.to_owned()));
        (self.on_event)(Event::Acting { what: what.to_owned() });
        match self.once(act, view.layout, None, what) {
            Sent::Review(question) => self.reviewed(act, view, what, question),
            sent => sent,
        }
    }

    fn once(&self, act: &Act<Point>, layout: u64, approval: Option<Approval>, what: &str) -> Sent {
        let outcome = match self.desk.act(act, layout, approval.is_some()) {
            Ok(outcome) => outcome,
            Err(Fault(why)) => {
                self.report(what, "", Status::Failed(why.clone()), 0);
                return match self.control.stopped() {
                    Some(stop) => Sent::Break(Break::Stopped(stop)),
                    None => Sent::Not(format!("the hands stopped answering, so it may or may not have been done ({})", flat(&why))),
                };
            }
        };
        if !matches!(outcome.status, Status::Review(_)) { self.report(what, &outcome.window, outcome.status.clone(), outcome.ms); }
        match outcome.status {
            Status::Done => {
                // The worker rechecked the reviewed destination. Pair keyboard receipts by the window and PID seen
                // before the review, never the title, which can change while a command is in progress.
                let console = approval.and_then(|a| a.target).filter(|_| {
                    outcome.window.split_once(" · ").is_some_and(|(process, _)| process.eq_ignore_ascii_case("conhost.exe"))
                });
                Sent::Did { receipt: Receipt { changed: outcome.changed, console }, settled: outcome.settled }
            }
            Status::Review(question) => Sent::Review(question),
            Status::Refused(why) => Sent::Blocked(format!("refused: {}. Do not try another way to do it", clip(&why, 160))),
            Status::Failed(why) => Sent::Not(why),
            Status::Human => Sent::Break(Break::User),
            Status::Stopped => Sent::Break(Break::Stopped(self.control.stopped().unwrap_or(Stop::Halted))),
        }
    }

    fn report(&self, what: &str, window: &str, status: Status, ms: u32) {
        (self.on_event)(Event::Acted { what: what.to_owned(), window: window.to_owned(), status, ms });
    }

    /// Asks the user, and does the act only if they approve it with a key and the same window is still in front.
    fn reviewed(&self, act: &Act<Point>, view: &View, what: &str, question: String) -> Sent {
        const NO: &str = "Do not try another way to do the same: ask the user or finish";
        let unseeable = |Fault(why)| Sent::Not(format!("not done: the screen could not be read ({})", flat(&why)));
        let before = match self.glance(Some(view.monitor)) { Ok(frame) => front(&frame), Err(fault) => return unseeable(fault) };
        // A word that is already waiting may change what is being asked.
        if self.spoken() { return Sent::Break(Break::User); }
        let preview = crate::risk::on_bar(&question, act);
        (self.on_event)(Event::Review(question));
        self.desk.hud(&Hud::Review(preview));
        let decision = self.decide();
        // Words are not the approval, but they may take it back.
        let spoke = self.spoken();
        let approved = decision == Decision::Approved && !spoke;
        // At once: while the question is on the bar, the keys that answer it are kept from the applications.
        self.desk.hud(&if approved { Hud::Acting(what.to_owned()) } else { Hud::Idle });
        (self.on_event)(Event::Reviewed { what: what.to_owned(), approved });
        match decision {
            Decision::Stopped(stop) => return Sent::Break(Break::Stopped(stop)),
            _ if spoke => return Sent::Blocked("not approved: the user spoke instead, read their words".into()),
            Decision::Denied => return Sent::Blocked(format!("the user said no. {NO}")),
            Decision::TimedOut => return Sent::Blocked(format!("the user did not approve it in time, which is a no. {NO}")),
            Decision::Approved => {}
        }
        // The approval is a key of the user's own: their hand is still on the keyboard.
        let free = self.control.wait_free(self.hold.min(self.left()));
        if let Some(stop) = self.control.stopped() { return Sent::Break(Break::Stopped(stop)); }
        if self.left().is_zero() { return Sent::Break(Break::Limit(Limit::Time)); }
        if !free || self.spoken() { return Sent::Break(Break::User); }
        match self.glance(Some(view.monitor)) {
            // Someone who answers «sí» in the chat leaves Aether in front: the hands go back to where the work was, and ask again
            // if what is there now is not what was approved.
            Ok(frame) if front(&frame) == before || answered_in_aether(&frame) => self.once(act, view.layout, Some(Approval { target: before }), what),
            Ok(_) => {
                self.report(what, "", Status::Failed("otra ventana pasó al frente antes de hacerlo".into()), 0);
                Sent::Not("approved, but another window came to the front before it was done: look again".into())
            }
            Err(fault) => unseeable(fault),
        }
    }

    /// The user's answer to the question on screen. Words close it too: they cannot approve, but the model must hear them now.
    fn decide(&self) -> Decision {
        let closed = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                while !closed.load(Ordering::SeqCst) && self.control.stopped().is_none() {
                    let words = self.control.wait_words(EAR);
                    if words.is_empty() { continue; }
                    self.keep(words);
                    // Again until it counts: the question may not be open yet.
                    while !closed.load(Ordering::SeqCst) { self.control.decide(false); std::thread::sleep(Duration::from_millis(5)); }
                }
            });
            let decision = self.control.review(self.review.min(self.left()));
            closed.store(true, Ordering::SeqCst);
            decision
        })
    }

    fn wait(&self, text: &str, ms: u32, tally: &mut Tally) -> Option<Break> {
        let end = Instant::now() + Duration::from_millis(ms.into()).min(self.left());
        let line = clip(text, LINE);
        loop {
            if let Some(why) = self.check() { tally.news.push(format!("not finished: {line}")); return Some(why); }
            let left = end.saturating_duration_since(Instant::now()).min(SLICE).as_millis() as u32;
            if left == 0 { tally.news.push(format!("did: {line} (nothing changed)")); return None; }
            match self.desk.wait_change(left) {
                Ok(true) => { tally.news.push(format!("did: {line} (the screen changed)")); return None; }
                Ok(false) => {}
                Err(fault) => return self.fault(text, &fault, tally),
            }
        }
    }

    fn fault(&self, text: &str, Fault(why): &Fault, tally: &mut Tally) -> Option<Break> {
        match self.control.stopped() {
            Some(stop) => Some(Break::Stopped(stop)),
            None => tally.error(text, why),
        }
    }
}

fn answered_in_aether(frame: &Frame) -> bool { frame.foreground.as_ref().is_some_and(|w| crate::risk::forbidden(&w.process, &w.class)) }

fn front(frame: &Frame) -> Option<Target> { frame.foreground.as_ref().map(|w| (w.hwnd, w.pid)) }

/// Leaves the bar at rest however the work ends, a panic included.
pub(crate) struct Rest<'a>(pub &'a dyn Desk);
impl Drop for Rest<'_> {
    fn drop(&mut self) { self.0.hud(&Hud::Idle); }
}
