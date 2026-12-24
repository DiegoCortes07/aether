//! Whether the screen changed, and whether it has stopped changing. Works on a small grey picture of the screen.
use std::time::{Duration, Instant};

pub const COLS: usize = 96;
pub const ROWS: usize = 54;

/// Mean brightness of each cell.
#[derive(Clone, PartialEq, Eq)]
pub struct Thumb(pub Vec<u8>);

/// From 32-bit BGRX rows of `stride` bytes. Reads a sample of each cell, not every pixel.
pub fn thumb(bgrx: &[u8], width: usize, height: usize, stride: usize) -> Thumb { let _ = (bgrx, width, height, stride); todo!() }

/// Whether a person would see a difference: a caret that blinks is not one.
pub fn changed(before: &Thumb, after: &Thumb) -> bool { let _ = (before, after); todo!() }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase { Waiting, Settled, TimedOut }

/// How long to wait after an act.
#[derive(Clone, Copy, Debug)]
pub struct Patience {
    /// No change by then: the act had no visible effect.
    pub first: Duration,
    /// Quiet for this long after a change: settled.
    pub quiet: Duration,
    pub cap: Duration,
}

/// Follows the screen after an act. Cells that never stop moving (a video, a spinner) do not hold it back.
pub struct Settle { _todo: () }

impl Settle {
    pub fn new(before: Thumb, start: Instant, patience: Patience) -> Self { let _ = (before, start, patience); todo!() }
    pub fn push(&mut self, now: Instant, thumb: &Thumb) -> Phase { let _ = (now, thumb); todo!() }
    /// Whether anything changed since the act.
    pub fn changed(&self) -> bool { todo!() }
}
