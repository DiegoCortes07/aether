//! The hands: mouse and keyboard through `SendInput`, every event tagged as ours.
//!
//! Whatever goes down comes up again: events that belong together travel in one call, so nothing can get between them, and
//! what stays down between two calls is noted in `Hands` until it is up.
use crate::{Button, Chord, Key, Point, Rect};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::OnceLock;
use std::time::Duration;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowThreadProcessId, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_SWAPBUTTON,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WHEEL_DELTA,
};

/// Between the two moves that make an arrival. Together they would be merged into one, and a menu that opens on hover wants
/// to see the pointer move inside it, not just appear.
const NUDGE: u64 = 3;
/// Between two characters. The Notepad of Windows 11 loses and swaps characters when many arrive in one call (3 of 10 texts
/// came out exact; one call per character with 15 ms between them, 30 of 30). Below 15 ms nobody has measured it: this is
/// the number to raise if a text ever arrives damaged.
const PACE: u64 = 5;
/// After Enter and Tab, which are real keys and often move the caret somewhere else.
const KEY_PACE: u64 = 20;
/// Between two presses of the same chord, and between two notches of the wheel.
const REPEAT: u64 = 12;
/// After the button goes down and before it comes up in a drag: the source has to notice the grip, and the target the visit.
const GRIP: u64 = 40;
/// Between two moves of a drag.
const DRAG_STEP: u64 = 10;
/// How long an act waits for the user to let go of a key. An approval is itself a hotkey, so the act it allows starts with
/// Ctrl and Alt still down.
const PATIENCE: u64 = 600;
/// The longest sleep without looking at the halt.
const SLICE: u64 = 10;
/// The error of an act that was told to stop.
const HALTED: &str = "halted";
/// A key code no keyboard has and no application uses.
const UNASSIGNED: u16 = 0xE8;

/// What our own events carry in `dwExtraInfo`, so that the hook can tell them from the user's.
pub fn tag() -> usize {
    static TAG: OnceLock<usize> = OnceLock::new();
    // 31 bits: it survives any narrower or signed field on the way, and is never one of the marks Windows itself puts on the
    // events of a pen or a finger (0xFF5157xx).
    *TAG.get_or_init(|| (RandomState::new().build_hasher().finish() as usize & 0x7FFF_FFFF).max(1))
}

/// Looked at between any two events of a long act; true stops it there.
pub type Halt<'a> = &'a dyn Fn() -> bool;

/// One event as `SendInput` takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    /// In 65536ths of the virtual desktop.
    Move(i32, i32),
    /// The physical button, whatever the user swapped.
    Button { button: Button, up: bool },
    Wheel { amount: i32, sideways: bool },
    Key { vk: u16, scan: u16, extended: bool, up: bool },
    /// One UTF-16 unit of a character, sent as text and not as a key.
    Unit { unit: u16, up: bool },
}

impl Event {
    /// The event that undoes this one, when it leaves something down.
    fn lifted(self) -> Option<Self> {
        match self {
            Self::Button { button, up: false } => Some(Self::Button { button, up: true }),
            Self::Key { vk, scan, extended, up: false } => Some(Self::Key { vk, scan, extended, up: true }),
            _ => None,
        }
    }
}

/// The key that writes a character in the keyboard layout of the window in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cap {
    vk: u16,
    shift: bool,
    altgr: bool,
    /// Writes nothing until the next key: an accent waiting for its vowel.
    dead: bool,
}

/// What the hands need from the system. The tests put a recorder in its place: no test may move the user's mouse.
trait Port {
    fn send(&self, events: &[Event]) -> Result<(), String>;
    fn cursor(&self) -> Option<Point>;
    /// The virtual desktop: every monitor.
    fn desktop(&self) -> Rect;
    fn is_down(&self, vk: u16) -> bool;
    fn swapped(&self) -> bool;
    fn cap(&self, c: char) -> Option<Cap>;
    fn scan(&self, vk: u16) -> u16;
    fn rest(&self, ms: u64);
}

struct System;

impl System {
    /// The layout the window in front reads the keys with, which need not be ours.
    fn layout(&self) -> HKL {
        // SAFETY: plain queries; without a window in front the thread is 0, which means our own layout.
        unsafe { GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), std::ptr::null_mut())) }
    }
}

impl Port for System {
    fn send(&self, events: &[Event]) -> Result<(), String> { send(events, tag()) }
    fn cursor(&self) -> Option<Point> {
        let mut at = POINT::default();
        // SAFETY: `at` outlives the call.
        (unsafe { GetCursorPos(&mut at) } != 0).then_some(Point { x: at.x, y: at.y })
    }
    fn desktop(&self) -> Rect {
        // SAFETY: plain queries.
        let [left, top, width, height] = [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN].map(|n| unsafe { GetSystemMetrics(n) });
        Rect { left, top, right: left + width, bottom: top + height }
    }
    fn is_down(&self, vk: u16) -> bool {
        // SAFETY: plain query.
        unsafe { GetAsyncKeyState(i32::from(vk)) < 0 }
    }
    fn swapped(&self) -> bool {
        // SAFETY: plain query.
        unsafe { GetSystemMetrics(SM_SWAPBUTTON) != 0 }
    }
    fn cap(&self, c: char) -> Option<Cap> {
        let unit = u16::try_from(u32::from(c)).ok()?;
        let layout = self.layout();
        // SAFETY: plain query.
        let found = unsafe { VkKeyScanExW(unit, layout) };
        let (vk, state) = ((found & 0xFF) as u16, found >> 8 & 0xFF);
        // Shift is 1, Ctrl 2 and Alt 4; Ctrl and Alt together are AltGr. Any other state, or -1, is no key a chord can use.
        let (shift, altgr) = match state { 0 => (false, false), 1 => (true, false), 6 => (false, true), 7 => (true, true), _ => return None };
        let mut keys = [0u8; 256];
        for (on, vk) in [(shift, VK_SHIFT), (altgr, VK_CONTROL), (altgr, VK_MENU)] {
            if on { keys[usize::from(vk)] = 0x80; }
        }
        let mut text = [0u16; 8];
        // SAFETY: the buffers outlive the call and have the sizes it is told. Flag 4 leaves the accents the user has pending alone.
        let written = unsafe { ToUnicodeEx(u32::from(vk), u32::from(self.scan(vk)), keys.as_ptr(), text.as_mut_ptr(), text.len() as i32, 4, layout) };
        Some(Cap { vk, shift, altgr, dead: written < 0 })
    }
    fn scan(&self, vk: u16) -> u16 {
        // SAFETY: plain query. The high byte only repeats that the key is extended.
        (unsafe { MapVirtualKeyExW(u32::from(vk), MAPVK_VK_TO_VSC_EX, self.layout()) } & 0xFF) as u16
    }
    fn rest(&self, ms: u64) { std::thread::sleep(Duration::from_millis(ms)); }
}

fn send(events: &[Event], tag: usize) -> Result<(), String> {
    let inputs: Vec<INPUT> = events.iter().map(|event| input(*event, tag)).collect();
    // SAFETY: the pointer, the count and the size describe the same vector, which outlives the call.
    let sent = unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32) };
    if sent as usize == inputs.len() { return Ok(()); }
    Err(format!("Windows no aceptó la entrada: {}", std::io::Error::last_os_error()))
}

fn input(event: Event, tag: usize) -> INPUT {
    let mouse = |dx, dy, data, flags| INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, mouseData: data, dwFlags: flags, time: 0, dwExtraInfo: tag } } };
    let key = |vk, scan, flags, up| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags | if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: tag } } };
    match event {
        Event::Move(x, y) => mouse(x, y, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK),
        Event::Button { button, up } => mouse(0, 0, 0, match (button, up) {
            (Button::Left, false) => MOUSEEVENTF_LEFTDOWN,
            (Button::Left, true) => MOUSEEVENTF_LEFTUP,
            (Button::Right, false) => MOUSEEVENTF_RIGHTDOWN,
            (Button::Right, true) => MOUSEEVENTF_RIGHTUP,
            (Button::Middle, false) => MOUSEEVENTF_MIDDLEDOWN,
            (Button::Middle, true) => MOUSEEVENTF_MIDDLEUP,
        }),
        Event::Wheel { amount, sideways } => mouse(0, 0, amount as u32, if sideways { MOUSEEVENTF_HWHEEL } else { MOUSEEVENTF_WHEEL }),
        Event::Key { vk, scan, extended, up } => key(vk, scan, if extended { KEYEVENTF_EXTENDEDKEY } else { 0 }, up),
        Event::Unit { unit, up } => key(0, unit, KEYEVENTF_UNICODE, up),
    }
}

/// `at` as an absolute move names it. It aims at the middle of the pixel: the usual `x * 65535 / (width - 1)` lands one pixel
/// off on some columns of every screen, because Windows cuts the fraction when it converts back.
fn normalised(at: Point, desktop: Rect) -> (i32, i32) {
    let axis = |at: i32, start: i32, size: i32| ((2 * i64::from(at - start) + 1) * 65_536 / (2 * i64::from(size))) as i32;
    (axis(at.x, desktop.left, desktop.width()), axis(at.y, desktop.top, desktop.height()))
}

/// The moves from one corner of a drag to the next, the last one exactly on it. Applications recognise a drag by its moves:
/// too few and it is a click that slipped, too many and it takes longer than it needs.
fn steps(from: Point, to: Point) -> Vec<Point> {
    let (dx, dy) = (i64::from(to.x) - i64::from(from.x), i64::from(to.y) - i64::from(from.y));
    let count = (dx.abs().max(dy.abs()) / 40).clamp(8, 20);
    (1..=count).map(|i| Point { x: (i64::from(from.x) + dx * i / count) as i32, y: (i64::from(from.y) + dy * i / count) as i32 }).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stroke { Char(char), Enter, Tab }

/// What to press to write `text`. A control character other than a line end or a tab is dropped: sent as text, some of them
/// are an order (backspace, escape), and nobody who asks for a text to be written means one.
fn strokes(text: &str) -> Vec<Stroke> {
    let mut chars = text.chars().peekable();
    let mut strokes = Vec::with_capacity(text.len());
    while let Some(c) = chars.next() {
        match c {
            '\r' => { chars.next_if_eq(&'\n'); strokes.push(Stroke::Enter) }
            '\n' => strokes.push(Stroke::Enter),
            '\t' => strokes.push(Stroke::Tab),
            c if c.is_control() => {}
            c => strokes.push(Stroke::Char(c)),
        }
    }
    strokes
}

/// A character as text: down and up of each of its UTF-16 units.
fn literal(c: char) -> Vec<Event> {
    c.encode_utf16(&mut [0; 2]).iter().flat_map(|&unit| [false, true].map(|up| Event::Unit { unit, up })).collect()
}

/// The code of a key that is the same in every layout, and whether it is an extended one: those share their scan code with
/// the numeric pad, and without the flag Shift+Down would be a 2.
fn named(key: Key) -> Option<(u16, bool)> {
    Some(match key {
        Key::Char(_) => return None,
        Key::Enter => (VK_RETURN, false),
        Key::Tab => (VK_TAB, false),
        Key::Escape => (VK_ESCAPE, false),
        Key::Backspace => (VK_BACK, false),
        Key::Space => (VK_SPACE, false),
        Key::Delete => (VK_DELETE, true),
        Key::Insert => (VK_INSERT, true),
        Key::Up => (VK_UP, true),
        Key::Down => (VK_DOWN, true),
        Key::Left => (VK_LEFT, true),
        Key::Right => (VK_RIGHT, true),
        Key::Home => (VK_HOME, true),
        Key::End => (VK_END, true),
        Key::PageUp => (VK_PRIOR, true),
        Key::PageDown => (VK_NEXT, true),
        Key::Win => (VK_LWIN, true),
        Key::F(n @ 1..=24) => (VK_F1 + u16::from(n) - 1, false),
        Key::F(_) => return None,
    })
}

/// How a chord is sent.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Plan {
    /// Modifiers in the order they go down, then the key.
    Keys { modifiers: Vec<(u16, bool)>, key: (u16, bool) },
    /// A character on its own that is safer written than pressed.
    Text(char),
}

fn plan(chord: Chord, cap: impl Fn(char) -> Option<Cap>) -> Result<Plan, String> {
    let Chord { mut ctrl, mut alt, mut shift, win, key } = chord;
    let mut pressed = named(key);
    if let Key::Char(c) = key {
        let found = cap(c);
        // Alone, a character is a character. The key is still preferred, because the shortcuts of a web page listen to keys,
        // but not when it would only leave an accent waiting, or when AltGr would look like Ctrl+Alt to the application.
        if !(ctrl || alt || win) && found.is_none_or(|cap| cap.dead || cap.altgr) {
            return Ok(Plan::Text(if shift { c.to_uppercase().next().unwrap_or(c) } else { c }));
        }
        pressed = match found {
            Some(cap) => {
                shift |= cap.shift;
                ctrl |= cap.altgr;
                alt |= cap.altgr;
                Some((cap.vk, false))
            }
            // Ctrl+C is Ctrl+C on a Russian keyboard too, where no key writes a c: letters and digits have the code of their capital.
            None if c.is_ascii_alphanumeric() => Some((c.to_ascii_uppercase() as u16, false)),
            None => None,
        };
    }
    let Some(key) = pressed else {
        return Err(match key {
            Key::Char(c) => format!("El teclado de esa ventana no tiene la tecla «{c}»."),
            other => format!("No existe la tecla {other:?}."),
        });
    };
    let modifiers = [(ctrl, (VK_LCONTROL, false)), (alt, (VK_LMENU, false)), (shift, (VK_LSHIFT, false)), (win, (VK_LWIN, true))];
    Ok(Plan::Keys { modifiers: modifiers.into_iter().filter(|(on, modifier)| *on && *modifier != key).map(|(_, modifier)| modifier).collect(), key })
}

/// Modifiers as the keyboard state names them: code, whether it is extended, and what the user calls it.
const MODIFIERS: [(u16, bool, &str); 8] = [
    (VK_LSHIFT, false, "pulsada la tecla Mayús"), (VK_RSHIFT, false, "pulsada la tecla Mayús"),
    (VK_LCONTROL, false, "pulsada la tecla Ctrl"), (VK_RCONTROL, true, "pulsada la tecla Ctrl"),
    (VK_LMENU, false, "pulsada la tecla Alt"), (VK_RMENU, true, "pulsada la tecla Alt"),
    (VK_LWIN, true, "pulsada la tecla Windows"), (VK_RWIN, true, "pulsada la tecla Windows"),
];
const BUTTONS: [(u16, Button); 3] = [(VK_LBUTTON, Button::Left), (VK_RBUTTON, Button::Right), (VK_MBUTTON, Button::Middle)];

fn outside(at: Point) -> String { format!("El punto ({}, {}) está fuera de las pantallas.", at.x, at.y) }

/// Keys and buttons that are down because of us. Dropping it, or `release`, lets go of all of them.
pub struct Hands {
    port: Box<dyn Port + Send>,
    /// The events that would lift what is down, oldest first.
    down: Vec<Event>,
}

impl Default for Hands {
    fn default() -> Self { Self { port: Box::new(System), down: Vec::new() } }
}

impl Drop for Hands {
    fn drop(&mut self) { self.release(); }
}

impl Hands {
    pub fn click(&mut self, at: Point, button: Button, count: u8, halt: Halt) -> Result<(), String> {
        self.act(halt, |hands| {
            hands.approach(at)?;
            hands.rest(0, halt)?;
            let button = hands.physical(button);
            // The move goes again in the same call: the user's own hand can no longer slip between the arrival and the press.
            // Every press of a double click goes with it, which is as far inside the double-click time as it gets.
            let mut events = vec![hands.toward(at)];
            for _ in 0..count { events.extend([false, true].map(|up| Event::Button { button, up })); }
            hands.send(&events)
        })
    }

    pub fn moves(&mut self, at: Point) -> Result<(), String> { self.act(&|| false, |hands| hands.approach(at)) }

    pub fn drag(&mut self, path: &[Point], halt: Halt) -> Result<(), String> {
        self.act(halt, |hands| {
            let (Some(&first), Some(&last), true) = (path.first(), path.last(), path.len() > 1) else {
                return Err("Para arrastrar hacen falta al menos dos puntos.".into());
            };
            let desktop = hands.port.desktop();
            if let Some(&at) = path.iter().find(|at| !desktop.contains(**at)) { return Err(outside(at)); }
            hands.approach(first)?;
            hands.rest(0, halt)?;
            let button = hands.physical(Button::Left);
            hands.send(&[Event::Button { button, up: false }])?;
            hands.rest(GRIP, halt)?;
            for pair in path.windows(2) {
                for at in steps(pair[0], pair[1]) {
                    let event = hands.toward(at);
                    hands.send(&[event])?;
                    hands.rest(DRAG_STEP, halt)?;
                }
            }
            hands.arrived(last)?;
            hands.rest(GRIP, halt)?;
            hands.send(&[Event::Button { button, up: true }])
        })
    }

    pub fn scroll(&mut self, at: Option<Point>, down: i32, right: i32, halt: Halt) -> Result<(), String> {
        self.act(halt, |hands| {
            if let Some(at) = at { hands.approach(at)?; }
            // The wheel turns away from the user to go up, and to the right to go right.
            let notch = WHEEL_DELTA as i32;
            let turns = [(-down.signum(), down.unsigned_abs(), false), (right.signum(), right.unsigned_abs(), true)];
            for (way, notches, sideways) in turns {
                for _ in 0..notches {
                    hands.wait_for_the_user(halt)?;
                    hands.send(&[Event::Wheel { amount: way * notch, sideways }])?;
                    hands.port.rest(REPEAT);
                }
            }
            Ok(())
        })
    }

    /// Returns how many characters were sent.
    pub fn text(&mut self, text: &str, halt: Halt) -> Result<usize, String> {
        self.act(halt, |hands| {
            let strokes = strokes(text);
            for stroke in &strokes {
                hands.wait_for_the_user(halt)?;
                let (events, pace) = match stroke {
                    Stroke::Char(c) => (literal(*c), PACE),
                    Stroke::Enter => (hands.tap((VK_RETURN, false)), KEY_PACE),
                    Stroke::Tab => (hands.tap((VK_TAB, false)), KEY_PACE),
                };
                hands.send(&events)?;
                hands.port.rest(pace);
            }
            Ok(strokes.len())
        })
    }

    pub fn press(&mut self, chord: Chord, times: u8, halt: Halt) -> Result<(), String> {
        self.act(halt, |hands| {
            let plan = plan(chord, |c| hands.port.cap(c))?;
            for turn in 1..=times {
                if turn > 1 { hands.rest(REPEAT, halt)?; }
                let events = match &plan {
                    Plan::Text(c) => literal(*c),
                    // The modifiers stay down from the first press to the last: Alt+Tab twice is two windows back, not there and
                    // back again. Pressed once, everything goes in one call.
                    Plan::Keys { modifiers, key } => {
                        let mut events = Vec::new();
                        if turn == 1 { events.extend(modifiers.iter().map(|key| hands.stroke(*key, false))); }
                        events.extend(hands.tap(*key));
                        if turn == times { events.extend(modifiers.iter().rev().map(|key| hands.stroke(*key, true))); }
                        events
                    }
                };
                hands.send(&events)?;
            }
            Ok(())
        })
    }

    pub fn release(&mut self) {
        while let Some(up) = self.down.last() {
            // Windows takes no input while another desktop is on screen (a lock, an elevation prompt). It stays noted for the
            // next act, or for the drop.
            if self.port.send(&[*up]).is_err() { return; }
            self.down.pop();
        }
    }

    /// Whatever happens to `body`, nothing stays down after it.
    fn act<T>(&mut self, halt: Halt, body: impl FnOnce(&mut Self) -> Result<T, String>) -> Result<T, String> {
        self.release();
        self.wait_for_the_user(halt)?;
        let result = body(self);
        self.release();
        result
    }

    /// A key the user holds changes what ours mean (a wheel with Ctrl is a zoom), and lifting it for them would break what they
    /// are doing: wait a moment, then refuse. Also looks at the halt.
    fn wait_for_the_user(&self, halt: Halt) -> Result<(), String> {
        let mut waited = 0;
        loop {
            self.rest(0, halt)?;
            let key = MODIFIERS.iter().find(|(vk, ..)| self.port.is_down(*vk)).map(|(.., name)| *name);
            let Some(held) = key.or_else(|| BUTTONS.iter().any(|(vk, _)| self.port.is_down(*vk)).then_some("pulsado un botón del ratón")) else { return Ok(()) };
            if waited >= PATIENCE { return Err(format!("El usuario mantiene {held}: no se envió nada.")); }
            self.port.rest(SLICE);
            waited += SLICE;
        }
    }

    /// Moves in two steps, the second one pixel long, and checks that the pointer is there.
    fn approach(&mut self, at: Point) -> Result<(), String> {
        let desktop = self.port.desktop();
        if !desktop.contains(at) { return Err(outside(at)); }
        let beside = Point { x: if at.x > desktop.left { at.x - 1 } else { at.x + 1 }, y: at.y };
        for (at, pause) in [(beside, NUDGE), (at, 0)] {
            let event = self.toward(at);
            self.send(&[event])?;
            self.port.rest(pause);
        }
        self.arrived(at)
    }

    /// Another program can keep the pointer inside its window (games do), and a click would then land somewhere else.
    fn arrived(&self, at: Point) -> Result<(), String> {
        let mut found = None;
        for pause in [0, 1, 2, 4, 8] {
            self.port.rest(pause);
            found = self.port.cursor();
            // One pixel of difference is a rounding, or the user's hand resting on the mouse.
            if found.is_some_and(|found| (found.x - at.x).abs() <= 1 && (found.y - at.y).abs() <= 1) { return Ok(()); }
        }
        let found = found.map_or_else(|| "no se sabe dónde está".into(), |found| format!("está en ({}, {})", found.x, found.y));
        Err(format!("El puntero no llegó a ({}, {}): {found}. Otro programa lo está moviendo o reteniendo.", at.x, at.y))
    }

    fn toward(&self, at: Point) -> Event {
        let (x, y) = normalised(at, self.port.desktop());
        Event::Move(x, y)
    }

    /// The button under the finger: `SendInput` presses the physical one, and Windows swaps it afterwards.
    fn physical(&self, button: Button) -> Button {
        match button {
            Button::Left if self.port.swapped() => Button::Right,
            Button::Right if self.port.swapped() => Button::Left,
            button => button,
        }
    }

    fn stroke(&self, (vk, extended): (u16, bool), up: bool) -> Event { Event::Key { vk, scan: self.port.scan(vk), extended, up } }
    fn tap(&self, key: (u16, bool)) -> Vec<Event> { vec![self.stroke(key, false), self.stroke(key, true)] }

    /// Sleeps `ms` and looks at the halt before, meanwhile and after.
    fn rest(&self, ms: u64, halt: Halt) -> Result<(), String> {
        let mut left = ms;
        loop {
            if halt() { return Err(HALTED.into()); }
            if left == 0 { return Ok(()); }
            let slice = left.min(SLICE);
            self.port.rest(slice);
            left -= slice;
        }
    }

    /// Everything that goes down is noted before it is sent: if Windows takes only a part, all of it is lifted.
    fn send(&mut self, events: &[Event]) -> Result<(), String> {
        self.down.extend(events.iter().filter_map(|event| event.lifted()));
        self.port.send(events)?;
        self.down.retain(|up| !events.contains(up));
        Ok(())
    }
}

/// Lets go of every modifier and mouse button that is down. For the process that outlives a worker killed in the middle of an act.
pub fn release_everything() {
    let events = leftovers(&System);
    // Nobody is left to hear about a failure, and there is nothing else to try.
    if !events.is_empty() { let _ = send(&events, tag()); }
}

fn leftovers(port: &dyn Port) -> Vec<Event> {
    let keys = MODIFIERS.iter().filter(|(vk, ..)| port.is_down(*vk)).map(|(vk, extended, _)| Event::Key { vk: *vk, scan: port.scan(*vk), extended: *extended, up: true });
    let buttons = BUTTONS.iter().filter(|(vk, _)| port.is_down(*vk)).map(|(_, button)| Event::Button { button: *button, up: true });
    keys.chain(buttons).collect()
}

/// Presses a key nothing uses while the modifiers of a hotkey are still down. The application never saw the key that went with
/// them, and Alt or Ctrl+Shift pressed and released alone mean something: the menu bar, the next keyboard language.
pub(super) fn cover(tag: usize) {
    // At worst the menu bar lights up.
    let _ = send(&[false, true].map(|up| Event::Key { vk: UNASSIGNED, scan: 0, extended: false, up }), tag);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::{Arc, Mutex};

    const SCREEN: Rect = Rect { left: 0, top: 0, right: 3328, bottom: 1152 };
    const NEVER: Halt<'static> = &|| false;

    #[derive(Default)]
    struct Record {
        sent: Vec<Vec<Event>>,
        rested: u64,
        cursor: Option<Point>,
        /// The pointer never leaves this point.
        stuck: Option<Point>,
        /// What the user holds, and between which moments of `rested`.
        held: Vec<u16>,
        since: u64,
        until: u64,
        swapped: bool,
        /// Calls Windows takes before it starts to refuse them.
        takes: Option<usize>,
        cyrillic: bool,
    }

    #[derive(Clone, Default)]
    struct Recorder(Arc<Mutex<Record>>);

    impl Recorder {
        fn with(change: impl FnOnce(&mut Record)) -> (Self, Hands) {
            let recorder = Self::default();
            change(&mut recorder.0.lock().unwrap());
            let hands = Hands { port: Box::new(recorder.clone()), down: Vec::new() };
            (recorder, hands)
        }
        fn sent(&self) -> Vec<Vec<Event>> { self.0.lock().unwrap().sent.clone() }
        fn events(&self) -> Vec<Event> { self.sent().concat() }
        /// Without the moves.
        fn presses(&self) -> Vec<Event> { self.events().into_iter().filter(|e| !matches!(e, Event::Move(..))).collect() }
        fn moves(&self) -> Vec<Point> {
            self.events().into_iter().filter_map(|e| if let Event::Move(x, y) = e { Some(landing(x, y, SCREEN, 65_536)) } else { None }).collect()
        }
    }

    impl Port for Recorder {
        fn send(&self, events: &[Event]) -> Result<(), String> {
            let mut record = self.0.lock().unwrap();
            if let Some(takes) = &mut record.takes {
                if *takes == 0 { return Err("no".into()); }
                *takes -= 1;
            }
            assert!(record.held.is_empty() || !(record.since..record.until).contains(&record.rested), "sent with the user's key down");
            record.sent.push(events.to_vec());
            for event in events {
                if let Event::Move(x, y) = event { record.cursor = Some(landing(*x, *y, SCREEN, 65_536)); }
            }
            Ok(())
        }
        fn cursor(&self) -> Option<Point> { let record = self.0.lock().unwrap(); record.stuck.or(record.cursor) }
        fn desktop(&self) -> Rect { SCREEN }
        fn is_down(&self, vk: u16) -> bool { let record = self.0.lock().unwrap(); record.held.contains(&vk) && (record.since..record.until).contains(&record.rested) }
        fn swapped(&self) -> bool { self.0.lock().unwrap().swapped }
        fn cap(&self, c: char) -> Option<Cap> { if self.0.lock().unwrap().cyrillic { None } else { spanish(c) } }
        fn scan(&self, vk: u16) -> u16 { vk + 1000 }
        fn rest(&self, ms: u64) { self.0.lock().unwrap().rested += ms; }
    }

    /// Some keys of the Spanish layout.
    fn spanish(c: char) -> Option<Cap> {
        let cap = |vk, shift, altgr, dead| Some(Cap { vk, shift, altgr, dead });
        match c {
            'a'..='z' | '0'..='9' => cap(c.to_ascii_uppercase() as u16, false, false, false),
            'ñ' => cap(0xC0, false, false, false),
            '?' => cap(0xDB, true, false, false),
            '@' => cap(0x32, false, true, false),
            '`' => cap(0xBA, false, false, true),
            _ => None,
        }
    }

    /// How Windows turns an absolute coordinate back into a pixel, for a divisor of 65536 or 65535: which one it uses is not written anywhere.
    fn landing(x: i32, y: i32, desktop: Rect, divisor: i64) -> Point {
        let axis = |at: i32, start: i32, size: i32| start + (i64::from(at) * i64::from(size) / divisor) as i32;
        Point { x: axis(x, desktop.left, desktop.width()), y: axis(y, desktop.top, desktop.height()) }
    }

    fn at(x: i32, y: i32) -> Point { Point { x, y } }
    fn key(vk: u16, extended: bool, up: bool) -> Event { Event::Key { vk, scan: vk + 1000, extended, up } }
    fn button(button: Button, up: bool) -> Event { Event::Button { button, up } }
    fn chord(keys: &str, key: Key) -> Chord {
        Chord { ctrl: keys.contains("ctrl"), alt: keys.contains("alt"), shift: keys.contains("shift"), win: keys.contains("win"), key }
    }
    /// False this many times, then true.
    fn after(calls: usize) -> impl Fn() -> bool {
        let left = Cell::new(calls);
        move || left.replace(left.get().saturating_sub(1)) == 0
    }

    #[test]
    fn a_move_lands_on_the_very_pixel_on_every_desktop() {
        let widths = [1280, 1366, 1600, 1680, 1920, 2048, 2256, 2560, 2880, 3072, 3328, 3440, 3840, 4480, 5120, 5760, 6400, 7680];
        let heights = [720, 768, 800, 900, 1050, 1080, 1152, 1200, 1440, 1504, 1600, 1800, 2160, 2880, 4320];
        let mut desktops: Vec<Rect> = [(0, 0), (-1920, -1080), (-2560, 300), (-1, -4320)].into_iter()
            .flat_map(|(left, top)| widths.into_iter().zip(heights.into_iter().cycle()).map(move |(w, h)| Rect { left, top, right: left + w, bottom: top + h }))
            .collect();
        desktops.extend([SCREEN, Rect { left: 0, top: 0, right: 2048, bottom: 1152 }, Rect { left: 2048, top: 242, right: 3328, bottom: 962 }]);
        for desktop in desktops {
            for divisor in [65_536, 65_535] {
                let check = |at: Point| {
                    let (x, y) = normalised(at, desktop);
                    assert!((0..=65_535).contains(&x) && (0..=65_535).contains(&y), "{at:?} on {desktop:?}");
                    assert_eq!(landing(x, y, desktop, divisor), at, "on {desktop:?} with {divisor}");
                };
                for x in desktop.left..desktop.right { check(Point { x, y: desktop.top }); }
                for y in desktop.top..desktop.bottom { check(Point { x: desktop.right - 1, y }); }
            }
        }
    }

    #[test]
    fn the_tag_is_the_same_for_the_whole_process_and_goes_on_every_event() {
        assert_eq!(tag(), tag());
        assert!(tag() > 0 && tag() <= 0x7FFF_FFFF);
        for event in [Event::Move(1, 2), button(Button::Left, false), Event::Wheel { amount: -120, sideways: false }] {
            // SAFETY: a mouse event fills this member of the union.
            assert_eq!(unsafe { input(event, 77).Anonymous.mi.dwExtraInfo }, 77);
        }
        for event in [key(VK_UP, true, true), Event::Unit { unit: 0xF1, up: false }] {
            // SAFETY: a keyboard event fills this member of the union.
            assert_eq!(unsafe { input(event, 77).Anonymous.ki.dwExtraInfo }, 77);
        }
    }

    #[test]
    fn events_become_what_windows_expects() {
        // SAFETY: each event fills the member that is read.
        unsafe {
            let wheel = input(Event::Wheel { amount: -120, sideways: true }, 1).Anonymous.mi;
            assert_eq!((wheel.dwFlags, wheel.mouseData as i32), (MOUSEEVENTF_HWHEEL, -120));
            let moved = input(Event::Move(5, 6), 1).Anonymous.mi;
            assert_eq!((moved.dx, moved.dy, moved.dwFlags), (5, 6, 0xC001));
            let arrow = input(key(VK_UP, true, true), 1).Anonymous.ki;
            assert_eq!((arrow.wVk, arrow.dwFlags), (VK_UP, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP));
            let unit = input(Event::Unit { unit: 0xF1, up: false }, 1).Anonymous.ki;
            assert_eq!((unit.wVk, unit.wScan, unit.dwFlags), (0, 0xF1, KEYEVENTF_UNICODE));
        }
    }

    #[test]
    fn a_click_arrives_first_and_presses_on_the_same_pixel_in_one_call() {
        let (recorder, mut hands) = Recorder::with(|_| {});
        hands.click(at(700, 300), Button::Left, 1, NEVER).unwrap();
        let sent = recorder.sent();
        assert_eq!(recorder.moves(), [at(699, 300), at(700, 300), at(700, 300)]);
        assert_eq!(sent.len(), 3);
        assert_eq!(sent[2][1..], [button(Button::Left, false), button(Button::Left, true)]);
        assert!(recorder.0.lock().unwrap().rested <= 5, "a click waits for nothing");
    }

    #[test]
    fn every_press_of_a_double_or_triple_click_goes_in_one_call() {
        for count in [2, 3] {
            let (recorder, mut hands) = Recorder::with(|_| {});
            hands.click(at(10, 10), Button::Right, count, NEVER).unwrap();
            let last = recorder.sent().pop().unwrap();
            assert_eq!(last[1..], [button(Button::Right, false), button(Button::Right, true)].repeat(usize::from(count)));
        }
    }

    #[test]
    fn a_left_handed_mouse_gets_the_other_button() {
        for (asked, pressed) in [(Button::Left, Button::Right), (Button::Right, Button::Left), (Button::Middle, Button::Middle)] {
            let (recorder, mut hands) = Recorder::with(|r| r.swapped = true);
            hands.click(at(10, 10), asked, 1, NEVER).unwrap();
            assert_eq!(recorder.presses(), [button(pressed, false), button(pressed, true)]);
        }
    }

    #[test]
    fn nothing_is_pressed_when_the_pointer_does_not_arrive() {
        let (recorder, mut hands) = Recorder::with(|r| r.stuck = Some(at(5, 5)));
        let error = hands.click(at(700, 300), Button::Left, 1, NEVER).unwrap_err();
        assert!(error.contains("(700, 300)") && error.contains("(5, 5)"), "{error}");
        assert!(hands.drag(&[at(700, 300), at(5, 5)], NEVER).is_err());
        assert!(hands.scroll(Some(at(700, 300)), 1, 0, NEVER).is_err());
        assert!(hands.moves(at(700, 300)).is_err());
        assert_eq!(recorder.presses(), []);
    }

    #[test]
    fn a_point_outside_the_screens_is_refused_before_anything_moves() {
        let (recorder, mut hands) = Recorder::with(|_| {});
        for p in [at(-1, 5), at(5, -1), at(SCREEN.right, 5), at(5, SCREEN.bottom)] {
            assert_eq!(hands.moves(p), Err(outside(p)));
            assert_eq!(hands.drag(&[at(5, 5), p], NEVER), Err(outside(p)));
        }
        assert_eq!(recorder.sent(), Vec::<Vec<Event>>::new());
        hands.moves(at(0, 0)).unwrap();
        assert_eq!(recorder.moves(), [at(1, 0), at(0, 0)], "the nudge stays inside too");
    }

    #[test]
    fn a_drag_goes_through_every_point_and_lets_go_on_the_last() {
        let path = [at(100, 100), at(900, 100), at(900, 130)];
        let (recorder, mut hands) = Recorder::with(|_| {});
        hands.drag(&path, NEVER).unwrap();
        let events = recorder.events();
        assert_eq!(recorder.presses(), [button(Button::Left, false), button(Button::Left, true)]);
        assert_eq!(events.last(), Some(&button(Button::Left, true)));
        let down = events.iter().position(|e| *e == button(Button::Left, false)).unwrap();
        let moves = recorder.moves();
        assert_eq!(moves[down - 1], path[0]);
        assert!(moves.contains(&path[1]) && moves.last() == Some(&path[2]));
        assert_eq!(moves.len() - down, 20 + 8);
    }

    #[test]
    fn a_drag_that_the_pointer_did_not_follow_is_a_failure_and_still_lets_go() {
        let (recorder, mut hands) = Recorder::with(|r| r.stuck = Some(at(5, 5)));
        assert!(hands.drag(&[at(5, 5), at(700, 300)], NEVER).unwrap_err().contains("(700, 300)"));
        assert_eq!(recorder.presses(), [button(Button::Left, false), button(Button::Left, true)]);
    }

    #[test]
    fn a_segment_takes_eight_to_twenty_even_moves_and_ends_on_its_corner() {
        for (to, count) in [(at(0, 0), 8), (at(30, -30), 8), (at(-500, 100), 12), (at(3000, 900), 20)] {
            let steps = steps(at(0, 0), to);
            assert_eq!((steps.len(), steps.last()), (count, Some(&to)));
            assert!(steps.windows(2).all(|p| (p[1].x - p[0].x).abs() <= to.x.abs() / count as i32 + 1));
        }
        assert_eq!(steps(at(i32::MIN, 0), at(i32::MAX, 0)).last(), Some(&at(i32::MAX, 0)));
    }

    #[test]
    fn a_halt_in_the_middle_of_a_drag_lets_go_of_the_button() {
        let (recorder, mut hands) = Recorder::with(|_| {});
        assert_eq!(hands.drag(&[at(100, 100), at(900, 100)], &after(12)), Err("halted".into()));
        assert_eq!(recorder.presses(), [button(Button::Left, false), button(Button::Left, true)]);
        assert!(recorder.moves().len() < 10 && hands.down.is_empty());
    }

    #[test]
    fn a_failure_in_the_middle_of_a_drag_leaves_the_button_noted_until_it_is_up() {
        let (recorder, mut hands) = Recorder::with(|r| r.takes = Some(5));
        assert_eq!(hands.drag(&[at(100, 100), at(900, 100)], NEVER), Err("no".into()));
        assert_eq!(hands.down, [button(Button::Left, true)], "windows refused the release as well");
        recorder.0.lock().unwrap().takes = None;
        hands.moves(at(1, 1)).unwrap();
        assert_eq!(recorder.presses(), [button(Button::Left, false), button(Button::Left, true)]);
        assert!(hands.down.is_empty());
    }

    #[test]
    fn dropping_the_hands_releases_what_is_down_newest_first() {
        let (recorder, mut hands) = Recorder::with(|_| {});
        hands.send(&[key(VK_LCONTROL, false, false), key(VK_LSHIFT, false, false), button(Button::Left, false)]).unwrap();
        drop(hands);
        assert_eq!(recorder.events()[3..], [button(Button::Left, true), key(VK_LSHIFT, false, true), key(VK_LCONTROL, false, true)]);
    }

    #[test]
    fn the_wheel_turns_one_notch_at_a_time_in_the_direction_asked() {
        let (recorder, mut hands) = Recorder::with(|_| {});
        hands.scroll(Some(at(50, 60)), 3, -2, NEVER).unwrap();
        assert_eq!(recorder.moves().last(), Some(&at(50, 60)));
        let (down, left) = (Event::Wheel { amount: -120, sideways: false }, Event::Wheel { amount: -120, sideways: true });
        assert_eq!(recorder.sent()[2..], [vec![down], vec![down], vec![down], vec![left], vec![left]]);

        let (recorder, mut hands) = Recorder::with(|_| {});
        hands.scroll(None, -1, 1, NEVER).unwrap();
        assert_eq!(recorder.events(), [Event::Wheel { amount: 120, sideways: false }, Event::Wheel { amount: 120, sideways: true }]);

        let (recorder, mut hands) = Recorder::with(|_| {});
        assert_eq!(hands.scroll(None, i32::MIN, 0, &after(5)), Err("halted".into()));
        assert_eq!(recorder.events().len(), 4);
    }

    #[test]
    fn a_text_becomes_characters_and_real_keys() {
        use Stroke::*;
        assert_eq!(strokes("ñ\r\nb\n\tc\rd"), [Char('ñ'), Enter, Char('b'), Enter, Tab, Char('c'), Enter, Char('d')]);
        assert_eq!(strokes("a\u{8}\u{1b}\0\u{7f}\u{85}b"), [Char('a'), Char('b')], "none of these is a character to write");
        assert_eq!(strokes("👩‍💻é"), [Char('👩'), Char('\u{200d}'), Char('💻'), Char('é')]);
        assert_eq!(strokes(""), []);
    }

    #[test]
    fn each_character_goes_in_a_call_of_its_own_and_a_pair_is_never_split() {
        let (recorder, mut hands) = Recorder::with(|_| {});
        assert_eq!(hands.text("ñ🐧\r\n", NEVER), Ok(3));
        let unit = |unit| [false, true].map(|up| Event::Unit { unit, up });
        assert_eq!(recorder.sent(), [
            unit(0xF1).to_vec(),
            [unit(0xD83D), unit(0xDC27)].concat(),
            vec![key(VK_RETURN, false, false), key(VK_RETURN, false, true)],
        ]);
        assert_eq!(recorder.0.lock().unwrap().rested, 2 * PACE + KEY_PACE);
    }

    #[test]
    fn a_halt_stops_a_text_between_two_characters() {
        let (recorder, mut hands) = Recorder::with(|_| {});
        assert_eq!(hands.text("abcdef", &after(4)), Err("halted".into()));
        assert_eq!(recorder.sent().len(), 3);
        assert_eq!(hands.text("abcdef", &|| true), Err("halted".into()));
        assert_eq!(recorder.sent().len(), 3, "halted before the first");
    }

    #[test]
    fn named_keys_have_their_code_and_the_ones_beside_the_numeric_pad_are_extended() {
        use Key::*;
        let table = [
            (Enter, 0x0D, false), (Tab, 0x09, false), (Escape, 0x1B, false), (Backspace, 0x08, false), (Space, 0x20, false),
            (Delete, 0x2E, true), (Insert, 0x2D, true), (Up, 0x26, true), (Down, 0x28, true), (Left, 0x25, true), (Right, 0x27, true),
            (Home, 0x24, true), (End, 0x23, true), (PageUp, 0x21, true), (PageDown, 0x22, true), (Win, 0x5B, true),
            (F(1), 0x70, false), (F(12), 0x7B, false), (F(24), 0x87, false),
        ];
        for (key, vk, extended) in table { assert_eq!(named(key), Some((vk, extended)), "{key:?}"); }
        for key in [F(0), F(25), Char('a')] { assert_eq!(named(key), None); }
    }

    #[test]
    fn a_chord_goes_down_in_order_and_up_in_reverse_in_one_call() {
        let (recorder, mut hands) = Recorder::with(|_| {});
        hands.press(chord("ctrl shift", Key::Left), 1, NEVER).unwrap();
        assert_eq!(recorder.sent(), [[
            key(VK_LCONTROL, false, false), key(VK_LSHIFT, false, false), key(VK_LEFT, true, false),
            key(VK_LEFT, true, true), key(VK_LSHIFT, false, true), key(VK_LCONTROL, false, true),
        ]]);
    }

    #[test]
    fn modifiers_stay_down_while_the_key_repeats_and_a_halt_lifts_them() {
        let tab = [key(VK_TAB, false, false), key(VK_TAB, false, true)];
        let (recorder, mut hands) = Recorder::with(|_| {});
        hands.press(chord("alt", Key::Tab), 3, NEVER).unwrap();
        assert_eq!(recorder.events(), [&[key(VK_LMENU, false, false)][..], &tab, &tab, &tab, &[key(VK_LMENU, false, true)]].concat());

        let (recorder, mut hands) = Recorder::with(|_| {});
        assert_eq!(hands.press(chord("alt", Key::Tab), 3, &after(2)), Err("halted".into()));
        assert_eq!(recorder.events(), [&[key(VK_LMENU, false, false)][..], &tab, &[key(VK_LMENU, false, true)]].concat());
    }

    #[test]
    fn a_character_is_pressed_where_the_layout_has_it() {
        let keys = |modifiers: &[u16], vk| Ok(Plan::Keys { modifiers: modifiers.iter().map(|vk| (*vk, false)).collect(), key: (vk, false) });
        assert_eq!(plan(chord("", Key::Char('c')), spanish), keys(&[], 0x43));
        assert_eq!(plan(chord("ctrl", Key::Char('ñ')), spanish), keys(&[VK_LCONTROL], 0xC0));
        assert_eq!(plan(chord("ctrl", Key::Char('?')), spanish), keys(&[VK_LCONTROL, VK_LSHIFT], 0xDB), "it needs shift");
        assert_eq!(plan(chord("ctrl shift", Key::Char('?')), spanish), keys(&[VK_LCONTROL, VK_LSHIFT], 0xDB), "and only once");
        assert_eq!(plan(chord("ctrl", Key::Char('@')), spanish), keys(&[VK_LCONTROL, VK_LMENU], 0x32), "AltGr is Ctrl+Alt");
        assert_eq!(plan(chord("win", Key::Win), spanish), Ok(Plan::Keys { modifiers: vec![], key: (VK_LWIN, true) }));
    }

    #[test]
    fn a_character_no_plain_key_writes_goes_as_text() {
        assert_eq!(plan(chord("", Key::Char('@')), spanish), Ok(Plan::Text('@')));
        assert_eq!(plan(chord("", Key::Char('`')), spanish), Ok(Plan::Text('`')), "its key would wait for a vowel");
        assert_eq!(plan(chord("", Key::Char('ж')), spanish), Ok(Plan::Text('ж')));
        assert_eq!(plan(chord("shift", Key::Char('ж')), spanish), Ok(Plan::Text('Ж')));
        assert!(plan(chord("ctrl", Key::Char('ж')), spanish).unwrap_err().contains("«ж»"));
        assert!(plan(chord("ctrl", Key::F(30)), spanish).unwrap_err().contains("F(30)"));
    }

    #[test]
    fn a_shortcut_with_a_latin_letter_works_on_a_keyboard_without_them() {
        let (recorder, mut hands) = Recorder::with(|r| r.cyrillic = true);
        hands.press(chord("ctrl", Key::Char('c')), 1, NEVER).unwrap();
        assert_eq!(recorder.events()[1], key(0x43, false, false));
    }

    #[test]
    fn a_key_the_user_holds_is_never_lifted_and_nothing_is_sent() {
        for held in [VK_RCONTROL, VK_LSHIFT, VK_RWIN, VK_LBUTTON] {
            let (recorder, mut hands) = Recorder::with(|r| { r.held = vec![held]; r.until = u64::MAX; });
            let errors = [
                hands.click(at(5, 5), Button::Left, 1, NEVER), hands.moves(at(5, 5)), hands.drag(&[at(5, 5), at(9, 9)], NEVER),
                hands.scroll(None, 1, 0, NEVER), hands.text("a", NEVER).map(|_| ()), hands.press(chord("ctrl", Key::Char('c')), 1, NEVER),
            ];
            assert!(errors.iter().all(|e| e.as_ref().is_err_and(|e| e.contains("El usuario mantiene pulsad"))), "{errors:?}");
            assert_eq!(hands.text("a", &after(3)), Err("halted".into()));
            drop(hands);
            assert_eq!(recorder.events(), []);
        }
    }

    #[test]
    fn an_act_waits_for_the_hotkey_that_approved_it_to_be_let_go() {
        let (recorder, mut hands) = Recorder::with(|r| { r.held = vec![VK_LCONTROL, VK_LMENU]; r.until = 250; });
        assert_eq!(hands.text("a", NEVER), Ok(1));
        assert_eq!(recorder.events().len(), 2);
    }

    #[test]
    fn a_text_and_the_wheel_wait_while_the_user_holds_a_key_halfway() {
        // The recorder itself fails when anything is sent with that key down.
        let (recorder, mut hands) = Recorder::with(|r| { r.held = vec![VK_RCONTROL]; r.since = 2 * PACE; r.until = 2 * PACE + 200; });
        assert_eq!(hands.text("abcd", NEVER), Ok(4));
        assert_eq!(recorder.sent().len(), 4);
        let (recorder, mut hands) = Recorder::with(|r| { r.held = vec![VK_LCONTROL]; r.since = REPEAT; r.until = u64::MAX; });
        assert!(hands.scroll(None, 5, 0, NEVER).unwrap_err().contains("Ctrl"));
        assert_eq!(recorder.sent().len(), 1);
    }

    #[test]
    fn what_a_dead_worker_left_down_is_lifted_and_nothing_else() {
        let (recorder, _hands) = Recorder::with(|r| { r.held = vec![VK_RMENU, VK_LSHIFT, VK_RBUTTON, 0x41]; r.until = 1; });
        assert_eq!(leftovers(&recorder), [key(VK_LSHIFT, false, true), key(VK_RMENU, true, true), button(Button::Right, true)]);
        assert_eq!(leftovers(&Recorder::default()), []);
    }

    #[test]
    fn the_layout_in_use_knows_the_letters_and_changes_nothing() {
        // Reads the real layout, whichever it is: only what any of them must answer is checked.
        assert_eq!(System.cap('👩'), None);
        if let Some(cap) = System.cap('a') { assert!(!cap.dead && System.scan(cap.vk) > 0); }
        assert!(System.scan(VK_LCONTROL) > 0);
    }

    // The tests below move the real mouse and type. They open a window of their own, click it to bring it forward and put the
    // pointer back at the end. Hands off meanwhile, and one at a time:
    //     cargo test --lib live_ -- --ignored --test-threads=1

    /// Until `done`, at most three seconds: the window gets its messages after the hands have finished.
    fn wait(done: impl Fn() -> bool) -> bool { (0..300).any(|_| done() || { std::thread::sleep(Duration::from_millis(10)); false }) }

    #[test]
    #[ignore = "moves the real mouse and clicks"]
    fn live_clicks_land_on_the_exact_pixel_at_the_corners_and_the_centre_of_each_monitor() {
        for monitor in board::monitors() {
            let rect = Rect { left: monitor.left + 40, top: monitor.top + 40, right: monitor.right - 40, bottom: monitor.bottom - 80 };
            let board = board::Board::open(rect, false);
            let mut hands = Hands::default();
            board.front(&mut hands);
            let (right, bottom) = (rect.right - 1, rect.bottom - 1);
            let spots = [at(rect.left, rect.top), at(right, rect.top), at(right, bottom), at(rect.left, bottom), at((rect.left + right) / 2, (rect.top + bottom) / 2)];
            for (spot, button, count) in spots.into_iter().zip([Button::Left, Button::Right, Button::Middle, Button::Left, Button::Left]).zip([1, 1, 1, 2, 3]).map(|((s, b), c)| (s, b, c)) {
                board.forget();
                hands.click(spot, button, count, NEVER).unwrap();
                assert!(wait(|| board.seen().iter().filter(|s| matches!(s, board::Seen::Up(..))).count() == usize::from(count)), "{:?}", board.seen());
                for seen in board.seen() {
                    if let board::Seen::Down(b, p) | board::Seen::Double(b, p) | board::Seen::Up(b, p) = seen { assert_eq!((b, p), (button, spot)); }
                }
                let doubles = board.seen().iter().filter(|s| matches!(s, board::Seen::Double(..))).count();
                assert_eq!(doubles, usize::from(count / 2), "count {count}");
                // Past the double-click time, so that the next click is a first one.
                std::thread::sleep(Duration::from_millis(600));
            }
        }
    }

    #[test]
    #[ignore = "types on the real keyboard"]
    fn live_a_long_text_with_accents_and_emoji_arrives_exact() {
        let board = board::Board::open(board::middle(), true);
        let mut hands = Hands::default();
        board.front(&mut hands);
        let text = "El pingüino Wenceslao comió kiwi, ¿y el ñandú? ¡También! 🐧\n\tÁrbol, café, corazón… 100 % «así» 👩‍💻 aa  bb\n".repeat(3) + "fin";
        assert!(text.chars().count() >= 300);
        let started = std::time::Instant::now();
        assert_eq!(hands.text(&text, NEVER), Ok(text.chars().count()));
        println!("{} characters in {:?}", text.chars().count(), started.elapsed());
        let expected = text.replace('\n', "\r\n");
        assert!(wait(|| board.text() == expected), "{:?}", board.text());
    }

    #[test]
    #[ignore = "types on the real keyboard"]
    fn live_chords_select_and_delete() {
        let board = board::Board::open(board::middle(), true);
        let mut hands = Hands::default();
        board.front(&mut hands);
        hands.text("uno dos", NEVER).unwrap();
        hands.press(chord("ctrl shift", Key::Left), 1, NEVER).unwrap();
        hands.text("tres", NEVER).unwrap();
        assert!(wait(|| board.text() == "uno tres"), "{:?}", board.text());
        hands.press(chord("shift", Key::Home), 1, NEVER).unwrap();
        hands.press(chord("", Key::Delete), 1, NEVER).unwrap();
        assert!(wait(|| board.text().is_empty()), "{:?}", board.text());
        hands.press(chord("", Key::Char('ñ')), 3, NEVER).unwrap();
        hands.press(chord("", Key::Char('@')), 1, NEVER).unwrap();
        hands.press(chord("", Key::Char('?')), 1, NEVER).unwrap();
        hands.press(chord("", Key::Backspace), 3, NEVER).unwrap();
        assert!(wait(|| board.text() == "ññ"), "{:?}", board.text());
        assert!(MODIFIERS.iter().all(|(vk, ..)| !System.is_down(*vk)));
    }

    #[test]
    #[ignore = "turns the real wheel"]
    fn live_the_wheel_turns_both_ways() {
        let rect = board::middle();
        let board = board::Board::open(rect, false);
        let mut hands = Hands::default();
        board.front(&mut hands);
        board.forget();
        hands.scroll(Some(at(rect.left + 50, rect.top + 50)), 4, -2, NEVER).unwrap();
        let turned = |sideways| board.seen().iter().filter_map(|s| if let board::Seen::Wheel(amount, way) = s { (*way == sideways).then_some(*amount) } else { None }).sum::<i32>();
        assert!(wait(|| (turned(false), turned(true)) == (-480, -240)), "{:?}", board.seen());
    }

    #[test]
    #[ignore = "drags with the real mouse"]
    fn live_a_drag_is_down_moves_and_up() {
        let rect = board::middle();
        let board = board::Board::open(rect, false);
        let mut hands = Hands::default();
        board.front(&mut hands);
        board.forget();
        let (from, to) = (at(rect.left + 20, rect.top + 20), at(rect.right - 20, rect.bottom - 20));
        hands.drag(&[from, to], NEVER).unwrap();
        assert!(wait(|| board.seen().last() == Some(&board::Seen::Up(Button::Left, to))), "{:?}", board.seen());
        let seen = board.seen();
        let down = seen.iter().position(|s| *s == board::Seen::Down(Button::Left, from)).unwrap();
        assert!(seen[down..].iter().filter(|s| matches!(s, board::Seen::Move(_))).count() >= 8);
        board.forget();
        assert_eq!(hands.drag(&[from, to], &after(12)), Err("halted".into()));
        assert!(wait(|| board.seen().iter().any(|s| matches!(s, board::Seen::Up(Button::Left, p) if *p != to))), "{:?}", board.seen());
        assert!(!System.is_down(VK_LBUTTON));
    }
}

/// A plain window of the test's own, for the tests that send real input: it notes every mouse message, or holds a text box.
#[cfg(test)]
pub(super) mod board {
    use super::*;
    use std::sync::{mpsc, Mutex, MutexGuard};
    use std::thread::JoinHandle;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Seen { Down(Button, Point), Double(Button, Point), Up(Button, Point), Move(Point), Wheel(i32, bool) }

    /// One window at a time: they share the mouse, and this list.
    static ONE: Mutex<()> = Mutex::new(());
    static SEEN: Mutex<Vec<Seen>> = Mutex::new(Vec::new());

    fn seen() -> MutexGuard<'static, Vec<Seen>> { SEEN.lock().unwrap_or_else(|e| e.into_inner()) }
    fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain([0]).collect() }

    pub struct Board { hwnd: isize, edit: isize, rect: Rect, before: Option<Point>, thread: Option<JoinHandle<()>>, _one: MutexGuard<'static, ()> }

    impl Board {
        pub fn open(rect: Rect, edit: bool) -> Self {
            let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            aware();
            seen().clear();
            let (tell, told) = mpsc::channel();
            let thread = std::thread::spawn(move || { aware(); run(rect, edit, &tell) });
            let (hwnd, edit) = told.recv().expect("the window of the test did not open");
            Self { hwnd, edit, rect, before: System.cursor(), thread: Some(thread), _one: one }
        }

        /// Clicks the window: the click of a mouse always brings a window forward, whoever has the keyboard.
        pub fn front(&self, hands: &mut Hands) {
            let (x, y) = ((self.rect.left + self.rect.right) / 2, (self.rect.top + self.rect.bottom) / 2);
            hands.click(Point { x, y }, Button::Left, 1, &|| false).unwrap();
            // SAFETY: plain query.
            assert!((0..100).any(|_| unsafe { GetForegroundWindow() } as isize == self.hwnd || { std::thread::sleep(Duration::from_millis(10)); false }), "the window did not come forward");
            std::thread::sleep(Duration::from_millis(600));
        }

        pub fn seen(&self) -> Vec<Seen> { seen().clone() }
        pub fn forget(&self) { seen().clear(); }

        pub fn text(&self) -> String {
            let mut text = vec![0u16; 4096];
            // SAFETY: the buffer outlives the call and has the size it is told; the window belongs to this process.
            let length = unsafe { SendMessageW(self.edit as HWND, WM_GETTEXT, text.len(), text.as_mut_ptr() as LPARAM) };
            String::from_utf16_lossy(&text[..length as usize])
        }
    }

    impl Drop for Board {
        fn drop(&mut self) {
            // SAFETY: the window belongs to this process; its own thread destroys it.
            unsafe {
                PostMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0);
                if let Some(at) = self.before { SetCursorPos(at.x, at.y); }
            }
            if let Some(thread) = self.thread.take() { let _ = thread.join(); }
        }
    }

    fn aware() {
        // SAFETY: changes only this thread.
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    }

    pub fn monitors() -> Vec<Rect> {
        unsafe extern "system" fn add(_: HMONITOR, _: HDC, rect: *mut RECT, list: LPARAM) -> i32 {
            // SAFETY: both pointers come from the call below, which waits for this one.
            let (rect, list) = unsafe { (*rect, &mut *(list as *mut Vec<Rect>)) };
            list.push(Rect { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom });
            1
        }
        aware();
        let mut list = Vec::new();
        // SAFETY: `list` outlives the call.
        unsafe { EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(add), &raw mut list as LPARAM) };
        list
    }

    /// A region of the first monitor, away from its edges.
    pub fn middle() -> Rect {
        let monitor = monitors()[0];
        Rect { left: monitor.left + 200, top: monitor.top + 200, right: monitor.left + 800, bottom: monitor.top + 600 }
    }

    fn run(rect: Rect, edit: bool, tell: &mpsc::Sender<(isize, isize)>) {
        let class = wide("AetherDesktopTestBoard");
        // SAFETY: every pointer outlives its call, and the window lives and dies on this thread.
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            let description = WNDCLASSW { style: CS_DBLCLKS, lpfnWndProc: Some(procedure), hInstance: module, lpszClassName: class.as_ptr(), hbrBackground: 6 as _, ..Default::default() };
            // Fails when an earlier test registered it, which is just as good.
            RegisterClassW(&description);
            let hwnd = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, class.as_ptr(), class.as_ptr(), WS_POPUP, rect.left, rect.top, rect.width(), rect.height(), std::ptr::null_mut(), std::ptr::null_mut(), module, std::ptr::null());
            if hwnd.is_null() { return; }
            let mut child = std::ptr::null_mut();
            if edit {
                let style = WS_CHILD | WS_VISIBLE | (ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL) as u32;
                child = CreateWindowExW(0, wide("EDIT").as_ptr(), std::ptr::null(), style, 0, 0, rect.width(), rect.height(), hwnd, std::ptr::null_mut(), module, std::ptr::null());
            }
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = tell.send((hwnd as isize, child as isize));
            let mut message = MSG::default();
            while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        // SAFETY: plain query. Two signed halves, in physical pixels of the virtual desktop.
        let packed = unsafe { GetMessagePos() };
        let at = Point { x: i32::from(packed as u16 as i16), y: i32::from((packed >> 16) as u16 as i16) };
        let wheel = i32::from((wparam >> 16) as u16 as i16);
        let event = match message {
            WM_LBUTTONDOWN => Some(Seen::Down(Button::Left, at)),
            WM_RBUTTONDOWN => Some(Seen::Down(Button::Right, at)),
            WM_MBUTTONDOWN => Some(Seen::Down(Button::Middle, at)),
            WM_LBUTTONDBLCLK => Some(Seen::Double(Button::Left, at)),
            WM_RBUTTONDBLCLK => Some(Seen::Double(Button::Right, at)),
            WM_MBUTTONDBLCLK => Some(Seen::Double(Button::Middle, at)),
            WM_LBUTTONUP => Some(Seen::Up(Button::Left, at)),
            WM_RBUTTONUP => Some(Seen::Up(Button::Right, at)),
            WM_MBUTTONUP => Some(Seen::Up(Button::Middle, at)),
            WM_MOUSEMOVE => Some(Seen::Move(at)),
            WM_MOUSEWHEEL => Some(Seen::Wheel(wheel, false)),
            WM_MOUSEHWHEEL => Some(Seen::Wheel(wheel, true)),
            _ => None,
        };
        if let Some(event) = event { seen().push(event); return 0; }
        if message == WM_DESTROY {
            // SAFETY: ends the loop of this thread.
            unsafe { PostQuitMessage(0) };
            return 0;
        }
        // SAFETY: the arguments are the ones Windows gave.
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }
}
