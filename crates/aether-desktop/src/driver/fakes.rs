//! A desktop, a model and a small language for the tests of the loop and of the tools. None of it touches the system.
use super::hands::Parts;
use super::{Brain, Event, Limits, Reply, Trouble, Turn};
use crate::{Act, Button, Chord, Desk, Fault, Frame, Grid, Hud, Key, Line, Look, Monitor, Outcome, Point, Rect, Spot, Status, View, Window};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Longer than anything that works takes: only a test that fails waits this much.
pub const LONG: Duration = Duration::from_secs(10);

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(PoisonError::into_inner) }

pub const PARTS: Parts = Parts { line, help, describe, act, region };

fn help() -> String { "click X Y\ntype TEXT\nopen APP\nscroll N\nwait MS\nzoom X1 Y1 X2 Y2\nmonitor N\nsay TEXT\nask TEXT\ndone TEXT\nfail TEXT".into() }

fn line(text: &str) -> Result<Option<Line>, String> {
    let (word, rest) = text.trim().split_once(' ').unwrap_or((text.trim(), ""));
    let numbers: Vec<f64> = rest.split(' ').filter_map(|n| n.parse().ok()).collect();
    let words = rest.to_owned();
    Ok(Some(match (word, &numbers[..]) {
        ("" | "```", _) => return Ok(None),
        ("click", &[x, y]) => Line::Act(Act::Click { at: Spot { x, y }, button: Button::Left, count: 1 }),
        ("scroll", &[down]) => Line::Act(Act::Scroll { at: None, down: down as i32, right: 0 }),
        ("wait", &[ms]) => Line::Wait { ms: ms as u32 },
        ("zoom", &[a, b, c, d]) => Line::Zoom { from: Spot { x: a, y: b }, to: Spot { x: c, y: d } },
        ("monitor", &[n]) => Line::Monitor { index: n as u8 },
        ("enter", _) => Line::Act(Act::Press { chord: Chord { ctrl: false, alt: false, shift: false, win: false, key: Key::Enter }, times: 1 }),
        ("type", _) => Line::Act(Act::Type { text: words }),
        ("open", _) => Line::Act(Act::Open { app: words }),
        ("say", _) => Line::Say(words),
        ("ask", _) => Line::Ask(words),
        ("done", _) => Line::Done(words),
        ("fail", _) => Line::Fail(words),
        _ => return Err("not a command; for example click 512 340".into()),
    }))
}

fn describe(act: &Act<Spot>) -> String {
    match act {
        Act::Click { .. } => "clic".into(),
        Act::Type { text } => format!("escribe {} caracteres", text.chars().count()),
        Act::Open { app } => format!("abre {app}"),
        _ => "otra cosa".into(),
    }
}

fn at(spot: Spot, view: &View) -> Result<Point, String> {
    if spot.x > 1000.0 || spot.y > 1000.0 { return Err("that point is outside the image".into()); }
    Ok(Point { x: view.source.left + spot.x as i32, y: view.source.top + spot.y as i32 })
}
fn act(act: &Act<Spot>, _: Grid, view: &View) -> Result<Act<Point>, String> {
    Ok(match act {
        Act::Click { at: p, button, count } => Act::Click { at: at(*p, view)?, button: *button, count: *count },
        Act::Scroll { down, right, .. } => Act::Scroll { at: None, down: *down, right: *right },
        Act::Type { text } => Act::Type { text: text.clone() },
        Act::Open { app } => Act::Open { app: app.clone() },
        Act::Press { chord, times } => Act::Press { chord: *chord, times: *times },
        other => return Err(format!("not in the tests: {other:?}")),
    })
}
fn region(from: Spot, to: Spot, _: Grid, view: &View) -> Result<Rect, String> {
    let (a, b) = (at(from, view)?, at(to, view)?);
    Ok(Rect { left: a.x, top: a.y, right: b.x, bottom: b.y })
}

pub fn window(hwnd: isize, process: &str, title: &str) -> Window {
    Window {
        hwnd, pid: hwnd as u32, process: process.into(), title: title.into(), class: String::new(),
        rect: Rect { left: 0, top: 0, right: 100, bottom: 100 }, monitor: 1, minimized: false, elevated: false,
    }
}

pub fn outcome(status: Status, changed: bool) -> Outcome { Outcome { status, changed, settled: true, ms: 5, window: "bloc".into() } }
pub fn did() -> Result<Outcome, Fault> { Ok(outcome(Status::Done, true)) }

/// The screen is a number that grows with every change.
pub struct Screen {
    pub now: u64,
    given: u64,
    pub layout: u64,
    pub front: Option<Window>,
    pub monitors: Vec<Monitor>,
    /// The next looks that fail.
    pub faults: u32,
    /// No region can be read.
    pub no_zoom: bool,
}

type OnAct<'a> = Box<dyn Fn(&Act<Point>, bool) -> Result<Outcome, Fault> + Send + Sync + 'a>;
type OnWait<'a> = Box<dyn Fn(u32) -> bool + Send + Sync + 'a>;

pub struct FakeDesk<'a> {
    pub screen: Mutex<Screen>,
    pub on_act: OnAct<'a>,
    pub on_wait: OnWait<'a>,
    pub acts: Mutex<Vec<(Act<Point>, bool)>>,
    pub looks: Mutex<Vec<Look>>,
    pub huds: Mutex<Vec<Hud>>,
    /// An act has begun and not ended.
    pub busy: AtomicBool,
}

impl<'a> FakeDesk<'a> {
    /// Every act works and changes the screen.
    pub fn new() -> Self { Self::acting(|_, _| did()) }
    pub fn acting(on_act: impl Fn(&Act<Point>, bool) -> Result<Outcome, Fault> + Send + Sync + 'a) -> Self {
        let monitor = |index: u8| Monitor {
            index, primary: index == 1, scale_percent: 100,
            rect: Rect { left: (index as i32 - 1) * 1000, top: 0, right: index as i32 * 1000, bottom: 1000 },
        };
        Self {
            screen: Mutex::new(Screen { now: 1, given: 0, layout: 7, front: Some(window(1, "notepad.exe", "Notas")), monitors: vec![monitor(1), monitor(2)], faults: 0, no_zoom: false }),
            on_act: Box::new(on_act), on_wait: Box::new(|_| false),
            acts: Mutex::default(), looks: Mutex::default(), huds: Mutex::default(), busy: AtomicBool::new(false),
        }
    }
    pub fn screen(&self) -> MutexGuard<'_, Screen> { lock(&self.screen) }
    /// The clicks and texts sent, in few letters: «click 1 1», «type hola», with «!» when approved.
    pub fn sent(&self) -> Vec<String> {
        lock(&self.acts).iter().map(|(act, approved)| {
            let act = match act {
                Act::Click { at, .. } => format!("click {} {}", at.x, at.y),
                Act::Type { text } => format!("type {text}"),
                Act::Open { app } => format!("open {app}"),
                other => format!("{other:?}"),
            };
            if *approved { act + "!" } else { act }
        }).collect()
    }
    pub fn huds(&self) -> Vec<Hud> { lock(&self.huds).clone() }
}

impl Desk for FakeDesk<'_> {
    fn look(&self, ask: &Look) -> Result<Frame, Fault> {
        lock(&self.looks).push(*ask);
        let mut screen = self.screen();
        if screen.faults > 0 { screen.faults -= 1; return Err(Fault("the worker is gone".into())); }
        if screen.no_zoom && ask.region.is_some() { return Err(Fault("not there".into())); }
        let monitor = ask.monitor.unwrap_or(1);
        let Some(shown) = screen.monitors.iter().find(|m| m.index == monitor).copied() else { return Err(Fault("no such monitor".into())) };
        let changed = screen.now != screen.given;
        screen.given = screen.now;
        let kind = if ask.region.is_some() { "zoom" } else { "whole" };
        Ok(Frame {
            view: View { id: screen.now, monitor, source: ask.region.unwrap_or(shown.rect), width: ask.max_width, height: ask.max_height, layout: screen.layout },
            jpeg: format!("{kind} {monitor} {}", screen.now).into_bytes(),
            foreground: screen.front.clone(),
            changed,
        })
    }
    fn act(&self, act: &Act<Point>, _: u64, approved: bool) -> Result<Outcome, Fault> {
        self.busy.store(true, Ordering::SeqCst);
        lock(&self.acts).push((act.clone(), approved));
        let result = (self.on_act)(act, approved);
        if matches!(&result, Ok(o) if o.changed) { self.screen().now += 1; }
        self.busy.store(false, Ordering::SeqCst);
        result
    }
    fn wait_change(&self, ms: u32) -> Result<bool, Fault> { Ok((self.on_wait)(ms)) }
    fn windows(&self) -> Result<Vec<Window>, Fault> { Ok(self.screen().front.clone().into_iter().chain([window(2, "chrome.exe", "Correo")]).collect()) }
    fn monitors(&self) -> Result<Vec<Monitor>, Fault> { Ok(self.screen().monitors.clone()) }
    fn hud(&self, hud: &Hud) { lock(&self.huds).push(hud.clone()); }
}

pub type Script<'a> = Box<dyn FnOnce(&AtomicBool, &(dyn Fn(&str) + Sync)) -> Result<Reply, Trouble> + Send + 'a>;

/// Answers each request with the next script, and keeps what it was asked.
pub struct FakeBrain<'a> {
    scripts: Mutex<VecDeque<Script<'a>>>,
    pub asked: Mutex<Vec<Vec<Turn>>>,
    pub systems: Mutex<Vec<String>>,
    pub grid: Grid,
}

impl<'a> FakeBrain<'a> {
    pub fn new(scripts: impl IntoIterator<Item = Script<'a>>) -> Self {
        Self { scripts: Mutex::new(scripts.into_iter().collect()), asked: Mutex::default(), systems: Mutex::default(), grid: Grid::Thousand }
    }
    /// One reply per text, whole and at once.
    pub fn saying(replies: &[&'a str]) -> Self { Self::new(replies.iter().map(|r| say(r))) }
    /// The text of the last turns of request `n`, those the model had not seen before.
    pub fn news(&self, n: usize) -> String {
        let asked = lock(&self.asked);
        let before = if n == 0 { 0 } else { asked[n - 1].len() };
        asked[n][before.min(asked[n].len())..].iter().filter(|t| t.role == super::Role::User).map(|t| t.text.clone()).collect::<Vec<_>>().join("\n")
    }
    pub fn requests(&self) -> usize { lock(&self.asked).len() }
}

pub fn say<'a>(text: &'a str) -> Script<'a> { Box::new(move |_, on_text| { on_text(text); reply(text) }) }
pub fn reply(text: &str) -> Result<Reply, Trouble> { Ok(Reply { text: text.into(), input_tokens: 10, output_tokens: 2 }) }
pub fn trouble(code: &str) -> Trouble { Trouble { code: code.into(), message: format!("test: {code}") } }

/// What a real model does with a reply that is no longer wanted.
pub fn until_cut(cut: &AtomicBool) -> Result<Reply, Trouble> {
    let start = Instant::now();
    while !cut.load(Ordering::SeqCst) {
        assert!(start.elapsed() < LONG, "nobody cut the reply");
        std::thread::sleep(Duration::from_millis(1));
    }
    Err(trouble("cancelled"))
}

impl Brain for FakeBrain<'_> {
    fn name(&self) -> String { "de prueba".into() }
    fn grid(&self) -> Grid { self.grid }
    fn image(&self) -> (u32, u32, u8) { (1280, 720, 70) }
    fn reply(&self, system: &str, turns: &[Turn], cut: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<Reply, Trouble> {
        lock(&self.asked).push(turns.to_vec());
        lock(&self.systems).push(system.into());
        let next = lock(&self.scripts).pop_front();
        next.expect("one more request than the test expected")(cut, on_text)
    }
}

pub fn limits() -> Limits {
    Limits { until: Instant::now() + Duration::from_secs(60), acts: 100, requests: 100, review: LONG, answer: LONG }
}

/// Keeps the events.
#[derive(Default)]
pub struct Log(pub Mutex<Vec<Event>>);
impl Log {
    pub fn push(&self, event: Event) { lock(&self.0).push(event); }
    /// All but the thinking and its times.
    pub fn told(&self) -> Vec<Event> { lock(&self.0).iter().filter(|e| !matches!(e, Event::Thinking | Event::Timing { .. })).cloned().collect() }
}

/// Presses the approval until it counts: one that comes too soon does not.
pub fn approve(control: &crate::control::Control) {
    let start = Instant::now();
    while !control.reviewing() && start.elapsed() < LONG { std::thread::sleep(Duration::from_millis(1)); }
    while control.reviewing() && start.elapsed() < LONG { control.signal(crate::Signal::Approve); std::thread::sleep(Duration::from_millis(10)); }
}
