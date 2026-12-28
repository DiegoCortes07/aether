use super::*;
use aether_worktrees::{config::Step, verify::StepStatus};
use std::{fs, time::Duration};

struct Folder(std::path::PathBuf);
impl Folder {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("compute-measurements-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Folder { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

fn result(status: StepStatus, duration_ms: u64, exit_code: Option<i32>) -> StepResult {
    StepResult {
        step: Step::new(&["cargo", "build"], ""), status, exit_code,
        duration: Duration::from_millis(duration_ms), accelerator: None,
        output_tail: "must not be persisted".into(), failed_tests: vec!["also private".into()],
    }
}

#[test]
fn stores_safe_step_timing_and_explicit_unknown_memory_without_output_or_commands() {
    let folder = Folder::new();
    let steps = vec![result(StepStatus::Passed, 12_345, Some(0)), result(StepStatus::TimedOut, 90_000, None)];
    let peaks = [
        aether_worktrees::verify::MemoryPeak::Unsupported("platform_process_tree_sampling_unavailable"),
        aether_worktrees::verify::MemoryPeak::Unknown("windows_job_assignment_unavailable"),
    ];
    record_steps(&folder.0, Kind::Build, &steps, &peaks, 1_800_000_000_000).unwrap();
    let store = super::super::store::Store::open(&folder.0).unwrap();
    let rows: Vec<(i64, String, i64, Option<i64>, String, String)> = {
        let mut query = store.conn.prepare("SELECT step_index,status,duration_ms,peak_memory_bytes,memory_state,memory_reason FROM compute_local_measurements ORDER BY step_index").unwrap();
        query.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)))
            .unwrap().map(Result::unwrap).collect()
    };
    assert_eq!(rows, vec![
        (0, "passed".into(), 12_345, None, "unsupported".into(), "platform_process_tree_sampling_unavailable".into()),
        (1, "timed-out".into(), 90_000, None, "unknown".into(), "windows_job_assignment_unavailable".into()),
    ]);
    let columns: Vec<String> = {
        let mut query = store.conn.prepare("PRAGMA table_info(compute_local_measurements)").unwrap();
        query.query_map([], |row| row.get(1)).unwrap().map(Result::unwrap).collect()
    };
    assert!(!columns.iter().any(|name| name == "output_tail" || name == "command" || name == "failed_tests"));
}

#[test]
fn an_empty_result_does_not_create_a_database_or_measurement_table() {
    let folder = Folder::new();
    record_steps(&folder.0, Kind::Quick, &[], &[], 1).unwrap();
    assert!(!folder.0.join("compute").exists());
}

#[test]
fn a_peak_is_recorded_and_legacy_unknown_rows_survive_the_additive_constraint_migration() {
    let folder = Folder::new();
    {
        let mut store = super::super::store::Store::open(&folder.0).unwrap();
        store.conn.execute_batch(
            "CREATE TABLE compute_local_measurements (
                observation_id TEXT NOT NULL, step_index INTEGER NOT NULL CHECK(step_index >= 0),
                kind TEXT NOT NULL CHECK(kind IN ('quick','full','build')),
                observed_at_ms INTEGER NOT NULL CHECK(observed_at_ms >= 0),
                duration_ms INTEGER NOT NULL CHECK(duration_ms >= 0),
                status TEXT NOT NULL CHECK(status IN ('passed','failed','timed-out')),
                exit_code INTEGER, peak_memory_bytes INTEGER,
                memory_state TEXT NOT NULL CHECK(memory_state = 'unknown'),
                memory_reason TEXT NOT NULL CHECK(memory_reason = 'process_tree_not_sampled'),
                PRIMARY KEY(observation_id, step_index)
             ) WITHOUT ROWID;
             INSERT INTO compute_local_measurements VALUES('legacy',0,'build',10,11,'passed',0,NULL,'unknown','process_tree_not_sampled');",
        ).unwrap();
    }
    let steps = [result(StepStatus::Passed, 20, Some(0))];
    let peaks = [aether_worktrees::verify::MemoryPeak::Measured(64 * 1024 * 1024)];
    record_steps(&folder.0, Kind::Build, &steps, &peaks, 30).unwrap();
    let store = super::super::store::Store::open(&folder.0).unwrap();
    let rows: Vec<(String, Option<i64>, String, String)> = {
        let mut query = store.conn.prepare(
            "SELECT observation_id,peak_memory_bytes,memory_state,memory_reason
             FROM compute_local_measurements ORDER BY observation_id",
        ).unwrap();
        query.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
            .unwrap().map(Result::unwrap).collect()
    };
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|row| row.0 == "legacy" && row.1.is_none() && row.2 == "unknown"));
    assert!(rows.iter().any(|row| row.0 != "legacy" && row.1 == Some(64 * 1024 * 1024) && row.2 == "measured" && row.3 == "windows_job_peak"));
}

#[test]
fn memory_rows_keep_measured_unknown_and_unsupported_distinct() {
    assert_eq!(sql_parts(MemoryPeak::Measured(4_096)), (Some(4_096), "measured", "windows_job_peak"));
    assert_eq!(sql_parts(MemoryPeak::Unknown("job_unavailable")), (None, "unknown", "job_unavailable"));
    assert_eq!(sql_parts(MemoryPeak::Unsupported("linux_unsampled")), (None, "unsupported", "linux_unsampled"));
    assert_eq!(sql_parts(MemoryPeak::Measured(0)), (None, "unknown", "peak_out_of_range"));
}
