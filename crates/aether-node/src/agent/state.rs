//! State transitions are serialized with the same short-lived lock in SSH
//! handlers and in the worker. Neither systemd calls nor model I/O hold it.

use super::*;
use crate::{read_json, replace_json_atomic, sync_dir, write_bytes_atomic, write_json_atomic};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Identity {
    version: u8,
    run: String,
    attempt: u32,
    epoch: u64,
    spec_sha: String,
    project: String,
    commit: String,
    machine: String,
    policy_sha: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct StatusRecord {
    pub version: u8,
    pub run: String,
    pub attempt: u32,
    pub epoch: u64,
    pub spec_sha: String,
    pub state: String,
    pub reason: Option<String>,
    pub quota_until_ms: Option<u64>,
    pub exit_code: Option<i32>,
}

impl StatusRecord {
    fn matches(&self, run: &str, digest: &str) -> bool {
        self.version == VERSION && self.run == run && self.attempt == 1
            && self.epoch == 1 && self.spec_sha == digest
            && aether_run::agent::activity::valid_state(&self.state, self.reason.as_deref(), self.exit_code)
    }
}

pub(super) fn write_status(dir: &Path, status: &StatusRecord) -> Result<(), String> {
    // Status remains authoritative. Activity capture runs only after its durable
    // replacement and is deliberately best-effort, so an event disk failure can
    // never change cancellation or worker safety semantics.
    let previous = previous_status(dir).ok();
    replace_json_atomic(dir, "status.json", status)?;
    let _ = super::events::record_transition(dir, previous.as_ref(), status);
    Ok(())
}

fn previous_status(dir: &Path) -> Result<StatusRecord, String> {
    let file = OpenOptions::new().read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(dir.join("status.json")).map_err(|_| "previous status unavailable")?;
    let meta = file.metadata().map_err(|_| "previous status unavailable")?;
    if !meta.is_file() || meta.uid() != unsafe { libc::geteuid() }
        || meta.mode() & 0o077 != 0 || meta.nlink() != 1 || meta.len() > 16 * 1024
    { return Err("unsafe previous status".into()); }
    let mut bytes = Vec::new();
    file.take(16 * 1024 + 1).read_to_end(&mut bytes)
        .map_err(|_| "previous status unavailable")?;
    if bytes.len() > 16 * 1024 { return Err("previous status too large".into()); }
    serde_json::from_slice(&bytes).map_err(|_| "previous status malformed".into())
}

fn private_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && m.mode() & 0o077 == 0
        && m.uid() == unsafe { libc::geteuid() })
}

fn frozen(dir: &Path) -> Result<Vec<u8>, String> {
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(dir.join("spec.json")).map_err(|_| "agent spec unavailable")?;
    let meta = file.metadata().map_err(|_| "agent spec unavailable")?;
    if !meta.is_file() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0
        || meta.len() > MAX_AGENT_BYTES as u64
    {
        return Err("unsafe agent spec file".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_AGENT_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|_| "spec unreadable")?;
    Ok(bytes)
}

pub(super) fn valid_identity(run: &str, attempt: u32, epoch: u64, digest: &str) -> bool {
    valid_run(run) && attempt == 1 && epoch == 1 && lower_hex(digest, 64)
}

impl AgentNode {
    pub(super) fn guard(&self) -> Result<File, String> {
        crate::worker_lock(&self.root.join("agent-serve.lock"))
    }

    fn policy_sha(&self) -> Result<String, String> {
        serde_json::to_vec(&self.policy).map(|v| sha256(&v)).map_err(|_| "policy unavailable".into())
    }

    pub(super) fn run_dir(&self, run: &str, attempt: u32) -> PathBuf {
        self.root.join("runs").join(run).join(attempt.to_string())
    }

    // Legacy records may still be inspected and cancelled but cannot run.
    #[cfg(test)]
    pub(super) fn publish(&self, spec: &AgentSpec, wire: &str, approval: &Approval)
        -> Result<StatusRecord, String>
    {
        self.publish_inner(spec, wire, approval, None)
    }

    /// Caller holds guard. A partial publish is not grounds for relaunch.
    fn publish_inner(
        &self, spec: &AgentSpec, wire: &str, approval: &Approval, budget: Option<&Budget>,
    ) -> Result<StatusRecord, String> {
        let run = &spec.run;
        let digest = sha256(wire.as_bytes());
        let parent = self.root.join("runs").join(&run.id);
        let dir = parent.join("1");
        ensure_private_dir(&parent)?;
        ensure_private_dir(&dir)?;
        let identity = Identity {
            version: VERSION, run: run.id.clone(), attempt: 1, epoch: 1,
            spec_sha: digest.clone(), project: run.project.clone(), commit: run.source_sha.clone(),
            machine: self.policy.machine.clone(), policy_sha: self.policy_sha()?,
        };
        let status = StatusRecord {
            version: VERSION, run: run.id.clone(), attempt: 1, epoch: 1, spec_sha: digest,
            state: "accepted".into(), reason: None, quota_until_ms: None, exit_code: None,
        };
        write_json_atomic(&dir, "owner.json", &identity)?;
        write_bytes_atomic(&dir, "spec.json", wire.as_bytes())?;
        write_json_atomic(&dir, "approval.json", approval)?;
        if let Some(budget) = budget { budget.publish(&dir)?; }
        write_json_atomic(&dir, "status.json", &status)?;
        let _ = super::events::record_initial(&dir, &status);
        sync_dir(&parent)?;
        sync_dir(&self.root.join("runs"))?;
        Ok(status)
    }

    /// The caller holds the agent guard while publishing both the attempt
    /// status and its immutable permit clock seal.
    pub(super) fn publish_with_budget(
        &self, spec: &AgentSpec, attempt: u32, wire: &str, approval: &Approval,
        budget: &crate::budget::Budget,
    ) -> Result<StatusRecord, String> {
        if attempt != 1 { return Err("invalid agent attempt".into()); }
        self.publish_inner(spec, wire, approval, Some(budget))
    }

    /// Only the worker can omit the wire digest; its trusted unit contains the run ID.
    pub(super) fn checked(&self, run: &str, requested: Option<&str>, launch: bool)
        -> Result<(StatusRecord, AgentSpec), String>
    {
        if !valid_run(run) { return Err("invalid run".into()); }
        let dir = self.run_dir(run, 1);
        if !private_dir(&self.root.join("runs").join(run)) || !private_dir(&dir) {
            return Err("unsafe agent state".into());
        }
        let owner: Identity = read_json(&dir.join("owner.json"))?;
        let bytes = frozen(&dir)?;
        let spec = AgentSpec::parse(&bytes)?;
        let status: StatusRecord = read_json(&dir.join("status.json"))?;
        let digest = sha256(&bytes);
        if requested.is_some_and(|v| v != digest) || !status.matches(run, &digest)
            || owner.version != VERSION || owner.run != run || owner.attempt != 1 || owner.epoch != 1
            || owner.spec_sha != digest || owner.policy_sha != self.policy_sha()?
            || spec.run.id != run || spec.run.source_sha != owner.commit || spec.run.project != owner.project
            || spec.run.destination != self.policy.machine || owner.machine != self.policy.machine
            || !self.policy.projects.contains_key(&owner.project)
        {
            return Err("agent identity or policy mismatch".into());
        }
        if launch {
            let approval: Approval = read_json(&dir.join("approval.json"))?;
            let boot = (self.read_boot)()?;
            let budget = Budget::load(&dir, &spec.run, owner.attempt, &digest, &boot)?;
            budget.remaining_secs()?;
            if !approval.matches(&bytes, &spec.approval_binding()?, budget.effective_ms()?)
            {
                return Err("agent authorization expired or changed".into());
            }
        }
        Ok((status, spec))
    }

    /// A stop may reach the server before an outstanding start. Fence it by
    /// immutable run and spec; no missing directory is ever proof of a stop.
    pub(super) fn fence(&self, run: &str, digest: &str, create: bool)
        -> Result<Option<StatusRecord>, String>
    {
        let dir = self.root.join("cancelled");
        let path = dir.join(run);
        if path.try_exists().map_err(|_| "unknown fence")? {
            let saved: StatusRecord = read_json(&path)?;
            if !saved.matches(run, digest) || saved.reason.as_deref() != Some("cancelled") {
                return Err("cancel fence conflict".into());
            }
            return Ok(Some(saved));
        }
        if !create { return Ok(None); }
        if self.root.join("runs").join(run).try_exists().map_err(|_| "unknown run")? {
            return Err("partial agent record".into());
        }
        let cancelled = StatusRecord {
            version: VERSION, run: run.into(), attempt: 1, epoch: 1, spec_sha: digest.into(),
            state: "ended".into(), reason: Some("cancelled".into()), quota_until_ms: None, exit_code: None,
        };
        write_json_atomic(&dir, run, &cancelled)?;
        Ok(Some(cancelled))
    }

    pub(super) fn unresolved_exists(&self) -> bool {
        let Ok(mut runs) = fs::read_dir(self.root.join("runs")) else { return true; };
        runs.any(|entry| {
            let Ok(entry) = entry else { return true; };
            let id = entry.file_name();
            let Some(id) = id.to_str() else { return true; };
            if !valid_run(id) || !private_dir(&entry.path()) { return true; }
            let path = self.run_dir(id, 1);
            if !private_dir(&path) { return true; }
            // Ended and explicitly suspended attempts no longer own the worker.
            // Neither needs to retain a current project grant forever.
            read_json::<StatusRecord>(&path.join("status.json")).map_or(true, |s| {
                !matches!(s.state.as_str(), "ended" | "suspended")
                    || !lower_hex(&s.spec_sha, 64) || !s.matches(id, &s.spec_sha)
            })
        })
    }
}
