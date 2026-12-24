//! What tells the user that something else is moving their mouse: a thin border and a small bar. It never takes a click or the
//! focus, and the model never sees it.
use crate::{Hud, Monitor};

pub struct Bar { _todo: () }

impl Bar {
    /// A thread with the windows, for as long as this lives.
    pub fn start() -> Result<Self, String> { todo!() }
    pub fn show(&self, hud: &Hud, monitor: &Monitor) { let _ = (hud, monitor); todo!() }
}
