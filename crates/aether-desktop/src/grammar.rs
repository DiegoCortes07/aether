//! The language the model acts in: one command per line, run as soon as the line is complete.
use crate::{Act, Line};

/// Parses one complete line. `Ok(None)` for a line that means nothing (blank, a code fence). The error is written for the
/// model: what was wrong and the form that works.
pub fn line(text: &str) -> Result<Option<Line>, String> { let _ = text; todo!() }

/// The command list of the system prompt. Every form shown here parses.
pub fn help() -> String { todo!() }

/// A few words in Spanish for the user: «clic», «escribe 12 caracteres», «abre spotify». Never the typed text itself.
pub fn describe<P>(act: &Act<P>) -> String { let _ = act; todo!() }
