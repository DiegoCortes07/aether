//! HUD (T8b, T17a, T19a; S4, S13, S23, S26): what the terminal shows on its single HUD row, from real data only.
//!
//! The row is a telemetry bar (`bar`): the brand, a status pill for the observer's state, the observer's own word (the
//! T8a mapping), the stale-build warning when the joined observer runs another build (S22), the radar counters and this
//! build's version. `HudModel::line` is the same information as plain text (`AETHER — <observer word>`), which the tests
//! read. The usage strip that used to be a second row moved to the quota panel (`quota.rs`, S23); the model still
//! carries that panel's data (`HudModel::quota`) because the 250 ms tick compares whole models to decide whether to
//! redraw, and both are built from the same observer view.
use super::quota::{quota_model, Quota};
use crate::observer::status_view::ObserverFacts;
use super::theme;
use crate::usage::{ClaudeUsageStatus, PlanUsage};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

#[cfg(test)]
mod tests;

const SEPARATOR: &str = " · ";
/// What the bar says with no observer connection.
pub(super) const NO_READING: &str = "sin lectura";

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

    /// The same model with what is left in DeepSeek in its quota panel (T20f, S27; `Quota::with_balance`). It is part of
    /// the model, so a new amount redraws on the next tick like any other change.
    pub(super) fn with_balance(mut self, report: Option<&crate::deepseek_balance::Report>) -> Self {
        self.quota = self.quota.with_balance(report);
        #[cfg(test)]
        {
            self.segments = self.quota.segments();
        }
        self
    }

    /// True when the row carries the stale-build warning, which the bar draws in amber.
    #[cfg(test)]
    pub(super) fn warns(&self) -> bool { self.stale_build }

    /// The status row as plain text.
    #[cfg(test)]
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

/// What the status pill of the bar says. The words come from the fixed tables of `observer` (a port of the desktop's
/// badge): only an exact known head maps to a signal, so nothing unknown is ever painted as live.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Signal {
    Live,
    /// Connected, but the history has a gap.
    Partial,
    Busy,
    Connecting,
    /// This window captures by itself (no shared observer).
    Local,
    Offline,
    /// A word outside the tables.
    Other,
    /// No observer connection at all: «sin lectura».
    None,
}

impl Signal {
    /// The signal of a status word: its head, before any ` · detail`.
    pub(super) fn of(word: &str) -> Self {
        match word.split(SEPARATOR).next().unwrap_or(word) {
            "Observador conectado" => Signal::Live,
            "Historial incompleto" => Signal::Partial,
            "Observador ocupado" => Signal::Busy,
            "Conectando…" => Signal::Connecting,
            "Captura local (sin observador)" => Signal::Local,
            "Sin observador" | "Conexión rechazada" | "Conexión perdida" | "Error del observador" | "Observación detenida" | "Observación caída" => Signal::Offline,
            _ => Signal::Other,
        }
    }

    /// The pill's text and accent.
    pub(super) fn pill(self) -> (&'static str, Color) {
        match self {
            Signal::Live => ("● LIVE", theme::EMERALD),
            Signal::Partial => ("◐ PARCIAL", theme::AMBER),
            Signal::Busy => ("◐ OCUPADO", theme::AMBER),
            Signal::Connecting => ("◌ CONECTANDO", theme::CYAN),
            Signal::Local => ("◆ LOCAL", theme::AMBER),
            Signal::Offline => ("✕ OFFLINE", theme::RUBY),
            Signal::Other => ("◇ ESTADO", theme::NEUTRAL),
            Signal::None => ("○ SIN SEÑAL", theme::NEUTRAL),
        }
    }
}

/// The sessions on the radar, for the bar's counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Stats {
    pub(super) active: usize,
    pub(super) resting: usize,
}

/// The telemetry bar (S26) for `width` cells: the brand, the status pill and the observer's own word, the stale-build
/// warning in amber, the radar counters and, at the right edge, this build's version. `model` of `None` (no observer
/// connection) reads «sin lectura» behind a neutral pill. Everything shown is real data: no latency is measured anywhere,
/// so none is drawn. What does not fit goes in this order: the version, then the counters; the word is cut by the terminal.
pub(super) fn bar(model: Option<&HudModel>, stats: Stats, width: usize) -> Line<'static> {
    let (signal, word, stale) = match model {
        Some(m) => (Signal::of(&m.word), m.word.as_str(), m.stale_build),
        None => (Signal::None, NO_READING, false),
    };
    let (label, accent) = signal.pill();
    let mut spans = vec![
        Span::styled(" ✦ AETHER", Style::new().fg(theme::LAVENDER).add_modifier(Modifier::BOLD)),
        theme::divider(),
        theme::pill(label, accent),
        Span::styled(format!(" {word}"), Style::new().fg(if model.is_some() { theme::TEXT } else { theme::MUTED })),
    ];
    if stale {
        spans.push(theme::divider());
        spans.push(Span::styled(format!("⚠ {STALE_BUILD}"), Style::new().fg(theme::AMBER).add_modifier(Modifier::BOLD)));
    }
    let used = |spans: &[Span]| spans.iter().map(Span::width).sum::<usize>();
    let mut counters = Vec::new();
    if stats.active + stats.resting > 0 {
        counters.push(theme::divider());
        counters.push(Span::styled(format!("● {}", plural(stats.active, "activo", "activos")), Style::new().fg(if stats.active > 0 { theme::EMERALD } else { theme::MUTED })));
        counters.push(Span::styled(format!("  ○ {} en reposo", stats.resting), Style::new().fg(theme::MUTED)));
    }
    let version = Span::styled(concat!("v", env!("CARGO_PKG_VERSION"), " "), Style::new().fg(theme::MUTED));
    if used(&spans) + used(&counters) <= width {
        spans.append(&mut counters);
    }
    let left = used(&spans);
    if left + 2 + version.width() <= width {
        spans.push(Span::raw(" ".repeat(width - left - version.width())));
        spans.push(version);
    }
    Line::from(spans)
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
