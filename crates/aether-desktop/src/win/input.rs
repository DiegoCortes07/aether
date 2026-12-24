//! The hands: mouse and keyboard through `SendInput`, every event tagged as ours.
use crate::{Button, Chord, Point};

/// What our own events carry in `dwExtraInfo`, so that the hook can tell them from the user's.
pub fn tag() -> usize { todo!() }

/// Looked at between any two events of a long act; true stops it there.
pub type Halt<'a> = &'a dyn Fn() -> bool;

/// Keys and buttons that are down because of us. Dropping it, or `release`, lets go of all of them.
#[derive(Default)]
pub struct Hands { _todo: () }

impl Hands {
    pub fn click(&mut self, at: Point, button: Button, count: u8, halt: Halt) -> Result<(), String> { let _ = (at, button, count, halt); todo!() }
    pub fn moves(&mut self, at: Point) -> Result<(), String> { let _ = at; todo!() }
    pub fn drag(&mut self, path: &[Point], halt: Halt) -> Result<(), String> { let _ = (path, halt); todo!() }
    pub fn scroll(&mut self, at: Option<Point>, down: i32, right: i32, halt: Halt) -> Result<(), String> { let _ = (at, down, right, halt); todo!() }
    /// Returns how many characters were sent.
    pub fn text(&mut self, text: &str, halt: Halt) -> Result<usize, String> { let _ = (text, halt); todo!() }
    pub fn press(&mut self, chord: Chord, times: u8, halt: Halt) -> Result<(), String> { let _ = (chord, times, halt); todo!() }
    pub fn release(&mut self) { todo!() }
}

/// Lets go of every modifier and mouse button that is down. For the process that outlives a worker killed in the middle of an act.
pub fn release_everything() { todo!() }
