//! Strict, provider-neutral frozen specification for one fresh agent turn.
//!
//! This describes one approved attempt; it contains no session file, transcript,
//! CLI argument list, credentials, or resume identifier.

pub mod activity;

use crate::{
    Approval, ApprovalBinding, Effects, Limits, Permit, Recipe, RecipeKind,
    RecipeSource, RetryBudget, Run, Step,
};
use serde::{Deserialize, Serialize};

pub const VERSION: u8 = 1;
pub const PROFILE_CODEX: &str = "codex";
pub const PROFILE_CLAUDE: &str = "claude";
pub const PROFILE_ANTIGRAVITY: &str = "agy";
pub const PROFILE_OPENCODE: &str = "opencode";
pub const PROFILE_GENTLE_SHELL: &str = "gentle-shell";

/// Every agent a node can run, with the same ids Aether uses on the PC: id, name shown to the user, recipe name and
/// the command the approval describes. The node adds the fixed flags of each one.
const PROFILES: [(&str, &str, &str, [&str; 2]); 5] = [
    (PROFILE_CODEX, "Codex", "codex-agent", ["codex", "exec"]),
    (PROFILE_CLAUDE, "Claude", "claude-agent", ["claude", "--print"]),
    (PROFILE_ANTIGRAVITY, "Antigravity", "agy-agent", ["agy", "--input-format=stream-json"]),
    (PROFILE_OPENCODE, "OpenCode", "opencode-agent", ["opencode", "run"]),
    (PROFILE_GENTLE_SHELL, "Gentle Shell", "gentle-shell-agent", ["gentle-shell", "--print"]),
];

pub fn profiles() -> impl Iterator<Item = &'static str> { PROFILES.iter().map(|entry| entry.0) }

/// The name of an agent as the user knows it.
pub fn profile_name(profile: &str) -> Option<&'static str> {
    PROFILES.iter().find(|entry| entry.0 == profile).map(|entry| entry.1)
}

/// The recipe name frozen in the run of an agent.
pub fn recipe_name(profile: &str) -> Option<&'static str> {
    PROFILES.iter().find(|entry| entry.0 == profile).map(|entry| entry.2)
}

/// The agent a run belongs to; `None` for a build or any other recipe.
pub fn recipe_profile(recipe: &str) -> Option<&'static str> {
    PROFILES.iter().find(|entry| entry.2 == recipe).map(|entry| entry.0)
}

pub const MAX_SUMMARY_BYTES: usize = 4 * 1024;
const ACTIVE_SECS: u64 = 4 * 60 * 60;
const LOG_MB: u32 = 64;

/// A new, one-shot agent task. `summary` is supplied by the user; it is not a
/// transcript or an attempt to move an existing provider session.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentSpec {
    pub version: u8,
    pub run: Run,
    pub profile: String,
    pub summary: String,
}

impl AgentSpec {
    /// Constructs one of the supported profiles with its fixed recipe and no retries.
    pub fn new(
        id: &str,
        project: &str,
        commit: &str,
        machine: &str,
        profile: &str,
        summary: &str,
        deadline_ms: u64,
    ) -> Result<Self, String> {
        let Some((_, name, recipe_name, command)) = PROFILES.iter().find(|entry| entry.0 == profile) else {
            return Err("unsupported agent profile".into());
        };
        validate_summary(summary)?;
        if deadline_ms == 0 {
            return Err("agent deadline must be positive".into());
        }
        let limits = Limits {
            time_secs: ACTIVE_SECS,
            idle_secs: None,
            log_mb: LOG_MB,
            recheck_secs: None,
        };
        let recipe = Recipe {
            recipe: 1,
            name: (*recipe_name).into(),
            title: format!("{name} agent task"),
            kind: RecipeKind::Task,
            source: Some(RecipeSource::Project),
            steps: vec![Step {
                run: command.iter().map(|part| (*part).to_owned()).collect(),
                cwd: ".".into(),
                name: Some("agent".into()),
                tests: false,
            }],
            limits: limits.clone(),
            retry: RetryBudget::default(),
            effects: Effects::External,
            recheck: None,
            outputs: Vec::new(),
        };
        let permit = Permit {
            version: 1,
            run: id.into(),
            limits,
            retries: RetryBudget::default(),
            effects: Effects::External,
            deadline_ms,
        };
        let run = Run::new(
            id,
            project,
            commit,
            machine,
            "aether-agent",
            recipe,
            permit,
        )?;
        Ok(Self {
            version: VERSION,
            run,
            profile: profile.into(),
            summary: summary.into(),
        })
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_SUMMARY_BYTES + 64 * 1024 {
            return Err("agent spec exceeds the supported size".into());
        }
        let spec: Self = serde_json::from_slice(bytes)
            .map_err(|_| "invalid agent spec".to_owned())?;
        spec.validate()?;
        Ok(spec)
    }

    pub fn validate(&self) -> Result<(), String> {
        let run = &self.run;
        let expected = Self::new(
            &run.id, &run.project, &run.source_sha, &run.destination,
            &self.profile, &self.summary, run.permit.deadline_ms,
        )?;
        // Keep the admission and construction contracts identical, including
        // every new field added to the run type (owner, epoch, idle policy...).
        if self != &expected {
            return Err("agent spec must describe the fixed fresh agent task".into());
        }
        Ok(())
    }

    /// Binding used by `Approval::bind` and by the trusted node.
    pub fn approval_binding(&self) -> Result<ApprovalBinding, String> {
        self.validate()?;
        let recipe = serde_json::to_vec(&self.run.recipe).map_err(|_| "agent recipe unavailable")?;
        Ok(ApprovalBinding {
            project: self.run.project.clone(),
            source_sha: self.run.source_sha.clone(),
            destination: self.run.destination.clone(),
            recipe_sha: crate::sha256(&recipe),
            limits: self.run.permit.limits.clone(),
        })
    }

    pub fn approval(&self, frozen_bytes: &[u8], expires_ms: u64) -> Result<Approval, String> {
        let binding = self.approval_binding()?;
        Approval::bind(frozen_bytes, binding, expires_ms)
    }
}

fn validate_summary(summary: &str) -> Result<(), String> {
    if summary.trim().is_empty() || summary.len() > MAX_SUMMARY_BYTES || summary.chars().any(char::is_control) {
        return Err("agent summary must be nonempty, at most 4096 UTF-8 bytes, and contain no control characters".into());
    }
    // A last-line guard against common paste mistakes, not a secret scanner.
    // Only an explicitly authored summary may be sent; never derive it from logs.
    let folded = summary.to_ascii_lowercase();
    if ["bearer ", "token=", "api_key=", "password=", "ghp_", "github_pat_",
        "sk-proj-", "private key-----", "authorization:"].iter().any(|v| folded.contains(*v))
        || summary.chars().any(|c| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    {
        return Err("do not include credentials or hidden instructions in the summary".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> AgentSpec {
        AgentSpec::new("0123456789abcdef0123456789abcdef", &"a".repeat(64), &"b".repeat(40), "lab", "codex", "Fix the parser and report the changed files.", 9_000_000).unwrap()
    }

    #[test]
    fn creates_fixed_external_codex_task_and_binds_exact_frozen_bytes() {
        let spec = spec();
        assert_eq!(spec.profile, "codex");
        assert_eq!(spec.run.destination, "lab");
        assert_eq!(
            spec.run.recipe.steps[0].run,
            vec!["codex".to_owned(), "exec".to_owned()]
        );
        assert_eq!(spec.run.permit.retries, RetryBudget::default());
        let bytes = serde_json::to_vec(&spec).unwrap();
        let approval = spec.approval(&bytes, 8_000_000).unwrap();
        assert!(approval.matches(&bytes, &spec.approval_binding().unwrap(), 7_000_000));
        let changed = [bytes.as_slice(), b" "].concat();
        assert!(!approval.matches(&changed, &spec.approval_binding().unwrap(), 7_000_000));
    }

    #[test]
    fn each_agent_has_its_own_fixed_task_and_none_passes_for_another() {
        assert_eq!(profiles().collect::<Vec<_>>(), ["codex", "claude", "agy", "opencode", "gentle-shell"]);
        for profile in profiles() {
            let spec = AgentSpec::new("0123456789abcdef0123456789abcdef", &"a".repeat(64), &"b".repeat(40), "lab", profile, "Fix the parser.", 9_000_000).unwrap();
            assert_eq!(recipe_profile(&spec.run.recipe.name), Some(profile));
            assert_eq!(recipe_name(profile), Some(spec.run.recipe.name.as_str()));
            assert_eq!(spec.run.recipe.steps[0].run[0], profile);
            assert_eq!(spec.run.owner, "aether-agent");
            assert_eq!(AgentSpec::parse(&serde_json::to_vec(&spec).unwrap()).unwrap(), spec);
            for other in profiles().filter(|other| *other != profile) {
                let mut changed = spec.clone();
                changed.profile = other.into();
                assert!(AgentSpec::parse(&serde_json::to_vec(&changed).unwrap()).is_err(), "{profile} as {other}");
            }
        }
        assert_eq!(profile_name("agy"), Some("Antigravity"));
        assert_eq!(profile_name(PROFILE_OPENCODE), Some("OpenCode"));
        assert_eq!(recipe_name(PROFILE_OPENCODE), Some("opencode-agent"));
        assert_eq!(recipe_profile("opencode-agent"), Some(PROFILE_OPENCODE));
        assert_eq!((recipe_profile("release"), recipe_name("gemini"), profile_name("")), (None, None, None));
    }

    #[test]
    fn accepts_only_a_fresh_owner_and_the_frozen_limits() {
        let original = spec();
        for field in ["owner", "epoch", "idle", "recheck"] {
            let mut changed = original.clone();
            match field {
                "owner" => changed.run.owner = "aether-build".into(),
                "epoch" => changed.run.epoch = 2,
                "idle" => changed.run.recipe.limits.idle_secs = Some(15),
                _ => changed.run.recipe.limits.recheck_secs = Some(60),
            }
            changed.run.permit.limits = changed.run.recipe.limits.clone();
            assert!(AgentSpec::parse(&serde_json::to_vec(&changed).unwrap()).is_err());
        }
    }

    #[test]
    fn refuses_credential_material_in_the_handoff() {
        for text in ["Bearer sample", "token=not-a-token", "ghp_not_a_token",
            "-----BEGIN OPENSSH PRIVATE KEY-----", "OPENAI_API_KEY=something"]
        {
            assert!(validate_summary(text).is_err());
        }
    }

    #[test]
    fn rejects_other_profiles_unbounded_or_untrusted_fields_and_stale_spec() {
        assert!(AgentSpec::new("0123456789abcdef0123456789abcdef", &"a".repeat(64), &"b".repeat(40), "lab", "gemini", "task", 10).is_err());
        assert!(AgentSpec::new("0123456789abcdef0123456789abcdef", &"a".repeat(64), &"b".repeat(40), "lab", "codex", &"x".repeat(MAX_SUMMARY_BYTES + 1), 10).is_err());
        let mut value = serde_json::to_value(spec()).unwrap();
        value["argv"] = serde_json::json!(["codex", "--dangerously-bypass-approvals-and-sandbox"]);
        assert!(AgentSpec::parse(&serde_json::to_vec(&value).unwrap()).is_err());
        value = serde_json::to_value(spec()).unwrap();
        value["version"] = serde_json::json!(2);
        assert!(AgentSpec::parse(&serde_json::to_vec(&value).unwrap()).is_err());
    }
}
