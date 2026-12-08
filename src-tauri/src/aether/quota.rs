//! Provider-reported quota, as a compact section of AETHER's world.
//!
//! Only the readings the providers themselves reported are described: source, window,
//! age and confidence. A missing reading is `sin datos`, never 0 %, and OpenCode's local
//! token/cost stats are not provider quota.
use crate::assistant::clean;
use crate::model::Agent;
use crate::opencode_usage::Report;
use crate::usage::{ClaudeUsageState, ClaudeUsageStatus, OauthState, PlanUsage, UsageWindow};

const MAX_CHARS: usize = 1_200;
const MAX_WINDOWS: usize = 8;
/// The windows a provider is expected to expose; one it omits is reported as missing.
const EXPECTED: [(Agent, &str, &[(&str, u64)]); 2] = [
    (Agent::Claude, "Claude Code", &[("5 hours", 300), ("Weekly", 10_080)]),
    (Agent::Codex, "Codex", &[("5 hours", 300), ("Weekly", 10_080)]),
];

/// Bounded text appended to the world; `now` is epoch milliseconds.
pub fn brief(usage: &[PlanUsage], claude: &ClaudeUsageStatus, opencode: &Report, now: u64) -> String {
    let mut out = String::from("## Quota (provider reports only; an absent reading is sin datos, never zero)\n");
    for (agent, label, expected) in EXPECTED {
        match usage.iter().find(|u| u.agent == agent) {
            Some(u) => push_reading(&mut out, label, u, expected, now),
            None => out.push_str(&format!("{label}: sin datos ({})\n", missing_reason(agent, claude))),
        }
    }
    // Antigravity's reading is passive (the `agy` status line, `agy_statusline`): its age is in «leído hace», and a
    // reading with no window in use is no reading.
    match usage.iter().find(|u| u.agent == Agent::Agy).filter(|u| !u.windows.is_empty()) {
        Some(u) => push_reading(&mut out, "Antigravity", u, &[], now),
        None => out.push_str("Antigravity: sin datos (sin lectura de la línea de estado de agy: necesita su hook opcional y una sesión de agy abierta)\n"),
    }
    out.push_str(&format!("OpenCode: sin cuota del proveedor; sus cifras son gasto local (estado: {})\n", clean(opencode.state, 20)));
    if out.chars().count() > MAX_CHARS {
        out = format!("{}…", out.chars().take(MAX_CHARS - 1).collect::<String>());
    }
    out
}

/// Whose quota a Gentle Shell session spends: Pi reports the provider family of each session (`pi_session::agent_for_provider`),
/// and that family is the card that carries the reading. No attributable provider reads as `sin datos`, never a number.
pub fn gentle_shell_quota(agents: &[Agent]) -> String {
    let mut names: Vec<&str> = Vec::new();
    for agent in agents {
        let name = match agent {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
            Agent::Agy => "Antigravity",
            Agent::Deepseek => "DeepSeek",
            Agent::Opencode => continue,
        };
        if !names.contains(&name) { names.push(name); }
    }
    if names.is_empty() { "Gentle Shell: sin datos de cuota".to_owned() } else { format!("Gentle Shell: usa la cuota de {}", names.join(", ")) }
}

fn missing_reason(agent: Agent, claude: &ClaudeUsageStatus) -> String {
    if agent != Agent::Claude {
        return "sin informe del proveedor todavía".to_owned();
    }
    let waiting = "esperando OAuth o la línea de estado";
    let Some(oauth) = claude.oauth.filter(|o| o.state != OauthState::Ok) else {
        return match claude.state {
            ClaudeUsageState::ConnectedWithoutLimits => "conectado, no informó límites".to_owned(),
            _ => waiting.to_owned(),
        };
    };
    let why = match oauth.state {
        OauthState::NoCredentials => "sin credenciales de Claude Code".to_owned(),
        OauthState::CredentialsInvalid => "credenciales de Claude Code ilegibles".to_owned(),
        OauthState::NoOauthToken => "cuenta sin token OAuth".to_owned(),
        OauthState::TokenExpired => "token OAuth caducado".to_owned(),
        OauthState::Unauthorized => "OAuth rechazado por Anthropic".to_owned(),
        OauthState::RateLimited => match oauth.retry_in_mins {
            Some(m) => format!("límite de consultas OAuth, reintento en {m} min"),
            None => "límite de consultas OAuth".to_owned(),
        },
        OauthState::Network => "sin red hacia el endpoint OAuth".to_owned(),
        OauthState::ParseError => "respuesta OAuth ilegible".to_owned(),
        OauthState::Ok => unreachable!(),
    };
    format!("{why}; {waiting}")
}

fn push_reading(out: &mut String, label: &str, u: &PlanUsage, expected: &[(&str, u64)], now: u64) {
    let age = now.saturating_sub(u.updated_ms);
    out.push_str(&format!("{label} · fuente: {} · confianza: informe del proveedor · leído hace {}\n", clean(&u.source, 60), span(age)));
    let usable = u.windows.iter().filter(|w| w.used_percent.is_finite());
    for (name, mins) in expected {
        match usable.clone().find(|w| w.window_mins == Some(*mins)) {
            Some(w) => push_window(out, label, name, w, now),
            None => out.push_str(&format!("{label} · {name}: sin datos de esta ventana\n")),
        }
    }
    if expected.is_empty() {
        for w in usable.take(MAX_WINDOWS) {
            let name = clean(if w.label.is_empty() { "límite" } else { &w.label }, 40);
            push_window(out, label, &name, w, now);
        }
    }
}

fn push_window(out: &mut String, label: &str, name: &str, w: &UsageWindow, now: u64) {
    let reset = match w.resets_at {
        Some(t) if t > now => format!(" · reinicia en {}", span(t - now)),
        Some(_) => " · ventana reiniciada".to_owned(),
        None => String::new(),
    };
    out.push_str(&format!("{label} · {}: {:.0}% usado{}\n", clean(name, 40), w.used_percent, reset));
}

/// Short human span: seconds, minutes, hours or days, never a fabricated precision.
fn span(ms: u64) -> String {
    let s = ms / 1_000;
    if s < 60 {
        format!("{s} s")
    } else if s < 3_600 {
        format!("{} min", s / 60)
    } else if s < 172_800 {
        let (h, m) = (s / 3_600, (s % 3_600) / 60);
        if m == 0 { format!("{h} h") } else { format!("{h} h {m} min") }
    } else {
        let (d, h) = (s / 86_400, (s % 86_400) / 3_600);
        if h == 0 { format!("{d} d") } else { format!("{d} d {h} h") }
    }
}

/// Threshold at or below which a provider's remaining quota is considered low/exhausted (`falta cuota`).
pub const LOW_QUOTA_PERCENT: f64 = 15.0;

/// Minimum remaining quota percentage (`0.0..=100.0`) per provider, or `None` when no reading was reported (`sin datos`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct QuotaRemaining {
    pub claude: Option<f64>,
    pub codex: Option<f64>,
    pub agy: Option<f64>,
    pub deepseek: Option<f64>,
}

impl QuotaRemaining {
    pub fn remaining(&self, agent: Agent) -> Option<f64> {
        match agent {
            Agent::Claude => self.claude,
            Agent::Codex => self.codex,
            Agent::Agy => self.agy,
            Agent::Deepseek => self.deepseek,
            Agent::Opencode => None,
        }
    }

    /// True only when the provider reported an active limit at or below [`LOW_QUOTA_PERCENT`]; `sin datos` (`None`) is never exhausted.
    pub fn is_exhausted(&self, agent: Agent) -> bool {
        self.remaining(agent).is_some_and(|pct| pct <= LOW_QUOTA_PERCENT)
    }

    pub fn has_any(&self) -> bool {
        self.claude.is_some() || self.codex.is_some() || self.agy.is_some() || self.deepseek.is_some()
    }
}

/// Computes remaining quota percentage per provider from live `PlanUsage` readings.
pub fn remaining_from_usage(usage: &[PlanUsage], now: u64) -> QuotaRemaining {
    let min_for = |agent: Agent| -> Option<f64> {
        let u = usage.iter().find(|u| u.agent == agent)?;
        u.windows
            .iter()
            .filter(|w| w.used_percent.is_finite())
            .map(|w| {
                if w.resets_at.is_some_and(|t| t <= now) {
                    100.0
                } else {
                    (100.0 - w.used_percent).clamp(0.0, 100.0)
                }
            })
            .reduce(f64::min)
    };
    QuotaRemaining {
        claude: min_for(Agent::Claude),
        codex: min_for(Agent::Codex),
        agy: min_for(Agent::Agy),
        deepseek: min_for(Agent::Deepseek),
    }
}

/// Extracts [`QuotaRemaining`] from the rendered `brief` section (or custom quota text wired via `set_quota_source`).
pub fn remaining_from_brief(text: &str) -> QuotaRemaining {
    let mut out = QuotaRemaining::default();
    for line in text.lines() {
        let trimmed = line.trim().trim_start_matches(['-', '*', '•']).trim();
        let Some((head, tail)) = trimmed.split_once(':') else { continue };
        let prefix = head.split_once(" · ").map_or(head, |(p, _)| p).trim();
        let slot = match prefix {
            "Claude Code" | "Claude" => &mut out.claude,
            "Codex" | "OpenAI" => &mut out.codex,
            "Antigravity" | "Gemini" => &mut out.agy,
            "DeepSeek" => &mut out.deepseek,
            _ => continue,
        };
        if tail.contains("sin datos") {
            continue;
        }
        if tail.contains("ventana reiniciada") {
            *slot = Some(slot.map_or(100.0, |prev: f64| prev.min(100.0)));
            continue;
        }
        if let Some(pct_str) = tail.trim().strip_suffix("usado").or_else(|| tail.contains("usado").then(|| tail.split("usado").next().unwrap_or(""))) {
            if let Some(num_str) = pct_str.trim().strip_suffix('%') {
                let token = num_str.split_whitespace().last().unwrap_or("");
                if let Ok(used) = token.parse::<f64>() {
                    if used.is_finite() {
                        let rem = (100.0 - used).clamp(0.0, 100.0);
                        *slot = Some(slot.map_or(rem, |prev: f64| prev.min(rem)));
                    }
                }
            }
            continue;
        }
        for segment in tail.split(';') {
            let seg = segment.trim();
            if let Some(after_resta) = seg.split("resta ").nth(1) {
                let num_token = after_resta.split('%').next().unwrap_or("").trim();
                if let Ok(rem) = num_token.parse::<f64>() {
                    if rem.is_finite() {
                        let clamped = rem.clamp(0.0, 100.0);
                        *slot = Some(slot.map_or(clamped, |prev: f64| prev.min(clamped)));
                    }
                }
            } else if let Some(after_dollar) = seg.split('$').nth(1) {
                let num_token: String = after_dollar.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                if let Ok(balance) = num_token.parse::<f64>() {
                    if balance.is_finite() {
                        let rem = if balance > 0.0 { 100.0 } else { 0.0 };
                        *slot = Some(slot.map_or(rem, |prev: f64| prev.min(rem)));
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::{ClaudeUsageState, UsageWindow};

    fn snapshot(agent: Agent, windows: Vec<UsageWindow>, updated: u64, source: &str) -> PlanUsage {
        PlanUsage { agent, plan: None, windows, updated_ms: updated, source: source.into() }
    }

    #[test]
    fn missing_readings_are_sin_datos_and_never_zero() {
        let text = brief(&[], &ClaudeUsageStatus::default(), &Report::default(), 10_000);
        assert!(text.starts_with("## Quota"));
        assert!(text.contains("sin datos"));
        assert!(!text.contains("0 %"), "missing must not become zero");
        assert!(text.contains("Claude Code") && text.contains("esperando OAuth o la línea de estado"));
        assert!(text.contains("Codex") && text.contains("Antigravity"));
        assert!(text.contains("OpenCode") && text.contains("gasto local"));
    }

    #[test]
    fn a_reading_carries_source_window_confidence_and_age() {
        let u = snapshot(Agent::Codex, vec![UsageWindow { label: "5 hours".into(), used_percent: 37.0, window_mins: Some(300), resets_at: Some(3_661_000) }], 1_000, "Codex app-server");
        let text = brief(&[u], &ClaudeUsageStatus::default(), &Report::default(), 61_000);
        assert!(text.contains("Codex · 5 hours: 37% usado"));
        assert!(text.contains("fuente: Codex app-server"));
        assert!(text.contains("confianza: informe del proveedor"));
        assert!(text.contains("leído hace 1 min"));
        assert!(text.contains("reinicia en 1 h"));
        assert!(text.contains("sin datos de esta ventana"), "the absent weekly window is not zero");
    }

    #[test]
    fn claude_explains_why_it_has_no_limits() {
        let status = ClaudeUsageStatus { state: ClaudeUsageState::ConnectedWithoutLimits, last_received_ms: Some(5_000), oauth: None };
        assert!(brief(&[], &status, &Report::default(), 10_000).contains("no informó límites"));
    }

    #[test]
    fn claude_names_the_oauth_failure_instead_of_waiting() {
        use crate::usage::{OauthState, OauthStatus};
        let mk = |state, retry| ClaudeUsageStatus::default().with_oauth(OauthStatus { state, retry_in_mins: retry }, 1);
        let expired = brief(&[], &mk(OauthState::TokenExpired, None), &Report::default(), 10_000);
        assert!(expired.contains("sin datos") && expired.contains("token OAuth caducado"), "{expired}");
        let limited = brief(&[], &mk(OauthState::RateLimited, Some(10)), &Report::default(), 10_000);
        assert!(limited.contains("límite de consultas") && limited.contains("10 min"), "{limited}");
        assert!(!expired.contains("0 %") && !limited.contains("0 %"));
    }

    #[test]
    fn opencode_local_stats_are_never_called_provider_quota() {
        let report = Report { state: "ready", updated_ms: 9_000, snapshot: None };
        let text = brief(&[], &ClaudeUsageStatus::default(), &report, 10_000);
        assert!(text.contains("gasto local") && text.contains("ready"));
        assert!(!text.contains("OpenCode · "), "no window is invented for OpenCode");
    }

    #[test]
    fn the_section_stays_bounded() {
        let windows = (0..40).map(|i| UsageWindow { label: format!("w{i}"), used_percent: i as f64, window_mins: None, resets_at: None }).collect();
        let u = snapshot(Agent::Agy, windows, 1_000, "Antigravity /usage");
        let text = brief(&[u], &ClaudeUsageStatus::default(), &Report::default(), 2_000);
        assert!(text.chars().count() <= 1_200, "bounded section");
        assert!(text.contains("w7") && !text.contains("w8 "), "at most eight windows per agent");
    }

    #[test]
    fn remaining_quota_is_extracted_from_usage_and_brief_without_treating_sin_datos_as_zero() {
        let usage = vec![
            snapshot(Agent::Claude, vec![UsageWindow { label: "5 hours".into(), used_percent: 94.0, window_mins: Some(300), resets_at: Some(90_000) }], 1_000, "Claude OAuth"),
            snapshot(Agent::Codex, vec![UsageWindow { label: "5 hours".into(), used_percent: 20.0, window_mins: Some(300), resets_at: Some(90_000) }], 1_000, "Codex app-server"),
            snapshot(Agent::Agy, vec![UsageWindow { label: "Gemini 4 Neon · weekly".into(), used_percent: 12.0, window_mins: Some(10_080), resets_at: Some(90_000) }], 1_000, "Antigravity /usage"),
        ];
        let direct = remaining_from_usage(&usage, 10_000);
        assert_eq!(direct.claude, Some(6.0));
        assert_eq!(direct.codex, Some(80.0));
        assert_eq!(direct.agy, Some(88.0));
        assert_eq!(direct.deepseek, None);
        assert!(direct.is_exhausted(Agent::Claude));
        assert!(!direct.is_exhausted(Agent::Codex));
        assert!(!direct.is_exhausted(Agent::Deepseek), "sin datos is never exhausted");

        let rendered = brief(&usage, &ClaudeUsageStatus::default(), &Report::default(), 10_000);
        let parsed = remaining_from_brief(&rendered);
        assert_eq!(parsed, direct);
    }

    #[test]
    fn antigravity_without_a_window_in_use_is_sin_datos_and_says_where_its_reading_comes_from() {
        const MISSING: &str = "Antigravity: sin datos (sin lectura de la línea de estado de agy: necesita su hook opcional y una sesión de agy abierta)";
        let no_windows = snapshot(Agent::Agy, vec![], 9_000, "Antigravity status line");
        for usage in [vec![], vec![no_windows]] {
            let text = brief(&usage, &ClaudeUsageStatus::default(), &Report::default(), 10_000);
            assert!(text.lines().any(|l| l == MISSING), "{text}");
        }
        let window = UsageWindow { label: "5 hours".into(), used_percent: 38.0, window_mins: Some(300), resets_at: Some(90_000) };
        let text = brief(&[snapshot(Agent::Agy, vec![window], 9_000, "Antigravity status line")], &ClaudeUsageStatus::default(), &Report::default(), 10_000);
        assert!(text.lines().any(|l| l.starts_with("Antigravity") && l.contains("Antigravity status line") && !l.contains("sin datos")), "{text}");
    }

    // odd/tasks/aether-c2-observability-parity.md S6/S10.
    #[test]
    fn no_agent_without_a_reported_quota_renders_zero_percent() {
        let text = brief(&[], &ClaudeUsageStatus::default(), &Report::default(), 10_000);
        assert!(!text.contains("0 %") && !text.contains("0%"), "{text}");
        for label in ["Claude Code", "Codex", "Antigravity"] {
            assert!(text.lines().any(|l| l.starts_with(label) && l.contains("sin datos")), "{label}: {text}");
        }
    }

    #[test]
    fn opencode_says_it_has_no_provider_quota_apart_from_its_local_spend() {
        let text = brief(&[], &ClaudeUsageStatus::default(), &Report::default(), 10_000);
        let line = text.lines().find(|l| l.starts_with("OpenCode")).expect("an OpenCode line");
        assert!(line.contains("sin cuota del proveedor") && line.contains("gasto local"), "{line}");
        assert!(!line.contains('%'), "{line}");
    }

    #[test]
    fn gentle_shell_says_whose_quota_it_uses_or_sin_datos() {
        assert_eq!(gentle_shell_quota(&[Agent::Codex]), "Gentle Shell: usa la cuota de Codex");
        assert_eq!(gentle_shell_quota(&[Agent::Claude, Agent::Codex, Agent::Claude]), "Gentle Shell: usa la cuota de Claude Code, Codex");
        assert_eq!(gentle_shell_quota(&[Agent::Agy]), "Gentle Shell: usa la cuota de Antigravity");
        assert_eq!(gentle_shell_quota(&[]), "Gentle Shell: sin datos de cuota");
        assert_eq!(gentle_shell_quota(&[Agent::Opencode]), "Gentle Shell: sin datos de cuota", "no provider quota to borrow");
    }
}
