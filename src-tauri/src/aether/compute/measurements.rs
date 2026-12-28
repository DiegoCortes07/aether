//! Local, non-secret observations from existing deliberate verify/build runs.
//! This only records and reads measurements; it never starts or monitors another process.

use aether_worktrees::verify::{MemoryPeak, StepResult};
use rusqlite::{params, Connection, TransactionBehavior};
use std::path::Path;

mod report;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind { Quick, Full, Build }

impl Kind {
    fn token(self) -> &'static str {
        match self { Self::Quick => "quick", Self::Full => "full", Self::Build => "build" }
    }
}

/// Read retained local measurements only; this path never initializes or migrates storage.
pub(super) fn summary(db: &super::store::Store) -> Result<String, String> {
    report::summary(db)
}

fn sql_parts(peak: MemoryPeak) -> (Option<i64>, &'static str, &'static str) {
    match peak {
        MemoryPeak::Measured(bytes) => match i64::try_from(bytes) {
            Ok(bytes) if bytes > 0 => (Some(bytes), "measured", "windows_job_peak"),
            _ => (None, "unknown", "peak_out_of_range"),
        },
        MemoryPeak::Unknown(reason) => (None, "unknown", reason),
        MemoryPeak::Unsupported(reason) => (None, "unsupported", reason),
    }
}

/// Persist safe per-step timing and outcome. Command text, environment, output,
/// test names, paths and credentials are intentionally excluded. Process-tree
/// memory is recorded only when measured; null has an explicit reason.
pub(crate) fn record_steps(
    data_root: &Path,
    kind: Kind,
    steps: &[StepResult],
    peaks: &[MemoryPeak],
    observed_at_ms: u64,
) -> Result<(), String> {
    if steps.is_empty() { return Ok(()); }
    let mut store = super::store::Store::open(data_root)?;
    store.writable()?;
    ensure_measurement_schema(&mut store.conn)?;

    let observed_at_ms = i64::try_from(observed_at_ms).map_err(|_| "hora de medición fuera de rango")?;
    let observation_id = uuid::Uuid::new_v4().simple().to_string();
    let tx = store.conn.transaction().map_err(|e| format!("mediciones de Compute: {e}"))?;
    for (index, step) in steps.iter().enumerate() {
        let step_index = i64::try_from(index).map_err(|_| "demasiados pasos medidos")?;
        let duration_ms = i64::try_from(step.duration.as_millis()).unwrap_or(i64::MAX);
        let peak = peaks.get(index).copied().unwrap_or(MemoryPeak::Unknown("measurement_unavailable"));
        let (peak_memory_bytes, memory_state, memory_reason) = sql_parts(peak);
        tx.execute(
            "INSERT INTO compute_local_measurements
             (observation_id,step_index,kind,observed_at_ms,duration_ms,status,exit_code,
              peak_memory_bytes,memory_state,memory_reason)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![observation_id, step_index, kind.token(), observed_at_ms, duration_ms,
                step.status.token(), step.exit_code, peak_memory_bytes, memory_state, memory_reason],
        ).map_err(|e| format!("mediciones de Compute: {e}"))?;
    }
    tx.commit().map_err(|e| format!("mediciones de Compute: {e}"))?;
    store.snapshot(observed_at_ms as u64)
}

const MEASUREMENTS_SCHEMA: &str =
    "CREATE TABLE IF NOT EXISTS compute_local_measurements (
            observation_id TEXT NOT NULL,
            step_index INTEGER NOT NULL CHECK(step_index >= 0),
            kind TEXT NOT NULL CHECK(kind IN ('quick','full','build')),
            observed_at_ms INTEGER NOT NULL CHECK(observed_at_ms >= 0),
            duration_ms INTEGER NOT NULL CHECK(duration_ms >= 0),
            status TEXT NOT NULL CHECK(status IN ('passed','failed','timed-out')),
            exit_code INTEGER,
            peak_memory_bytes INTEGER CHECK(peak_memory_bytes IS NULL OR peak_memory_bytes > 0),
            memory_state TEXT NOT NULL CHECK(memory_state IN ('measured','unknown','unsupported')),
            memory_reason TEXT NOT NULL CHECK(length(memory_reason) > 0),
            CHECK((memory_state = 'measured' AND peak_memory_bytes IS NOT NULL)
               OR (memory_state IN ('unknown','unsupported') AND peak_memory_bytes IS NULL)),
            PRIMARY KEY(observation_id, step_index)
        ) WITHOUT ROWID;";

fn ensure_measurement_schema(conn: &mut Connection) -> Result<(), String> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| format!("mediciones de Compute: {e}"))?;
    tx.execute_batch(MEASUREMENTS_SCHEMA)
        .map_err(|e| format!("mediciones de Compute: {e}"))?;
    let sql: String = tx.query_row(
        "SELECT sql FROM sqlite_master WHERE type='table' AND name='compute_local_measurements'",
        [],
        |row| row.get(0),
    ).map_err(|e| format!("mediciones de Compute: {e}"))?;
    if sql.contains("memory_state = 'unknown'") {
        tx.execute_batch("ALTER TABLE compute_local_measurements RENAME TO compute_local_measurements_legacy;")
            .map_err(|e| format!("mediciones de Compute: {e}"))?;
        tx.execute_batch(MEASUREMENTS_SCHEMA).map_err(|e| format!("mediciones de Compute: {e}"))?;
        tx.execute_batch(
            "INSERT INTO compute_local_measurements
                (observation_id,step_index,kind,observed_at_ms,duration_ms,status,exit_code,peak_memory_bytes,memory_state,memory_reason)
             SELECT observation_id,step_index,kind,observed_at_ms,duration_ms,status,exit_code,peak_memory_bytes,memory_state,memory_reason
             FROM compute_local_measurements_legacy;
             DROP TABLE compute_local_measurements_legacy;",
        ).map_err(|e| format!("mediciones de Compute: {e}"))?;
    }
    tx.commit().map_err(|e| format!("mediciones de Compute: {e}"))
}

/// Product hook: no global database side effects in test builds. The run itself
/// is already deliberate and completed; failure to record never changes it.
pub(crate) fn record_product_steps(kind: Kind, steps: &[StepResult], peaks: &[MemoryPeak]) {
    #[cfg(not(test))]
    if let Some(data_root) = crate::platform_paths::data_root() {
        let now = crate::collector::now_ms();
        let _ = record_steps(&data_root, kind, steps, peaks, now);
    }
    #[cfg(test)]
    let _ = (kind, steps, peaks);
}

#[cfg(test)]
#[path = "measurements/tests.rs"]
mod tests;
