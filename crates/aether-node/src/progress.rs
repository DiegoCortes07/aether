//! Optional, bounded progress metadata for the fixed Linux build recipe.

use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    time::UNIX_EPOCH,
};

#[cfg(test)]
mod tests;

const MAX_PROGRESS_BYTES: u64 = 2048;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ProgressRecord {
    version: u8,
    run: String,
    attempt: u32,
    epoch: u64,
    spec_sha: String,
    step: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Snapshot {
    pub step: String,
    pub log_bytes: u64,
    pub capped: bool,
    pub silence_secs: Option<u64>,
}

pub(crate) fn begin(dir: &Path, run: &str, attempt: u32, epoch: u64, spec_sha: &str, recipe: &str, step: &str) -> Result<(), String> {
    if !valid_step(step, recipe) { return Err("unsupported fixed build step".into()); }
    let record = ProgressRecord { version: 1, run: run.into(), attempt, epoch, spec_sha: spec_sha.into(), step: step.into() };
    let path = dir.join("progress.json");
    if path.exists() { super::replace_json_atomic(dir, "progress.json", &record) }
    else { super::write_json_atomic(dir, "progress.json", &record) }
}

pub(crate) fn read(
    dir: &Path, run: &str, attempt: u32, epoch: u64, spec_sha: &str, recipe: &str, max_log_bytes: u64, now_ms: u64,
) -> Option<Snapshot> {
    let bytes = read_private(&dir.join("progress.json"), MAX_PROGRESS_BYTES)?;
    let step = parse_record(&bytes, run, attempt, epoch, spec_sha, recipe)?;
    let log = fs::symlink_metadata(dir.join("output.log")).ok()?;
    if !log.file_type().is_file() || log.uid() != unsafe { libc::geteuid() } || log.mode() & 0o077 != 0 || log.nlink() != 1 || log.len() > max_log_bytes {
        return None;
    }
    let capped = max_log_bytes == 0 || log.len() >= max_log_bytes;
    let silence_secs = if capped || log.len() == 0 { None } else {
        log.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|elapsed| elapsed.as_millis().min(u64::MAX as u128) as u64)
            .and_then(|last_output_ms| now_ms.checked_sub(last_output_ms))
            .map(|elapsed| elapsed / 1000).filter(|secs| *secs <= 9000)
    };
    Some(Snapshot { step, log_bytes: log.len(), capped, silence_secs })
}

fn parse_record(bytes: &[u8], run: &str, attempt: u32, epoch: u64, spec_sha: &str, recipe: &str) -> Option<String> {
    if bytes.len() as u64 > MAX_PROGRESS_BYTES { return None; }
    let record: ProgressRecord = serde_json::from_slice(bytes).ok()?;
    (record.version == 1 && record.run == run && record.attempt == attempt && record.epoch == epoch
        && record.spec_sha == spec_sha && valid_step(&record.step, recipe)).then_some(record.step)
}

fn valid_step(step: &str, recipe: &str) -> bool {
    let cargo = matches!(step,"cargo_fetch_0" | "cargo_fetch_1" | "cargo_fetch_2" | "cargo_fetch_3" | "cargo_fetch_4");
    match recipe {
        "full" => super::isolation::is_loopback_full_step(recipe, step) || step == "npm_install" || cargo,
        "release" => cargo || step == "verify_release",
        aether_run::windows_release::RECIPE => cargo || step == "verify_release_windows",
        aether_run::deliver::RECIPE => {
            super::isolation::is_loopback_full_step(recipe, step)
                || step == "npm_install"
                || cargo
                || matches!(step, "verify_release" | "verify_release_windows")
        }
        _ => false,
    }
}

fn read_private(path: &Path, maximum: u64) -> Option<Vec<u8>> {
    let mut options = OpenOptions::new();
    options.read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC);
    let file = options.open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.uid() != unsafe { libc::geteuid() } || metadata.mode() & 0o077 != 0 || metadata.nlink() != 1 || metadata.len() > maximum {
        return None;
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(maximum + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= maximum).then_some(bytes)
}
