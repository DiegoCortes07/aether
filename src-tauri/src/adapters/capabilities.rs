//! What Aether really observes of each harness: the one declarative table behind the World coverage section, the
//! monitor's alert wording and the TUI detail line. Each value below is what the code does today; when a harness gains
//! a signal, flip that one field (and its evidence comment), then `docs/adapters.md` (a test keeps them in step).
use crate::model::Agent;
use serde::Serialize;

/// How a pending approval of the user reaches Aether while it is pending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionSignal { Hook, PtyHeuristic, Transcript, None }

/// Where the provider quota of a harness comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QuotaSource { Oauth, AppServer, UsageCmd, ProviderRollup, None }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct HarnessCapabilities {
    pub harness: &'static str,
    pub live_permission_signal: PermissionSignal,
    pub turn_end_signal: bool,
    pub provider_quota_source: QuotaSource,
    pub subagent_lineage: bool,
}

pub const CAPABILITIES: [HarnessCapabilities; 5] = [
    // Evidence: adapters/claude.rs (PermissionRequest hook, Stop -> TurnEnd), claude_oauth_usage.rs, claude_origin.rs (parent ids).
    HarnessCapabilities { harness: "claude", live_permission_signal: PermissionSignal::Hook, turn_end_signal: true, provider_quota_source: QuotaSource::Oauth, subagent_lineage: true },
    // aether/live_wait.rs: a current hosted screen only, not a native hook (Codex, OpenCode, AGY).
    // Evidence: codex_watcher.rs (task_complete/turn_aborted -> TurnEnd, spawn_parent; no PermissionRequest), codex_usage.rs (`codex app-server` JSON-RPC).
    HarnessCapabilities { harness: "codex", live_permission_signal: PermissionSignal::PtyHeuristic, turn_end_signal: true, provider_quota_source: QuotaSource::AppServer, subagent_lineage: true },
    // Evidence: opencode_session.rs (idle -> TurnEnd), opencode_watcher.rs (parentID; no PermissionRequest), opencode_usage.rs (local spend, no provider quota).
    HarnessCapabilities { harness: "opencode", live_permission_signal: PermissionSignal::PtyHeuristic, turn_end_signal: true, provider_quota_source: QuotaSource::None, subagent_lineage: true },
    // Evidence: agy_session.rs (TurnEnd on a response without tools; no PermissionRequest), agy_watcher.rs (parent ids), agy_usage.rs (`agy usage`, polled only while
    // `agy_usage::ENABLED`; it is off because agy can open a terminal window of its own).
    HarnessCapabilities { harness: "agy", live_permission_signal: PermissionSignal::PtyHeuristic, turn_end_signal: true, provider_quota_source: if crate::agy_usage::ENABLED { QuotaSource::UsageCmd } else { QuotaSource::None }, subagent_lineage: true },
    // Evidence: pi_session.rs (stopReason stop/aborted -> TurnEnd; Lineage parents), pi_live.rs (permission frames -> PermissionRequest/Resolved),
    // scripts/aether-observer.ts `ui_prompt_start`/`ui_prompt_end` (prompts raised through pi's extension UI only),
    // aether/quota.rs gentle_shell_quota (agent_for_provider attributes the session to its provider's quota).
    HarnessCapabilities { harness: "gentle-shell", live_permission_signal: PermissionSignal::Hook, turn_end_signal: true, provider_quota_source: QuotaSource::ProviderRollup, subagent_lineage: true },
];

/// The row of a harness by its id (`claude`, `codex`, `opencode`, `agy`, `gentle-shell`; `pi` is Gentle Shell).
pub fn for_harness(id: &str) -> Option<&'static HarnessCapabilities> {
    let id = if id.eq_ignore_ascii_case("pi") { "gentle-shell" } else { id };
    CAPABILITIES.iter().find(|c| c.harness.eq_ignore_ascii_case(id))
}

/// The row of a session: Gentle Shell wins over the provider family its agent carries; DeepSeek has no harness of its own.
pub fn for_agent(agent: Agent, source: Option<&str>) -> Option<&'static HarnessCapabilities> {
    if source == Some(crate::pi_session::SOURCE) { return for_harness("gentle-shell"); }
    for_harness(match agent { Agent::Claude => "claude", Agent::Codex => "codex", Agent::Opencode => "opencode", Agent::Agy => "agy", Agent::Deepseek => return None })
}

/// Same lookup from the textual agent of a session row or alert (`claude`, `codex`, …) and its source.
pub fn for_agent_name(agent: &str, source: Option<&str>) -> Option<&'static HarnessCapabilities> {
    if source == Some(crate::pi_session::SOURCE) { return for_harness("gentle-shell"); }
    for_harness(agent)
}

impl PermissionSignal {
    pub fn word(self) -> &'static str {
        match self {
            Self::Hook => "hook",
            Self::PtyHeuristic => "heurística PTY",
            Self::Transcript => "transcripción",
            Self::None => "sin señal",
        }
    }
}

impl QuotaSource {
    pub fn word(self) -> &'static str {
        match self {
            Self::Oauth => "oauth",
            Self::AppServer => "app_server",
            Self::UsageCmd => "usage_cmd",
            Self::ProviderRollup => "cuota del proveedor subyacente",
            Self::None => "sin datos",
        }
    }
}

fn yes(b: bool) -> &'static str { if b { "sí" } else { "no" } }

impl HarnessCapabilities {
    /// One line, generated from the row: `claude · permiso en vivo: hook · fin de turno: sí · cuota: oauth · subagentes: sí`.
    pub fn line(&self) -> String {
        format!(
            "{} · permiso en vivo: {} · fin de turno: {} · cuota: {} · linaje de subagentes: {}",
            self.harness, self.live_permission_signal.word(), yes(self.turn_end_signal), self.provider_quota_source.word(), yes(self.subagent_lineage),
        )
    }

    /// The same facts without the harness name, for a panel that already shows it.
    pub fn short(&self) -> String {
        format!(
            "cobertura: permiso en vivo {} · fin de turno {} · cuota {} · subagentes {}",
            self.live_permission_signal.word(), yes(self.turn_end_signal), self.provider_quota_source.word(), yes(self.subagent_lineage),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOCS: &str = include_str!("../../../docs/adapters.md");

    fn row(id: &str) -> &'static HarnessCapabilities { for_harness(id).unwrap() }

    #[test]
    fn the_table_reflects_what_each_harness_does_today() {
        use PermissionSignal as P;
        use QuotaSource as Q;
        let got: Vec<_> = CAPABILITIES.iter().map(|c| (c.harness, c.live_permission_signal, c.turn_end_signal, c.provider_quota_source, c.subagent_lineage)).collect();
        assert_eq!(got, vec![
            ("claude", P::Hook, true, Q::Oauth, true),
            ("codex", P::PtyHeuristic, true, Q::AppServer, true),
            ("opencode", P::PtyHeuristic, true, Q::None, true),
            // The AGY quota poll is off (agy_usage::ENABLED): no quota source is claimed while it is.
            ("agy", P::PtyHeuristic, true, Q::None, true),
            ("gentle-shell", P::Hook, true, Q::ProviderRollup, true),
        ]);
    }

    #[test]
    fn enums_serialize_as_the_lowercase_snake_words_of_the_spec() {
        let w = |v: &dyn Json| v.json();
        assert_eq!(w(&PermissionSignal::PtyHeuristic), "\"pty_heuristic\"");
        assert_eq!(w(&PermissionSignal::Hook), "\"hook\"");
        assert_eq!(w(&QuotaSource::AppServer), "\"app_server\"");
        assert_eq!(w(&QuotaSource::ProviderRollup), "\"provider_rollup\"");
        assert_eq!(w(&QuotaSource::UsageCmd), "\"usage_cmd\"");
    }

    trait Json { fn json(&self) -> String; }
    impl<T: Serialize> Json for T { fn json(&self) -> String { serde_json::to_string(self).unwrap() } }

    #[test]
    fn lookup_by_harness_agent_and_source() {
        assert_eq!(row("pi").harness, "gentle-shell");
        assert!(for_harness("nope").is_none());
        assert_eq!(for_agent(Agent::Codex, None).unwrap().harness, "codex");
        assert_eq!(for_agent(Agent::Codex, Some("gentle-shell")).unwrap().harness, "gentle-shell", "a Pi session wears its provider's agent");
        assert!(for_agent(Agent::Deepseek, None).is_none());
        assert_eq!(for_agent_name("agy", None).unwrap().harness, "agy");
    }

    #[test]
    fn lines_are_generated_from_the_row() {
        assert_eq!(row("claude").line(), "claude · permiso en vivo: hook · fin de turno: sí · cuota: oauth · linaje de subagentes: sí");
        assert!(row("opencode").line().contains("permiso en vivo: heurística PTY") && row("opencode").line().contains("cuota: sin datos"));
        assert!(row("codex").short().starts_with("cobertura: permiso en vivo heurística PTY"));
    }

    /// `docs/adapters.md` carries the table as `| harness | permission | turn end | quota | lineage |` rows.
    #[test]
    fn docs_agree_with_the_table_on_every_harness() {
        for c in CAPABILITIES {
            let want = format!("| {} | {} | {} | {} | {} |", c.harness, c.live_permission_signal.word(), yes(c.turn_end_signal), c.provider_quota_source.word(), yes(c.subagent_lineage));
            assert!(DOCS.contains(&want), "docs/adapters.md lacks the row: {want}");
        }
    }
}
