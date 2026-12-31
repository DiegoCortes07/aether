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

/// A dispatch choice independent of the model and its reasoning level, shared by local and VM launches.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LaunchMode {
    Swarm,
    Ultracode,
}

impl LaunchMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Swarm => "swarm",
            Self::Ultracode => "ultracode",
        }
    }

    pub fn validate(self, profile: &str) -> Result<(), String> {
        match (self, profile) {
            (Self::Swarm, PROFILE_ANTIGRAVITY) | (Self::Ultracode, PROFILE_CLAUDE) => Ok(()),
            _ => Err("unsupported launch mode for this agent".into()),
        }
    }
}

/// The single prompt for an explicitly approved Antigravity swarm. A slash in the task can never replace the command.
pub fn swarm_prompt(task: &str) -> String {
    let mut body = task.trim_start();
    loop {
        let (word, rest) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
        if !word.eq_ignore_ascii_case("/swarm") { break; }
        body = rest.trim_start();
    }
    format!("/swarm {body}")
}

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
/// The whole brief of a task. The longest one written by Aether so far takes 19 KB.
pub const MAX_HANDOFF_BYTES: usize = 64 * 1024;
/// A frozen spec as JSON: its brief may take twice its size there, since each quote, backslash, line break or tab is
/// written with two characters.
pub const MAX_SPEC_BYTES: usize = MAX_SUMMARY_BYTES + 64 * 1024 + 2 * MAX_HANDOFF_BYTES;
/// What a node announces when it takes the brief of a task (`AgentSpec::handoff`).
pub const HANDOFF_CAPABILITY: &str = "agent_handoff";
/// What a node announces when it applies per-run model and effort overrides (`AgentSpec::model`, `AgentSpec::effort`).
pub const OPTIONS_CAPABILITY: &str = "agent_launch_options";
/// The node applies the approved, provider-specific launch mode.
pub const MODE_CAPABILITY: &str = "agent_launch_mode";
const MAX_MODEL_BYTES: usize = 100;
const MAX_EFFORT_BYTES: usize = 64;
/// What an agent node announces when it supports multiple concurrent agent runs on the same account.
pub const CONCURRENCY_CAPABILITY: &str = "agent_concurrency";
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
    /// The whole brief, in several lines: the agent receives it instead of `summary`, which stays as the short name of the
    /// task. A task without one keeps the bytes, and so the hash, of a spec that does not know this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<String>,
    /// Marks a non-interactive automated repair turn inside Cloud Delivery. Omitted when false to preserve v1 wire bytes.
    #[serde(default, skip_serializing_if = "is_false")]
    pub repair: bool,
    /// Optional model override for this run. Omitted when None to preserve v1 wire bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Optional reasoning effort for this run. Omitted when None to preserve v1 wire bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Explicit dispatch mode. Omission preserves the bytes approved for ordinary v1 launches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<LaunchMode>,
}

fn is_false(flag: &bool) -> bool { !*flag }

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
            handoff: None,
            repair: false,
            model: None,
            effort: None,
            mode: None,
        })
    }

    /// The same task with its whole brief.
    pub fn with_handoff(mut self, handoff: &str) -> Result<Self, String> {
        validate_handoff(handoff)?;
        self.handoff = Some(handoff.into());
        Ok(self)
    }

    /// Marks this task as a non-interactive automated repair turn.
    pub fn with_repair(mut self, repair: bool) -> Self {
        self.repair = repair;
        self
    }

    /// Overrides the agent's model for this run.
    pub fn with_model(mut self, model: &str) -> Result<Self, String> {
        validate_model(&self.profile, model)?;
        self.model = Some(model.into());
        Ok(self)
    }

    /// Sets the reasoning effort for this run.
    pub fn with_effort(mut self, effort: &str) -> Result<Self, String> {
        validate_effort(&self.profile, effort)?;
        if self.repair && self.profile == PROFILE_CLAUDE && effort == LaunchMode::Ultracode.as_str() {
            return Err("agent repair cannot request a launch mode".into());
        }
        self.effort = Some(effort.into());
        Ok(self)
    }

    pub fn with_mode(mut self, mode: LaunchMode) -> Result<Self, String> {
        mode.validate(&self.profile)?;
        if self.repair { return Err("agent repair cannot request a launch mode".into()); }
        self.mode = Some(mode);
        Ok(self)
    }

    /// What the agent has to do, as it receives it.
    pub fn task(&self) -> &str { self.handoff.as_deref().unwrap_or(&self.summary) }

    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_SPEC_BYTES {
            return Err("agent spec exceeds the supported size".into());
        }
        let spec: Self = serde_json::from_slice(bytes)
            .map_err(|_| "invalid agent spec".to_owned())?;
        spec.validate()?;
        Ok(spec)
    }

    pub fn validate(&self) -> Result<(), String> {
        let run = &self.run;
        let mut expected = Self::new(
            &run.id, &run.project, &run.source_sha, &run.destination,
            &self.profile, &self.summary, run.permit.deadline_ms,
        )?;
        if let Some(handoff) = &self.handoff { expected = expected.with_handoff(handoff)?; }
        if self.repair { expected = expected.with_repair(true); }
        if let Some(model) = &self.model { expected = expected.with_model(model)?; }
        if let Some(effort) = &self.effort { expected = expected.with_effort(effort)?; }
        if let Some(mode) = self.mode { expected = expected.with_mode(mode)?; }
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

pub fn validate_model(profile: &str, model: &str) -> Result<(), String> {
    let ok_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '/' | '@' | '+' | '-');
    let ok = (1..=MAX_MODEL_BYTES).contains(&model.len())
        && !model.starts_with(['-', '.'])
        && !model.contains("..")
        && model.chars().all(ok_char);
    if !ok {
        return Err("invalid agent model".into());
    }
    if profile == PROFILE_OPENCODE {
        let Some((provider, name)) = model.split_once('/') else {
            return Err("OpenCode model must be an explicit provider/model id".into());
        };
        let valid_part = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
        if !valid_part(provider) || !valid_part(name) {
            return Err("OpenCode model must be an explicit provider/model id".into());
        }
    }
    Ok(())
}

pub fn validate_effort(profile: &str, effort: &str) -> Result<(), String> {
    if matches!(profile, PROFILE_ANTIGRAVITY | PROFILE_OPENCODE) {
        return Err("reasoning effort is not supported as a separate flag for this agent".into());
    }
    let ok_char = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.');
    let ok = (1..=MAX_EFFORT_BYTES).contains(&effort.len())
        && effort.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && !effort.contains("..")
        && effort.chars().all(ok_char);
    if !ok {
        return Err("invalid agent reasoning effort".into());
    }
    Ok(())
}

pub fn validate_summary(summary: &str) -> Result<(), String> {
    if summary.trim().is_empty() || summary.len() > MAX_SUMMARY_BYTES || summary.chars().any(char::is_control) {
        return Err("agent summary must be nonempty, at most 4096 UTF-8 bytes, and contain no control characters".into());
    }
    // A last-line guard against common paste mistakes, not a secret scanner.
    // Only an explicitly authored summary may be sent; never derive it from logs.
    let folded = summary.to_ascii_lowercase();
    if ["bearer ", "token=", "api_key=", "password=", "ghp_", "github_pat_",
        "sk-proj-", "private key-----", "authorization:"].iter().any(|v| folded.contains(*v))
        || summary.chars().any(reorders)
    {
        return Err("do not include credentials or hidden instructions in the summary".into());
    }
    Ok(())
}

/// Characters that make a text read differently from what it says.
pub fn reorders(c: char) -> bool { matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') }

/// Whoever writes the brief masks its credentials first; this is the same last-line guard as the one of the summary. A
/// brief may talk about `password=` or a bearer token, so there only a name with a value beside it counts.
pub fn validate_handoff(handoff: &str) -> Result<(), String> {
    if handoff.trim().is_empty() || handoff.len() > MAX_HANDOFF_BYTES
        || handoff.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err("agent handoff must be nonempty, at most 65536 UTF-8 bytes, and contain no control characters but line breaks and tabs".into());
    }
    let folded = handoff.to_ascii_lowercase();
    let valued = |mark: &str| folded.match_indices(mark).any(|(at, _)| {
        let value = folded[at + mark.len()..].trim_start_matches([' ', '"', '\'', '`']);
        value.bytes().take_while(|b| b.is_ascii_alphanumeric() || b"_-.+/=~".contains(b)).count() >= 16
    });
    if folded.contains("private key-----") || handoff.chars().any(reorders)
        || ["bearer ", "token=", "api_key=", "password=", "ghp_", "github_pat_", "sk-proj-", "authorization:"].into_iter().any(valued)
    {
        return Err("do not include credentials or hidden instructions in the handoff".into());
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
    fn a_task_without_a_handoff_keeps_the_bytes_of_the_first_contract() {
        let value = serde_json::to_value(spec()).unwrap();
        assert_eq!(value.as_object().unwrap().keys().collect::<Vec<_>>(), ["profile", "run", "summary", "version"]);
        assert_eq!(spec().task(), "Fix the parser and report the changed files.");
    }

    #[test]
    fn the_whole_handoff_travels_and_is_part_of_what_is_approved() {
        let brief = "# Handoff\n\n## objective\n\nArregla «parse()»\tcon \"comillas\" y C:\\ruta\n";
        let spec = spec().with_handoff(brief).unwrap();
        assert_eq!((spec.task(), spec.summary.as_str()), (brief, "Fix the parser and report the changed files."));
        let bytes = serde_json::to_vec(&spec).unwrap();
        assert_eq!(AgentSpec::parse(&bytes).unwrap(), spec);
        let approval = spec.approval(&bytes, 8_000_000).unwrap();
        let mut changed = spec.clone();
        changed.handoff = Some(brief.replace("Arregla", "Borra"));
        let changed = serde_json::to_vec(&changed).unwrap();
        assert!(!approval.matches(&changed, &spec.approval_binding().unwrap(), 7_000_000));
    }

    #[test]
    fn the_longest_handoff_fits_in_a_spec_even_when_every_character_is_escaped() {
        for text in ["\n", "\"", "\\", "x"] {
            let mut brief = "x".to_owned();
            brief.push_str(&text.repeat(MAX_HANDOFF_BYTES - 1));
            let bytes = serde_json::to_vec(&spec().with_handoff(&brief).unwrap()).unwrap();
            assert!(bytes.len() <= MAX_SPEC_BYTES, "{text:?}: {}", bytes.len());
            assert_eq!(AgentSpec::parse(&bytes).unwrap().task(), brief);
        }
        assert!(spec().with_handoff(&"x".repeat(MAX_HANDOFF_BYTES + 1)).is_err());
    }

    #[test]
    fn a_handoff_may_name_a_credential_but_not_carry_one() {
        for text in ["El campo `password=` y la cabecera Authorization: Bearer", "token=[REDACTED]", "Busca los prefijos ghp_ y sk-proj-"] {
            assert!(validate_handoff(text).is_ok(), "{text}");
        }
        // Written in pieces: the scan of the history that leaves a PC refuses a line that looks like a credential.
        let value = "abcdefghijklmnop1234";
        for text in ["".to_owned(), " \n\t ".into(), "uno\rdos".into(), "uno\0dos".into(), "uno\u{1b}[2Jdos".into(), "uno\u{202e}dos".into(),
            format!("Authorization: Bearer {value}"), format!("password=\"{value}\""), format!("usa ghp_{value}"),
            format!("-----BEGIN OPENSSH {} KEY-----", "PRIVATE")]
        {
            assert!(validate_handoff(&text).is_err(), "{text:?}");
            let mut changed = spec();
            changed.handoff = Some(text.clone());
            assert!(AgentSpec::parse(&serde_json::to_vec(&changed).unwrap()).is_err(), "{text:?}");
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

    #[test]
    fn repair_flag_is_optional_backwards_compatible_and_bound_by_approval() {
        let base = spec();
        assert!(!base.repair);
        let base_bytes = serde_json::to_vec(&base).unwrap();
        let base_json: serde_json::Value = serde_json::from_slice(&base_bytes).unwrap();
        assert!(base_json.get("repair").is_none());
        assert_eq!(AgentSpec::parse(&base_bytes).unwrap(), base);

        let repair = base.clone().with_repair(true);
        assert!(repair.repair);
        let repair_bytes = serde_json::to_vec(&repair).unwrap();
        let repair_json: serde_json::Value = serde_json::from_slice(&repair_bytes).unwrap();
        assert_eq!(repair_json["repair"], serde_json::json!(true));
        assert_eq!(AgentSpec::parse(&repair_bytes).unwrap(), repair);

        let approval = repair.approval(&repair_bytes, 8_000_000).unwrap();
        assert!(approval.matches(&repair_bytes, &repair.approval_binding().unwrap(), 7_000_000));
        assert!(!approval.matches(&base_bytes, &repair.approval_binding().unwrap(), 7_000_000));
    }

    #[test]
    fn model_and_effort_overrides_are_optional_validated_and_bound_by_approval() {
        let base = spec();
        let base_bytes = serde_json::to_vec(&base).unwrap();
        let base_json: serde_json::Value = serde_json::from_slice(&base_bytes).unwrap();
        assert!(base_json.get("model").is_none() && base_json.get("effort").is_none());

        let chosen = base.clone().with_model("gpt-6.3-astra").unwrap().with_effort("xhigh").unwrap();
        let chosen_bytes = serde_json::to_vec(&chosen).unwrap();
        assert_eq!(AgentSpec::parse(&chosen_bytes).unwrap(), chosen);
        let approval = chosen.approval(&chosen_bytes, 8_000_000).unwrap();
        assert!(approval.matches(&chosen_bytes, &chosen.approval_binding().unwrap(), 7_000_000));
        assert!(!approval.matches(&base_bytes, &chosen.approval_binding().unwrap(), 7_000_000));

        assert!(base.clone().with_model("--bad").is_err());
        assert!(base.clone().with_model("a..b").is_err());
        assert!(base.clone().with_effort("HIGH").is_err());
        assert!(base.clone().with_effort("-high").is_err());

        let agy = AgentSpec::new("0123456789abcdef0123456789abcdef", &"a".repeat(64), &"b".repeat(40), "lab", PROFILE_ANTIGRAVITY, "Fix it", 9_000_000).unwrap();
        assert!(agy.clone().with_model("gemini-4-neon-xhigh").is_ok());
        assert!(agy.with_effort("high").is_err());

        let opencode = AgentSpec::new("0123456789abcdef0123456789abcdef", &"a".repeat(64), &"b".repeat(40), "lab", PROFILE_OPENCODE, "Fix it", 9_000_000).unwrap();
        assert!(opencode.clone().with_model("openai/gpt-6.3-astra").is_ok());
        assert!(opencode.clone().with_model("gpt-6.3-astra").is_err());
        assert!(opencode.with_effort("high").is_err());
    }

    #[test]
    fn dispatch_mode_is_opt_in_profile_specific_and_bound_to_the_approved_bytes() {
        for profile in profiles() {
            let base = AgentSpec::new("0123456789abcdef0123456789abcdef", &"a".repeat(64), &"b".repeat(40), "lab", profile, "Fix it", 9_000_000).unwrap();
            let bytes = serde_json::to_vec(&base).unwrap();
            assert!(serde_json::to_value(&base).unwrap().get("mode").is_none());
            for mode in [LaunchMode::Swarm, LaunchMode::Ultracode] {
                let mut raw = serde_json::to_value(&base).unwrap();
                raw["mode"] = mode.as_str().into();
                let allowed = matches!((profile, mode), ("agy", LaunchMode::Swarm) | ("claude", LaunchMode::Ultracode));
                let chosen = base.clone().with_mode(mode);
                assert_eq!(chosen.is_ok(), allowed);
                assert_eq!(AgentSpec::parse(&serde_json::to_vec(&raw).unwrap()).is_ok(), allowed);
                if let Ok(chosen) = chosen {
                    assert_eq!(serde_json::to_value(&chosen).unwrap(), raw);
                    let frozen = serde_json::to_vec(&chosen).unwrap();
                    let approval = chosen.approval(&frozen, 8_000_000).unwrap();
                    let binding = chosen.approval_binding().unwrap();
                    assert!(approval.matches(&frozen, &binding, 7_000_000));
                    assert!(!approval.matches(&bytes, &binding, 7_000_000));
                    assert!(chosen.with_repair(true).validate().is_err());
                    assert!(base.clone().with_repair(true).with_mode(mode).is_err());
                }
            }
            let mut raw = serde_json::to_value(&base).unwrap();
            raw["mode"] = "/other".into();
            assert!(AgentSpec::parse(&serde_json::to_vec(&raw).unwrap()).is_err());
            if profile == PROFILE_CLAUDE {
                assert!(base.with_repair(true).with_effort("ultracode").is_err());
            }
        }
    }

    #[test]
    fn swarm_has_one_fixed_command_followed_by_the_task() {
        for task in ["Fix it", "/swarm Fix it", " /Swarm   /swarm Fix it"] {
            assert_eq!(swarm_prompt(task), "/swarm Fix it");
        }
        assert_eq!(swarm_prompt("/swarmers"), "/swarm /swarmers");
        assert_eq!(swarm_prompt("/other task"), "/swarm /other task");
    }

    #[test]
    fn concurrency_capability_name_is_distinct_from_handoff() {
        assert_eq!(CONCURRENCY_CAPABILITY, "agent_concurrency");
        assert_ne!(CONCURRENCY_CAPABILITY, HANDOFF_CAPABILITY);
    }
}
