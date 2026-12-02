//! What the guided setup says, as meaning rather than as styling: a [`Tone`] tells the front end how to colour a line and the
//! text already carries its icon, so a plain pipe, a log and a test read the same as a coloured terminal.
//!
//! Icons: `✓` done, `!` needs attention, `·` information, `○` waits on the user, `●` a finished step. All are one cell wide.
use super::{Prompter, Tone};

/// The longest line the welcome and the step headers draw.
const RULE: usize = 44;

pub(crate) const STEPS: [&str; 5] = ["Entorno", "Proveedor", "Clave o inicio de sesión", "Claude Code", "Resumen"];

/// `●●○○○`: finished and current steps filled, the rest empty.
pub(crate) fn progress(step: usize) -> String {
    (1..=STEPS.len()).map(|i| if i <= step { '●' } else { '○' }).collect()
}

/// `Paso 2 de 5 · Proveedor`.
pub(crate) fn step_title(step: usize) -> String {
    format!("Paso {step} de {} · {}", STEPS.len(), STEPS[step - 1])
}

pub(crate) fn welcome(p: &mut dyn Prompter) {
    p.emit(Tone::Title, "✦ AETHER · configuración");
    p.emit(Tone::Dim, &"─".repeat(RULE));
    p.say("Te acompaño paso a paso y no cambio nada sin tu confirmación.");
    p.emit(Tone::Dim, "Ctrl+C cancela en cualquier momento.");
}

/// A step header with its progress, one sentence about it, and a blank line before and after.
pub(crate) fn step(p: &mut dyn Prompter, n: usize, blurb: &str) {
    p.say("");
    p.emit(Tone::Step, &format!("{}  {}", step_title(n), progress(n)));
    p.emit(Tone::Dim, blurb);
    p.say("");
}

pub(crate) fn ok(p: &mut dyn Prompter, text: &str) { p.emit(Tone::Ok, &format!("  ✓ {text}")); }

pub(crate) fn warn(p: &mut dyn Prompter, text: &str) { p.emit(Tone::Warn, &format!("  ! {text}")); }

pub(crate) fn info(p: &mut dyn Prompter, text: &str) { p.emit(Tone::Info, &format!("  · {text}")); }

/// Lines the user may copy (a command, a JSON block), each on its own indented line.
pub(crate) fn block(p: &mut dyn Prompter, text: &str) {
    for line in text.lines() { p.emit(Tone::Command, &format!("    {line}")); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_fills_up_to_the_current_step() {
        assert_eq!([progress(1), progress(3), progress(5)], ["●○○○○", "●●●○○", "●●●●●"]);
        assert_eq!(step_title(2), "Paso 2 de 5 · Proveedor");
    }
}
