//! Provider-neutral, version-1 run contract. This crate validates decisions; it does not dispatch work.

pub mod agent;
pub mod auth;
pub mod bundle;
pub mod deliver;
pub mod usage;
pub mod windows_release;

use serde::{Deserialize, Serialize};

const MAX_TIME_SECS: u64 = 7 * 24 * 60 * 60;
const MAX_LOG_MB: u32 = 1024;
const MAX_RETRIES: u32 = 10;

/// What a build node announces when it runs up to `MAX_CONCURRENT_BUILDS` builds and queues the rest FIFO.
pub const BUILD_QUEUE_CAPABILITY: &str = "build_queue";
/// Maximum total concurrent builds allowed on one VM build node.
pub const MAX_CONCURRENT_BUILDS: usize = 2;

/// SHA-256 of the exact bytes supplied by the caller, encoded as lowercase hexadecimal.
pub fn sha256(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    let mut out = String::with_capacity(64);
    for byte in digest.as_ref() {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Effects { None, Idempotent, External }

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RecipeKind { Task }

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputPolicy { Bring, Offer, Never }

/// A direct process invocation. `run` is argv, not a command-line string.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub run: Vec<String>,
    pub cwd: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub tests: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Output {
    pub name: String,
    pub paths: Vec<String>,
    #[serde(default)]
    pub policy: Option<OutputPolicy>,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub max_mb: Option<u32>,
    #[serde(default)]
    pub keep_days: Option<u32>,
}

/// Non-renewing ceilings. All supplied resource limits must be positive and bounded.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Limits {
    pub time_secs: u64,
    #[serde(default)]
    pub idle_secs: Option<u64>,
    pub log_mb: u32,
    #[serde(default)]
    pub recheck_secs: Option<u64>,
}

impl Limits {
    pub fn validate(&self) -> Result<(), String> {
        if self.time_secs == 0 || self.time_secs > MAX_TIME_SECS { return Err("timeSecs is outside the supported range".into()); }
        if self.idle_secs.is_some_and(|n| n == 0 || n > self.time_secs) { return Err("idleSecs must be positive and no greater than timeSecs".into()); }
        if self.log_mb == 0 || self.log_mb > MAX_LOG_MB { return Err("logMb is outside the supported range".into()); }
        if self.recheck_secs.is_some_and(|n| n == 0 || n > 24 * 60 * 60) { return Err("recheckSecs is outside the supported range".into()); }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RetryBudget {
    #[serde(default)]
    pub infrastructure: u32,
    #[serde(default)]
    pub code: u32,
}

impl RetryBudget {
    fn validate(&self) -> Result<(), String> {
        if self.infrastructure > MAX_RETRIES || self.code > MAX_RETRIES { return Err("retry budget exceeds the supported maximum".into()); }
        Ok(())
    }
    fn for_class(&self, class: FailureClass) -> u32 {
        match class { FailureClass::Infrastructure => self.infrastructure, FailureClass::Code => self.code, FailureClass::Other => 0 }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Recheck {
    #[serde(default)]
    pub clean: bool,
    #[serde(default)]
    pub base: bool,
}

/// Strict v1 recipe. Parsing never evaluates, normalizes, or executes its values.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub recipe: u8,
    pub name: String,
    pub title: String,
    pub kind: RecipeKind,
    #[serde(default)]
    pub source: Option<RecipeSource>,
    pub steps: Vec<Step>,
    pub limits: Limits,
    #[serde(default)]
    pub retry: RetryBudget,
    pub effects: Effects,
    #[serde(default)]
    pub recheck: Option<Recheck>,
    #[serde(default)]
    pub outputs: Vec<Output>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RecipeSource { Project, None }

impl Recipe {
    pub fn parse(json: &str) -> Result<Self, String> {
        let recipe: Self = serde_json::from_str(json).map_err(|e| format!("invalid recipe: {e}"))?;
        recipe.validate()?;
        Ok(recipe)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.recipe != 1 { return Err("only recipe contract version 1 is supported".into()); }
        valid_text(&self.name, 128, "name")?;
        valid_text(&self.title, 256, "title")?;
        if self.name.is_empty() || self.title.is_empty() { return Err("name and title must not be empty".into()); }
        if self.steps.is_empty() || self.steps.len() > 64 { return Err("steps must contain between 1 and 64 entries".into()); }
        for (i, step) in self.steps.iter().enumerate() {
            if step.run.is_empty() || step.run.len() > 128 { return Err(format!("steps[{i}].run must contain between 1 and 128 arguments")); }
            for (n, arg) in step.run.iter().enumerate() { valid_text(arg, 4096, &format!("steps[{i}].run[{n}]"))?; }
            if step.run[0].is_empty() { return Err(format!("steps[{i}].run[0] must not be empty")); }
            valid_text(&step.cwd, 1024, &format!("steps[{i}].cwd"))?;
            if !relative_path(&step.cwd) {
                return Err(format!("steps[{i}].cwd must be a nonempty relative path"));
            }
            if let Some(name) = &step.name { valid_text(name, 128, &format!("steps[{i}].name"))?; }
        }
        self.limits.validate()?;
        self.retry.validate()?;
        if self.recheck.is_some() && self.effects == Effects::External { return Err("recheck is forbidden when effects is external".into()); }
        if self.outputs.len() > 64 { return Err("outputs exceeds the supported maximum".into()); }
        for (i, output) in self.outputs.iter().enumerate() {
            valid_text(&output.name, 128, &format!("outputs[{i}].name"))?;
            if output.paths.is_empty() || output.paths.len() > 64 { return Err(format!("outputs[{i}].paths must contain between 1 and 64 paths")); }
            for path in &output.paths {
                valid_text(path, 1024, &format!("outputs[{i}].paths"))?;
                if !relative_path(path) { return Err("output paths must be nonempty relative paths".into()); }
            }
            if output.max_mb.is_some_and(|n| n == 0 || n > 1024 * 1024) { return Err("output maxMb is outside the supported range".into()); }
            if output.keep_days.is_some_and(|n| n == 0 || n > 3650) { return Err("output keepDays is outside the supported range".into()); }
        }
        Ok(())
    }
}

fn valid_text(value: &str, max_bytes: usize, field: &str) -> Result<(), String> {
    if value.len() > max_bytes || value.chars().any(char::is_control) { return Err(format!("{field} is too long or contains control characters")); }
    Ok(())
}

fn relative_path(value: &str) -> bool {
    !value.is_empty() && !value.starts_with('/') && !value.starts_with('\\') && !value.contains(':')
        && !value.split(|c| c == '/' || c == '\\').any(|part| part == ".." || part.is_empty())
}

/// Run-scoped non-renewing authority; independent of the recipe's requested limits.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Permit {
    pub version: u8,
    pub run: String,
    pub limits: Limits,
    pub retries: RetryBudget,
    pub effects: Effects,
    pub deadline_ms: u64,
}

impl Permit {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 { return Err("only permit version 1 is supported".into()); }
        validate_run_id(&self.run)?;
        self.limits.validate()?;
        self.retries.validate()?;
        if self.deadline_ms == 0 { return Err("deadlineMs must be positive".into()); }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ApprovalBinding {
    pub project: String,
    pub source_sha: String,
    pub destination: String,
    pub recipe_sha: String,
    pub limits: Limits,
}

impl ApprovalBinding {
    pub fn validate(&self) -> Result<(), String> {
        valid_text(&self.project, 256, "project")?;
        valid_text(&self.destination, 256, "destination")?;
        if self.project.is_empty() || self.destination.is_empty() { return Err("project and destination must not be empty".into()); }
        if !is_lower_hex(&self.source_sha, 40) { return Err("sourceSha must be 40 lowercase hexadecimal characters".into()); }
        if !is_lower_hex(&self.recipe_sha, 64) { return Err("recipeSha must be 64 lowercase hexadecimal characters".into()); }
        self.limits.validate()
    }
}

/// Exact-byte approval token. The caller owns and supplies frozen bytes on each comparison.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Approval {
    pub version: u8,
    pub frozen_sha: String,
    pub binding: ApprovalBinding,
    pub expires_ms: u64,
}

impl Approval {
    pub fn bind(frozen_bytes: &[u8], binding: ApprovalBinding, expires_ms: u64) -> Result<Self, String> {
        binding.validate()?;
        if expires_ms == 0 { return Err("expiresMs must be positive".into()); }
        Ok(Self { version: 1, frozen_sha: sha256(frozen_bytes), binding, expires_ms })
    }

    pub fn matches(&self, frozen_bytes: &[u8], binding: &ApprovalBinding, now_ms: u64) -> bool {
        self.expires_ms > now_ms && self.matches_binding(frozen_bytes, binding)
    }

    /// Checks exact-byte and binding integrity without re-checking initial start expiry.
    /// Intended only for already-admitted runs (e.g., queued builds at promotion).
    pub fn matches_binding(&self, frozen_bytes: &[u8], binding: &ApprovalBinding) -> bool {
        self.version == 1 && self.expires_ms > 0 && self.binding == *binding
            && self.frozen_sha == sha256(frozen_bytes) && binding.validate().is_ok()
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState { Waiting, Active, Uncertain, Suspended, Ended }

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Desired { Run, Suspend, Stop }

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AttemptState { Offered, Accepted, Running, Collecting, Failed, Lost, Preempted, Succeeded, Stopped, TimedOut, Refused, Suspended, Uncertain }

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureClass { Infrastructure, Code, Other }

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Attempt {
    pub number: u32,
    pub state: AttemptState,
    #[serde(default)]
    pub failure: Option<FailureClass>,
    pub effects: Effects,
    pub active_secs: u64,
}

/// A compact version-1 owner record; persistence and transport are deliberately elsewhere.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub id: String,
    pub project: String,
    pub source_sha: String,
    pub destination: String,
    pub state: RunState,
    pub desired: Desired,
    pub owner: String,
    pub epoch: u64,
    pub recipe: Recipe,
    pub permit: Permit,
    #[serde(default)]
    pub attempts: Vec<Attempt>,
}

impl Run {
    /// Creates the first saved owner record with epoch 1 and no attempts.
    pub fn new(
        id: impl Into<String>, project: impl Into<String>, source_sha: impl Into<String>,
        destination: impl Into<String>, owner: impl Into<String>, recipe: Recipe, permit: Permit,
    ) -> Result<Self, String> {
        let run = Self {
            id: id.into(), project: project.into(), source_sha: source_sha.into(), destination: destination.into(),
            state: RunState::Waiting, desired: Desired::Run, owner: owner.into(), epoch: 1,
            recipe, permit, attempts: Vec::new(),
        };
        run.validate()?;
        Ok(run)
    }

    pub fn validate(&self) -> Result<(), String> {
        validate_run_id(&self.id)?;
        if self.permit.run != self.id { return Err("permit run does not match run id".into()); }
        if !is_lower_hex(&self.source_sha, 40) { return Err("sourceSha must be 40 lowercase hexadecimal characters".into()); }
        valid_text(&self.project, 256, "project")?;
        valid_text(&self.destination, 256, "destination")?;
        valid_text(&self.owner, 256, "owner")?;
        if self.project.is_empty() || self.destination.is_empty() || self.owner.is_empty() { return Err("project, destination, and owner must not be empty".into()); }
        if self.epoch == 0 { return Err("epoch must start at 1".into()); }
        self.recipe.validate()?;
        self.permit.validate()?;
        if effects_rank(self.recipe.effects) > effects_rank(self.permit.effects) {
            return Err("recipe effects exceed the permit".into());
        }
        if self.attempts.len() > 1024 { return Err("attempt history exceeds the supported maximum".into()); }
        let mut consumed = 0u64;
        for (i, attempt) in self.attempts.iter().enumerate() {
            if attempt.number != i as u32 + 1 { return Err("attempt numbers must be contiguous and 1-based".into()); }
            if i + 1 < self.attempts.len() && !matches!(attempt.state,
                AttemptState::Failed | AttemptState::Lost | AttemptState::Preempted | AttemptState::Refused |
                AttemptState::Stopped | AttemptState::TimedOut | AttemptState::Suspended) {
                return Err("previous attempt is not resolved for another start".into());
            }
            if effects_rank(attempt.effects) > effects_rank(self.permit.effects) {
                return Err("attempt effects exceed the permit".into());
            }
            consumed = consumed.saturating_add(attempt.active_secs);
            if matches!(attempt.state, AttemptState::Failed | AttemptState::Lost | AttemptState::Preempted) && attempt.failure.is_none() {
                return Err("failed, lost, and preempted attempts require a failure class".into());
            }
        }
        if consumed > MAX_TIME_SECS { return Err("consumed attempt time exceeds the supported maximum".into()); }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DecisionInput<'a> {
    pub run: &'a Run,
    pub now_ms: u64,
    /// The newly observed failure, if any. It must agree with the last persisted attempt.
    pub failure: Option<FailureClass>,
}

/// Pure next-step result. No variant identifies or invokes a program, provider, or tool.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Decision { StartAttempt { attempt: u32 }, Hold, Suspend, Stop, End, RequireUser }

pub fn decide(input: &DecisionInput<'_>) -> Decision {
    let run = input.run;
    if run.validate().is_err() { return Decision::Hold; }
    if run.state == RunState::Ended { return Decision::End; }
    if run.state == RunState::Uncertain || run.attempts.last().is_some_and(|a| a.state == AttemptState::Uncertain) {
        return Decision::Hold;
    }
    if input.now_ms >= run.permit.deadline_ms {
        let live = run.state == RunState::Active || run.attempts.last().is_some_and(|a| matches!(
            a.state, AttemptState::Offered | AttemptState::Accepted | AttemptState::Running | AttemptState::Collecting));
        return if live { Decision::Stop } else { Decision::End };
    }
    match run.desired { Desired::Stop => return Decision::Stop, Desired::Suspend => return Decision::Suspend, Desired::Run => {} }
    if run.state == RunState::Active { return Decision::Hold; }
    if matches!(run.state, RunState::Suspended) { return Decision::Hold; }
    let Some(last) = run.attempts.last() else {
        return if input.failure.is_none() { Decision::StartAttempt { attempt: 1 } } else { Decision::Hold };
    };
    if matches!(last.state, AttemptState::Uncertain | AttemptState::Offered | AttemptState::Accepted | AttemptState::Running | AttemptState::Collecting) { return Decision::Hold; }
    if last.state == AttemptState::Succeeded { return Decision::End; }
    if matches!(last.state, AttemptState::Stopped | AttemptState::TimedOut | AttemptState::Refused | AttemptState::Suspended) { return Decision::RequireUser; }
    let Some(class) = last.failure else { return Decision::Hold; };
    if input.failure != Some(class) { return Decision::Hold; }
    if run.recipe.effects == Effects::External || run.permit.effects == Effects::External || run.attempts.iter().any(|a| a.effects == Effects::External) {
        return Decision::RequireUser;
    }
    let consumed_secs = run.attempts.iter().fold(0u64, |sum, a| sum.saturating_add(a.active_secs));
    let active_limit = run.recipe.limits.time_secs.min(run.permit.limits.time_secs);
    if consumed_secs >= active_limit { return Decision::RequireUser; }
    let retry_limit = run.recipe.retry.for_class(class).min(run.permit.retries.for_class(class));
    let used_retries = run.attempts.iter().filter(|a| a.failure == Some(class)).count().saturating_sub(1);
    if used_retries >= retry_limit as usize { return Decision::RequireUser; }
    match last.number.checked_add(1) { Some(number) => Decision::StartAttempt { attempt: number }, None => Decision::RequireUser }
}

fn validate_run_id(value: &str) -> Result<(), String> {
    if is_lower_hex(value, 32) { Ok(()) } else { Err("run id must be 32 lowercase hexadecimal characters".into()) }
}

fn is_lower_hex(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn effects_rank(effects: Effects) -> u8 {
    match effects { Effects::None => 0, Effects::Idempotent => 1, Effects::External => 2 }
}

#[cfg(test)]
mod capability_and_binding_tests {
    use super::*;

    #[test]
    fn build_queue_capability_and_binding_check_preserve_fail_closed_invariants() {
        assert_eq!(BUILD_QUEUE_CAPABILITY, "build_queue");
        assert_eq!(MAX_CONCURRENT_BUILDS, 2);
        let binding = ApprovalBinding {
            project: "a".repeat(64),
            source_sha: "b".repeat(40),
            destination: "nube-compila".into(),
            recipe_sha: "c".repeat(64),
            limits: Limits { time_secs: 9000, idle_secs: None, log_mb: 64, recheck_secs: None },
        };
        let bytes = br#"{"example":true}"#;
        let approval = Approval::bind(bytes, binding.clone(), 1_000).unwrap();
        assert!(approval.matches(bytes, &binding, 999));
        assert!(!approval.matches(bytes, &binding, 1_000));
        assert!(approval.matches_binding(bytes, &binding));
        assert!(!approval.matches_binding(br#"{"example":false}"#, &binding));
        let mut zero_expiry = approval.clone();
        zero_expiry.expires_ms = 0;
        assert!(!zero_expiry.matches_binding(bytes, &binding));
        let mut bad_version = approval;
        bad_version.version = 2;
        assert!(!bad_version.matches_binding(bytes, &binding));
    }
}
