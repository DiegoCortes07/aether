//! A waiting integration as it is kept on disk, and how it comes back when AETHER is opened again.
use super::{parse_schedule_mode, parse_schedule_strategy, parse_schedule_verify, strategy_token, DeferredIntegration, Expected, Mode};
use crate::aether::Call;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;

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
    };
    serde_json::to_string(&kept).unwrap_or_default()
}

/// A kept integration, waiting again; `None` for one that cannot be read. One allowed to go in without asking needs a
/// new yes for that: nothing acts just because it was loaded.
pub(super) fn read(kept: &str) -> Option<DeferredIntegration> {
    let kept: Kept = serde_json::from_str(kept).ok()?;
    let choices = Call { tool: String::new(), args: kept.choices };
    let mut item = DeferredIntegration::new(kept.repo, kept.base, kept.batch, parse_schedule_strategy(&choices).ok()??, kept.created_ms);
    item.id = kept.id;
    item.wait_for = kept.wait_for;
    item.verify = parse_schedule_verify(&choices).ok()?;
    item.rebuild = kept.rebuild;
    item.rebuild_steps = kept.rebuild_steps;
    item.renew = parse_schedule_mode(&choices).ok()? == Mode::Preauthorized;
    item.kept = true;
    Some(item)
}
