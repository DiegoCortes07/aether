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
    record_steps(&folder.0, Kind::Build, &steps, 1_800_000_000_000).unwrap();
    let store = super::super::store::Store::open(&folder.0).unwrap();
    let rows: Vec<(i64, String, i64, Option<i64>, String, String)> = {
        let mut query = store.conn.prepare("SELECT step_index,status,duration_ms,peak_memory_bytes,memory_state,memory_reason FROM compute_local_measurements ORDER BY step_index").unwrap();
        query.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)))
            .unwrap().map(Result::unwrap).collect()
    };
    assert_eq!(rows, vec![
        (0, "passed".into(), 12_345, None, "unknown".into(), "process_tree_not_sampled".into()),
        (1, "timed-out".into(), 90_000, None, "unknown".into(), "process_tree_not_sampled".into()),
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
    record_steps(&folder.0, Kind::Quick, &[], 1).unwrap();
    assert!(!folder.0.join("compute").exists());
}
