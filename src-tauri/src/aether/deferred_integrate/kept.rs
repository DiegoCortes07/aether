//! A waiting integration as it is kept on disk, which window attends it, and how it comes back when AETHER is opened
//! again.
use super::{parse_schedule_mode, parse_schedule_strategy, parse_schedule_verify, strategy_token, DeferredIntegration, Expected, Mode};
use crate::aether::Call;
use crate::observer::ownership::Guard;
use crate::persistence::Memory;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::ErrorKind;
use std::path::PathBuf;

/// That a window attends a waiting integration, so no other one looks at it: a file it keeps locked. The system frees it
/// when the window closes, however it ends, and then another one can take over.
#[derive(Debug)]
pub(in crate::aether) struct Attended {
    _lock: Option<Guard>,
}

fn lock_of(disk: &Memory, id: &str) -> Option<PathBuf> {
    Some(disk.folder()?.join("deferred").join(format!("{id}.lock")))
}

/// Takes charge of the integration `id` of `disk`; `None` while another open window does, or while that cannot be told.
/// Where there is nothing to lock every window attends it, and the first one to delete its row acts.
pub(super) fn attend(disk: &Memory, id: &str) -> Option<Attended> {
    let Some(lock) = lock_of(disk, id) else { return Some(Attended { _lock: None }) };
    let taken = lock.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| Guard::take(&lock));
    match taken {
        Ok(guard) => guard.map(|guard| Attended { _lock: Some(guard) }),
        Err(error) => (error.kind() == ErrorKind::Unsupported).then_some(Attended { _lock: None }),
    }
}

/// Forgets the integration `id` of `disk`, which this window attends. Whether it was still kept: when it was not, another
/// window ended it.
pub(super) fn forget(disk: &Memory, id: &str) -> Result<bool, String> {
    let kept = disk.deferred_take(id)?;
    if let Some(lock) = lock_of(disk, id) { let _ = std::fs::remove_file(lock); }
    Ok(kept)
}

/// The choices are kept as the tool takes them (`strategy`, `verify`, `mode`), so one reader serves both.
#[derive(Serialize, Deserialize)]
struct Kept {
    id: String,
    created_ms: u64,
    repo: PathBuf,
    base: String,
    batch: Vec<Expected>,
    wait_for: Vec<Expected>,
    choices: Value,
    rebuild: bool,
    rebuild_steps: Vec<String>,
    /// Only what the interactive chat scheduled has them (`DeferredIntegration::order`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    order: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    moved: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    held: Vec<String>,
}

pub(super) fn write(item: &DeferredIntegration) -> String {
    // Still allowed to go in without asking as far as anybody said, until that is asked again.
    let mode = if item.renew { Mode::Preauthorized } else { item.mode };
    let kept = Kept {
        id: item.id.clone(),
        created_ms: item.created_ms,
        repo: item.repo.clone(),
        base: item.base.clone(),
        batch: item.missions.clone(),
        wait_for: item.wait_for.clone(),
        choices: json!({ "strategy": strategy_token(item.strategy), "verify": item.verify.token(), "mode": mode.token() }),
        rebuild: item.rebuild,
        rebuild_steps: item.rebuild_steps.clone(),
        order: item.order.clone(),
        moved: item.moved.clone(),
        held: item.held.clone(),
    };
    serde_json::to_string(&kept).unwrap_or_default()
}

/// A kept integration, waiting again; `None` for one that cannot be read. One allowed to go in without asking needs a
/// new yes for that: nothing acts just because it was loaded. The order it was kept with is that yes in the interactive chat
/// (`Aether::bind_deferred`).
pub(super) fn read(kept: &str) -> Option<DeferredIntegration> {
    let kept: Kept = serde_json::from_str(kept).ok()?;
    let choices = Call { tool: String::new(), args: kept.choices };
    let mut item = DeferredIntegration::new(kept.repo, kept.base, kept.batch, parse_schedule_strategy(&choices).ok()??, kept.created_ms);
    item.id = kept.id;
    item.wait_for = kept.wait_for;
    item.verify = parse_schedule_verify(&choices).ok()?;
    item.rebuild = kept.rebuild;
    item.rebuild_steps = kept.rebuild_steps;
    item.order = kept.order;
    item.moved = kept.moved;
    item.held = kept.held;
    item.renew = parse_schedule_mode(&choices).ok()? == Mode::Preauthorized;
    Some(item)
}
