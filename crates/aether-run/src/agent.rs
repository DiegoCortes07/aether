//! Strict, provider-neutral frozen specification for a fresh Codex agent turn.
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
    /// Constructs the single supported profile with a fixed recipe and no retries.
    pub fn new(
        id: &str,
        project: &str,
        commit: &str,
        machine: &str,
        profile: &str,
        summary: &str,
        deadline_ms: u64,
    ) -> Result<Self, String> {
        if profile != PROFILE_CODEX {
            return Err("only the codex profile is supported".into());
        }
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
            name: "codex-agent".into(),
            title: "Codex agent task".into(),
            kind: RecipeKind::Task,
            source: Some(RecipeSource::Project),
            steps: vec![Step {
                run: vec!["codex".into(), "exec".into()],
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
            return Err("agent spec must describe the fixed fresh Codex task".into());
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
        assert!(AgentSpec::new("0123456789abcdef0123456789abcdef", &"a".repeat(64), &"b".repeat(40), "lab", "claude", "task", 10).is_err());
        assert!(AgentSpec::new("0123456789abcdef0123456789abcdef", &"a".repeat(64), &"b".repeat(40), "lab", "codex", &"x".repeat(MAX_SUMMARY_BYTES + 1), 10).is_err());
        let mut value = serde_json::to_value(spec()).unwrap();
        value["argv"] = serde_json::json!(["codex", "--dangerously-bypass-approvals-and-sandbox"]);
        assert!(AgentSpec::parse(&serde_json::to_vec(&value).unwrap()).is_err());
        value = serde_json::to_value(spec()).unwrap();
        value["version"] = serde_json::json!(2);
        assert!(AgentSpec::parse(&serde_json::to_vec(&value).unwrap()).is_err());
    }
}
