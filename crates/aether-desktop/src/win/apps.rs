//! Windows and applications: which are open, which has the keyboard, and how to start or bring one forward.
use crate::{Monitor, Point, Window};

/// The windows a person would see in Alt+Tab, front to back.
pub fn windows(monitors: &[Monitor]) -> Vec<Window> { let _ = monitors; todo!() }
pub fn foreground(monitors: &[Monitor]) -> Option<Window> { let _ = monitors; todo!() }
/// The top-level window that would receive a click at `at`.
pub fn under(at: Point, monitors: &[Monitor]) -> Option<Window> { let _ = (at, monitors); todo!() }
/// The best match for what the user or the model called it, among `windows`.
pub fn find<'a>(name: &str, windows: &'a [Window]) -> Option<&'a Window> { let _ = (name, windows); todo!() }
/// Brings it forward and checks that it is.
pub fn focus(hwnd: isize) -> Result<(), String> { let _ = hwnd; todo!() }
/// Starts an installed application by the name in the Start menu. Never a path, a command line or a document.
pub fn launch(name: &str) -> Result<(), String> { let _ = name; todo!() }
pub fn installed(name: &str) -> bool { let _ = name; todo!() }
/// The normal desktop is on screen: no lock screen, no elevation prompt.
pub fn desktop_ready() -> Result<(), String> { todo!() }
