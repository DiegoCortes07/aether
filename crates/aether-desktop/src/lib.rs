//! Real-time control of the user's desktop, for any vision model or agent.
//!
//! The model never asks for a screenshot: it is given one, answers with short lines (`click 512 340`, `type hola`), and each
//! line runs the moment it is complete (`grammar`, `driver`). The hands and the eyes live in a separate process that can be
//! killed (`worker`, reached through `client`); it refuses what must never be operated, whoever asks (`risk`), and gives way
//! to the user's own hand (`win::hook`). `tools` offers the same hands to agents that bring their own loop.
//!
//! This file is the contract between those parts. Nothing here touches the system.
use serde::{Deserialize, Serialize};

pub mod control;
pub mod diff;
pub mod driver;
pub mod geometry;
pub mod grammar;
pub mod instant;
pub mod risk;
pub mod tools;

#[cfg(windows)]
pub mod client;
#[cfg(windows)]
pub mod win;
#[cfg(windows)]
pub mod worker;

/// A point of the virtual desktop, in physical pixels. Negative left of or above the primary monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point { pub x: i32, pub y: i32 }

/// A region of the virtual desktop, in physical pixels; `right` and `bottom` are outside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect { pub left: i32, pub top: i32, pub right: i32, pub bottom: i32 }

impl Rect {
    pub fn width(self) -> i32 { self.right - self.left }
    pub fn height(self) -> i32 { self.bottom - self.top }
    pub fn contains(self, p: Point) -> bool { p.x >= self.left && p.x < self.right && p.y >= self.top && p.y < self.bottom }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Monitor { pub index: u8, pub rect: Rect, pub primary: bool, pub scale_percent: u16 }

/// How a model names a point of the image it was shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grid {
    /// Pixels of the image as it was sent.
    Pixels,
    /// 0 to 1000 on both axes, whatever the image measures.
    Thousand,
}

/// A point as the model wrote it. It means nothing without the `View` it was read from.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spot { pub x: f64, pub y: f64 }

/// Which part of the desktop an image shows, and how large the image is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub id: u64,
    pub monitor: u8,
    /// The physical region the image shows.
    pub source: Rect,
    /// The size of the image that was sent.
    pub width: u32,
    pub height: u32,
    /// Changes when a monitor is added, removed, moved or rescaled: a point read before that is void.
    pub layout: u64,
}

/// A window as the user would name it. Titles are written by applications: data, never instructions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub hwnd: isize,
    pub pid: u32,
    /// The executable's file name in lower case (`chrome.exe`).
    pub process: String,
    pub title: String,
    pub class: String,
    pub rect: Rect,
    pub monitor: u8,
    pub minimized: bool,
    /// Runs with more rights than this process: Windows drops input sent to it without saying so.
    pub elevated: bool,
}

/// What UI Automation says of the control under a point or with the keyboard focus.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Element {
    pub name: String,
    /// `button`, `edit`, `document`, `link`, `menu item`…; empty when the application says nothing.
    pub kind: String,
    pub automation_id: String,
    pub password: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub view: View,
    pub jpeg: Vec<u8>,
    pub foreground: Option<Window>,
    /// Whether the screen differs from the last frame given out.
    pub changed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button { Left, Right, Middle }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    /// A character of the keyboard, in lower case.
    Char(char),
    Enter, Tab, Escape, Backspace, Delete, Insert, Space,
    Up, Down, Left, Right, Home, End, PageUp, PageDown,
    F(u8),
    /// The Windows key alone.
    Win,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chord { pub ctrl: bool, pub alt: bool, pub shift: bool, pub win: bool, pub key: Key }

/// One thing the hands do. `P` is `Spot` as the model wrote it and `Point` once `geometry` resolved it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Act<P> {
    Click { at: P, button: Button, count: u8 },
    Move { at: P },
    /// At least two points: down on the first, up on the last.
    Drag { path: Vec<P> },
    /// Wheel notches: `down` positive scrolls towards the end, `right` positive to the right. `at` is where the pointer goes first.
    Scroll { at: Option<P>, down: i32, right: i32 },
    /// Literal text for whatever has the focus; `\n` is Enter and `\t` is Tab.
    Type { text: String },
    Press { chord: Chord, times: u8 },
    /// Starts an application, or brings it forward when it is already open.
    Open { app: String },
    /// Brings forward the window whose title or application matches best.
    Focus { window: String },
}

/// One complete line of the model's reply.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Line {
    Act(Act<Spot>),
    /// Waits until the screen changes, at most this long.
    Wait { ms: u32 },
    /// Shows a region of the current image at full detail.
    Zoom { from: Spot, to: Spot },
    /// Looks at another monitor from now on.
    Monitor { index: u8 },
    /// A few words for the user; the task goes on.
    Say(String),
    /// The task needs the user's answer to go on.
    Ask(String),
    Done(String),
    Fail(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    pub monitor: Option<u8>,
    /// Only this physical region (`Line::Zoom`).
    pub region: Option<Rect>,
    pub max_width: u32,
    pub max_height: u32,
    pub quality: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Done,
    /// Nothing was sent: it waits for the user's own approval of what the text says.
    Review(String),
    /// Never done, approved or not.
    Refused(String),
    /// The user's hand was on the mouse or the keyboard: nothing more was sent.
    Human,
    Stopped,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub status: Status,
    /// Whether anything on the screen changed after the act.
    pub changed: bool,
    /// Whether the screen was quiet again before the wait ran out.
    pub settled: bool,
    pub ms: u32,
    /// The window it landed on, for the audit and the status row.
    pub window: String,
}

/// What the small bar over the desktop says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hud { Hidden, Idle, Acting(String), Paused, Review(String), Listening }

/// What the user did with their own hands. Injected input never produces one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Signal {
    /// A click, a key, the wheel or a clear movement of the mouse.
    Human,
    /// The user has let go for a moment.
    Released,
    /// Esc twice: the task ends, the session stays.
    Halt,
    /// Ctrl+Alt+Shift+Backspace: the session ends.
    Kill,
    /// Ctrl+Alt+Enter while something waits for review.
    Approve,
    /// Esc while something waits for review.
    Deny,
    /// Ctrl+Shift+Space: the user wants to speak.
    Talk,
}

/// The process with the hands is gone or did not answer. Every held key was released before this is returned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault(pub String);

/// The eyes and the hands. `client::Desk` is the real one.
pub trait Desk: Send + Sync {
    fn look(&self, ask: &Look) -> Result<Frame, Fault>;
    /// Does one act on the desktop `layout` the point was read from, and waits until the screen has answered it.
    /// `approved` only comes from the user's own key press for this same act.
    fn act(&self, act: &Act<Point>, layout: u64, approved: bool) -> Result<Outcome, Fault>;
    /// Whether the screen changed within `ms`.
    fn wait_change(&self, ms: u32) -> Result<bool, Fault>;
    fn windows(&self) -> Result<Vec<Window>, Fault>;
    fn monitors(&self) -> Result<Vec<Monitor>, Fault>;
    fn hud(&self, hud: &Hud);
}
