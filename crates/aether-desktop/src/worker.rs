//! The process with the eyes and the hands.
//!
//! It is a process of its own so that a frozen application, a driver or a mistake here never takes Aether down, and so that
//! killing it always ends the control. It lives as long as the session and answers one request at a time; what must not wait
//! (the bar, a stop) is handled by the thread that reads the requests. Everything a model must never do is refused here,
//! from what is under the pointer at that moment, whoever sent the request.
//!
//! Requests: a little-endian length and JSON. Messages back: two lengths, JSON and the bytes of a picture.
use crate::diff::{self, Patience, Phase, Settle, Thumb};
use crate::risk::{self, Scene, Verdict};
use crate::win::{apps, capture, element, hook, input, overlay};
use crate::{Act, Frame, Hud, Key, Look, Monitor, Outcome, Point, Rect, Signal, Status, View, Window};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// A request is a line of the model at most.
const REQUEST: usize = 64 * 1024;
const HEADER: usize = 256 * 1024;
const PICTURE: usize = 8 * 1024 * 1024;
/// How often the screen is looked at while it settles.
const SAMPLE: Duration = Duration::from_millis(16);
/// Two waits this close are one wait of the user's, asked in slices.
const SLICES: Duration = Duration::from_millis(120);
/// How long a program may take to show its first window.
const APPEAR: Duration = Duration::from_secs(7);
const NEVER: u8 = 0;

#[derive(Serialize, Deserialize)]
pub(crate) enum Ask {
    /// The first message, once this process is contained: who started it.
    Hello(u32),
    Look(Look),
    Act { act: Act<Point>, layout: u64, approved: bool },
    WaitChange(u32),
    Windows,
    Monitors,
    Installed(String),
    Hud(Hud),
    /// Whether a question waits for the user's key.
    Reviewing(bool),
    /// A new task begins: a halt of the one before no longer counts.
    Arm,
    /// The act under way is no longer wanted: a stop, a pause or new words that came by voice or from the chat.
    Abandon,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Request { pub id: u64, pub ask: Ask }

#[derive(Serialize, Deserialize)]
pub(crate) enum Answer {
    /// The picture follows the header.
    Frame { view: View, foreground: Option<Window>, changed: bool },
    Outcome(Outcome),
    Yes(bool),
    Windows(Vec<Window>),
    Monitors(Vec<Monitor>),
}

#[derive(Serialize, Deserialize)]
pub(crate) enum Message {
    /// The hooks are in place: from here on the user's hand and the stop keys are heard.
    Ready,
    Refused(String),
    Reply { id: u64, answer: Result<Answer, String> },
    Signal(Signal),
}

pub(crate) fn send(to: &mut impl Write, json: &[u8], picture: Option<&[u8]>) -> std::io::Result<()> {
    to.write_all(&(json.len() as u32).to_le_bytes())?;
    if let Some(picture) = picture { to.write_all(&(picture.len() as u32).to_le_bytes())?; }
    to.write_all(json)?;
    if let Some(picture) = picture { to.write_all(picture)?; }
    to.flush()
}

fn length(from: &mut impl Read, limit: usize) -> Option<usize> {
    let mut n = [0; 4];
    from.read_exact(&mut n).ok()?;
    Some(u32::from_le_bytes(n) as usize).filter(|n| *n <= limit)
}

fn bytes(from: &mut impl Read, len: usize) -> Option<Vec<u8>> {
    let mut data = vec![0; len];
    from.read_exact(&mut data).ok()?;
    Some(data)
}

fn request(from: &mut impl Read) -> Option<Request> {
    let len = length(from, REQUEST)?;
    serde_json::from_slice(&bytes(from, len)?).ok()
}

pub(crate) fn message(from: &mut impl Read) -> Option<(Message, Vec<u8>)> {
    let (header, picture) = (length(from, HEADER)?, length(from, PICTURE)?);
    let message = serde_json::from_slice(&bytes(from, header)?).ok()?;
    Some((message, bytes(from, picture)?))
}

/// The one way out: whole messages, from any thread. A parent that is gone ends the process.
#[derive(Clone)]
struct Out(Arc<Mutex<std::io::Stdout>>);

impl Out {
    fn message(&self, message: &Message, picture: &[u8]) {
        let Ok(json) = serde_json::to_vec(message) else { return };
        let mut out = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if send(&mut *out, &json, Some(picture)).is_err() { std::process::exit(3); }
    }
}

/// Why the hands must be still, as the hooks and the parent say it. Shared by every thread.
#[derive(Default)]
struct Brake {
    /// Esc twice, until the next task.
    halted: AtomicBool,
    killed: AtomicBool,
    /// Counts what was abandoned: an act goes on only while the count is the one it began with.
    abandoned: AtomicU64,
}

impl Brake {
    fn on(&self) -> bool { self.halted.load(Ordering::SeqCst) || self.killed.load(Ordering::SeqCst) }
    fn abandoned(&self) -> u64 { self.abandoned.load(Ordering::SeqCst) }
}

/// The entry of the process. It does nothing until its parent says hello, and `trusted` decides whether that process is this
/// same program: nobody else may borrow these hands.
pub fn entry(trusted: impl FnOnce(u32) -> bool) -> i32 {
    let mut from = std::io::stdin().lock();
    if !introduced(&mut from, trusted) { return 2; }
    let out = Out(Arc::new(Mutex::new(std::io::stdout())));
    if let Err(why) = serve(&mut from, &out) {
        out.message(&Message::Refused(why), &[]);
        return 1;
    }
    0
}

fn introduced(from: &mut impl Read, trusted: impl FnOnce(u32) -> bool) -> bool {
    matches!(request(from), Some(Request { ask: Ask::Hello(parent), .. }) if trusted(parent))
}

fn serve(from: &mut impl Read, out: &Out) -> Result<(), String> {
    aware()?;
    if elevated() {
        return Err("Aether se ejecuta como administrador: así podría tocar ventanas protegidas. Ábrelo sin elevar.".into());
    }
    apps::desktop_ready()?;
    let brake = Arc::new(Brake::default());
    let reviewing = Arc::new(AtomicBool::new(false));
    let watch = {
        let (out, brake) = (out.clone(), brake.clone());
        hook::Watch::start(input::tag(), reviewing.clone(), Box::new(move |signal| {
            // The brake goes first: the hands stop here before the parent hears of it.
            match signal {
                Signal::Halt => brake.halted.store(true, Ordering::SeqCst),
                Signal::Kill => brake.killed.store(true, Ordering::SeqCst),
                _ => {}
            }
            out.message(&Message::Signal(signal), &[]);
        }))?
    };
    let watch = Arc::new(watch);
    // Without the bar the user would not know that something else moves the mouse.
    let bar = overlay::Bar::start()?;
    let looked_at = Arc::new(AtomicU64::new(NEVER.into()));
    let (tx, rx) = mpsc::channel::<Request>();
    let hands = {
        let (out, brake, watch, looked_at) = (out.clone(), brake.clone(), watch.clone(), looked_at.clone());
        std::thread::Builder::new().name("desktop-hands".into())
            .spawn(move || Body::new(brake, watch, looked_at).serve(rx, &out))
            .map_err(|_| "no se pudo iniciar el control".to_owned())?
    };
    out.message(&Message::Ready, &[]);
    while let Some(request) = request(from) {
        match request.ask {
            Ask::Hud(hud) => {
                let monitors = capture::monitors();
                let index = looked_at.load(Ordering::SeqCst) as u8;
                if let Some(monitor) = monitors.iter().find(|m| m.index == index).or_else(|| monitors.iter().find(|m| m.primary)) { bar.show(&hud, monitor); }
            }
            Ask::Reviewing(on) => reviewing.store(on, Ordering::SeqCst),
            Ask::Arm => brake.halted.store(false, Ordering::SeqCst),
            Ask::Abandon => { brake.abandoned.fetch_add(1, Ordering::SeqCst); }
            _ => if tx.send(request).is_err() { break },
        }
    }
    // The parent is gone or closed the session: nothing more is sent, and what is held is let go.
    brake.killed.store(true, Ordering::SeqCst);
    drop(tx);
    let _ = hands.join();
    Ok(())
}

/// Physical pixels everywhere, whatever the scale of each monitor.
fn aware() -> Result<(), String> {
    use windows_sys::Win32::UI::HiDpi::*;
    // SAFETY: no window exists yet in this process, and the call takes no pointer.
    let set = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) } != 0
        || !unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }.is_null();
    set.then_some(()).ok_or_else(|| "este Windows no permite medir la pantalla en píxeles reales".into())
}

/// Unknown counts as elevated.
fn elevated() -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    // SAFETY: the token is closed on every path, and the buffer is exactly the structure asked for.
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 { return true; }
        let mut is = TOKEN_ELEVATION { TokenIsElevated: 1 };
        let mut len = 0;
        let ok = GetTokenInformation(token, TokenElevation, (&mut is as *mut TOKEN_ELEVATION).cast(), std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut len);
        CloseHandle(token);
        ok == 0 || is.TokenIsElevated != 0
    }
}

/// How long the screen is given to answer each kind of act.
fn patience<P>(act: &Act<P>) -> Patience {
    let of = |first, quiet, cap| Patience { first: Duration::from_millis(first), quiet: Duration::from_millis(quiet), cap: Duration::from_millis(cap) };
    match act {
        Act::Click { .. } | Act::Press { .. } | Act::Drag { .. } => of(350, 80, 900),
        Act::Type { .. } => of(200, 50, 400),
        Act::Scroll { .. } => of(200, 60, 500),
        Act::Move { .. } => of(120, 50, 250),
        // Its window is already there; what it shows in it comes later.
        Act::Open { .. } => of(700, 200, 2500),
        Act::Focus { .. } => of(300, 80, 700),
    }
}

/// The act the user was asked about, so that their yes is for that one and no other.
struct Asked { act: Act<Point>, question: String }

struct Body {
    brake: Arc<Brake>,
    watch: Arc<hook::Watch>,
    looked_at: Arc<AtomicU64>,
    eyes: capture::Eyes,
    hands: input::Hands,
    probe: Option<element::Probe>,
    /// The last frame given out of each monitor, to know whether there is anything new.
    given: Vec<(u8, Thumb)>,
    views: u64,
    /// The window the task works on: the last one operated or opened.
    target: Option<isize>,
    typed: bool,
    asked: Option<Asked>,
    /// Where the last wait that saw nothing began, so that one asked in slices misses nothing between them.
    waited: Option<(u8, Instant, Thumb)>,
}

impl Body {
    fn new(brake: Arc<Brake>, watch: Arc<hook::Watch>, looked_at: Arc<AtomicU64>) -> Self {
        Self { brake, watch, looked_at, eyes: capture::Eyes::new(), hands: input::Hands::default(), probe: element::Probe::new(), given: Vec::new(), views: 0, target: None, typed: false, asked: None, waited: None }
    }

    /// The slow first times happen now, while the user still reads that the session is open.
    fn warm(&mut self) {
        for monitor in capture::monitors() { let _ = self.eyes.thumb(&monitor); }
        // Reads the Start menu.
        let _ = std::thread::Builder::new().name("desktop-apps".into()).spawn(|| apps::installed("calculadora"));
    }

    fn serve(mut self, requests: mpsc::Receiver<Request>, out: &Out) {
        self.warm();
        while let Ok(Request { id, ask }) = requests.recv() {
            let mut picture = Vec::new();
            let answer = match ask {
                Ask::Look(look) => self.look(&look).map(|frame| {
                    picture = frame.jpeg;
                    Answer::Frame { view: frame.view, foreground: frame.foreground, changed: frame.changed }
                }),
                Ask::Act { act, layout, approved } => Ok(Answer::Outcome(self.act(&act, layout, approved))),
                Ask::WaitChange(ms) => self.wait_change(ms).map(Answer::Yes),
                Ask::Windows => Ok(Answer::Windows(apps::windows(&capture::monitors()))),
                Ask::Monitors => Ok(Answer::Monitors(capture::monitors())),
                Ask::Installed(name) => Ok(Answer::Yes(apps::installed(&name))),
                Ask::Hello(_) | Ask::Hud(_) | Ask::Reviewing(_) | Ask::Arm | Ask::Abandon => continue,
            };
            out.message(&Message::Reply { id, answer }, &picture);
        }
        self.hands.release();
    }

    /// The monitor asked for, else the one where the work is.
    fn monitor(&self, asked: Option<u8>, monitors: &[Monitor]) -> Option<Monitor> {
        let by = |index: u8| monitors.iter().find(|m| m.index == index).copied();
        if asked.is_some() { return asked.and_then(by); }
        let working = apps::foreground(monitors).filter(|w| !risk::forbidden(&w.process, &w.class)).map(|w| w.monitor)
            .or_else(|| self.target.and_then(|hwnd| apps::windows(monitors).into_iter().find(|w| w.hwnd == hwnd)).map(|w| w.monitor));
        working.and_then(by).or_else(|| monitors.iter().find(|m| m.primary).copied()).or_else(|| monitors.first().copied())
    }

    fn look(&mut self, look: &Look) -> Result<Frame, String> {
        apps::desktop_ready()?;
        let monitors = capture::monitors();
        let layout = capture::layout(&monitors);
        // A region belongs to the monitor it is on.
        let asked = look.monitor.or_else(|| look.region.and_then(|r| monitors.iter().find(|m| m.rect.contains(Point { x: r.left, y: r.top })).map(|m| m.index)));
        let monitor = self.monitor(asked, &monitors).ok_or("no hay ningún monitor con ese número")?;
        self.looked_at.store(monitor.index.into(), Ordering::SeqCst);
        let thumb = self.eyes.thumb(&monitor)?;
        let shot = self.eyes.grab(&monitor)?;
        let whole = shot.rect;
        let source = match look.region {
            Some(r) => Rect { left: r.left.max(whole.left), top: r.top.max(whole.top), right: r.right.min(whole.right), bottom: r.bottom.min(whole.bottom) },
            None => whole,
        };
        if source.width() <= 0 || source.height() <= 0 { return Err("esa región está fuera de la pantalla".into()); }
        let (width, height) = crate::geometry::fit(source.width() as u32, source.height() as u32, look.max_width, look.max_height);
        let jpeg = capture::jpeg(shot, source, width, height, look.quality)?;
        let changed = look.region.is_some() || !self.given.iter().any(|(index, given)| *index == monitor.index && !diff::changed(given, &thumb));
        if look.region.is_none() {
            self.given.retain(|(index, _)| *index != monitor.index);
            self.given.push((monitor.index, thumb));
        }
        self.views += 1;
        Ok(Frame { view: View { id: self.views, monitor: monitor.index, source, width, height, layout }, jpeg, foreground: apps::foreground(&monitors), changed })
    }

    fn wait_change(&mut self, ms: u32) -> Result<bool, String> {
        let monitors = capture::monitors();
        let index = self.looked_at.load(Ordering::SeqCst) as u8;
        let monitor = monitors.iter().find(|m| m.index == index).copied().or_else(|| self.monitor(None, &monitors)).ok_or("no hay ningún monitor")?;
        let before = match self.waited.take() {
            Some((index, ended, before)) if index == monitor.index && ended.elapsed() < SLICES => before,
            _ => self.eyes.thumb(&monitor)?,
        };
        let until = Instant::now() + Duration::from_millis(ms.into());
        let begun = self.brake.abandoned();
        while Instant::now() < until && !self.brake.on() && !self.watch.human() && self.brake.abandoned() == begun {
            std::thread::sleep(SAMPLE);
            if diff::changed(&before, &self.eyes.thumb(&monitor)?) { return Ok(true); }
        }
        self.waited = Some((monitor.index, Instant::now(), before));
        Ok(false)
    }

    fn act(&mut self, act: &Act<Point>, layout: u64, approved: bool) -> Outcome {
        let start = Instant::now();
        let mut window = String::new();
        let (status, changed, settled) = self.attempt(act, layout, approved, &mut window)
            .unwrap_or_else(|status| (status, false, true));
        Outcome { status, changed, settled, ms: start.elapsed().as_millis() as u32, window }
    }

    /// What stands in the way before anything is sent, or how it went.
    fn attempt(&mut self, act: &Act<Point>, layout: u64, approved: bool, landed: &mut String) -> Result<(Status, bool, bool), Status> {
        if self.brake.on() { return Err(Status::Stopped); }
        if self.watch.human() { return Err(Status::Human); }
        apps::desktop_ready().map_err(Status::Failed)?;
        let monitors = capture::monitors();
        if capture::layout(&monitors) != layout { return Err(Status::Failed("the monitors changed: look at the new frame first".into())); }
        let keyboard = matches!(act, Act::Type { .. } | Act::Press { .. });
        // The user answered or corrected from Aether's own window: the work goes back to where it was.
        if keyboard || approved { self.back_to_target(&monitors); }

        let scene = self.scene(act, &monitors)?;
        if let Some(w) = &scene.window { *landed = format!("{} · {}", w.process, w.title); }
        match risk::judge(act, &scene) {
            Verdict::Allow => {}
            Verdict::Refuse(why) => return Err(Status::Refused(why)),
            Verdict::Review(question) => {
                // Their yes was for the control that was there then. Another one under the same point is another question.
                let same = self.asked.take().is_some_and(|asked| approved && asked.act == *act && asked.question == question);
                if !same {
                    self.asked = Some(Asked { act: act.clone(), question: question.clone() });
                    return Err(Status::Review(question));
                }
            }
        }
        let at = match act {
            Act::Click { at, .. } | Act::Move { at } => Some(*at),
            Act::Drag { path } => path.last().copied(),
            Act::Scroll { at, .. } => *at,
            _ => None,
        };
        let watched = at.and_then(|p| monitors.iter().find(|m| m.rect.contains(p)).copied())
            .or_else(|| scene.window.as_ref().and_then(|w| monitors.iter().find(|m| m.index == w.monitor).copied()))
            .or_else(|| self.monitor(None, &monitors)).ok_or_else(|| Status::Failed("no monitor".into()))?;
        let before = self.eyes.thumb(&watched).map_err(Status::Failed)?;
        let mut sent = Instant::now();
        self.waited = None;
        self.perform(act, &scene).map_err(|why| self.why(why))?;
        if let (Act::Open { app }, None) = (act, &scene.window) {
            self.appear(app, &monitors);
            sent = Instant::now();
        }
        match act {
            Act::Type { .. } => self.typed = true,
            Act::Click { .. } | Act::Open { .. } | Act::Focus { .. } => self.typed = false,
            // Sent, or on a new line of its own: what is written next is another text.
            Act::Press { chord, .. } if chord.key == Key::Enter => self.typed = false,
            _ => {}
        }
        let (changed, settled) = self.settle(before, sent, act, &watched);
        if !matches!(act, Act::Move { .. }) {
            // What the act left in front is what the task works on, whether it was clicked or just opened.
            if let Some(front) = apps::foreground(&capture::monitors()).filter(|w| !risk::forbidden(&w.process, &w.class)) { self.target = Some(front.hwnd); }
        }
        Ok((Status::Done, changed, settled))
    }

    /// A long act stops between two events when the user takes the mouse or asks to stop.
    fn why(&self, error: String) -> Status {
        if self.brake.on() { Status::Stopped } else if error == "halted" || self.watch.human() { Status::Human } else { Status::Failed(error) }
    }

    fn back_to_target(&mut self, monitors: &[Monitor]) {
        let away = apps::foreground(monitors).is_none_or(|w| risk::forbidden(&w.process, &w.class));
        if let Some(hwnd) = self.target.filter(|_| away) { let _ = apps::focus(hwnd); }
    }

    fn scene(&self, act: &Act<Point>, monitors: &[Monitor]) -> Result<Scene, Status> {
        let at = match act {
            Act::Click { at, .. } | Act::Move { at } | Act::Scroll { at: Some(at), .. } => Some(*at),
            Act::Drag { path } => path.first().copied(),
            _ => None,
        };
        if let Some(at) = at {
            if !monitors.iter().any(|m| m.rect.contains(at)) { return Err(Status::Failed("that point is on no monitor".into())); }
            // Only a click presses what is under it; the rest does not need the name of the control.
            let element = matches!(act, Act::Click { .. }).then(|| self.probe.as_ref().and_then(|p| p.at(at))).flatten();
            return Ok(Scene { window: apps::under(at, monitors), element, typed: self.typed });
        }
        match act {
            Act::Focus { window } => {
                let open = apps::windows(monitors);
                let found = apps::find(window, &open).cloned().ok_or_else(|| Status::Failed(format!("no open window matches «{window}»; try open")))?;
                Ok(Scene { window: Some(found), element: None, typed: false })
            }
            // Not open yet: `launch` refuses by the name of the program it resolves.
            Act::Open { app } => Ok(Scene { window: apps::running(app, &apps::windows(monitors)).cloned(), element: None, typed: false }),
            _ => Ok(Scene { window: apps::foreground(monitors), element: self.probe.as_ref().and_then(|p| p.focused()), typed: self.typed }),
        }
    }

    fn perform(&mut self, act: &Act<Point>, scene: &Scene) -> Result<(), String> {
        let (brake, watch, begun) = (self.brake.clone(), self.watch.clone(), self.brake.abandoned());
        let halt = move || brake.on() || watch.human() || brake.abandoned() != begun;
        match act {
            Act::Click { at, button, count } => self.hands.click(*at, *button, *count, &halt),
            Act::Move { at } => self.hands.moves(*at),
            Act::Drag { path } => self.hands.drag(path, &halt),
            Act::Scroll { at, down, right } => self.hands.scroll(*at, *down, *right, &halt),
            Act::Type { text } => self.hands.text(text, &halt).map(|_| ()),
            Act::Press { chord, times } => self.hands.press(*chord, *times, &halt),
            Act::Open { app } => match &scene.window {
                Some(open) => apps::focus(open.hwnd),
                None => apps::launch(app),
            },
            Act::Focus { .. } => match &scene.window {
                Some(found) => apps::focus(found.hwnd),
                None => Err("no such window".into()),
            },
        }
    }

    /// Waits for the first window of a program that was just started, and brings it to the front: Windows often leaves it behind.
    fn appear(&self, app: &str, before: &[Monitor]) {
        let known: Vec<isize> = apps::windows(before).iter().map(|w| w.hwnd).collect();
        let (until, begun) = (Instant::now() + APPEAR, self.brake.abandoned());
        while Instant::now() < until && !self.brake.on() && !self.watch.human() && self.brake.abandoned() == begun {
            std::thread::sleep(SAMPLE * 2);
            let monitors = capture::monitors();
            let front = apps::foreground(&monitors);
            let open = apps::windows(&monitors);
            if let Some(window) = apps::running(app, &open) {
                if front.is_none_or(|w| w.hwnd != window.hwnd) { let _ = apps::focus(window.hwnd); }
                return;
            }
            // Some programs have a name in the menu that their window does not show.
            if front.is_some_and(|w| !known.contains(&w.hwnd)) { return; }
        }
    }

    /// Whether the screen answered, and whether it was quiet again in time.
    fn settle(&mut self, before: Thumb, sent: Instant, act: &Act<Point>, monitor: &Monitor) -> (bool, bool) {
        let mut settle = Settle::new(before, sent, patience(act));
        let begun = self.brake.abandoned();
        loop {
            // The act is already done: the user's hand or new words only end the wait.
            if self.brake.on() || self.watch.human() || self.brake.abandoned() != begun { return (settle.changed(), false); }
            std::thread::sleep(SAMPLE);
            let Ok(thumb) = self.eyes.thumb(monitor) else { return (settle.changed(), false) };
            match settle.push(Instant::now(), &thumb) {
                Phase::Waiting => {}
                Phase::Settled => return (settle.changed(), true),
                Phase::TimedOut => return (settle.changed(), false),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_and_its_picture_travel_whole() {
        let mut wire = Vec::new();
        let json = serde_json::to_vec(&Message::Reply { id: 7, answer: Ok(Answer::Yes(true)) }).unwrap();
        send(&mut wire, &json, Some(&[1, 2, 3])).unwrap();
        send(&mut wire, &serde_json::to_vec(&Message::Signal(Signal::Kill)).unwrap(), Some(&[])).unwrap();
        let mut from = &wire[..];
        let (first, picture) = message(&mut from).unwrap();
        assert!(matches!(first, Message::Reply { id: 7, answer: Ok(Answer::Yes(true)) }) && picture == [1, 2, 3]);
        assert!(matches!(message(&mut from).unwrap().0, Message::Signal(Signal::Kill)));
        assert!(message(&mut from).is_none(), "the end of the pipe is the end of the session");
    }

    #[test]
    fn a_request_larger_than_a_line_is_not_read() {
        assert!(request(&mut &u32::MAX.to_le_bytes()[..]).is_none());
        assert!(message(&mut &[0xff; 8][..]).is_none());
    }

    #[test]
    fn nothing_is_done_for_a_parent_that_does_not_introduce_itself_or_is_not_trusted() {
        let wire = |ask| { let mut wire = Vec::new(); send(&mut wire, &serde_json::to_vec(&Request { id: 0, ask }).unwrap(), None).unwrap(); wire };
        assert!(introduced(&mut &wire(Ask::Hello(7))[..], |parent| parent == 7));
        assert!(!introduced(&mut &wire(Ask::Hello(8))[..], |parent| parent == 7));
        assert!(!introduced(&mut &wire(Ask::Windows)[..], |_| true));
        assert!(!introduced(&mut &[][..], |_| true));
    }
}
