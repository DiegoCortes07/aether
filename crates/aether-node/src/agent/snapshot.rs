//! Immutable copy of a workspace that is still in use: an agent that is `running`, or a
//! terminal visit (`attended`) of a run that had already passed. It reuses the sealing of
//! `result` (same scan, secret and size limits, same Bundle), but never touches the agent,
//! its status, or the folders of the final result and visit receipts.

use super::{result, AgentNode, StatusRecord};
use aether_run::{agent::AgentSpec, bundle::Bundle};
use serde_json::{json, Value};
use std::{fs, io, os::unix::fs::MetadataExt, path::Path};

const FAILURE: &str = "agent snapshot unavailable or unsafe";
const FOLDER: &str = "snapshots";
/// Complete copies kept per run, newest first. Each one is bounded by the Bundle limit.
const KEEP: usize = 3;
const PENDING: &str = ".pending";

fn live(status: &StatusRecord) -> bool {
    matches!(status.state.as_str(), "running" | "attended")
}

/// Short service lock only. A new copy needs the same authorization as a terminal: the
/// original policy, approval and permit clock. The agent keeps running while it is built.
fn authorize(node: &AgentNode, run: &str, spec_sha: &str, visit: Option<u64>) -> Result<(StatusRecord, AgentSpec), String> {
    let _guard = node.guard()?;
    let (status, spec) = node.checked_terminal(run, spec_sha)?;
    if !node.policy.terminal || !live(&status) || visit.is_some_and(|expected| expected != status.visit) {
        return Err(FAILURE.into());
    }
    // The launcher marks the attempt running before materializing its checkout.
    // Logs::create runs afterwards; until then missing files need not be deletions.
    if status.state == "running" {
        let log = fs::symlink_metadata(node.run_dir(run, 1).join("agent.log")).map_err(|_| FAILURE)?;
        if !log.is_file() { return Err(FAILURE.into()); }
    }
    Ok((status, spec))
}

/// `Ok(false)` when no copy was ever made. Anything that is not our private directory is
/// refused, so a replaced `snapshots` is never followed.
fn private_folder(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink()
            && meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0 => Ok(true),
        Ok(_) => Err(FAILURE.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(FAILURE.into()),
    }
}

pub(super) fn offer(
    node: &AgentNode, run: &str, attempt: u32, epoch: u64, spec_sha: &str, snapshot: &str, visit: Option<u64>,
) -> Result<Bundle, String> {
    if !super::valid_identity(run, attempt, epoch, spec_sha) || !super::lower_hex(snapshot, 32) { return Err(FAILURE.into()); }
    // Snapshots only exclude each other. The seal lock stays free for terminal visits and exits.
    let _serial = crate::worker_lock(&node.root.join("agent-snapshot.lock"))?;
    let dir = node.run_dir(run, attempt);
    let folder = dir.join(FOLDER);
    if private_folder(&folder)? && fs::symlink_metadata(folder.join(snapshot)).is_ok() {
        // A repeated nonce returns the copy already sealed, even after the visit ended.
        let spec = readable_spec(node, run, spec_sha)?;
        return result::load_frozen(&folder.join(snapshot), &spec, spec_sha).map(|(bundle, _)| bundle);
    }
    let (first, spec) = authorize(node, run, spec_sha, visit)?;
    let created = !private_folder(&folder)?;
    super::ensure_private_dir(&folder)?;
    if created { crate::sync_dir(&dir)?; }
    prune(&folder)?;
    result::freeze_with(node, &spec, spec_sha, result::Seal::Snapshot(snapshot.into()), || {
        // If the agent changed hands while it was sealed, that copy is not offered.
        let (latest, _) = authorize(node, run, spec_sha, Some(first.visit))?;
        (latest.state == first.state).then_some(()).ok_or_else(|| FAILURE.into())
    })
}

pub(super) fn chunk(
    node: &AgentNode, run: &str, attempt: u32, epoch: u64, spec_sha: &str, snapshot: &str, digest: &str, offset: u64,
) -> Result<Value, String> {
    if !super::valid_identity(run, attempt, epoch, spec_sha) || !super::lower_hex(snapshot, 32) { return Err(FAILURE.into()); }
    let spec = readable_spec(node, run, spec_sha)?;
    let folder = node.run_dir(run, attempt).join(FOLDER);
    if !private_folder(&folder)? { return Err(FAILURE.into()); }
    let mut block = result::frozen_chunk(&folder.join(snapshot), &spec, spec_sha, digest, offset)?;
    block["snapshot"] = json!(snapshot);
    Ok(block)
}

/// Reading a sealed copy is as open as `agent_recv` (identity and project policy through
/// `checked`), because the copy is immutable. Creating one is what needs the terminal grant.
fn readable_spec(node: &AgentNode, run: &str, spec_sha: &str) -> Result<AgentSpec, String> {
    let _guard = node.guard()?;
    node.checked(run, Some(spec_sha), false).map(|(_, spec)| spec)
}

/// Caller holds the snapshot lock, so any `.pending` left here is from a failed attempt.
/// Anything that is not one of our own private folders makes the whole request fail closed.
fn prune(folder: &Path) -> Result<(), String> {
    let mut done = Vec::new();
    for entry in fs::read_dir(folder).map_err(|_| FAILURE)? {
        let entry = entry.map_err(|_| FAILURE)?;
        let name = entry.file_name().into_string().map_err(|_| FAILURE)?;
        let stem = name.strip_suffix(PENDING).unwrap_or(&name);
        let meta = fs::symlink_metadata(entry.path()).map_err(|_| FAILURE)?;
        if !super::lower_hex(stem, 32) || !meta.is_dir() || meta.file_type().is_symlink()
            || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
            return Err(FAILURE.into());
        }
        if stem.len() != name.len() {
            fs::remove_dir_all(entry.path()).map_err(|_| FAILURE)?;
        } else {
            done.push(((meta.mtime(), meta.mtime_nsec(), name), entry.path()));
        }
    }
    done.sort();
    let excess = (done.len() + 1).saturating_sub(KEEP);
    for (_, path) in done.into_iter().take(excess) {
        fs::remove_dir_all(path).map_err(|_| FAILURE)?;
    }
    crate::sync_dir(folder)
}

#[cfg(test)]
mod tests;
