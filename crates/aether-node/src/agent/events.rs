//! Best-effort typed lifecycle history, separate from authoritative status.
//! Event loss can make a page incomplete, but can never authorize or block a
//! status transition, cancellation, or worker launch.

#[cfg(test)]
mod tests;

use super::{now_ms, AgentNode, StatusRecord, VERSION};
use aether_run::agent::activity::{valid_history, valid_state, Event, MAX_EVENTS};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::{self, OpenOptions},
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

pub(super) const EVENTS_FILE: &str = "events.json";
const MAX_EVENT_BYTES: u64 = 32 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct EventLog {
    version: u8,
    run: String,
    attempt: u32,
    epoch: u64,
    spec_sha: String,
    complete: bool,
    events: Vec<Event>,
}

fn event(seq: u64, at_ms: u64, status: &StatusRecord) -> Result<Event, String> {
    if seq == 0 || at_ms == 0 || !valid_state(&status.state, status.reason.as_deref(), status.exit_code) {
        return Err("invalid lifecycle event".into());
    }
    Ok(Event { seq, at_ms, state: status.state.clone(), reason: status.reason.clone(), exit_code: status.exit_code })
}

fn matches_status(event: &Event, status: &StatusRecord) -> bool {
    event.state == status.state && event.reason == status.reason && event.exit_code == status.exit_code
}

impl EventLog {
    fn new(status: &StatusRecord, complete: bool, event: Event) -> Self {
        Self {
            version: VERSION,
            run: status.run.clone(),
            attempt: status.attempt,
            epoch: status.epoch,
            spec_sha: status.spec_sha.clone(),
            complete,
            events: vec![event],
        }
    }

    fn valid_for(&self, status: &StatusRecord) -> bool {
        self.version == VERSION && self.run == status.run && self.attempt == status.attempt
            && self.epoch == status.epoch && self.spec_sha == status.spec_sha
            && !self.events.is_empty() && valid_history(&self.events, self.complete)
    }
}

/// Called only after status.json is durably published. Failure is deliberately ignored.
pub(super) fn record_initial(dir: &Path, status: &StatusRecord) -> Result<(), String> {
    if status.state != "accepted" || status.reason.is_some() || status.exit_code.is_some() {
        return Err("invalid initial agent status".into());
    }
    match read_log(dir)? {
        Some(log) if log.valid_for(status) && log.events.len() == 1 && matches_status(&log.events[0], status) => Ok(()),
        Some(_) => Err("existing activity log conflicts".into()),
        None => {
            let at = now_ms();
            let event = event(1, at, status)?;
            let log = EventLog::new(status, true, event);
            write_log(dir, &log, true)
        }
    }
}

/// Append only the just-observed transition; never reconstruct earlier events.
/// A missing log yields an explicitly incomplete one-event history. A malformed
/// existing log is preserved and cannot be silently reset to a new sequence.
pub(super) fn record_transition(
    dir: &Path,
    previous: Option<&StatusRecord>,
    status: &StatusRecord,
) -> Result<(), String> {
    if previous.is_some_and(|old| same_state(old, status)) { return Ok(()); }
    let at = now_ms();
    if at == 0 { return Err("wall clock unavailable".into()); }
    let (mut log, created) = match read_log(dir)? {
        Some(existing) if existing.valid_for(status) => (existing, false),
        Some(_) => return Err("existing activity log conflicts".into()),
        None => (EventLog::new(status, false, event(1, at, status)?), true),
    };
    if created { return write_log(dir, &log, true); }
    if log.events.last().is_some_and(|event| matches_status(event, status)) {
        return Ok(());
    }
    if previous.map_or(true, |old| log.events.last().map_or(true, |event| !matches_status(event, old))) {
        log.complete = false;
    }
    if log.events.len() >= MAX_EVENTS {
        log.complete = false;
        return write_log(dir, &log, false);
    }
    let last_at = log.events.last().map(|event| event.at_ms).unwrap_or(0);
    if at < last_at { return Err("wall clock moved backwards".into()); }
    let seq = log.events.last().map(|event| event.seq).unwrap_or(0)
        .checked_add(1).ok_or("event sequence exhausted")?;
    log.events.push(event(seq, at, status)?);
    write_log(dir, &log, false)
}

pub(super) fn read(
    node: &AgentNode,
    run: &str,
    attempt: u32,
    epoch: u64,
    spec_sha: &str,
    after: u64,
) -> Result<Value, String> {
    if !super::valid_identity(run, attempt, epoch, spec_sha) {
        return Err("invalid agent identity".into());
    }
    let _guard = node.guard()?;
    let (status, _) = node.checked(run, Some(spec_sha), false)?;
    let dir = node.run_dir(run, attempt);
    let log = read_log(&dir).ok().flatten();
    page_status(&status, log, after)
}

fn page_status(status: &StatusRecord, log: Option<EventLog>, after: u64) -> Result<Value, String> {
    let log = log.filter(|log| log.valid_for(status));
    let (complete, events, last_seq) = if let Some(log) = log {
        let aligned = log.events.last().is_some_and(|event| matches_status(event, status));
        let last_seq = log.events.last().map(|event| event.seq).unwrap_or(0);
        (log.complete && aligned, log.events, last_seq)
    } else {
        (false, Vec::new(), 0)
    };
    if after > last_seq { return Err("activity cursor out of range".into()); }
    Ok(json!({
        "run": status.run,
        "attempt": status.attempt,
        "epoch": status.epoch,
        "spec_sha": status.spec_sha,
        "after": after,
        "events": events.into_iter().filter(|event| event.seq > after).collect::<Vec<_>>(),
        "complete": complete
    }))
}

fn same_state(left: &StatusRecord, right: &StatusRecord) -> bool {
    left.state == right.state && left.reason == right.reason && left.exit_code == right.exit_code
}

#[cfg(test)]
fn page(dir: &Path, status: &StatusRecord, after: u64) -> Result<Value, String> {
    page_status(status, read_log(dir).ok().flatten(), after)
}

fn read_log(dir: &Path) -> Result<Option<EventLog>, String> {
    let path = dir.join(EVENTS_FILE);
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("activity state unavailable".into()),
        Ok(meta) if !meta.is_file() || meta.uid() != unsafe { libc::geteuid() }
            || meta.mode() & 0o077 != 0 || meta.nlink() != 1 || meta.len() > MAX_EVENT_BYTES => {
                return Err("unsafe activity state".into());
            }
        Ok(_) => {}
    }
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path).map_err(|_| "activity state unavailable")?;
    let meta = file.metadata().map_err(|_| "activity state unavailable")?;
    if !meta.is_file() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 || meta.nlink() != 1
        || meta.len() > MAX_EVENT_BYTES
    { return Err("unsafe activity state".into()); }
    let mut bytes = Vec::new();
    file.take(MAX_EVENT_BYTES + 1).read_to_end(&mut bytes).map_err(|_| "activity state unavailable")?;
    if bytes.len() as u64 > MAX_EVENT_BYTES { return Err("activity state too large".into()); }
    serde_json::from_slice(&bytes).map(Some).map_err(|_| "activity state malformed".into())
}

fn write_log(dir: &Path, log: &EventLog, initial: bool) -> Result<(), String> {
    if !valid_history(&log.events, log.complete) { return Err("invalid lifecycle history".into()); }
    if serde_json::to_vec(log).map_err(|_| "activity state malformed")?.len() as u64 > MAX_EVENT_BYTES {
        return Err("activity state too large".into());
    }
    if initial { crate::write_json_atomic(dir, EVENTS_FILE, log) }
    else { crate::replace_json_atomic(dir, EVENTS_FILE, log) }
}
