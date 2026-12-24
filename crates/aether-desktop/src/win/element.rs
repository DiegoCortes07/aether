//! What UI Automation says of one control, quickly or not at all.
use crate::{Element, Point};

/// Owns the automation client of one thread.
pub struct Probe { _todo: () }

impl Probe {
    pub fn new() -> Option<Self> { todo!() }
    pub fn at(&self, at: Point) -> Option<Element> { let _ = at; todo!() }
    pub fn focused(&self) -> Option<Element> { todo!() }
}
