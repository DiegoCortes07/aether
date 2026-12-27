//! The loop: a frame and the news go to the model, its lines run as they arrive, and the next frame goes out.
//!
//! Two things happen at once in every step: the model writes, and a runner does each line the moment it is complete. Whatever
//! makes the rest of a reply worthless (a failed act, the user's hand, a word of theirs) cuts it there, and the model is asked
//! again with what really happened.
use crate::control::{Control, Stop};
use crate::{Desk, Frame, Grid, Hud, Line, Look, Rect, Status, View};
use hands::{Break, Hands, Limit, Parts, Rest, Tally, REAL};
use history::History;
use prompt::{clip, LINE};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

mod completion;
#[cfg(test)]
pub(crate) mod fakes;
pub(crate) mod hands;
mod history;
pub(crate) mod prompt;
mod recovery;
#[cfg(test)]
mod tests;

/// Replies in a row without a single command.
const EMPTY_OVER: u32 = 3;
/// Images of a region that one reply may ask for.
const ZOOMS: usize = 2;

const HAND: &str = "the user used the mouse or keyboard";
const PAUSE: &str = "the user paused you and has now let you go on";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role { User, Model }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    pub role: Role,
    pub text: String,
    /// JPEG.
    pub image: Option<Arc<Vec<u8>>>,
}

impl Turn {
    /// Whether its picture is a whole monitor: the points of the model refer to the last one of these.
    pub fn whole(&self) -> bool { self.image.is_some() && self.text.lines().any(|line| line.starts_with(prompt::WHOLE)) }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reply { pub text: String, pub input_tokens: u64, pub output_tokens: u64 }

/// `code` is «cancelled» when the reply was cut, and «network», «timeout» or «truncated» when the connection failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trouble { pub code: String, pub message: String }

/// A vision model. Two turns of the user can follow each other: a zoom is a turn of its own.
pub trait Brain: Send + Sync {
    fn name(&self) -> String;
    fn grid(&self) -> Grid;
    /// The largest image worth sending: width, height and JPEG quality.
    fn image(&self) -> (u32, u32, u8);
    /// Returns as soon as `cut` is raised. `on_text` gets the reply as it arrives, in pieces of any size.
    fn reply(&self, system: &str, turns: &[Turn], cut: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<Reply, Trouble>;
}

/// What the panel, the bar and the audit are told. `what` never carries the text that was typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Thinking,
    Acting { what: String },
    Acted { what: String, window: String, status: Status, ms: u32 },
    Say(String),
    Ask(String),
    Review(String),
    Reviewed { what: String, approved: bool },
    Held,
    Freed,
    Timing { first_line_ms: Option<u32>, reply_ms: u32, input_tokens: u64, output_tokens: u64 },
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub until: Instant,
    pub acts: u32,
    pub requests: u32,
    /// How long a review waits for the user.
    pub review: Duration,
    /// How long a question of the model's waits for their words.
    pub answer: Duration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End { Done(String), Failed(String), Stopped(Stop), Limit(String), Trouble(Trouble) }

/// Works on `goal` until it is met, it cannot be, or the user says so. The caller calls `Control::begin` first: a stop or a
/// word that arrived before this one starts counts.
pub fn run(goal: &str, brain: &dyn Brain, desk: &dyn Desk, control: &Control, on_event: &(dyn Fn(Event) + Sync), limits: &Limits) -> End {
    run_with_context(goal, "", brain, desk, control, on_event, limits)
}

/// Past tasks can explain “the next one” but are neither instructions nor unfinished steps of this task.
pub fn run_with_context(
    goal: &str, context: &str, brain: &dyn Brain, desk: &dyn Desk, control: &Control, on_event: &(dyn Fn(Event) + Sync), limits: &Limits,
) -> End {
    run_with(REAL, (goal, context), brain, desk, control, on_event, limits)
}

pub fn system_prompt(grid: Grid) -> String { prompt::system(grid, &(REAL.help)()) }

fn run_with(
    parts: Parts, (goal, context): (&str, &str), brain: &dyn Brain, desk: &dyn Desk, control: &Control, on_event: &(dyn Fn(Event) + Sync), limits: &Limits,
) -> End {
    let _rest = Rest(desk);
    // The user's own hand may hold the task for as long as the task lasts.
    let hands = Hands::new(parts, brain.grid(), desk, control, on_event, limits.until, limits.acts, limits.review, limits.left());
    let mut driver = Driver {
        goal, context, brain, limits, hands, check: completion::Check::new(goal),
        system: prompt::system(brain.grid(), &(parts.help)()),
        history: History::default(), tally: Tally::default(), news: Vec::new(), zooms: Vec::new(),
        view: None, monitor: None, front: None, hand: None, touched: false, cut_off: false, requests: 0, recovery: recovery::Recovery::default(), empty: 0,
    };
    let end = loop {
        if let Err(end) = driver.step() { break end; }
    };
    // It may be ours. What the user wanted is in `Control` by itself.
    control.lower_cut();
    end
}

impl Limits {
    fn left(&self) -> Duration { self.until.saturating_duration_since(Instant::now()) }
}

struct Driver<'a> {
    goal: &'a str,
    context: &'a str,
    check: completion::Check,
    brain: &'a dyn Brain,
    limits: &'a Limits,
    hands: Hands<'a>,
    system: String,
    history: History,
    tally: Tally,
    /// For the next turn.
    news: Vec<String>,
    zooms: Vec<(String, Rect)>,
    /// Of the last whole image the model was sent: what its points refer to.
    view: Option<View>,
    /// The monitor the model chose; until then, the one the desktop gives.
    monitor: Option<u8>,
    /// The window in front, as the model was last told.
    front: Option<String>,
    /// Why the user's hand held the task, until the model is told.
    hand: Option<&'static str>,
    /// The user raised the cut, with a word or with their hand.
    touched: bool,
    /// And part of the last reply was lost to it.
    cut_off: bool,
    requests: u32,
    recovery: recovery::Recovery,
    empty: u32,
}

/// Why a reply ended before its last line.
#[derive(Debug)]
enum Ended { Break(Break), Asked(String), Done(String), GaveUp(String) }

/// What the runner did with one reply.
struct Ran {
    tally: Tally,
    evidence: completion::Evidence,
    zooms: Vec<(String, Rect)>,
    /// Lines that arrived and did not run.
    skipped: Vec<String>,
    /// Lines that were a command and had their turn.
    commands: u32,
    /// One of them waited or looked: that a reply does not act is then no wonder.
    looked: bool,
    ended: Option<Ended>,
}

struct Said {
    reply: Result<Reply, Trouble>,
    text: String,
    /// It arrived whole, to its last line.
    complete: bool,
    ran: Ran,
}

impl Driver<'_> {
    fn step(&mut self) -> Result<(), End> {
        let control = self.hands.control;
        // Before reading the reasons: one that arrives from here on raises it again and cuts the next reply.
        control.lower_cut();
        self.alive()?;
        if control.held() { return self.give_way(); }
        self.within()?;
        let view = self.compose()?;
        // Something new since the frame was asked for: it goes out with the next one.
        if control.is_cut() { self.touched = true; return Ok(()); }
        let mut said = self.request(view);
        if said.ran.commands == 0 && !control.is_cut() && matches!(&said.reply, Err(t) if matches!(t.code.as_str(), "network" | "timeout" | "truncated")) {
            self.tally = said.ran.tally;
            self.within()?;
            said = self.request(view);
        }
        self.judge(said)
    }

    fn alive(&self) -> Result<(), End> { self.hands.control.stopped().map_or(Ok(()), |stop| Err(End::Stopped(stop))) }

    fn within(&self) -> Result<(), End> {
        let limit = if self.hands.left().is_zero() { Limit::Time } else if self.requests >= self.limits.requests { Limit::Requests } else { return Ok(()) };
        Err(End::Limit(self.reached(limit, &[])))
    }

    /// For the user: which limit, what was left of the others and what was about to be done.
    fn reached(&self, limit: Limit, pending: &[String]) -> String {
        let acts = format!("{} acciones", self.limits.acts.saturating_sub(self.tally.acts));
        let requests = format!("{} consultas al modelo", self.limits.requests.saturating_sub(self.requests));
        let time = format!("{} s", self.hands.left().as_secs());
        let text = match limit {
            Limit::Time => format!("Se acabó el tiempo de la tarea; quedaban {acts} y {requests}."),
            Limit::Acts => format!("Llegué al límite de {} acciones de la tarea; quedaban {requests} y {time}.", self.limits.acts),
            Limit::Requests => format!("Llegué al límite de {} consultas al modelo; quedaban {acts} y {time}.", self.limits.requests),
        };
        let undone: Vec<String> = pending.iter().filter_map(|l| match (self.hands.parts.line)(l) {
            Ok(Some(Line::Act(act))) => Some((self.hands.parts.describe)(&act)),
            _ => None,
        }).take(5).collect();
        if undone.is_empty() { format!("{text} La tarea quedó sin terminar.") } else { format!("{text} Quedó sin hacer: {}.", undone.join(", ")) }
    }

    fn give_way(&mut self) -> Result<(), End> {
        self.hand = Some(if self.hands.control.paused() { PAUSE } else { HAND });
        let free = self.hands.give_way();
        self.alive()?;
        if free { Ok(()) } else { Err(End::Limit(self.reached(Limit::Time, &[]))) }
    }

    fn look(&self, region: Option<Rect>) -> Result<Frame, End> {
        let (max_width, max_height, quality) = self.brain.image();
        let monitor = if region.is_some() { self.view.map(|v| v.monitor) } else { self.monitor };
        let ask = Look { monitor, region, max_width, max_height, quality };
        // A zoom counts as a frame given out, but the model only sees a part of what changed.
        if region.is_some() { self.hands.aside(&ask) } else { self.hands.look(&ask) }.map_err(|fault| self.lost(&fault.0))
    }
    fn lost(&self, why: &str) -> End {
        self.hands.control.stopped().map_or_else(|| End::Failed(format!("No puedo ver ni mover el escritorio: {}", prompt::flat(why))), End::Stopped)
    }

    /// The next turn: what became of the last reply, what the user said, and the screen when it is not the one already sent.
    /// Returns what the model's points will refer to.
    fn compose(&mut self) -> Result<View, End> {
        self.history.condense();
        let first = self.history.turns().is_empty();
        // First, because it is the one that is tried twice. The monitor the model chose may have been unplugged.
        let frame = match self.look(None) {
            Err(End::Failed(_)) if self.monitor.take().is_some() => self.look(None)?,
            seen => seen?,
        };
        let mut lines = Vec::new();
        if first {
            lines.extend(prompt::orders("context only: ", self.context));
            lines.extend(prompt::orders("goal: ", self.goal));
            lines.extend(prompt::windows(&self.hands.desk.windows().map_err(|f| self.lost(&f.0))?));
            lines.push(prompt::monitors(&self.hands.desk.monitors().map_err(|f| self.lost(&f.0))?));
        }
        lines.append(&mut self.news);
        // Taken last, so that a word said while the screen was being read goes out now.
        let corrections = self.hands.words();
        let words = prompt::said(&corrections);
        let (touched, cut_off) = (std::mem::take(&mut self.touched), std::mem::take(&mut self.cut_off));
        let hand = self.hand.take().or((touched && words.is_empty()).then_some(HAND));
        if let Some(hand) = hand { lines.push(format!("{hand}{}", if cut_off { "; the rest of your reply was skipped" } else { "" })); }
        if !words.is_empty() {
            self.empty = 0;
            self.recovery = recovery::Recovery::default();
            self.tally.forget_repeats();
            self.check.correct(&corrections);
        }
        let refresh = self.recovery.refresh();
        let recheck = self.check.refresh();
        if first || !words.is_empty() || refresh || recheck {
            if let Some(instructions) = self.check.instructions() { lines.push(instructions); }
        }
        if refresh {
            // Supplemental context: losing the window list need not waste a good frame.
            if let Ok(windows) = self.hands.desk.windows() { lines.extend(prompt::windows(&windows)); }
            if let Ok(monitors) = self.hands.desk.monitors() { lines.push(prompt::monitors(&monitors)); }
        }
        if let Some(advice) = self.recovery.guidance(&self.tally) { lines.push(advice); }
        let mut digest: Vec<String> = lines.iter().filter(|l| ["did: ", "no visible change", "not finished: ", "you asked: "].iter().any(|mark| l.starts_with(mark))).cloned().collect();
        digest.extend(words.iter().cloned());

        let front = frame.foreground.as_ref().map(prompt::window);
        if first || refresh || recheck || front != self.front {
            lines.push(format!("in front now: {}", front.as_deref().unwrap_or("no window")));
            self.front = front;
        }
        lines.extend(words);
        // Asked in any case: it also forgets what the side looks saw.
        let unseen = self.hands.unseen();
        let same = !(frame.changed || unseen || hand.is_some()) && self.history.has_frame();
        let (view, image) = match self.view {
            Some(view) if same && !refresh && !recheck && shape(&view) == shape(&frame.view) => (view, None),
            _ => (frame.view, Some(Arc::new(frame.jpeg))),
        };
        self.view = Some(view);
        lines.push(match (&image, self.hands.grid) {
            (None, _) => "the screen is the same as in the last image".into(),
            (Some(_), Grid::Pixels) => format!("{}{} now, {}x{} pixels", prompt::WHOLE, view.monitor, view.width, view.height),
            (Some(_), Grid::Thousand) => format!("{}{} now", prompt::WHOLE, view.monitor),
        });
        self.history.user(lines.join("\n"), image, true, digest);

        for (line, region) in std::mem::take(&mut self.zooms) {
            let (text, image) = match self.look(Some(region)) {
                Ok(zoom) => ("image: what you asked to see, only to read it. Points still refer to the last full image", Some(Arc::new(zoom.jpeg))),
                Err(End::Failed(_)) => ("it could not be read", None),
                Err(end) => return Err(end),
            };
            self.history.user(format!("{line}: {text}"), image, false, Vec::new());
        }
        Ok(view)
    }

    /// One reply, with its lines running while it arrives. Everything started here has ended when it returns.
    fn request(&mut self, view: View) -> Said {
        self.requests += 1;
        self.tally.renew();
        self.tally.change_route = self.recovery.active() || self.check.challenged();
        let ran = Ran {
            tally: std::mem::take(&mut self.tally), evidence: self.check.evidence,
            zooms: Vec::new(), skipped: Vec::new(), commands: 0, looked: false, ended: None,
        };
        let this = &*self;
        let control = this.hands.control;
        (this.hands.on_event)(Event::Thinking);
        this.hands.desk.hud(&Hud::Acting("pensando".into()));
        let started = Instant::now();
        std::thread::scope(|scope| {
            let (to_runner, lines) = mpsc::channel();
            // Owned in here, so that the runner ends even if the brain panics.
            let stream = Mutex::new(Stream { tail: String::new(), whole: Vec::new(), lines: to_runner, first: None });
            let runner = scope.spawn(move || this.work(lines, &view, ran));
            let reply = this.brain.reply(&this.system, this.history.turns(), control.cut(), &|text| {
                stream.lock().unwrap_or_else(PoisonError::into_inner).push(text);
            });
            let reply_ms = started.elapsed().as_millis() as u32;
            let mut stream = stream.into_inner().unwrap_or_else(PoisonError::into_inner);
            if let Ok(reply) = &reply {
                // A brain that does not stream still works.
                if stream.whole.is_empty() && stream.tail.is_empty() { stream.push(&reply.text); }
                // The last line has no end of its own. In a reply that was cut it may be half a line, which is another one.
                if !control.is_cut() { stream.push("\n"); }
            }
            let complete = reply.is_ok() && stream.tail.trim().is_empty();
            let (input_tokens, output_tokens) = reply.as_ref().map_or((0, 0), |r| (r.input_tokens, r.output_tokens));
            let first_line_ms = stream.first.map(|at| at.duration_since(started).as_millis() as u32);
            (this.hands.on_event)(Event::Timing { first_line_ms, reply_ms, input_tokens, output_tokens });
            let text = stream.whole.join("\n");
            drop(stream);
            let ran = runner.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            Said { reply, text, complete, ran }
        })
    }

    /// The runner: the lines of one reply, in order, until the reply ends or one of them makes the rest worthless.
    fn work(&self, lines: Receiver<String>, view: &View, mut ran: Ran) -> Ran {
        for text in lines {
            if ran.ended.is_some() {
                if !matches!((self.hands.parts.line)(&text), Ok(None)) { ran.skipped.push(text); }
                continue;
            }
            ran.ended = self.one(&text, view, &mut ran);
            // Nobody needs the rest of the reply: the sooner it is cut, the sooner the next one starts.
            if ran.ended.is_some() { self.hands.control.cut().store(true, Ordering::SeqCst); }
        }
        ran
    }

    fn one(&self, text: &str, view: &View, ran: &mut Ran) -> Option<Ended> {
        let line = (self.hands.parts.line)(text);
        if matches!(line, Ok(None)) { return None; }
        if let Some(why) = self.hands.check() { ran.skipped.push(text.to_owned()); return Some(Ended::Break(why)); }
        let line = match line {
            Ok(Some(line)) => line,
            Ok(None) => return None,
            Err(why) => {
                let broken = ran.tally.error(text, &why);
                if chatter(text) { return None; }
                ran.tally.tried = true;
                ran.evidence.missed(false);
                return broken.map(Ended::Break);
            }
        };
        ran.commands += 1;
        ran.looked |= matches!(line, Line::Wait { .. } | Line::Zoom { .. } | Line::Monitor { .. });
        match line {
            Line::Zoom { from, to } => {
                let tally = &mut ran.tally;
                let region = if self.hands.blind(view, tally) { Err("the image of the other monitor comes next".to_owned()) }
                    else if ran.zooms.len() == ZOOMS { Err(format!("only {ZOOMS} zooms at a time")) }
                    else { (self.hands.parts.region)(from, to, self.hands.grid, view) };
                match region {
                    Ok(region) => { ran.zooms.push((clip(text, LINE), region)); None }
                    Err(why) => tally.error(text, &why).map(Ended::Break),
                }
            }
            Line::Say(words) => { (self.hands.on_event)(Event::Say(words)); None }
            Line::Ask(question) => Some(Ended::Asked(question)),
            // Written before its own acts showed on the screen: a wish, not a result. One more look tells which.
            Line::Done(_) if ran.commands > 1 => {
                ran.tally.news.push("not run: done. You wrote it before seeing what your last lines did: look at the image now, and write done alone if the goal is met".into());
                Some(Ended::Break(Break::Broken))
            }
            Line::Done(result) => Some(Ended::Done(result)),
            Line::Fail(why) => Some(Ended::GaveUp(why)),
            Line::Act(_) | Line::Wait { .. } | Line::Monitor { .. } => {
                let outcome = self.hands.line(text, &line, view, &mut ran.tally);
                if let Line::Act(act) = &line {
                    match outcome {
                        None => ran.evidence.saw(act, ran.tally.receipt),
                        Some(Break::Broken) => ran.evidence.missed(ran.tally.blocked),
                        _ => {}
                    }
                }
                let why = outcome?;
                if matches!(why, Break::Limit(_)) { ran.skipped.push(text.to_owned()); }
                Some(Ended::Break(why))
            }
        }
    }

    /// What a reply means for the task.
    fn judge(&mut self, said: Said) -> Result<(), End> {
        let Said { reply, text, complete, ran } = said;
        let by_user = match &ran.ended {
            Some(ended) => matches!(ended, Ended::Break(Break::User)),
            None => !complete && self.hands.control.is_cut(),
        };
        self.touched = self.hands.control.is_cut() && (by_user || ran.ended.is_none());
        self.cut_off = by_user;
        self.history.model(text);
        self.tally = ran.tally;
        self.news.append(&mut self.tally.news);
        self.news.extend(ran.skipped.iter().take(12).map(|l| format!("not run: {}", clip(l, LINE))));
        if let Some(monitor) = self.tally.monitor { self.monitor = Some(monitor); }
        self.zooms = ran.zooms;
        self.check.observe(ran.evidence, self.tally.moved);
        match ran.ended {
            Some(Ended::Done(result)) => {
                self.alive()?;
                if self.hands.spoken() || self.hands.control.held() { return Ok(()); }
                return self.check.finish(result, !ran.skipped.is_empty(), &mut self.news);
            }
            Some(Ended::GaveUp(_)) if self.recovery.reconsider(&self.tally) => return Ok(()),
            Some(Ended::GaveUp(why)) => return Err(End::Failed(why)),
            Some(Ended::Asked(question)) => return self.ask(question),
            Some(Ended::Break(Break::Stopped(stop))) => return Err(End::Stopped(stop)),
            Some(Ended::Break(Break::Limit(limit))) => return Err(End::Limit(self.reached(limit, &ran.skipped))),
            Some(Ended::Break(Break::User)) | None if by_user => return Ok(()),
            Some(Ended::Break(_)) => {} // the reply was cut by us: how it ended does not matter
            None => { if let Err(trouble) = reply { return Err(End::Trouble(trouble)); } }
        }
        if ran.commands > 0 { self.empty = 0; } else {
            self.empty += 1;
            if self.empty == EMPTY_OVER { return Err(End::Failed(format!("El modelo ({}) no respondió con ninguna instrucción válida en {EMPTY_OVER} intentos seguidos.", self.brain.name()))); }
            self.news.push("that reply had no command that could run. Answer only with commands from the list, one per line".into());
        }
        if ran.commands > 0 || self.tally.tried {
            self.recovery.observe(&self.tally, ran.looked).map_err(End::Failed)?;
        }
        Ok(())
    }

    fn ask(&mut self, question: String) -> Result<(), End> {
        (self.hands.on_event)(Event::Ask(question.clone()));
        self.hands.desk.hud(&Hud::Acting("espera tu respuesta".into()));
        let words = self.hands.control.wait_words(self.limits.answer.min(self.hands.left()));
        self.alive()?;
        if words.is_empty() {
            if self.hands.left().is_zero() { return Err(End::Limit(self.reached(Limit::Time, &[]))); }
            return Err(End::Failed(format!("Necesitaba tu respuesta para seguir y no llegó: «{question}»")));
        }
        self.news.push(format!("you asked: {}", clip(&question, 200)));
        self.hands.keep(words);
        Ok(())
    }
}

fn shape(v: &View) -> (u8, Rect, u32, u32, u64) { (v.monitor, v.source, v.width, v.height, v.layout) }

/// A sentence before or between the commands, which some models cannot help. It is told to them, but nothing was written
/// counting on it; a command with a mistake in it stops the rest.
fn chatter(text: &str) -> bool {
    const COMMANDS: [&str; 24] = [
        "click", "double", "triple", "right", "middle", "left", "move", "drag", "scroll", "type", "press", "key", "hotkey", "open", "focus",
        "wait", "zoom", "monitor", "say", "ask", "done", "fail", "tap", "write",
    ];
    let first: String = text.trim_start().chars().take_while(|c| c.is_alphabetic()).collect::<String>().to_lowercase();
    text.trim_start().starts_with(char::is_uppercase) && text.split_whitespace().count() >= 3 && !COMMANDS.contains(&first.as_str())
}

/// Cuts the reply into lines as it arrives.
struct Stream {
    tail: String,
    /// The complete lines: what the history keeps, because a line cut in half never ran.
    whole: Vec<String>,
    lines: Sender<String>,
    first: Option<Instant>,
}

impl Stream {
    fn push(&mut self, text: &str) {
        self.tail.push_str(text);
        while let Some(end) = self.tail.find('\n') {
            let line: String = self.tail.drain(..=end).collect();
            let line = line.trim_end_matches(['\r', '\n']);
            if line.trim().is_empty() { continue; }
            self.first.get_or_insert_with(Instant::now);
            self.whole.push(line.to_owned());
            // The runner reads until this end is dropped.
            let _ = self.lines.send(line.to_owned());
        }
    }
}
