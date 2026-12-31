//! Conservative quota evidence from the final structured Codex event only; the other agents reuse its safe log tail.

#[cfg(test)]
mod tests;

use std::{
    fs::{self, OpenOptions},
    io::{Read, Seek, SeekFrom},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

const TAIL_BYTES: usize = super::overflow::CAPACITY as usize;

/// A signal-only termination is uncertain failure, not provider quota proof.
pub(super) fn is_quota_exit(exit_code: Option<i32>, path: &Path) -> bool {
    aether_run::agent::activity::valid_state("waiting", Some("quota"), exit_code)
        && final_tail(path).is_ok_and(|tail| final_quota_event(&tail))
}

pub(super) fn final_tail(path: &Path) -> Result<Vec<u8>, ()> {
    let mut file = OpenOptions::new().read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path).map_err(|_| ())?;
    let before = file.metadata().map_err(|_| ())?;
    if !crate::private_state::private_regular(&before) { return Err(()); }

    let size = usize::try_from(before.len().min(TAIL_BYTES as u64)).map_err(|_| ())?;
    let start = before.len().checked_sub(size as u64).ok_or(())?;
    // A suffix window can begin inside an older JSONL record. Never let the
    // resulting fragment masquerade as a complete provider event.
    let starts_at_record = if start == 0 {
        true
    } else {
        file.seek(SeekFrom::Start(start - 1)).map_err(|_| ())?;
        let mut previous = [0u8; 1];
        file.read_exact(&mut previous).map_err(|_| ())?;
        previous[0] == b'\n'
    };
    file.seek(SeekFrom::Start(start)).map_err(|_| ())?;
    let mut tail = vec![0; size];
    file.read_exact(&mut tail).map_err(|_| ())?;

    let after = file.metadata().map_err(|_| ())?;
    let current_path = fs::symlink_metadata(path).map_err(|_| ())?;
    if current_path.file_type().is_symlink()
        || !crate::private_state::same_file_state(&before, &after)
        || !crate::private_state::same_file_state(&before, &current_path)
    {
        return Err(());
    }

    if starts_at_record { return Ok(tail); }
    let Some(newline) = tail.iter().position(|byte| *byte == b'\n') else { return Err(()); };
    Ok(tail[newline + 1..].to_vec())
}

fn final_quota_event(bytes: &[u8]) -> bool {
    // Only the final nonempty line is authoritative; stale errors are ignored.
    let Some(line) = bytes.split(|byte| *byte == b'\n')
        .rev().find(|line| !line.iter().all(u8::is_ascii_whitespace)) else { return false; };
    let Ok(event) = serde_json::from_slice::<serde_json::Value>(line) else { return false; };
    let error = match event["type"].as_str() {
        Some("turn.failed") if event["error"].is_object() => &event["error"],
        Some("error") if event["error"].is_object() && event["code"].is_null() => &event["error"],
        Some("error") if event["error"].is_null() => &event,
        _ => return false,
    };
    if !error["code"].is_null() {
        let Some(code) = error["code"].as_str() else { return false; };
        return matches!(code,
            "quota_exceeded" | "rate_limit_exceeded" | "usage_limit_reached" | "insufficient_quota");
    }
    let message = error["message"].as_str().unwrap_or("").trim().to_ascii_lowercase();
    ["you've hit your usage limit", "usage limit reached", "usage limit exceeded"].iter()
        .any(|prefix| message.strip_prefix(*prefix).is_some_and(|tail| tail.is_empty()
            || tail.starts_with(['.', ':', ' '])))
}
