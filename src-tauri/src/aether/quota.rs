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
    match usage.iter().find(|u| u.agent == Agent::Agy) {
        Some(u) => push_reading(&mut out, "Antigravity", u, &[], now),
        None => out.push_str("Antigravity: sin datos (sin informe del proveedor todavía)\n"),
    }
    out.push_str(&format!("OpenCode: sin cuota del proveedor; sus cifras son gasto local (estado: {})\n", clean(opencode.state, 20)));
    if out.chars().count() > MAX_CHARS {
        out = format!("{}…", out.chars().take(MAX_CHARS - 1).collect::<String>());
    }
    out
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
}
