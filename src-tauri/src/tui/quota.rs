//! Quota panel (T17a; S23, S13): the remaining quota of each provider in its own bordered box, one battery per window.
//!
//! The semantics are the desktop's `usageRow` (`ui/app.js:1278-1305`) over the quota agents Claude, Codex and Antigravity
//! (`QUOTA_AGENTS`, `ui/app.js:13`; OpenCode and DeepSeek are not quota agents):
//! - the bar fills with what is USED, clamped to 0–100 (`:1280-1286`), and the text says what is left, `100 − round(used)`
//!   (`:1287`, `:1295` «N% restante»); the colour goes brand → amber at 70 % used → red at 90 % (`:1282`, `ui/app.css:304-305`);
//! - a window whose reset time has passed reads «reiniciado» with an empty bar (`:1279-1280`, `:1295`);
//! - the reset countdown is `reinicia en <fmtIn>` while it lies in the future (`:1292`, `fmtIn` `:1176-1182`);
//! - a provider without windows reads «sin lectura»; Claude adds why, in the desktop's words (`usageCards`, `:1427-1433`,
//!   `claudeOauthHint`, `:1385-1401`). A window without a finite percent reads «sin lectura» too. Never a bar without a number (S13).
//!
//! The model (`Quota`) is plain data, width independent and compared by the tick to decide whether to redraw; `Quota::lines`
//! fits it to a panel. Every battery is exactly one row: when it does not fit, the bar shrinks first (10 → 3 cells), then the
//! reset text goes (and the bar grows back), then the bar itself; as a last resort the text is cut with «…». A panel too short
//! for the full layout (header, one row per window) falls back to one row per provider with all its windows side by side.
use super::theme;
use crate::model::Agent;
use crate::usage::{ClaudeUsageState, ClaudeUsageStatus, OauthState, PlanUsage, UsageWindow};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

#[cfg(test)]
mod tests;

pub(super) const TITLE: &str = "⚡ Cuotas";

const SIN_LECTURA: &str = "sin lectura";
const BAR_MAX: usize = 10;
const BAR_MIN: usize = 3;
/// Widest window label drawn; a longer one is cut with «…».
const LABEL_MAX: usize = 8;
const ELLIPSIS: &str = "…";

/// What the panel shows, before fitting to a size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Quota {
    pub(super) entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    /// The agent key of `theme::identity`.
    pub(super) id: &'static str,
    pub(super) name: &'static str,
    pub(super) plan: Option<String>,
    pub(super) body: Body,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Body {
    Windows(Vec<Battery>),
    /// No windows: «sin lectura», with the reason when the desktop gives one (Claude only).
    Missing { reason: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Battery {
    pub(super) label: String,
    reading: Reading,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Reading {
    /// `used` is the clamped, rounded percent; `level` comes from the unrounded value like the desktop's.
    Used { used: u8, level: Level, reset: Option<String> },
    Expired,
    Unreadable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Level {
    Ok,
    Mid,
    High,
}

impl Quota {
    /// Every provider without a reading: what the panel shows with no observer connection.
    pub(super) fn empty() -> Self {
        quota_model(&[], None, 0)
    }

    /// One plain summary per provider, the shape the session tests read.
    #[cfg(test)]
    pub(super) fn segments(&self) -> Vec<String> {
        self.entries
            .iter()
            .map(|e| match &e.body {
                Body::Windows(b) => format!("{} {}", e.name, b.iter().map(|b| format!("{} {}", b.label, b.text())).collect::<Vec<_>>().join(" · ")),
                Body::Missing { reason: Some(r) } => format!("{} {SIN_LECTURA} ({r})", e.name),
                Body::Missing { reason: None } => format!("{} {SIN_LECTURA}", e.name),
            })
            .collect()
    }

    /// The panel rows for an inner `width`×`height`. Full layout (a header and one row per window, blank rows between
    /// providers when they fit) when it fits `height`, otherwise one compact row per provider (three rows).
    pub(super) fn lines(&self, width: usize, height: usize) -> Vec<Line<'static>> {
        let full: Vec<Vec<Line<'static>>> = self.entries.iter().map(|e| e.full(width)).collect();
        let rows: usize = full.iter().map(Vec::len).sum();
        let gaps = full.len().saturating_sub(1);
        if rows + gaps <= height || rows <= height {
            let blank = rows + gaps <= height;
            let mut out = Vec::new();
            for (i, block) in full.into_iter().enumerate() {
                if i > 0 && blank {
                    out.push(Line::raw(""));
                }
                out.extend(block);
            }
            return out;
        }
        self.entries.iter().map(|e| e.compact(width)).collect()
    }
}

/// The quota panel data for the given real data. `claude` of `None` reads as the desktop's initial status
/// (`ui/app.js:344`, waiting for the status line).
pub(super) fn quota_model(usage: &[PlanUsage], claude: Option<&ClaudeUsageStatus>, now_ms: u64) -> Quota {
    let default = ClaudeUsageStatus::default();
    let claude = claude.unwrap_or(&default);
    let entries = [(Agent::Claude, "claude", "Claude"), (Agent::Codex, "codex", "Codex"), (Agent::Agy, "agy", "Antigravity")]
        .into_iter()
        .map(|(agent, id, name)| {
            let found = usage.iter().find(|u| u.agent == agent).filter(|u| !u.windows.is_empty());
            match found {
                Some(u) => Entry { id, name, plan: u.plan.clone().filter(|p| !p.trim().is_empty()), body: Body::Windows(u.windows.iter().map(|w| Battery::new(w, now_ms)).collect()) },
                None => Entry { id, name, plan: None, body: Body::Missing { reason: (agent == Agent::Claude).then(|| claude_copy(claude)) } },
            }
        })
        .collect();
    Quota { entries }
}

impl Battery {
    fn new(w: &UsageWindow, now_ms: u64) -> Self {
        let reading = if w.resets_at.is_some_and(|r| r <= now_ms) {
            Reading::Expired
        } else if !w.used_percent.is_finite() {
            Reading::Unreadable
        } else {
            let used = w.used_percent.clamp(0.0, 100.0);
            let level = if used >= 90.0 { Level::High } else if used >= 70.0 { Level::Mid } else { Level::Ok };
            let reset = w.resets_at.filter(|r| *r != 0 && *r > now_ms).map(|r| format!("reinicia en {}", fmt_in(r - now_ms)));
            Reading::Used { used: js_round(used) as u8, level, reset }
        };
        Self { label: window_label(w), reading }
    }

    pub(super) fn level(&self) -> Level {
        match self.reading {
            Reading::Used { level, .. } => level,
            _ => Level::Ok,
        }
    }

    /// «N% restante», «reiniciado» or «sin lectura».
    fn text(&self) -> String {
        match &self.reading {
            Reading::Used { used, .. } => format!("{}% restante", 100 - used),
            Reading::Expired => "reiniciado".to_string(),
            Reading::Unreadable => SIN_LECTURA.to_string(),
        }
    }

    fn reset(&self) -> Option<&str> {
        match &self.reading {
            Reading::Used { reset, .. } => reset.as_deref(),
            _ => None,
        }
    }

    /// Cells of a `cells`-wide bar that are filled; `None` when the window has no number to draw a bar from.
    fn filled(&self, cells: usize) -> Option<usize> {
        match &self.reading {
            Reading::Used { used, .. } => Some((usize::from(*used) * cells + 50) / 100),
            Reading::Expired => Some(0),
            Reading::Unreadable => None,
        }
    }

    /// This battery as one row of at most `width` cells, its label held to `label_w` cells.
    pub(super) fn row(&self, label_w: usize, width: usize) -> Row {
        let label = pad(&clip(&self.label, label_w), label_w);
        let (text, reset) = (self.text(), self.reset());
        let fixed = cells(&label) + 1 + cells(&text);
        let row = |bar: Option<usize>, reset: Option<&str>, text: String| Row {
            label: label.clone(),
            bar: bar.and_then(|c| self.filled(c).map(|f| (f, c))),
            text,
            reset: reset.map(str::to_string),
            level: self.level(),
        };
        if self.filled(BAR_MAX).is_some() {
            if let Some(reset) = reset {
                if let Some(c) = (BAR_MIN..=BAR_MAX).rev().find(|c| fixed + 1 + c + 2 + 3 + cells(reset) <= width) {
                    return row(Some(c), Some(reset), text);
                }
            }
            if let Some(c) = (BAR_MIN..=BAR_MAX).rev().find(|c| fixed + 1 + c + 2 <= width) {
                return row(Some(c), None, text);
            }
        }
        if fixed <= width {
            return row(None, None, text);
        }
        match width.checked_sub(cells(&label) + 1).filter(|room| *room > 0) {
            Some(room) => row(None, None, clip(&text, room)),
            None => Row { label: clip(&label, width), bar: None, text: String::new(), reset: None, level: self.level() },
        }
    }

    /// The compact unit `label ▕bar▏ NN%` with a `c`-cell bar.
    fn unit(&self, c: usize, brand: Color) -> Vec<Span<'static>> {
        let short = match &self.reading {
            Reading::Used { used, .. } => format!("{}%", 100 - used),
            Reading::Expired => "—".to_string(),
            Reading::Unreadable => return vec![Span::styled(self.label.clone(), Style::new().fg(Color::Gray)), Span::raw(format!(" {SIN_LECTURA}"))],
        };
        let mut spans = vec![Span::styled(format!("{} ", self.label), Style::new().fg(Color::Gray))];
        spans.extend(bar_spans(self.filled(c).unwrap_or(0), c, self.level(), brand));
        spans.push(Span::styled(format!(" {short}"), level_style(self.level())));
        spans
    }
}

/// One battery row, fitted: `label ▕bar▏ text · reset`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Row {
    label: String,
    /// Filled and total cells of the bar.
    bar: Option<(usize, usize)>,
    text: String,
    reset: Option<String>,
    level: Level,
}

impl Row {
    #[cfg(test)]
    pub(super) fn plain(&self) -> String {
        let mut out = self.label.clone();
        if let Some((filled, cells)) = self.bar {
            out.push_str(&format!(" ▕{}{}▏", "█".repeat(filled), "░".repeat(cells - filled)));
        }
        if !self.text.is_empty() {
            out.push(' ');
            out.push_str(&self.text);
        }
        if let Some(reset) = &self.reset {
            out.push_str(&format!(" · {reset}"));
        }
        out
    }

    fn spans(&self, brand: Color) -> Vec<Span<'static>> {
        let mut spans = vec![Span::styled(self.label.clone(), Style::new().fg(Color::Gray))];
        if let Some((filled, cells)) = self.bar {
            spans.push(Span::raw(" "));
            spans.extend(bar_spans(filled, cells, self.level, brand));
        }
        if !self.text.is_empty() {
            spans.push(Span::styled(format!(" {}", self.text), level_style(self.level)));
        }
        if let Some(reset) = &self.reset {
            spans.push(Span::styled(format!(" · {reset}"), Style::new().fg(theme::TIME)));
        }
        spans
    }
}

impl Entry {
    fn brand(&self) -> Color {
        theme::identity(self.id).color
    }

    fn title(&self) -> Vec<Span<'static>> {
        let mut spans = vec![Span::styled(format!("{} {}", theme::identity(self.id).icon, self.name), Style::new().fg(self.brand()).add_modifier(Modifier::BOLD))];
        if let Some(plan) = &self.plan {
            spans.push(Span::styled(format!(" · {plan}"), Style::new().fg(theme::TIME)));
        }
        spans
    }

    fn missing(reason: &Option<String>) -> Vec<String> {
        let mut rows = vec![SIN_LECTURA.to_string()];
        rows.extend(reason.iter().map(|r| format!("({r})")));
        rows
    }

    /// Header and one row per window (or per «sin lectura» line), each indented by one cell.
    fn full(&self, width: usize) -> Vec<Line<'static>> {
        let mut lines = vec![clip_line(self.title(), width)];
        match &self.body {
            Body::Windows(batteries) => {
                let label_w = batteries.iter().map(|b| cells(&b.label)).max().unwrap_or(0).min(LABEL_MAX);
                for b in batteries {
                    let mut spans = vec![Span::raw(" ")];
                    spans.extend(b.row(label_w, width.saturating_sub(1)).spans(self.brand()));
                    lines.push(Line::from(spans));
                }
            }
            Body::Missing { reason } => {
                for text in Self::missing(reason) {
                    lines.push(Line::styled(format!(" {}", clip(&text, width.saturating_sub(1))), Style::new().add_modifier(Modifier::DIM)));
                }
            }
        }
        lines
    }

    /// The whole provider on one row: shrink every bar first, then drop whole trailing windows behind « …».
    fn compact(&self, width: usize) -> Line<'static> {
        let head = self.title();
        let fits = |spans: &[Span<'static>]| Line::from(spans.to_vec()).width() <= width;
        let batteries = match &self.body {
            Body::Windows(batteries) => batteries,
            Body::Missing { reason } => {
                let mut spans = head;
                let tail = reason.as_ref().map(|r| format!(" ({r})")).unwrap_or_default();
                spans.push(Span::styled(format!(" {SIN_LECTURA}{tail}"), Style::new().add_modifier(Modifier::DIM)));
                return clip_line(spans, width);
            }
        };
        for keep in (1..=batteries.len()).rev() {
            for c in (BAR_MIN..=BAR_MAX).rev() {
                let mut spans = head.clone();
                for (i, b) in batteries[..keep].iter().enumerate() {
                    spans.push(Span::raw(if i == 0 { " " } else { "  " }));
                    spans.extend(b.unit(c, self.brand()));
                }
                if keep < batteries.len() {
                    spans.push(Span::styled(format!(" {ELLIPSIS}"), Style::new().fg(theme::TIME)));
                }
                if fits(&spans) {
                    return Line::from(spans);
                }
            }
        }
        let mut spans = head;
        spans.push(Span::raw(" "));
        spans.extend(batteries[0].unit(BAR_MIN, self.brand()));
        clip_line(spans, width)
    }
}

fn level_style(level: Level) -> Style {
    match level {
        Level::Ok => Style::new(),
        Level::Mid => Style::new().fg(theme::AMBER),
        Level::High => Style::new().fg(theme::RED).add_modifier(Modifier::BOLD),
    }
}

/// `▕████░░░░░░▏`: the fill in the level's colour (the brand's while it is fine), the rest and the caps in the border colour.
fn bar_spans(filled: usize, cells: usize, level: Level, brand: Color) -> Vec<Span<'static>> {
    let fill = match level {
        Level::Ok => brand,
        Level::Mid => theme::AMBER,
        Level::High => theme::RED,
    };
    let edge = Style::new().fg(theme::BORDER);
    let mut spans = vec![Span::styled("▕", edge)];
    if filled > 0 {
        spans.push(Span::styled("█".repeat(filled), Style::new().fg(fill)));
    }
    if cells > filled {
        spans.push(Span::styled("░".repeat(cells - filled), edge));
    }
    spans.push(Span::styled("▏", edge));
    spans
}

fn cells(text: &str) -> usize {
    Line::from(text).width()
}

fn pad(text: &str, width: usize) -> String {
    format!("{text}{}", " ".repeat(width.saturating_sub(cells(text))))
}

/// `text` cut to `width` cells, ending in «…» when something was cut.
fn clip(text: &str, width: usize) -> String {
    if cells(text) <= width {
        return text.to_string();
    }
    let mut out = String::new();
    for ch in text.chars() {
        let next = format!("{out}{ch}");
        if cells(&next) + 1 > width {
            break;
        }
        out = next;
    }
    if width == 0 { out } else { format!("{out}{ELLIPSIS}") }
}

/// A row of spans cut to `width` cells (the styles of what is kept stay).
fn clip_line(spans: Vec<Span<'static>>, width: usize) -> Line<'static> {
    let mut out: Vec<Span<'static>> = Vec::new();
    let mut used = 0;
    for span in spans {
        let w = cells(&span.content);
        if used + w <= width {
            used += w;
            out.push(span);
        } else {
            out.push(Span::styled(clip(&span.content, width - used), span.style));
            break;
        }
    }
    Line::from(out)
}

/// JavaScript `Math.round`: halves go up.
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
