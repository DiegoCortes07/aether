//! HUD (T8b, T17a, T19a; S4, S13, S23, S26): what the terminal shows on its single HUD row, from real data only.
//!
//! The row is a telemetry bar (`bar`) that stays quiet while things go well (tui-constelacion S2): the brand, one
//! sentence about the sessions on the radar, one amber pill for what needs the user, and `● en línea` with this build's
//! version at the right edge. A service is named only while it is not well: a status chip for the observer (its signal,
//! and its own word of the T8a mapping when that says more), a second chip for Engram (`Aether::memory_status`,
//! engram-memory S5) and the stale-build warning when the joined observer runs another build (S22). Both chips are
//! `theme::chip`, so the two services read alike. `HudModel::line` is the observer's part as plain text (`AETHER — <observer word>`), which the tests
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

/// The sessions on the radar, for the bar's sentence (tui-constelacion S2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Stats {
    /// The sessions listed on the radar; a sub-agent is part of its session and is not counted.
    pub(super) sessions: usize,
    /// The sessions that work right now (`tree::is_working`).
    pub(super) working: usize,
    /// The lines that need the user (`tree::needs_user`): a permission wait, an error.
    pub(super) alerts: usize,
    /// The sessions whose activity the user has not seen yet (terminal-manager S8: the «unread» dot of the sky).
    pub(super) unread: usize,
}

/// The pill of the unread sessions (terminal-manager S8).
pub(super) const UNREAD_WORDS: &str = "sin leer";

/// What Engram reads while it is well: it is then not named on the bar.
const MEMORY_AVAILABLE: &str = "available";

/// The telemetry bar (S26, tui-constelacion S2) for `width` cells. It is quiet while things go well: the brand, one
/// sentence about the radar (` 6 sesiones · 3 trabajando`), one amber pill when something needs the user (` 2 avisos `),
/// one cyan pill when sessions did something the user has not seen yet (` • 3 sin leer `, terminal-manager S8) and, at
/// the right edge, `● en línea` and this build's version.
///
/// A service is named only while it is not well, right after the brand, so what is wrong is read first. The observer's
/// chip is its signal; its own word follows when it says more than the chip (a detail, a lost or partial state), and so
/// does the stale-build warning in amber. `model` of `None` (no observer connection) reads «sin lectura» behind a neutral
/// chip. `memory` is the chat's Engram state (`Panel::memory_state`), `None` without a chat: Engram's chip and where it
/// listens are drawn for any state but `available`. «en línea» is drawn only when no service is named. Everything shown
/// is real data: no latency is measured anywhere, so none is drawn. What does not fit goes in this order: the version,
/// Engram's address, the sentence, «en línea»; the pills and a named service always stay (the terminal cuts the rest).
pub(super) fn bar(model: Option<&HudModel>, stats: Stats, memory: Option<&str>, width: usize) -> Line<'static> {
    let (signal, word, stale) = match model {
        Some(m) => (Signal::of(&m.word), m.word.as_str(), m.stale_build),
        None => (Signal::None, NO_READING, false),
    };
    let muted = Style::new().fg(theme::MUTED);
    let observer_well = model.is_some() && signal == Signal::Live && signal.says(word) && !stale;
    let engram = memory.filter(|state| *state != MEMORY_AVAILABLE).map(memory_reading);
    let mut named = vec![Span::styled(" ✦ AETHER", Style::new().fg(theme::LAVENDER).add_modifier(Modifier::BOLD))];
    if !observer_well {
        let (reading, accent) = signal.reading();
        named.push(theme::divider());
        named.extend(theme::chip("Observador", reading, accent));
        if !signal.says(word) {
            named.push(Span::styled(format!(" {word}"), Style::new().fg(if model.is_some() { theme::TEXT } else { theme::MUTED })));
        }
        if stale {
            named.push(theme::divider());
            named.push(Span::styled(format!("⚠ {STALE_BUILD}"), Style::new().fg(theme::AMBER).add_modifier(Modifier::BOLD)));
        }
    }
    if let Some((reading, accent)) = engram {
        named.push(theme::divider());
        named.extend(theme::chip("Engram", reading, accent));
    }
    let mut sentence = Vec::new();
    if stats.sessions > 0 {
        sentence.push(Span::styled(plural(stats.sessions, "sesión", "sesiones"), Style::new().fg(theme::NEUTRAL)));
        if stats.working > 0 {
            sentence.push(Span::styled(format!(" · {} trabajando", stats.working), muted));
        }
    }
    // What needs the user, then what changed unseen (terminal-manager S8): the amber pill counts the sky's badges, the
    // cyan one its «unread» dots. Both always stay on the bar.
    let pills: Vec<Span<'static>> = [
        (stats.alerts > 0).then(|| theme::pill(plural(stats.alerts, "aviso", "avisos"), theme::AMBER)),
        (stats.unread > 0).then(|| theme::pill(format!("• {} {UNREAD_WORDS}", stats.unread), theme::CYAN)),
    ]
    .into_iter()
    .flatten()
    .collect();
    let online = observer_well && engram.is_none();
    // The row for one set of optional parts: what goes at the left and what is pushed to the right edge.
    let row = |version: bool, address: bool, counts: bool, reading: bool| {
        let mut left = named.clone();
        if address && engram.is_some() {
            left.push(Span::styled(format!(" {MEMORY_ENDPOINT}"), muted));
        }
        let counts = counts && !sentence.is_empty();
        if counts {
            left.push(theme::divider());
            left.extend(sentence.iter().cloned());
        }
        for (i, pill) in pills.iter().enumerate() {
            left.push(if i > 0 || counts { Span::raw("  ") } else { theme::divider() });
            left.push(pill.clone());
        }
        let mut right = Vec::new();
        if reading && online {
            right.push(Span::styled("●", Style::new().fg(theme::EMERALD)));
            right.push(Span::styled(" en línea", muted));
        }
        if version {
            if !right.is_empty() {
                right.push(Span::raw("  "));
            }
            right.push(Span::styled(concat!("v", env!("CARGO_PKG_VERSION")), muted));
        }
        if !right.is_empty() {
            right.push(Span::raw(" "));
        }
        (left, right)
    };
    let used = |spans: &[Span]| spans.iter().map(Span::width).sum::<usize>();
    // The fullest row that fits, in the order its parts give way; with no room at all, the one with nothing optional.
    let ladder = [(true, true, true, true), (false, true, true, true), (false, false, true, true), (false, false, false, true), (false, false, false, false)];
    let (mut spans, right) = ladder
        .into_iter()
        .map(|(version, address, counts, reading)| row(version, address, counts, reading))
        .find(|(left, right)| used(left) + if right.is_empty() { 0 } else { 2 + used(right) } <= width)
        .unwrap_or_else(|| row(false, false, false, false));
    if !right.is_empty() {
        spans.push(Span::raw(" ".repeat(width.saturating_sub(used(&spans) + used(&right)))));
        spans.extend(right);
    }
    Line::from(spans)
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
