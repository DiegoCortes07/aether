//! The user's own hand: tells it from ours, and hears the hotkeys from any application.
use crate::Signal;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// Low-level hooks on a thread of their own, for as long as this lives.
pub struct Watch { _todo: () }

impl Watch {
    /// `reviewing` says whether a question waits: only then are Ctrl+Alt+Enter and a single Esc answers, and kept from the
    /// application. Fails when the hooks cannot be installed: without them nothing may be operated.
    pub fn start(tag: usize, reviewing: Arc<AtomicBool>, signal: Box<dyn Fn(Signal) + Send>) -> Result<Self, String> { let _ = (tag, reviewing, signal); todo!() }
    /// Whether the user's hand is on the mouse or the keyboard now.
    pub fn human(&self) -> bool { todo!() }
}
