//! HUD text (T8b; S4, S13): what the terminal shows on its two HUD rows, from real data only.
//!
//! Row 1 is `AETHER — <observer word>` (the T8a mapping). Row 2 is the usage strip, a port of the
//! desktop header strip `usageStrip` (`ui/app.js:1454-1500`) over the quota agents Claude, Codex and
//! Antigravity (`QUOTA_AGENTS`, `ui/app.js:13`). Everything is plain text: never a bar, gauge or
//! invented number. A number appears only when a `PlanUsage` window carries it (the rounded percent,
//! the window length in its label, the reset countdown), and an absent agent reads «sin lectura».
//!
//! The model is width independent (`HudModel`, compared by the 250 ms tick to decide whether to
//! redraw); `lines` fits it to a width by dropping whole trailing segments and appending « …», so a
//! number is never cut in half.
use crate::model::Agent;
use crate::observer::status_view::ObserverFacts;
use crate::usage::{ClaudeUsageState, ClaudeUsageStatus, OauthState, PlanUsage, UsageWindow};
use ratatui::text::Line;

#[cfg(test)]
mod tests;

const SIN_LECTURA: &str = "sin lectura";
const SEPARATOR: &str = " · ";
const ELLIPSIS: &str = "…";

/// Row 1 suffix when the joined observer runs another build than this terminal (or reports none, as an
/// older one does): its quotas and data may not be what this build expects.
pub(super) const STALE_BUILD: &str = "observador de otra versión · reinícialo con: aether-tui --observer-stop";

/// What the HUD shows, before fitting to a width.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HudModel {
    /// The observer status word of row 1.
    pub(super) word: String,
    /// Usage units of row 2, in order; each is a whole window or a whole agent without data.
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

    /// True when row 1 carries the stale-build warning, which the renderer draws in Yellow.
    pub(super) fn warns(&self) -> bool { self.stale_build }

    /// Row 1 unfitted (the terminal clips it); row 2 fitted to `width` cells.
    pub(super) fn lines(&self, width: u16) -> Vec<String> {
        let head = format!("AETHER — {}", self.word);
        let head = if self.stale_build { format!("{head}{SEPARATOR}{STALE_BUILD}") } else { head };
        vec![head, fit(&self.segments, width)]
    }
}

/// The two HUD rows for the given real data. `claude` of `None` reads as the desktop's initial status
/// (`ui/app.js:344`, waiting for the status line).
#[cfg(test)] // production goes through `hud_model` + `HudModel::lines`; this is the one-call form the tests pin
pub(super) fn hud_lines(word: &str, usage: &[PlanUsage], claude: Option<&ClaudeUsageStatus>, now_ms: u64, width: u16) -> Vec<String> {
    hud_model(word, usage, claude, now_ms).lines(width)
}

pub(super) fn hud_model(word: &str, usage: &[PlanUsage], claude: Option<&ClaudeUsageStatus>, now_ms: u64) -> HudModel {
    let default = ClaudeUsageStatus::default();
    let claude = claude.unwrap_or(&default);
    let mut segments = Vec::new();
    // `QUOTA_AGENTS`: Claude, Codex, Antigravity; OpenCode and DeepSeek are not quota agents (ui/app.js:12-13).
    for (agent, name) in [(Agent::Claude, "Claude"), (Agent::Codex, "Codex"), (Agent::Agy, "Antigravity")] {
        let windows = usage.iter().find(|u| u.agent == agent).map(|u| u.windows.as_slice()).filter(|w| !w.is_empty());
        match windows {
            Some(windows) => {
                for (i, w) in windows.iter().enumerate() {
                    let body = window_text(w, now_ms);
                    segments.push(if i == 0 { format!("{name} {body}") } else { body });
                }
            }
            None if agent == Agent::Claude => segments.push(format!("{name} {SIN_LECTURA} ({})", claude_copy(claude))),
            None => segments.push(format!("{name} {SIN_LECTURA}")),
        }
    }
    HudModel { word: word.to_string(), segments, stale_build: false }
}

/// JavaScript `Math.round`: halves go up, also for negatives.
fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// `fmtIn` (ui/app.js:1176-1182): minutes under an hour, `Hh MMm` under 48 h, otherwise `Dd Hh`.
fn fmt_in(ms: u64) -> String {
    let m = js_round(ms as f64 / 60_000.0) as u64;
    if m < 60 {
        return format!("{m}m");
    }
    let h = m / 60;
    if h < 48 {
        return format!("{h}h {:02}m", m % 60);
    }
    format!("{}d {}h", h / 24, h % 24)
}

/// `winLabel` (ui/app.js:1262-1275) and `stripLabel` (1449-1452: "Sem" for the week). The group
/// clean-up of the desktop regexes is done word by word: drop a leading `Gemini <version> `, drop the
/// words model/models, `and` becomes `+`, spaces around `+` go.
fn window_label(w: &UsageWindow) -> String {
    if w.window_mins == Some(10_080) {
        return "Sem".to_string();
    }
    let time = match w.window_mins.filter(|m| *m != 0) {
        Some(m) if m % 1440 == 0 => format!("{}d", m / 1440),
        Some(m) if m % 60 == 0 => format!("{}h", m / 60),
        Some(m) => format!("{m}m"),
        None => String::new(),
    };
    let parts: Vec<&str> = w.label.split('·').map(str::trim).filter(|s| !s.is_empty()).collect();
    if time.is_empty() || parts.len() < 2 {
        return if time.is_empty() { w.label.clone() } else { time };
    }
    let group = clean_group(&parts[..parts.len() - 1].join(" "));
    if group.is_empty() { time } else { format!("{group} {time}") }
}

fn clean_group(group: &str) -> String {
    let mut words: Vec<&str> = group.split_whitespace().collect();
    let is_version = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '.') && s.chars().any(|c| c.is_ascii_digit());
    if words.len() > 2 && words[0].eq_ignore_ascii_case("gemini") && is_version(words[1]) {
        words.drain(..2);
    }
    let kept: Vec<&str> = words
        .into_iter()
        .filter(|w| !(w.eq_ignore_ascii_case("model") || w.eq_ignore_ascii_case("models")))
        .map(|w| if w.eq_ignore_ascii_case("and") { "+" } else { w })
        .collect();
    kept.join(" ").replace(" + ", "+").replace(" +", "+").replace("+ ", "+")
}

/// One window as the strip writes it: label, rounded percent (a dash once the window has reset), and
/// the reset countdown while it is in the future (`usageStrip` title, ui/app.js:1488-1490).
fn window_text(w: &UsageWindow, now_ms: u64) -> String {
    let label = window_label(w);
    let expired = w.resets_at.is_some_and(|r| r <= now_ms);
    if expired {
        return format!("{label} —");
    }
    if !w.used_percent.is_finite() {
        return format!("{label} {SIN_LECTURA}");
    }
    let percent = format!("{}%", js_round(w.used_percent) as i64);
    match w.resets_at.filter(|r| *r != 0 && *r > now_ms) {
        Some(r) => format!("{label} {percent} (reinicia en {})", fmt_in(r - now_ms)),
        None => format!("{label} {percent}"),
    }
}

/// Why Claude has no windows, in the desktop's words (`usageCards`, ui/app.js:1427-1433), with the
/// OAuth hint first while waiting (`claudeOauthHint`, ui/app.js:1385-1401).
fn claude_copy(status: &ClaudeUsageStatus) -> String {
    match status.state {
        ClaudeUsageState::WaitingForStatusline => oauth_hint(status).unwrap_or_else(|| "Esperando la línea de estado".to_string()),
        ClaudeUsageState::ConnectedWithoutLimits => "No se informaron límites de cuota".to_string(),
        ClaudeUsageState::Available => "Esperando a Claude…".to_string(),
    }
}

fn oauth_hint(status: &ClaudeUsageStatus) -> Option<String> {
    let o = status.oauth?;
    Some(match o.state {
        OauthState::Ok => return None,
        OauthState::TokenExpired => "Token caducado: abre Claude Code para renovarlo".to_string(),
        OauthState::NoCredentials => "Sin acceso OAuth: no hay credenciales de Claude Code".to_string(),
        OauthState::NoOauthToken => "Sin acceso OAuth: la cuenta no usa token OAuth".to_string(),
        OauthState::CredentialsInvalid => "Sin acceso OAuth: credenciales de Claude Code ilegibles".to_string(),
        OauthState::Unauthorized => "Sin acceso OAuth: Anthropic rechazó el token; abre Claude Code".to_string(),
        OauthState::RateLimited => match o.retry_in_mins.filter(|m| *m != 0) {
            Some(m) => format!("Límite de consultas, reintento en {m} min"),
            None => "Límite de consultas, se reintentará".to_string(),
        },
        OauthState::Network => "Sin conexión con el endpoint de uso; se reintenta".to_string(),
        OauthState::ParseError => "Respuesta de uso ilegible; se reintenta".to_string(),
    })
}

fn cells(text: &str) -> usize {
    Line::from(text).width()
}

/// Joins as many leading segments as fit in `width` cells. When some are dropped, ` …` closes the line
/// and itself must fit, which may drop one more; with nothing left only `…` (or nothing at width 0).
fn fit(segments: &[String], width: u16) -> String {
    let width = usize::from(width);
    let full = segments.join(SEPARATOR);
    if cells(&full) <= width {
        return full;
    }
    for keep in (1..segments.len()).rev() {
        let text = format!("{} {ELLIPSIS}", segments[..keep].join(SEPARATOR));
        if cells(&text) <= width {
            return text;
        }
    }
    if cells(ELLIPSIS) <= width { ELLIPSIS.to_string() } else { String::new() }
}
