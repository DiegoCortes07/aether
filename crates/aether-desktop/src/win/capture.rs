//! The eyes: a copy of a monitor in a few milliseconds.
use crate::diff::Thumb;
use crate::{Monitor, Rect};

pub fn monitors() -> Vec<Monitor> { todo!() }
/// Changes with the number, place, size or scale of the monitors.
pub fn layout(monitors: &[Monitor]) -> u64 { let _ = monitors; todo!() }

/// The last picture taken of one monitor, 32-bit BGRX, top row first.
pub struct Shot { pub rect: Rect, pub width: usize, pub height: usize, pub stride: usize, pub bgrx: Vec<u8> }

/// Owns the capture devices of one thread. Desktop Duplication first; GDI when it is not available.
pub struct Eyes { _todo: () }

impl Eyes {
    pub fn new() -> Self { todo!() }
    /// The screen now. A screen that has not changed gives the last picture again.
    pub fn grab(&mut self, monitor: &Monitor) -> Result<&Shot, String> { let _ = monitor; todo!() }
    pub fn thumb(&mut self, monitor: &Monitor) -> Result<Thumb, String> { let _ = monitor; todo!() }
}

/// `region` of the shot (physical pixels, inside it), scaled to `width` x `height` by averaging, as JPEG.
pub fn jpeg(shot: &Shot, region: Rect, width: u32, height: u32, quality: u8) -> Result<Vec<u8>, String> { let _ = (shot, region, width, height, quality); todo!() }
