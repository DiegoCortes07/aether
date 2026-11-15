//! HUD (T8b, T17a, T19a; S4, S13, S23, S26): what the terminal shows on its single HUD row, from real data only.
//!
//! The row is a telemetry bar (`bar`): the brand, a status chip for the observer (its signal, and its own word of the T8a
//! mapping when that says more), a second chip for Engram (`Aether::memory_status`, engram-memory S5), the stale-build
//! warning when the joined observer runs another build (S22), the radar counters and this build's version. Both chips
//! are `theme::chip`, so the two services read alike. `HudModel::line` is the observer's part as plain text (`AETHER — <observer word>`), which the tests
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

    /// The reading of the observer's chip and its accent.
    pub(super) fn reading(self) -> (&'static str, Color) {
        match self {
            Signal::Live => ("● conectado", theme::EMERALD),
            Signal::Partial => ("◐ parcial", theme::AMBER),
            Signal::Busy => ("◐ ocupado", theme::AMBER),
            Signal::Connecting => ("◌ conectando", theme::CYAN),
            Signal::Local => ("◆ local", theme::AMBER),
            Signal::Offline => ("✕ desconectado", theme::RUBY),
            Signal::Other => ("◇ estado", theme::NEUTRAL),
            Signal::None => ("○ sin señal", theme::NEUTRAL),
        }
    }

    /// True when the chip already says everything `word` says, so the word is not repeated beside it. A word with a
    /// detail (` · Motivo: …`) or of any other signal carries more than its chip and is always shown.
    fn says(self, word: &str) -> bool {
        matches!((self, word), (Signal::Live, "Observador conectado") | (Signal::Busy, "Observador ocupado") | (Signal::Connecting, "Conectando…"))
    }
}

/// Where Engram listens (`engram::DEFAULT_BASE` without its scheme): the quiet detail beside its chip.
const MEMORY_ENDPOINT: &str = "127.0.0.1:7437";

/// The reading of Engram's chip and its accent, from `Aether::memory_status` (available | offline | unknown | unavailable).
/// Only `available` is painted as working; anything else, a new state included, reads «no disponible».
pub(super) fn memory_reading(state: &str) -> (&'static str, Color) {
    match state {
        "available" => ("● disponible", theme::EMERALD),
        "offline" => ("✕ sin conexión", theme::RUBY),
        "unknown" => ("◌ comprobando", theme::CYAN),
        _ => ("○ no disponible", theme::NEUTRAL),
    }
}

/// The sessions on the radar, for the bar's counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Stats {
    pub(super) active: usize,
    pub(super) resting: usize,
}

/// The telemetry bar (S26) for `width` cells: the brand, one status chip per service (the observer, then Engram), the
/// stale-build warning in amber, the radar counters and, at the right edge, this build's version.
///
/// The observer's chip is its signal; its own word follows only when it says more than the chip (a detail, a lost or
/// partial state). `model` of `None` (no observer connection) reads «sin lectura» behind a neutral chip. `memory` is the
/// chat's Engram state (`Panel::memory_state`), `None` without a chat: then there is no Engram chip at all. Everything
/// shown is real data: no latency is measured anywhere, so none is drawn. What does not fit goes in this order: the
/// version, Engram's address, the counters, Engram's chip; the observer's chip always stays (the terminal cuts its word).
pub(super) fn bar(model: Option<&HudModel>, stats: Stats, memory: Option<&str>, width: usize) -> Line<'static> {
    let (signal, word, stale) = match model {
        Some(m) => (Signal::of(&m.word), m.word.as_str(), m.stale_build),
        None => (Signal::None, NO_READING, false),
    };
    let (reading, accent) = signal.reading();
    let mut spans = vec![Span::styled(" ✦ AETHER", Style::new().fg(theme::LAVENDER).add_modifier(Modifier::BOLD)), theme::divider()];
    spans.extend(theme::chip("Observador", reading, accent));
    if !signal.says(word) {
        spans.push(Span::styled(format!(" {word}"), Style::new().fg(if model.is_some() { theme::TEXT } else { theme::MUTED })));
    }
    if stale {
        spans.push(theme::divider());
        spans.push(Span::styled(format!("⚠ {STALE_BUILD}"), Style::new().fg(theme::AMBER).add_modifier(Modifier::BOLD)));
    }
    let used = |spans: &[Span]| spans.iter().map(Span::width).sum::<usize>();
    let engram: Vec<Span> = memory.map(memory_reading).map_or_else(Vec::new, |(reading, accent)| {
        let mut chip = vec![theme::divider()];
        chip.extend(theme::chip("Engram", reading, accent));
        chip
    });
    let endpoint = Span::styled(format!(" {MEMORY_ENDPOINT}"), Style::new().fg(theme::MUTED));
    let mut counters = Vec::new();
    if stats.active + stats.resting > 0 {
        counters.push(theme::divider());
        counters.push(Span::styled(format!("● {}", plural(stats.active, "activo", "activos")), Style::new().fg(if stats.active > 0 { theme::EMERALD } else { theme::MUTED })));
        counters.push(Span::styled(format!("  ○ {} en reposo", stats.resting), Style::new().fg(theme::MUTED)));
    }
    // The fullest set of optional segments that fits, in the order they give way; they are drawn in reading order.
    let room = width.saturating_sub(used(&spans));
    let (with_engram, with_endpoint, with_counters) = [(true, true, true), (true, false, true), (true, false, false), (false, false, false)]
        .into_iter()
        .find(|&(chip, address, count)| {
            let engram_width = if chip { used(&engram) + if address && !engram.is_empty() { endpoint.width() } else { 0 } } else { 0 };
            engram_width + if count { used(&counters) } else { 0 } <= room
        })
        .unwrap_or_default();
    if with_engram && !engram.is_empty() {
        spans.extend(engram);
        if with_endpoint {
            spans.push(endpoint);
        }
    }
    if with_counters {
        spans.append(&mut counters);
    }
    // The version is the first to go: it is drawn only beside a bar that kept everything else.
    let version = Span::styled(concat!("v", env!("CARGO_PKG_VERSION"), " "), Style::new().fg(theme::MUTED));
    let left = used(&spans);
    if with_endpoint && left + 2 + version.width() <= width {
        spans.push(Span::raw(" ".repeat(width - left - version.width())));
        spans.push(version);
    }
    Line::from(spans)
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
