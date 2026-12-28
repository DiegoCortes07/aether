//! Local, non-secret observations from existing deliberate verify/build runs.
//! This only writes measurements; it never starts or monitors another process.

use aether_worktrees::verify::StepResult;
use rusqlite::params;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind { Quick, Full, Build }

impl Kind {
    fn token(self) -> &'static str {
        match self { Self::Quick => "quick", Self::Full => "full", Self::Build => "build" }
    }
}

/// Persist safe per-step timing and outcome. Command text, environment, output,
/// test names, paths and credentials are intentionally excluded. Process-tree
/// memory was not sampled, so null is accompanied by an explicit reason.
pub(crate) fn record_steps(data_root: &Path, kind: Kind, steps: &[StepResult], observed_at_ms: u64) -> Result<(), String> {
    if steps.is_empty() { return Ok(()); }
    let mut store = super::store::Store::open(data_root)?;
    store.writable()?;
    store.conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS compute_local_measurements (
            observation_id TEXT NOT NULL,
            step_index INTEGER NOT NULL CHECK(step_index >= 0),
            kind TEXT NOT NULL CHECK(kind IN ('quick','full','build')),
            observed_at_ms INTEGER NOT NULL CHECK(observed_at_ms >= 0),
            duration_ms INTEGER NOT NULL CHECK(duration_ms >= 0),
            status TEXT NOT NULL CHECK(status IN ('passed','failed','timed-out')),
            exit_code INTEGER,
            peak_memory_bytes INTEGER,
            memory_state TEXT NOT NULL CHECK(memory_state = 'unknown'),
            memory_reason TEXT NOT NULL CHECK(memory_reason = 'process_tree_not_sampled'),
            PRIMARY KEY(observation_id, step_index)
        ) WITHOUT ROWID;")
        .map_err(|e| format!("mediciones de Compute: {e}"))?;

    let observed_at_ms = i64::try_from(observed_at_ms).map_err(|_| "hora de medición fuera de rango")?;
    let observation_id = uuid::Uuid::new_v4().simple().to_string();
    let tx = store.conn.transaction().map_err(|e| format!("mediciones de Compute: {e}"))?;
    for (index, step) in steps.iter().enumerate() {
        let step_index = i64::try_from(index).map_err(|_| "demasiados pasos medidos")?;
        let duration_ms = i64::try_from(step.duration.as_millis()).unwrap_or(i64::MAX);
        tx.execute(
            "INSERT INTO compute_local_measurements
             (observation_id,step_index,kind,observed_at_ms,duration_ms,status,exit_code,
              peak_memory_bytes,memory_state,memory_reason)
             VALUES(?1,?2,?3,?4,?5,?6,?7,NULL,'unknown','process_tree_not_sampled')",
            params![observation_id, step_index, kind.token(), observed_at_ms, duration_ms,
                step.status.token(), step.exit_code],
        ).map_err(|e| format!("mediciones de Compute: {e}"))?;
    }
    tx.commit().map_err(|e| format!("mediciones de Compute: {e}"))?;
    store.snapshot(observed_at_ms as u64)
}

/// Product hook: no global database side effects in test builds. The run itself
/// is already deliberate and completed; failure to record never changes it.
pub(crate) fn record_product_steps(kind: Kind, steps: &[StepResult]) {
    #[cfg(not(test))]
    if let Some(data_root) = crate::platform_paths::data_root() {
        let now = crate::collector::now_ms();
        let _ = record_steps(&data_root, kind, steps, now);
    }
    #[cfg(test)]
    let _ = (kind, steps);
}

#[cfg(test)]
#[path = "measurements/tests.rs"]
mod tests;
