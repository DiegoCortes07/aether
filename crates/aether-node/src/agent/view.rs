//! Read-only display of untrusted log events. Neither steps nor the cursor attest to work or status.

mod events;
#[cfg(test)]
mod tests;

use super::{AgentNode, MAX_LOG_BYTES};
use crate::private_state::{private_regular, same_file_state};
use serde::Serialize;
use serde_json::Value;
use std::{
    fs::{self, OpenOptions},
    io::{Read, Seek, SeekFrom},
    os::unix::fs::OpenOptionsExt,
};

const WINDOW: usize = 4 * 1024 * 1024;
const MAX_STEPS: usize = 128;
// Reserve space for the envelope, two cursor fields and array punctuation.
const BUDGET: usize = 511 * 1024;

#[derive(Serialize)]
pub(super) struct Step {
    pub kind: &'static str,
    pub text: String,
}

#[derive(Serialize)]
pub(super) struct Page {
    pub steps: Vec<Step>,
    pub next: u64,
    pub more: bool,
}

/// Start at zero or an arbitrary tail offset; subsequent polls use `next`, even for empty pages.
pub(super) fn read(node: &AgentNode, run: &str, attempt: u32, epoch: u64, spec_sha: &str, after: u64)
    -> Result<Page, String>
{
    if !super::valid_identity(run, attempt, epoch, spec_sha) { return Err("invalid agent identity".into()); }
    let (_, spec) = { let _guard = node.guard()?; node.checked(run, Some(spec_sha), false)? };
    let dir = node.run_dir(run, attempt);
    let path = dir.join("agent.log");
    let mut file = OpenOptions::new().read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(&path).map_err(|_| "agent log unavailable")?;
    let before = file.metadata().map_err(|_| "agent log unavailable")?;
    if !private_regular(&before) || before.len() > MAX_LOG_BYTES || after > before.len() {
        return Err("invalid agent log or offset".into());
    }
    // Keep a bounded lookbehind for repeated tool updates and the final Antigravity summary.
    let context = match spec.profile.as_str() {
        aether_run::agent::PROFILE_ANTIGRAVITY | aether_run::agent::PROFILE_OPENCODE => 64 * 1024,
        _ => 1,
    };
    let start = after.saturating_sub(context);
    let size = (before.len() - after).min(WINDOW as u64) as usize;
    let prefix = (after - start) as usize;
    let mut bytes = vec![0; size + prefix];
    file.seek(SeekFrom::Start(start)).and_then(|_| file.read_exact(&mut bytes))
        .map_err(|_| "agent log unavailable")?;
    let current = fs::symlink_metadata(&path).map_err(|_| "agent log unavailable")?;
    let opened = file.metadata().map_err(|_| "agent log unavailable")?;
    if !same_file_state(&before, &opened) || !same_file_state(&before, &current) {
        return Err("agent log changed".into());
    }
    Ok(page(&spec.profile, &dir.join("checkout").to_string_lossy(), &bytes[prefix..], after,
        &bytes[..prefix], before.len() > after + size as u64))
}

fn page(profile: &str, folder: &str, bytes: &[u8], after: u64, previous: &[u8], beyond: bool) -> Page {
    let mut reader = events::Reader::new(profile, folder);
    let mut skip = !previous.is_empty() && !previous.ends_with(b"\n");
    if !skip { reader.resume(previous); }
    let mut result = Page { steps: Vec::new(), next: after, more: false };
    let mut consumed = 0;
    let mut committed = 0;
    let mut budget = BUDGET;
    let mut shortened = false;
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        if !line.ends_with(b"\n") { break; }
        consumed += line.len();
        if !std::mem::take(&mut skip) {
            if let Ok(event) = serde_json::from_slice::<Value>(line) {
                let old = result.steps.len();
                reader.read(&event, &mut result.steps);
                for i in old..result.steps.len() {
                    let cost = serde_json::to_vec(&result.steps[i]).map_or(BUDGET, |s| s.len());
                    if shortened || i >= MAX_STEPS || cost > budget {
                        // Retry a whole record on the next page. If one record alone exceeds
                        // a page, show only its prefix instead of retrying it forever.
                        if committed == 0 {
                            result.steps.truncate(i);
                            shortened = true;
                            break;
                        }
                        result.steps.truncate(committed);
                        result.more = true;
                        return result;
                    }
                    budget -= cost;
                }
            }
        }
        // Antigravity may interleave tool events with unfinished response fragments.
        if !reader.pending() {
            result.next = after + consumed as u64;
            committed = result.steps.len();
            if shortened {
                result.more = beyond || consumed < bytes.len();
                return result;
            }
        }
    }
    result.steps.truncate(committed);
    result.more = beyond;
    if result.next == after && (beyond || bytes.len() == WINDOW) {
        // A single oversized line or unterminated fragment group fills the window.
        // Discard only complete lines when possible; otherwise skip through this line.
        result.next += (if consumed == 0 { bytes.len() } else { consumed }) as u64;
        result.more |= consumed != 0 && consumed < bytes.len();
    }
    result
}
