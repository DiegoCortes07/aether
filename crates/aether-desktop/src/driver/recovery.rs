//! A stuck model gets a fresh view and a different way forward, not more of the same input.
use super::hands::Tally;
use crate::Act;

const REORIENT: u32 = 2;
const REPLAN: u32 = 4;
const STOP: u32 = 6;

#[derive(Default)]
pub(super) struct Recovery {
    stale: u32,
    /// Give the model one extra look (e.g. zoom to read a label), not an unlimited chain of waits.
    looked: bool,
    refresh: bool,
    reconsidered: bool,
}

impl Recovery {
    pub fn active(&self) -> bool { self.stale >= REORIENT }

    /// Re-read the windows and send a full image once per stage, even on a static screen.
    pub fn refresh(&mut self) -> bool { std::mem::take(&mut self.refresh) }

    /// A missing or slow window is not proof the task is impossible. Give the model the actual
    /// window list once, without replaying the launch or second-guessing a denial.
    pub fn reconsider(&mut self, tally: &Tally) -> bool {
        if self.reconsidered || self.active() || tally.blocked || self.stale == 0 && !tally.tried { return false; }
        if !matches!(&tally.last, Some(Act::Open { .. } | Act::Focus { .. })) { return false; }
        self.reconsidered = true;
        self.stale = REORIENT;
        self.refresh = true;
        true
    }

    pub fn observe(&mut self, tally: &Tally, looked: bool) -> Result<(), String> {
        if tally.moved {
            *self = Self::default();
        } else if !tally.tried && looked && !self.looked {
            self.looked = true;
        } else {
            self.stale += 1;
            self.refresh = matches!(self.stale, REORIENT | REPLAN);
            if self.stale >= STOP {
                return Err(format!("No avancé tras {STOP} intentos. Dejé la tarea sin terminar para no repetir acciones. {}", Self::help(tally)));
            }
        }
        Ok(())
    }

    /// Only trusted, typed outcomes choose advice. Titles, errors and command text are never instructions.
    pub fn guidance(&self, tally: &Tally) -> Option<String> {
        if !self.active() { return None; }
        let advice = if tally.blocked {
            "A refusal or missing approval is final: do not bypass it or repeat the action. Ask about remaining work or report the blocker."
        } else if self.stale + 1 == STOP {
            "Do not guess. Ask one specific question about the blocker or report what remains unfinished."
        } else if self.stale >= REPLAN {
            "Stop and replan from the goal and latest user words. Identify what is still missing. Change route or ask; never repeat an uncertain side effect."
        } else if !tally.tried && self.looked {
            "More observation alone is not helping. Identify the next unmet step and take one concrete action or ask."
        } else {
            match tally.last.as_ref() {
                Some(Act::Click { .. } | Act::Move { .. } | Act::Drag { .. }) =>
                    "Check the window and monitor first. Try a keyboard shortcut or zoom to locate a DIFFERENT target, not another nearby click.",
                Some(Act::Type { .. }) =>
                    "Do not type the text again. Inspect what appeared and which field has focus; ask if unsure.",
                Some(Act::Scroll { .. }) =>
                    "Check the scroll area. Try search or keyboard navigation instead of the same scroll.",
                Some(Act::Open { .. } | Act::Focus { .. }) =>
                    "Check current windows, their titles and monitors. Focus the exact existing window instead of relaunching, or ask.",
                Some(Act::Press { .. }) =>
                    "Inspect focus and any dialog. Use a visible control instead, without resubmitting anything.",
                None => "Talking is not progress. Take one concrete action toward the next unmet step or ask what is missing.",
            }
        };
        Some(format!("no progress for {} replies. {advice}", self.stale))
    }

    fn help(tally: &Tally) -> &'static str {
        if tally.blocked { return "Hay una acción que no se autorizó."; }
        match tally.last.as_ref() {
            Some(Act::Type { .. } | Act::Press { .. }) => "Revisa el campo activo y lo que ya se escribió.",
            Some(Act::Open { .. } | Act::Focus { .. }) => "Comprueba que la aplicación esté abierta y visible.",
            _ => "Puedes indicar la ventana o el control que falta.",
        }
    }
}
