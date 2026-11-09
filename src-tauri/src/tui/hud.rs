//! HUD text (T8b, T17a; S4, S13, S23): what the terminal shows on its single HUD row, from real data only.
//!
//! The row is `AETHER — <observer word>` (the T8a mapping), followed by the stale-build warning when the joined observer
//! runs another build (S22). The usage strip that used to be a second row moved to the quota panel (`quota.rs`, S23); the
//! model still carries that panel's data (`HudModel::quota`) because the 250 ms tick compares whole models to decide whether
//! to redraw, and both are built from the same observer view.
use super::quota::{quota_model, Quota};
use crate::observer::status_view::ObserverFacts;
use crate::usage::{ClaudeUsageStatus, PlanUsage};

#[cfg(test)]
mod tests;

const SEPARATOR: &str = " · ";

/// Row suffix when the joined observer runs another build than this terminal (or reports none, as an
/// older one does): its quotas and data may not be what this build expects.
pub(super) const STALE_BUILD: &str = "observador de otra versión · reinícialo con: aether-tui --observer-stop";

/// What the HUD shows, before drawing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HudModel {
    /// The observer status word of the row.
    pub(super) word: String,
    /// The quota panel's data.
    pub(super) quota: Quota,
    /// One plain summary per provider of the quota panel, for the tests that read the session's model.
    #[cfg(test)]
    pub(super) segments: Vec<String>,
    /// The joined observer is from another build than this terminal (S22).
    stale_build: bool,
}

impl HudModel {
    /// Compares the observer's reported build with `own`. Without facts there is no observer to compare with.
    pub(super) fn with_build(mut self, observer: Option<&ObserverFacts>, own: &str) -> Self {
        self.stale_build = observer.is_some_and(|facts| facts.build.as_deref() != Some(own));
        self
    }

    /// True when the row carries the stale-build warning, which the renderer draws in Yellow.
    pub(super) fn warns(&self) -> bool { self.stale_build }

    /// The status row, unfitted (the terminal clips it).
    pub(super) fn line(&self) -> String {
        let head = format!("AETHER — {}", self.word);
        if self.stale_build { format!("{head}{SEPARATOR}{STALE_BUILD}") } else { head }
    }
}

/// The HUD for the given real data. `claude` of `None` reads as the desktop's initial status
/// (`ui/app.js:344`, waiting for the status line).
pub(super) fn hud_model(word: &str, usage: &[PlanUsage], claude: Option<&ClaudeUsageStatus>, now_ms: u64) -> HudModel {
    let quota = quota_model(usage, claude, now_ms);
    HudModel {
        word: word.to_string(),
        #[cfg(test)]
        segments: quota.segments(),
        quota,
        stale_build: false,
    }
}
