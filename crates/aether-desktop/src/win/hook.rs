//! The user's own hand: tells it from ours, and hears the hotkeys from any application.
//!
//! The whole system waits for a low-level hook at every move of the mouse, so its thread only decides (`Sense`, a few
//! comparisons) and leaves the news in a queue. Another thread tells them, however long whoever listens may take.
use super::input;
use crate::Signal;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, sync_channel, Sender, SyncSender};
use std::sync::Arc;
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// The mouse moved this far (pixels, in a straight line) within `WINDOW`: that is a hand. A sensor on a glossy table trembles
/// a pixel or two around the same place all day, and must not stop the agent.
const TRAVEL: i64 = 24;
const WINDOW: u64 = 300;
/// How much of one single move counts on each axis, so that it takes three to make a `TRAVEL`. Another program that puts the
/// pointer somewhere else, or a tremble that crosses one of our own jumps, looks like one enormous move.
const STEP: i64 = 8;
/// Once the hand is on the mouse, this much is enough to say that it still is: people slow down to aim.
const NUDGE: i64 = 6;
/// The path is remembered at most this often, which bounds it to `WINDOW / SAMPLE` points at any polling rate.
const SAMPLE: u64 = 15;
/// Without anything from the user for this long, and nothing held, they have let go.
const QUIET: u64 = 900;
/// A modifier held this long is not on its way to a hotkey.
const GRACE: u64 = 400;
/// Esc and Esc again within this time stop the task.
const TWICE: u64 = 1000;
/// A held key repeats, at the slowest setting after one second. Without news for longer, what is noted as held is checked:
/// the release of Win+L happens on the lock screen, where no hook hears it.
const SILENCE: u64 = 1200;
/// How often the thread looks at the time.
const TICK: u32 = 100;
/// The hook is not set again more often than this: over a window with more rights than ours it hears nothing however new it is.
const RENEW: Duration = Duration::from_secs(2);
/// How much later than the last event we heard the last input of the system must be to say that we missed it.
const SLACK: i32 = 500;
/// News waiting for whoever listens. A person does not make this many in a minute.
const QUEUE: usize = 256;

/// Who made an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    /// A finger on a device.
    Hand,
    /// Another program on the user's behalf: the on-screen keyboard, dictation, remote control.
    Program,
    /// `input`.
    Us,
}

impl By {
    /// Only injected events can be ours, and only ours carry the tag.
    fn of(injected: bool, extra: usize, tag: usize) -> Self {
        match injected { false => Self::Hand, true if extra == tag => Self::Us, true => Self::Program }
    }
}

/// A set of key codes.
#[derive(Clone, Default)]
struct Keys([u64; 4]);

impl Keys {
    fn slot(vk: u8) -> (usize, u64) { (usize::from(vk >> 6), 1 << (vk & 63)) }
    fn has(&self, vk: u8) -> bool { let (i, bit) = Self::slot(vk); self.0[i] & bit != 0 }
    fn any(&self, vks: &[u16]) -> bool { vks.iter().any(|&vk| self.has(vk as u8)) }
    fn is_empty(&self) -> bool { self.0 == [0; 4] }
    /// Whether it was not there.
    fn add(&mut self, vk: u8) -> bool { let (i, bit) = Self::slot(vk); let new = self.0[i] & bit == 0; self.0[i] |= bit; new }
    /// Whether it was there.
    fn take(&mut self, vk: u8) -> bool { let (i, bit) = Self::slot(vk); let had = self.0[i] & bit != 0; self.0[i] &= !bit; had }
    fn keep(&mut self, stays: &dyn Fn(u8) -> bool) { for vk in 0..=255 { if self.has(vk) && !stays(vk) { self.take(vk); } } }
}

const CTRL: [u16; 3] = [VK_LCONTROL, VK_RCONTROL, VK_CONTROL];
const ALT: [u16; 3] = [VK_LMENU, VK_RMENU, VK_MENU];
const SHIFT: [u16; 3] = [VK_LSHIFT, VK_RSHIFT, VK_SHIFT];
const WIN: [u16; 2] = [VK_LWIN, VK_RWIN];
const BUTTONS: [u16; 5] = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2];

fn is_modifier(vk: u8) -> bool { [&CTRL[..], &ALT, &SHIFT, &WIN].iter().any(|keys| keys.contains(&u16::from(vk))) }

/// What an event means: the news, and whether the application must not see it.
#[derive(Debug, Default, PartialEq, Eq)]
struct Heard { signals: Vec<Signal>, swallow: bool }

/// Turns events into signals. Times are milliseconds of any steady clock.
///
/// A modifier alone is not yet the user's hand: it may be the start of a hotkey, and a hotkey is an order to us, not a sign
/// that the user wants the mouse. It becomes one when anything else goes with it, or after `GRACE`. Until then `input::Hands`
/// takes care of itself: it sends nothing while the user holds one.
#[derive(Default)]
struct Sense {
    /// What each of them holds. Apart, because a hotkey only counts from the user's own fingers.
    hand: Keys,
    program: Keys,
    /// One bit for each button of the mouse.
    buttons: u8,
    /// The keys of a hotkey the application never saw go down: it must not see them repeat or go up either.
    swallowed: Keys,
    /// `Human` was signalled, and `Released` was not yet.
    active: bool,
    /// The last thing the user did while active, and the last key event of any kind.
    last: u64,
    last_key: u64,
    /// When the modifiers now held went down, until they turn out to be something.
    armed: Option<u64>,
    escape: Option<u64>,
    pointer: Option<(i32, i32)>,
    /// Where the user's own moves alone would have taken the pointer: our jumps are not in it.
    travel: (i64, i64),
    trail: VecDeque<(u64, (i64, i64))>,
    /// `travel` when the mouse last said that the hand is still on it.
    anchor: (i64, i64),
}

fn far(a: (i64, i64), b: (i64, i64), distance: i64) -> bool { (a.0 - b.0).pow(2) + (a.1 - b.1).pow(2) >= distance * distance }

impl Sense {
    /// Whether anybody holds a modifier.
    fn modifiers(&self) -> bool { [&self.hand, &self.program].iter().any(|keys| keys.any(&CTRL) || keys.any(&ALT) || keys.any(&SHIFT) || keys.any(&WIN)) }

    fn touch(&mut self, now: u64, signals: &mut Vec<Signal>) {
        self.last = now;
        self.armed = None;
        self.anchor = self.travel;
        self.trail.clear();
        if !self.active { self.active = true; signals.push(Signal::Human); }
    }

    fn key(&mut self, now: u64, vk: u8, down: bool, by: By, reviewing: bool) -> Heard {
        let mut heard = Heard::default();
        let held = match by { By::Us => return heard, By::Hand => &mut self.hand, By::Program => &mut self.program };
        self.last_key = now;
        if !down {
            held.take(vk);
            heard.swallow = by == By::Hand && self.swallowed.take(vk);
            if !self.modifiers() { self.armed = None; }
            if self.active && !heard.swallow { self.last = now; }
            return heard;
        }
        if by == By::Hand && self.swallowed.has(vk) { heard.swallow = true; return heard; }
        let fresh = held.add(vk);
        if is_modifier(vk) {
            if self.active { self.last = now; } else if fresh { self.armed.get_or_insert(now); }
            return heard;
        }
        let fresh = fresh && by == By::Hand;
        if let Some(signal) = self.hotkey(vk, reviewing).filter(|_| fresh) {
            self.hand.take(vk);
            self.swallowed.add(vk);
            // The modifiers have shown what they were for.
            self.armed = None;
            // Whoever answers Esc and insists wants everything to stop.
            self.escape = (signal == Signal::Deny).then_some(now);
            heard.signals.push(signal);
            heard.swallow = true;
            return heard;
        }
        self.touch(now, &mut heard.signals);
        if fresh {
            let before = self.escape.take();
            if u16::from(vk) == VK_ESCAPE && !self.modifiers() {
                if before.is_some_and(|before| now - before <= TWICE) { heard.signals.push(Signal::Halt); } else { self.escape = Some(now); }
            }
        }
        heard
    }

    fn hotkey(&self, vk: u8, reviewing: bool) -> Option<Signal> {
        let [ctrl, alt, shift, win] = [self.hand.any(&CTRL), self.hand.any(&ALT), self.hand.any(&SHIFT), self.hand.any(&WIN)];
        match (u16::from(vk), ctrl, alt, shift, win) {
            // The emergency brake: one key too many must not make it fail.
            (VK_BACK, true, true, true, _) => Some(Signal::Kill),
            (VK_SPACE, true, false, true, false) => Some(Signal::Talk),
            (VK_RETURN, true, true, false, false) if reviewing => Some(Signal::Approve),
            (VK_ESCAPE, false, false, false, false) if reviewing => Some(Signal::Deny),
            _ => None,
        }
    }

    fn button(&mut self, now: u64, bit: u8, down: bool, by: By) -> Heard {
        let mut heard = Heard::default();
        if by == By::Us { return heard; }
        if down {
            self.buttons |= bit;
            self.escape = None;
            self.touch(now, &mut heard.signals);
        } else {
            self.buttons &= !bit;
            if self.active { self.last = now; }
        }
        heard
    }

    /// Anything that is a hand by itself: the wheel, or input nobody could show us.
    fn other(&mut self, now: u64, by: By) -> Heard {
        let mut heard = Heard::default();
        if by != By::Us { self.touch(now, &mut heard.signals); }
        heard
    }

    /// The pointer is about to be at `at`, moved by `by`.
    fn moved(&mut self, now: u64, at: (i32, i32), by: By) -> Heard {
        let mut heard = Heard::default();
        let before = self.pointer.replace(at);
        let (Some(before), true) = (before, by != By::Us) else { return heard };
        let step = |from: i32, to: i32| (i64::from(to) - i64::from(from)).clamp(-STEP, STEP);
        let start = self.travel;
        self.travel = (start.0 + step(before.0, at.0), start.1 + step(before.1, at.1));
        if self.active {
            if far(self.travel, self.anchor, NUDGE) { self.last = now; self.anchor = self.travel; }
            return heard;
        }
        while self.trail.front().is_some_and(|(then, _)| now - then > WINDOW) { self.trail.pop_front(); }
        if self.trail.back().is_none_or(|(then, _)| now - then >= SAMPLE) { self.trail.push_back((now, start)); }
        if self.trail.iter().any(|(_, from)| far(self.travel, *from, TRAVEL)) { self.touch(now, &mut heard.signals); }
        heard
    }

    /// Time went by. `down` is what the system says of a key now.
    fn tick(&mut self, now: u64, down: &dyn Fn(u8) -> bool) -> Vec<Signal> {
        let mut signals = Vec::new();
        if now - self.last_key >= SILENCE {
            self.swallowed = Keys::default();
            self.hand.keep(down);
            self.program.keep(down);
            if !self.modifiers() { self.armed = None; }
        }
        if self.armed.is_some_and(|since| now - since >= GRACE) { self.touch(now, &mut signals); }
        if self.active && now - self.last >= QUIET {
            if self.buttons != 0 && !BUTTONS.iter().any(|&vk| down(vk as u8)) { self.buttons = 0; }
            if self.buttons == 0 && self.hand.is_empty() && self.program.is_empty() {
                self.active = false;
                self.trail.clear();
                signals.push(Signal::Released);
            }
        }
        signals
    }
}

/// Windows removes a low-level hook that once answered too late, and tells nobody. The system also keeps the time of its last
/// input, whoever hears it: when that one goes on and ours does not, we are deaf. In milliseconds of `GetTickCount`, which
/// starts again every 49 days.
struct Pulse { heard: u32, doubt: Option<u32> }

impl Pulse {
    /// `last` is the time of the last input of the system. One look is not enough: the event may be waiting for this very thread.
    fn deaf(&mut self, last: u32) -> bool {
        let missed = |time: u32| time.wrapping_sub(self.heard) as i32 > SLACK;
        let deaf = self.doubt.is_some_and(missed);
        self.doubt = (!deaf && missed(last)).then_some(last);
        if deaf { self.heard = last; }
        deaf
    }
}

/// What the callbacks work with. It lives on the thread of the hooks, the only one that runs them.
struct Ear {
    sense: Sense,
    pulse: Pulse,
    tag: usize,
    start: Instant,
    reviewing: Arc<AtomicBool>,
    human: Arc<AtomicBool>,
    news: SyncSender<Signal>,
}

thread_local! { static EAR: RefCell<Option<Ear>> = const { RefCell::new(None) }; }

impl Ear {
    fn now(&self) -> u64 { self.start.elapsed().as_millis() as u64 }

    fn tell(&self, signals: Vec<Signal>) {
        self.human.store(self.sense.active, Ordering::SeqCst);
        // Full only when whoever listens has hung for minutes: waiting here would freeze the user's mouse as well.
        for signal in signals { let _ = self.news.try_send(signal); }
    }

    fn with<T>(work: impl FnOnce(&mut Self) -> T) -> Option<T> {
        EAR.try_with(|ear| ear.try_borrow_mut().ok()?.as_mut().map(work)).ok()?
    }

    /// An event reached us. Returns whether to keep it from the application.
    fn hear(injected: bool, extra: usize, mean: impl FnOnce(&mut Sense, u64, By, bool) -> Heard) -> bool {
        Self::with(|ear| {
            // SAFETY: plain query.
            ear.pulse.heard = unsafe { GetTickCount() };
            let now = ear.now();
            let heard = mean(&mut ear.sense, now, By::of(injected, extra, ear.tag), ear.reviewing.load(Ordering::SeqCst));
            ear.tell(heard.signals);
            heard.swallow
        }).unwrap_or(false)
    }

    /// Returns whether input went by without us.
    fn tick() -> bool {
        Self::with(|ear| {
            // SAFETY: plain query.
            let signals = ear.sense.tick(ear.now(), &|vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0);
            ear.tell(signals);
            let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
            // SAFETY: `last` outlives the call and says its own size.
            let deaf = unsafe { GetLastInputInfo(&mut last) } != 0 && ear.pulse.deaf(last.dwTime);
            // Somebody is at the mouse or the keyboard where we cannot see it, a window with more rights than ours or the lock
            // screen, and no hotkey would reach us from there: until it is quiet again, that is the user's hand.
            if deaf { let heard = ear.sense.other(ear.now(), By::Hand); ear.tell(heard.signals); }
            deaf
        }).unwrap_or(false)
    }
}

unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: with this code Windows passes a KBDLLHOOKSTRUCT that lives as long as the call.
        let event = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        // AltGr arrives as itself and as a left Ctrl nobody pressed, with this scan code. Counted, AltGr+Enter would approve.
        let phantom = event.scanCode == 0x21D;
        let swallow = Ear::hear(event.flags & LLKHF_INJECTED != 0, event.dwExtraInfo, |sense, now, by, reviewing| {
            if phantom { return Heard::default(); }
            sense.key(now, event.vkCode as u8, event.flags & LLKHF_UP == 0, by, reviewing)
        });
        if swallow { return 1; }
    }
    // SAFETY: passes on what Windows gave.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

unsafe extern "system" fn on_mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: with this code Windows passes a MSLLHOOKSTRUCT that lives as long as the call.
        let event = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
        Ear::hear(event.flags & LLMHF_INJECTED != 0, event.dwExtraInfo, |sense, now, by, _| {
            // Which of the two extra buttons it is comes in the high half.
            let extra = if event.mouseData >> 16 == 1 { 8 } else { 16 };
            match wparam as u32 {
                WM_MOUSEMOVE => sense.moved(now, (event.pt.x, event.pt.y), by),
                WM_LBUTTONDOWN => sense.button(now, 1, true, by),
                WM_LBUTTONUP => sense.button(now, 1, false, by),
                WM_RBUTTONDOWN => sense.button(now, 2, true, by),
                WM_RBUTTONUP => sense.button(now, 2, false, by),
                WM_MBUTTONDOWN => sense.button(now, 4, true, by),
                WM_MBUTTONUP => sense.button(now, 4, false, by),
                WM_XBUTTONDOWN => sense.button(now, extra, true, by),
                WM_XBUTTONUP => sense.button(now, extra, false, by),
                WM_MOUSEWHEEL | WM_MOUSEHWHEEL => sense.other(now, by),
                _ => Heard::default(),
            }
        });
    }
    // SAFETY: passes on what Windows gave.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

struct Hook(HHOOK);

impl Hook {
    fn set(kind: WINDOWS_HOOK_ID, callback: HOOKPROC) -> Result<Self, String> {
        // SAFETY: the callback is a function of this module, which stays loaded for as long as the process.
        let hook = unsafe { SetWindowsHookExW(kind, callback, GetModuleHandleW(std::ptr::null()), 0) };
        if hook.is_null() { Err(format!("No se puede vigilar el ratón y el teclado del usuario: {}", std::io::Error::last_os_error())) } else { Ok(Self(hook)) }
    }
    fn both() -> Result<[Self; 2], String> { Ok([Self::set(WH_MOUSE_LL, Some(on_mouse))?, Self::set(WH_KEYBOARD_LL, Some(on_key))?]) }
}

impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: the handle is ours. It fails when Windows had already removed the hook.
        unsafe { UnhookWindowsHookEx(self.0) };
    }
}

struct Timer(usize);

impl Drop for Timer {
    fn drop(&mut self) {
        // SAFETY: the timer belongs to this thread.
        unsafe { KillTimer(std::ptr::null_mut(), self.0) };
    }
}

/// The thread of the hooks: Windows calls them from inside `GetMessageW`.
fn listen(ear: Ear, ready: &Sender<Result<u32, String>>) {
    let (human, news) = (ear.human.clone(), ear.news.clone());
    let mut message = MSG::default();
    // SAFETY: plain calls about this thread. The first look at the queue creates it, so that whoever stops us can post to it.
    // A busy processor must not make the hook late: Windows would remove it, and the user's mouse would stutter until then.
    let thread = unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
        GetCurrentThreadId()
    };
    EAR.set(Some(ear));
    // SAFETY: a timer of this thread, without a window.
    let timer = Timer(unsafe { SetTimer(std::ptr::null_mut(), 0, TICK, None) });
    let mut hooks = match Hook::both() {
        Ok(hooks) if timer.0 != 0 => hooks,
        Ok(_) => { let _ = ready.send(Err("No se puede vigilar el ratón y el teclado del usuario: falta el reloj.".into())); return; }
        Err(e) => { let _ = ready.send(Err(e)); return; }
    };
    let mut set = Instant::now();
    if ready.send(Ok(thread)).is_err() { return; }
    loop {
        // SAFETY: `message` outlives the call.
        let got = unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) };
        if got == 0 { return; }
        let mut watching = got > 0;
        if watching && message.message == WM_TIMER && Ear::tick() && set.elapsed() >= RENEW {
            set = Instant::now();
            // The new ones are in place before the old ones go.
            match Hook::both() { Ok(new) => hooks = new, Err(_) => watching = false }
        }
        if !watching { break; }
    }
    // Nobody hears the user any more: nothing may be operated without their brake.
    drop(hooks);
    human.store(true, Ordering::SeqCst);
    let _ = news.try_send(Signal::Kill);
}

/// Low-level hooks on a thread of their own, for as long as this lives.
pub struct Watch { human: Arc<AtomicBool>, id: u32, thread: Option<JoinHandle<()>> }

impl Watch {
    /// `reviewing` says whether a question waits: only then are Ctrl+Alt+Enter and a single Esc answers, and kept from the
    /// application. Fails when the hooks cannot be installed: without them nothing may be operated.
    pub fn start(tag: usize, reviewing: Arc<AtomicBool>, signal: Box<dyn Fn(Signal) + Send>) -> Result<Self, String> {
        let failed = |e: std::io::Error| format!("No se puede vigilar el ratón y el teclado del usuario: {e}");
        let (news, told) = sync_channel(QUEUE);
        // Ends by itself when the other thread does. Nobody waits for it: it may be inside a `signal` that takes long.
        Builder::new().name("user-news".into()).spawn(move || {
            for heard in told {
                if matches!(heard, Signal::Kill | Signal::Talk | Signal::Approve) { input::cover(tag); }
                signal(heard);
            }
        }).map_err(failed)?;
        let human = Arc::new(AtomicBool::new(false));
        // SAFETY: plain query.
        let pulse = Pulse { heard: unsafe { GetTickCount() }, doubt: None };
        let ear = Ear { sense: Sense::default(), pulse, tag, start: Instant::now(), reviewing, human: human.clone(), news };
        let (ready, answer) = channel();
        let thread = Builder::new().name("user-hand".into()).spawn(move || listen(ear, &ready)).map_err(failed)?;
        match answer.recv() {
            Ok(Ok(id)) => Ok(Self { human, id, thread: Some(thread) }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("No se puede vigilar el ratón y el teclado del usuario.".into()),
        }
    }

    /// Whether the user's hand is on the mouse or the keyboard now: from `Human` to `Released`, and for good once the hooks are
    /// lost. The keys of a hotkey do not count, though they may still be down.
    pub fn human(&self) -> bool { self.human.load(Ordering::SeqCst) }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: the thread made its queue before it gave its number. It fails when the thread has already ended.
        unsafe { PostThreadMessageW(self.id, WM_QUIT, 0, 0) };
        if let Some(thread) = self.thread.take() { let _ = thread.join(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Signal::*;

    const ENTER: u16 = VK_RETURN;
    const ESC: u16 = VK_ESCAPE;
    const A: u16 = 0x41;

    /// A session of events with its own clock.
    #[derive(Default)]
    struct Play {
        sense: Sense,
        now: u64,
        reviewing: bool,
        by: Option<By>,
        /// What the system says is down.
        down: Vec<u16>,
        heard: Vec<Signal>,
        /// What the application got.
        seen: Vec<(u16, bool)>,
    }

    impl Play {
        fn new() -> Self { Self { now: 10_000, ..Default::default() } }
        fn by(mut self, by: By) -> Self { self.by = Some(by); self }
        fn reviewing(mut self) -> Self { self.reviewing = true; self }
        fn who(&self) -> By { self.by.unwrap_or(By::Hand) }
        fn key(&mut self, vk: u16, down: bool) -> &mut Self {
            let heard = self.sense.key(self.now, vk as u8, down, self.who(), self.reviewing);
            if !heard.swallow {
                self.seen.push((vk, down));
                self.down.retain(|&held| held != vk);
                if down { self.down.push(vk); }
            }
            self.heard.extend(heard.signals);
            self
        }
        fn press(&mut self, vk: u16) -> &mut Self { self.key(vk, true).key(vk, false) }
        /// Down in the order given, up in the same one: the worst for a stuck key.
        fn chord(&mut self, vks: &[u16]) -> &mut Self {
            for &vk in vks { self.key(vk, true).wait(30); }
            for &vk in vks { self.key(vk, false).wait(10); }
            self
        }
        fn button(&mut self, down: bool) -> &mut Self { let heard = self.sense.button(self.now, 1, down, self.who()); self.heard.extend(heard.signals); self }
        fn wheel(&mut self) -> &mut Self { let heard = self.sense.other(self.now, self.who()); self.heard.extend(heard.signals); self }
        fn at(&mut self, x: i32, y: i32) -> &mut Self { let heard = self.sense.moved(self.now, (x, y), self.who()); self.heard.extend(heard.signals); self }
        /// Time goes by with a tick every 100 ms, as in the real thread.
        fn wait(&mut self, ms: u64) -> &mut Self {
            let end = self.now + ms;
            while self.now < end {
                let next = ((self.now / 100 + 1) * 100).min(end);
                self.now = next;
                if next.is_multiple_of(100) { let heard = self.sense.tick(next, &|vk| self.down.contains(&u16::from(vk))); self.heard.extend(heard); }
            }
            self
        }
        fn take(&mut self) -> Vec<Signal> { std::mem::take(&mut self.heard) }
    }

    #[test]
    fn a_click_a_key_and_the_wheel_are_the_user_at_once_and_only_once() {
        for start in [|p: &mut Play| { p.button(true).button(false); }, |p: &mut Play| { p.press(A); }, |p: &mut Play| { p.wheel(); }] {
            let mut p = Play::new();
            start(&mut p);
            assert_eq!(p.take(), [Human]);
            assert!(p.sense.active);
            start(p.wait(300));
            assert_eq!(p.take(), []);
            assert_eq!(p.wait(850).take(), []);
            assert_eq!(p.wait(200).take(), [Released]);
            assert!(!p.sense.active);
            start(&mut p);
            assert_eq!(p.take(), [Human], "and again the next time");
        }
    }

    #[test]
    fn a_trembling_sensor_never_stops_the_agent() {
        let mut p = Play::new();
        for i in 0..20_000 {
            let (dx, dy) = [(0, 0), (1, 0), (2, 1), (-1, 2), (0, -2), (-2, 0)][i % 6];
            p.at(500 + dx, 500 + dy).wait(1);
        }
        assert_eq!(p.take(), []);
        // Nor one that creeps: a pixel every 20 ms is 15 in the window.
        for i in 0..500 { p.at(500 + i, 500).wait(20); }
        assert_eq!(p.take(), []);
    }

    #[test]
    fn a_trembling_sensor_does_not_keep_the_agent_waiting_either() {
        let mut p = Play::new();
        p.at(500, 500).button(true).button(false);
        for i in 0..1000 { p.at(500 + i % 3, 500).wait(1); }
        assert_eq!(p.take(), [Human, Released]);
    }

    #[test]
    fn a_clear_movement_is_the_user_in_any_direction() {
        for (dx, dy) in [(3, 0), (-3, 0), (0, 3), (2, -2), (-2, -2), (40, 0), (-200, 90)] {
            let mut p = Play::new();
            p.at(0, 0);
            let mut moves = 0;
            while p.heard.is_empty() && moves < 50 { moves += 1; p.wait(8).at(dx * moves, dy * moves); }
            assert_eq!(p.take(), [Human], "({dx}, {dy})");
            let length = f64::from(moves * dx).hypot(f64::from(moves * dy));
            assert!(moves >= 3 && length >= 24.0 && moves <= 12, "({dx}, {dy}) after {moves} moves, {length} px");
        }
    }

    #[test]
    fn a_movement_counts_by_its_last_300_ms() {
        let mut p = Play::new();
        // 23 pixels, a rest, and 23 more.
        for i in 0..=23 { p.at(i, 0).wait(5); }
        p.wait(400);
        for i in 23..=46 { p.at(i, 0).wait(5); }
        assert_eq!(p.take(), []);
        // The same 46 in one go.
        p.wait(400);
        for i in 46..=92 { p.at(i, 0).wait(5); }
        assert_eq!(p.take(), [Human]);
    }

    #[test]
    fn a_hand_that_slows_down_to_aim_still_has_the_mouse() {
        let mut p = Play::new();
        for i in 0..10 { p.at(i * 10, 0).wait(8); }
        // A pixel every 100 ms, far too slow to have started with.
        for i in 0..50 { p.at(100 + i, 0).wait(100); }
        assert_eq!(p.take(), [Human]);
        assert_eq!(p.wait(1000).take(), [Released]);
    }

    #[test]
    fn our_own_events_are_never_the_user() {
        let mut p = Play::new().by(By::Us).reviewing();
        p.at(0, 0).at(900, 900).button(true).at(100, 100).button(false).wheel().press(A);
        p.chord(&[VK_LCONTROL, VK_LMENU, ENTER]).chord(&[VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_BACK]).press(ESC).press(ESC);
        assert_eq!(p.wait(2000).take(), []);
        assert!(!p.sense.active);
    }

    #[test]
    fn a_tremble_between_our_own_jumps_is_not_a_movement() {
        let mut p = Play::new();
        p.at(500, 500);
        for i in 0..200 {
            p.by = Some(By::Us);
            let x = if i % 2 == 0 { 1500 } else { 200 };
            p.at(x, 300);
            p.by = Some(By::Hand);
            // One of them was already on its way when we jumped, and still speaks of the old place.
            p.at(if i % 2 == 0 { 201 } else { 1501 }, 300).at(x + 1, 300).at(x, 300).wait(20);
        }
        assert_eq!(p.take(), []);
    }

    #[test]
    fn a_hand_is_noticed_while_we_drag() {
        let mut p = Play::new();
        p.at(0, 0);
        let mut x = 0;
        for i in 1..=10 {
            p.by = Some(By::Us);
            x = i * 40;
            p.at(x, 0);
            p.by = Some(By::Hand);
            p.at(x, 5).wait(10);
        }
        assert!(x > 0);
        assert_eq!(p.take(), [Human]);
    }

    #[test]
    fn another_program_that_puts_the_pointer_elsewhere_is_not_a_hand() {
        let mut p = Play::new().by(By::Program);
        p.at(0, 0).wait(50).at(1500, 900).wait(50);
        p.by = Some(By::Hand);
        p.at(1501, 900).at(1500, 900);
        assert_eq!(p.take(), []);
    }

    #[test]
    fn what_another_program_injects_counts_as_the_user() {
        let mut p = Play::new().by(By::Program);
        assert_eq!(p.press(A).take(), [Human]);
        assert_eq!(p.wait(1000).take(), [Released]);
        assert_eq!(p.button(true).button(false).take(), [Human]);
        assert_eq!(p.wait(1000).take(), [Released]);
        for i in 0..10 { p.at(i * 10, 0).wait(8); }
        assert_eq!(p.take(), [Human]);
    }

    #[test]
    fn only_the_users_own_fingers_make_a_hotkey() {
        let mut p = Play::new().by(By::Program).reviewing();
        p.chord(&[VK_LCONTROL, VK_LMENU, ENTER]).chord(&[VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_BACK]).chord(&[VK_LCONTROL, VK_LSHIFT, VK_SPACE]).press(ESC);
        p.reviewing = false;
        p.press(ESC).press(ESC);
        assert_eq!(p.take(), [Human]);
        // Nor half and half.
        let mut p = Play::new().by(By::Program).reviewing();
        p.key(VK_LCONTROL, true).key(VK_LMENU, true);
        p.by = Some(By::Hand);
        assert_eq!(p.press(ENTER).take(), [Human]);
    }

    #[test]
    fn hotkeys_work_with_either_side_in_any_order_and_never_reach_the_application() {
        for ctrl in [VK_LCONTROL, VK_RCONTROL] {
            for alt in [VK_LMENU, VK_RMENU] {
                for shift in [VK_LSHIFT, VK_RSHIFT] {
                    for keys in [[ctrl, alt, shift], [shift, alt, ctrl], [alt, ctrl, shift], [alt, shift, ctrl]] {
                        let mut p = Play::new();
                        p.chord(&[&keys[..], &[VK_BACK]].concat());
                        assert_eq!(p.take(), [Kill], "{keys:?}");
                        assert!(p.seen.iter().all(|(vk, _)| *vk != VK_BACK));
                        assert!(p.down.is_empty(), "every modifier the application saw go down went up");
                    }
                }
                for keys in [[ctrl, alt], [alt, ctrl]] {
                    let mut p = Play::new().reviewing();
                    p.chord(&[&keys[..], &[ENTER]].concat());
                    assert_eq!((p.take(), p.down.len()), (vec![Approve], 0));
                    assert!(p.seen.iter().all(|(vk, _)| *vk != ENTER));
                }
            }
            let mut p = Play::new();
            p.chord(&[ctrl, VK_RSHIFT, VK_SPACE]);
            assert_eq!((p.take(), p.down.len()), (vec![Talk], 0));
            assert!(p.seen.iter().all(|(vk, _)| *vk != VK_SPACE));
        }
    }

    #[test]
    fn a_hotkey_is_not_the_users_hand_however_long_its_modifiers_stay_down() {
        let mut p = Play::new().reviewing();
        p.key(VK_LCONTROL, true).key(VK_LMENU, true).key(ENTER, true);
        assert_eq!(p.take(), [Approve]);
        assert_eq!(p.key(ENTER, false).wait(3000).take(), []);
        p.key(VK_LMENU, false).key(VK_LCONTROL, false);
        assert_eq!(p.wait(2000).take(), []);
    }

    #[test]
    fn a_modifier_alone_is_the_user_only_when_it_becomes_something_else() {
        let mut p = Play::new();
        assert_eq!(p.press(VK_LSHIFT).wait(2000).take(), [], "a tap");
        assert_eq!(p.key(VK_LCONTROL, true).wait(300).take(), []);
        assert_eq!(p.key(0x43, true).take(), [Human], "Ctrl+C");
        p.key(0x43, false).key(VK_LCONTROL, false).wait(1100);
        assert_eq!(p.take(), [Released]);
        assert_eq!(p.key(VK_LCONTROL, true).button(true).take(), [Human], "Ctrl+click");
        p.button(false).key(VK_LCONTROL, false).wait(1100).take();
        assert_eq!(p.key(VK_LSHIFT, true).wait(600).take(), [Human], "held for something");
        assert_eq!(p.wait(5000).take(), []);
        assert_eq!(p.key(VK_LSHIFT, false).wait(1100).take(), [Released]);
    }

    #[test]
    fn hotkeys_with_other_modifiers_or_out_of_place_are_ordinary_keys() {
        for (reviewing, keys) in [
            (false, vec![VK_LCONTROL, VK_LMENU, ENTER]), (true, vec![VK_LCONTROL, ENTER]), (true, vec![VK_LCONTROL, VK_LMENU, VK_LSHIFT, ENTER]),
            (true, vec![VK_LSHIFT, ESC]), (true, vec![VK_LCONTROL, VK_LSHIFT, ESC]), (false, vec![VK_LCONTROL, VK_LMENU, VK_BACK]),
            (false, vec![VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_SPACE]), (false, vec![VK_LCONTROL, VK_SPACE]), (true, vec![ENTER]),
        ] {
            let mut p = Play { reviewing, ..Play::new() };
            assert_eq!(p.chord(&keys).take(), [Human], "{keys:?}");
            assert_eq!(p.seen.len(), 2 * keys.len(), "the application saw all of it");
        }
        // The emergency brake forgives one key too many.
        assert_eq!(Play::new().chord(&[VK_LWIN, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_BACK]).take(), [Kill]);
    }

    #[test]
    fn a_held_hotkey_is_said_once_and_its_repeats_never_reach_the_application() {
        let mut p = Play::new().reviewing();
        p.key(VK_LCONTROL, true).key(VK_LMENU, true).key(ENTER, true);
        // The question is gone, and the finger is still there.
        p.reviewing = false;
        for _ in 0..30 { p.wait(33).key(ENTER, true); }
        p.key(ENTER, false).key(VK_LMENU, false).key(VK_LCONTROL, false);
        assert_eq!(p.take(), [Approve]);
        assert!(p.seen.iter().all(|(vk, _)| *vk != ENTER));
        assert_eq!(p.press(ENTER).take(), [Human], "the next one is an ordinary key again");
        assert!(p.seen.contains(&(ENTER, true)));
    }

    #[test]
    fn a_key_already_held_does_not_become_a_hotkey() {
        let mut p = Play::new();
        p.key(VK_SPACE, true).key(VK_LCONTROL, true).key(VK_LSHIFT, true).key(VK_SPACE, true);
        assert_eq!(p.take(), [Human]);
    }

    #[test]
    fn escape_twice_stops_and_the_application_still_gets_both() {
        let mut p = Play::new();
        assert_eq!(p.press(ESC).take(), [Human]);
        assert_eq!(p.wait(700).press(ESC).take(), [Halt]);
        assert_eq!(p.seen, [(ESC, true), (ESC, false), (ESC, true), (ESC, false)]);
        assert_eq!(p.press(ESC).take(), [], "a third is the first of another pair");
        assert_eq!(p.press(ESC).take(), [Halt]);
    }

    #[test]
    fn escape_twice_must_be_quick_deliberate_and_uninterrupted() {
        let mut p = Play::new();
        p.press(ESC).wait(1100).press(ESC);
        assert!(!p.take().contains(&Halt), "too slow");
        let mut p = Play::new();
        p.key(ESC, true);
        for _ in 0..60 { p.wait(33).key(ESC, true); }
        assert_eq!(p.take(), [Human], "held down is one");
        let mut p = Play::new();
        p.press(ESC).press(A).press(ESC).button(true).button(false).press(ESC);
        assert_eq!(p.take(), [Human], "something else in between");
        let mut p = Play::new();
        p.press(ESC).chord(&[VK_LCONTROL, ESC]);
        assert_eq!(p.take(), [Human], "that opens the Start menu");
    }

    #[test]
    fn escape_answers_a_question_and_insisting_stops_everything() {
        let mut p = Play::new().reviewing();
        assert_eq!(p.press(ESC).take(), [Deny]);
        assert_eq!(p.seen, []);
        assert!(!p.sense.active);
        p.reviewing = false;
        assert_eq!(p.wait(400).press(ESC).take(), [Human, Halt]);
    }

    #[test]
    fn a_key_held_for_ten_seconds_is_the_user_all_along() {
        // Repeating, and silent because another key took over the repeat.
        for repeats in [true, false] {
            let mut p = Play::new();
            p.key(A, true).wait(500);
            for _ in 0..288 { p.wait(33); if repeats { p.key(A, true); } }
            assert_eq!(p.take(), [Human]);
            assert!(p.sense.active);
            p.key(A, false);
            assert_eq!(p.wait(800).take(), []);
            assert_eq!(p.wait(200).take(), [Released]);
        }
    }

    #[test]
    fn a_button_held_still_is_the_user_until_it_goes_up() {
        let mut p = Play::new();
        p.down = vec![VK_LBUTTON];
        assert_eq!(p.button(true).wait(5000).take(), [Human]);
        p.down.clear();
        assert_eq!(p.button(false).wait(1000).take(), [Released]);
    }

    #[test]
    fn a_release_nobody_heard_does_not_hold_the_agent_for_ever() {
        // Win+L: both go up on the lock screen.
        let mut p = Play::new();
        p.key(VK_LWIN, true).key(0x4C, true).button(true);
        p.down.clear();
        assert_eq!(p.wait(2000).take(), [Human, Released]);
        assert!(!p.sense.active);
        // The end of a hotkey, too: the key must work again, and the modifiers must not count.
        let mut p = Play::new();
        p.key(VK_LCONTROL, true).key(VK_LSHIFT, true).key(VK_SPACE, true);
        p.down.clear();
        assert_eq!(p.wait(2000).take(), [Talk]);
        assert!(!p.sense.active);
        p.press(VK_SPACE);
        assert_eq!((p.take(), p.seen.last()), (vec![Human], Some(&(VK_SPACE, false))));
    }

    #[test]
    fn only_an_injected_event_with_our_tag_is_ours() {
        assert_eq!(By::of(true, 7, 7), By::Us);
        assert_eq!(By::of(true, 0, 7), By::Program);
        assert_eq!(By::of(false, 0, 7), By::Hand);
        assert_eq!(By::of(false, 7, 7), By::Hand, "a device cannot be ours");
    }

    #[test]
    fn a_hook_is_deaf_when_the_system_goes_on_without_it() {
        for start in [5_000, u32::MAX - 100] {
            let at = |ms: u32| start.wrapping_add(ms);
            let mut pulse = Pulse { heard: at(0), doubt: None };
            assert!(!pulse.deaf(at(0)) && !pulse.deaf(at(300)), "the clocks differ a little");
            // After a long rest: the event is counted by the system and still on its way to us.
            assert!(!pulse.deaf(at(9_000)));
            pulse.heard = at(9_010);
            assert!(!pulse.deaf(at(9_000)) && !pulse.deaf(at(9_050)));
            // Nothing reached us this time.
            assert!(!pulse.deaf(at(20_000)));
            assert!(pulse.deaf(at(20_080)));
            assert!(!pulse.deaf(at(20_080)) && !pulse.deaf(at(20_080)), "said once");
            assert!(!pulse.deaf(at(21_000)) && pulse.deaf(at(21_000)), "and again if it goes on");
        }
    }

    #[test]
    fn input_nobody_could_show_us_is_the_user() {
        let mut p = Play::new();
        assert_eq!(p.wheel().take(), [Human]);
        assert_eq!(p.wait(1000).take(), [Released]);
    }

    // The tests below install the hooks and send real input to a window of their own. Hands off meanwhile, and one at a time:
    //     cargo test --lib live_ -- --ignored --test-threads=1
    // The one with the hotkeys is for a person: nothing can press a physical key but a finger.
    //     cargo test --lib by_hand_ -- --ignored --nocapture

    use crate::win::input::board;
    use crate::Button;
    use std::sync::Mutex;

    fn watch(tag: usize) -> (Watch, Arc<Mutex<Vec<Signal>>>, Arc<AtomicBool>) {
        let (heard, reviewing) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicBool::new(false)));
        let list = heard.clone();
        let watch = Watch::start(tag, reviewing.clone(), Box::new(move |signal| list.lock().unwrap().push(signal))).unwrap();
        (watch, heard, reviewing)
    }

    #[test]
    #[ignore = "installs the hooks, moves the real mouse and types"]
    fn live_the_hook_knows_our_hands_from_any_others() {
        let rect = board::middle();
        let board = board::Board::open(rect, true);
        let mut hands = input::Hands::default();
        board.front(&mut hands);
        let act = |hands: &mut input::Hands| {
            let at = |dx, dy| crate::Point { x: rect.left + dx, y: rect.top + dy };
            hands.click(at(300, 200), Button::Left, 1, &|| false).unwrap();
            hands.drag(&[at(20, 20), at(400, 300)], &|| false).unwrap();
            hands.text("ñandú 🐧", &|| false).unwrap();
            hands.scroll(None, 2, 0, &|| false).unwrap();
        };
        let (watch, heard, _) = watch(input::tag());
        act(&mut hands);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(*heard.lock().unwrap(), [], "or somebody touched the mouse");
        assert!(!watch.human());
        drop(watch);
        // To a watch that expects another tag, the very same events are another program's.
        let (watch, heard, _) = self::watch(input::tag() + 1);
        act(&mut hands);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(*heard.lock().unwrap(), [Human]);
        assert!(watch.human());
        std::thread::sleep(Duration::from_millis(1200));
        assert_eq!(*heard.lock().unwrap(), [Human, Released]);
        assert!(!watch.human());
    }

    #[test]
    #[ignore = "installs the hooks"]
    fn live_the_hooks_come_and_go_without_waiting() {
        for _ in 0..5 {
            let started = Instant::now();
            let (watch, ..) = watch(input::tag());
            std::thread::sleep(Duration::from_millis(250));
            drop(watch);
            assert!(started.elapsed() < Duration::from_secs(2));
        }
    }

    #[test]
    #[ignore = "a person presses the hotkeys during thirty seconds"]
    fn by_hand_say_what_the_user_does() {
        let (watch, heard, reviewing) = watch(input::tag());
        for second in 0..30 {
            // Every other ten seconds a question waits.
            reviewing.store(second / 10 == 1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_secs(1));
            println!("{second:2} s, question: {}, hand: {}, {:?}", second / 10 == 1, watch.human(), std::mem::take(&mut *heard.lock().unwrap()));
        }
    }
}
