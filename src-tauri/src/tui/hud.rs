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
//!
//! The status bar (`status_bar`) is that bar plus «PLAN» while plan mode is on (`Chat`) and the quotas that run low
//! (`HudModel::left`: the lowest share left of each provider's windows, as the quota panel reads it, and a DeepSeek
//! balance that is spent). terminal-manager S14 had it say everything («proveedor · modelo · esfuerzo · tokens/cuota ·
//! agentes · alertas»); tui-remodel S2 took back what another panel already says: the provider · model · effort is the
//! AETHER panel's title, the hosted agents are rows of the radar, and a quota that does not run low is read in the quota
//! panel. PLAN never gives way, like the pills; the quotas are the first to give way, then the sentence.
use super::quota::{quota_model, Balance, Body, Quota};
use crate::model::Agent;
use crate::observer::status_view::ObserverFacts;
use super::theme;
use crate::usage::{ClaudeUsageStatus, PlanUsage, UsageWindow};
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
    /// What is left of each quota provider (S14): its name and the lowest share left among its windows, as the quota
    /// panel says it; a provider without a reading is absent, never 0.
    left: Vec<(&'static str, u8)>,
    /// Every window under `LOW_SHARE`, for the Bandeja (bandeja S2), in the providers' order.
    lows: Vec<Low>,
}

/// A quota window that runs low (under `LOW_SHARE`): what the Bandeja lists of it (bandeja S2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Low {
    /// The agent whose brand it wears (`theme::identity`): `claude`, `codex`, `agy`.
    pub(super) agent: &'static str,
    /// The provider as the quota panel names it.
    pub(super) provider: &'static str,
    /// The window's short label, as the quota panel draws it (`5h`, `Sem`).
    pub(super) window: String,
    /// The share left, in percent.
    pub(super) left: u8,
    /// When it renews (ms since the epoch), when the reading says.
    pub(super) resets_at: Option<u64>,
}

impl HudModel {
    /// Compares the observer's reported build with `own`. Without facts there is no observer to compare with.
    pub(super) fn with_build(mut self, observer: Option<&ObserverFacts>, own: &str) -> Self {
        self.stale_build = observer.is_some_and(|facts| facts.build.as_deref() != Some(own));
        self
    }

    /// The same model with why Antigravity has no reading, as the observer said it (`Quota::with_agy`).
    pub(super) fn with_agy(mut self, status: Option<crate::usage::AgyUsageStatus>) -> Self {
        self.quota = self.quota.with_agy(status);
        #[cfg(test)]
        {
            self.segments = self.quota.segments();
        }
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

    /// The same model with what the direct API keys spent in its quota panel (`Quota::with_spend`). Part of the model,
    /// like the balance: a new sum redraws on the next tick.
    pub(super) fn with_spend(mut self, spend: &[crate::persistence::ApiSpend]) -> Self {
        self.quota = self.quota.with_spend(spend);
        #[cfg(test)]
        {
            self.segments = self.quota.segments();
        }
        self
    }

    /// The same model with the OpenCode Go subscription in its quota panel (`Quota::with_opencode_go`).
    pub(super) fn with_opencode_go(mut self, report: Option<&crate::opencode_go_usage::Report>, now_ms: u64) -> Self {
        self.quota = self.quota.with_opencode_go(report, now_ms);
        #[cfg(test)]
        {
            self.segments = self.quota.segments();
        }
        self
    }

    /// The same model without the quotas the user took off the board (`/cuotas`, `quota::shown`). Only the panel
    /// changes: the low-quota alerts still read every provider.
    pub(super) fn shown(mut self) -> Self {
        self.quota = self.quota.without(&super::quota::shown::hidden());
        #[cfg(test)]
        {
            self.segments = self.quota.segments();
        }
        self
    }

    /// The quota windows under `LOW_SHARE` (bandeja S2).
    pub(super) fn lows(&self) -> &[Low] { &self.lows }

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

/// The HUD for the given real data. `claude` of `None` reads as the initial status
/// (`ClaudeUsageStatus::default()`, waiting for the status line).
pub(super) fn hud_model(word: &str, usage: &[PlanUsage], claude: Option<&ClaudeUsageStatus>, now_ms: u64) -> HudModel {
    let quota = quota_model(usage, claude, now_ms);
    const PROVIDERS: [(Agent, &str, &str); 3] = [(Agent::Claude, "Claude", "claude"), (Agent::Codex, "Codex", "codex"), (Agent::Agy, "Antigravity", "agy")];
    let left = PROVIDERS
        .into_iter()
        .filter_map(|(agent, name, _)| usage.iter().find(|u| u.agent == agent)?.windows.iter().filter_map(|w| left_of(w, now_ms)).min().map(|left| (name, left)))
        .collect();
    let lows = PROVIDERS
        .into_iter()
        .filter_map(|(agent, provider, brand)| Some((usage.iter().find(|u| u.agent == agent)?, provider, brand)))
        .flat_map(|(plan, provider, brand)| plan.windows.iter().filter_map(move |w| {
            let left = left_of(w, now_ms).filter(|left| *left < LOW_SHARE)?;
            Some(Low { agent: brand, provider, window: super::quota::window_label(w), left, resets_at: w.resets_at })
        }))
        .collect();
    HudModel {
        word: word.to_string(),
        #[cfg(test)]
        segments: quota.segments(),
        quota,
        stale_build: false,
        left,
        lows,
    }
}

/// The share of a window that is left, as the quota panel reads it: a window that has reset is whole, one without a
/// finite share has no reading.
fn left_of(w: &UsageWindow, now_ms: u64) -> Option<u8> {
    if w.resets_at.is_some_and(|at| at <= now_ms) {
        return Some(100);
    }
    w.used_percent.is_finite().then(|| 100 - (w.used_percent.clamp(0.0, 100.0) + 0.5).floor() as u8)
}

/// What the status bar adds from AETHER's chat (terminal-manager S14, tui-remodel S2). The default adds nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Chat {
    /// Plan mode is on: AETHER may only read.
    pub(super) plan: bool,
    /// The profile of the autonomy in force for the selected project, when an automatic switch is on (`AUTO: dev`).
    pub(super) auto: Option<String>,
}

/// The share left of a quota, in percent, from which the bar names its provider (tui-remodel S2), and under which it
/// is said in ruby: the marks the bar always coloured its shares by.
pub(super) const LOW_SHARE: u8 = 30;
pub(super) const CRITICAL_SHARE: u8 = 10;
/// What the bar says before the shares that run low.
const LOW_WORDS: &str = "cuota baja: ";

/// The pill of plan mode (S14).
pub(super) const PLAN: &str = "PLAN";

/// What the status pill of the bar says. The words come from the fixed tables of `observer` (`badge`):
/// only an exact known head maps to a signal, so nothing unknown is ever painted as live.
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
    /// The sessions whose activity the user has not seen yet (terminal-manager S8: the «unread» dot of the radar).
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
/// It is `status_bar` with nothing from the chat.
#[cfg(test)]
pub(super) fn bar(model: Option<&HudModel>, stats: Stats, memory: Option<&str>, width: usize) -> Line<'static> {
    status_bar(model, stats, memory, &Chat::default(), width)
}

/// `bar` plus what `chat` says, in this order after the brand: «PLAN» (a pill that never gives way), the named
/// services, the sentence, the pills, then the quotas that run low (tui-remodel S2: one that does not is read in the
/// quota panel, never here). A provider's lowest share left is named from `LOW_SHARE` percent down, in amber, and in
/// ruby under `CRITICAL_SHARE`; a DeepSeek balance is named only once it is spent. What does not fit goes in this order:
/// the version, Engram's address, the quotas, the sentence, «en línea».
pub(super) fn status_bar(model: Option<&HudModel>, stats: Stats, memory: Option<&str>, chat: &Chat, width: usize) -> Line<'static> {
    status_bar_with_edits(model, stats, memory, chat, false, None, width)
}

/// The pills of the modes in force, in the bar's order: PLAN or EDITA (plan mode wins), then the autonomy's profile.
/// Empty with none. «Riel · Órbita» has no bar and draws these alone, beside the engine over the chat: the observer's
/// and Engram's states are not said there.
pub(super) fn modes(chat: &Chat, edits: bool) -> Vec<Span<'static>> {
    let mut pills = Vec::new();
    if chat.plan {
        pills.push(theme::pill(PLAN, theme::LAVENDER));
    } else if edits {
        pills.push(theme::pill("EDITA", theme::LAVENDER));
    }
    if let Some(profile) = chat.auto.as_deref() {
        pills.push(theme::pill(format!("AUTO: {profile}"), theme::CYAN));
    }
    pills
}

/// The bar's left part: the brand, PLAN or EDITA, and the observer's and Engram's chips when they are not well; whether
/// the observer is well, and Engram's reading when it is not available.
fn named(model: Option<&HudModel>, memory: Option<&str>, chat: &Chat, edits: bool) -> (Vec<Span<'static>>, bool, Option<(&'static str, ratatui::style::Color)>) {
    let (signal, word, stale) = match model {
        Some(m) => (Signal::of(&m.word), m.word.as_str(), m.stale_build),
        None => (Signal::None, NO_READING, false),
    };
    let observer_well = model.is_some() && signal == Signal::Live && signal.says(word) && !stale;
    let engram = memory.filter(|state| *state != MEMORY_AVAILABLE).map(memory_reading);
    let mut named = vec![Span::styled(" ✦ AETHER", Style::new().fg(theme::LAVENDER).add_modifier(Modifier::BOLD))];
    for pill in modes(chat, edits) {
        named.push(Span::raw(" "));
        named.push(pill);
    }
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
    (named, observer_well, engram)
}

pub(super) fn status_bar_with_edits(model: Option<&HudModel>, stats: Stats, memory: Option<&str>, chat: &Chat, edits: bool, process: Option<&str>, width: usize) -> Line<'static> {
    let (mut named, observer_well, engram) = named(model, memory, chat, edits);
    let muted = Style::new().fg(theme::MUTED);
    let mut sentence = Vec::new();
    if stats.sessions > 0 {
        sentence.push(Span::styled(plural(stats.sessions, "sesión", "sesiones"), Style::new().fg(theme::NEUTRAL).add_modifier(Modifier::BOLD)));
        if stats.working > 0 {
            sentence.push(Span::styled(" ·", muted));
            sentence.push(theme::pill(stats.working.to_string(), theme::EMERALD));
            sentence.push(Span::styled("trabajando", muted));
        }
    }
    // The quotas that run low (S2), each share in its level's colour, after the word that says what the numbers are.
    let mut quota: Vec<Span<'static>> = Vec::new();
    for (name, left) in model.map_or(&[][..], |m| m.left.as_slice()).iter().filter(|(_, left)| *left <= LOW_SHARE) {
        let accent = if *left < CRITICAL_SHARE { theme::RUBY } else { theme::AMBER };
        quota.push(Span::styled(format!("{}{name} ", if quota.is_empty() { LOW_WORDS } else { " · " }), muted));
        quota.push(Span::styled(format!("{left}%"), Style::new().fg(accent)));
    }
    let spent = model.and_then(|m| m.quota.entries.iter().find(|e| matches!(e.body, Body::Balance(Balance::Empty)))).map(|e| e.name.to_string());
    if let Some(name) = spent {
        quota.push(Span::styled(if quota.is_empty() { String::new() } else { " · ".to_owned() }, muted));
        quota.push(Span::styled(format!("{name} sin saldo"), Style::new().fg(theme::RUBY)));
    }
    // What needs the user, then what changed unseen (terminal-manager S8): the amber pill counts the radar's alert glyphs, the
    // cyan one its «unread» dots. Both always stay on the bar.
    let pills: Vec<Span<'static>> = [
        (stats.alerts > 0).then(|| theme::pill(plural(stats.alerts, "aviso", "avisos"), theme::AMBER)),
        (stats.unread > 0).then(|| theme::pill(format!("• {} {UNREAD_WORDS}", stats.unread), theme::CYAN)),
    ]
    .into_iter()
    .flatten()
    .collect();
    let online = observer_well && engram.is_none();
    if let Some(process) = process {
        let badge = Span::styled(format!("● {process}"), Style::new().fg(theme::AMBER));
        let divider = theme::divider();
        if named.iter().map(Span::width).sum::<usize>() + divider.width() + badge.width() <= width {
            named.extend([divider, badge]);
        } else {
            // The final fitting rung may still overflow on narrow screens with warnings.
            // Keep the live indicator in the visible part rather than beyond the right edge.
            let compact = Span::styled("● proc", Style::new().fg(theme::AMBER));
            if named[0].width() + divider.width() + compact.width() <= width {
                named.splice(1..1, [divider, compact]);
            } else {
                named.insert(0, compact);
            }
        }
    }
    // The row for one set of optional parts: what goes at the left and what is pushed to the right edge.
    let row = |version: bool, address: bool, shares: bool, counts: bool, reading: bool| {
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
        // What runs low follows what needs the user.
        if shares && !quota.is_empty() {
            left.push(theme::divider());
            left.extend(quota.iter().cloned());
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
            right.push(Span::styled(crate::version::VERSION, muted));
        }
        if !right.is_empty() {
            right.push(Span::raw(" "));
        }
        (left, right)
    };
    let used = |spans: &[Span]| spans.iter().map(Span::width).sum::<usize>();
    // The fullest row that fits, in the order its parts give way; with no room at all, the one with nothing optional.
    let ladder = [(true, true, true, true, true), (false, true, true, true, true), (false, false, true, true, true), (false, false, false, true, true), (false, false, false, false, true), (false, false, false, false, false)];
    let (mut spans, right) = ladder
        .into_iter()
        .map(|(version, address, shares, counts, reading)| row(version, address, shares, counts, reading))
        .find(|(left, right)| used(left) + if right.is_empty() { 0 } else { 2 + used(right) } <= width)
        .unwrap_or_else(|| row(false, false, false, false, false));
    if !right.is_empty() {
        spans.push(Span::raw(" ".repeat(width.saturating_sub(used(&spans) + used(&right)))));
        spans.extend(right);
    }
    Line::from(spans)
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
