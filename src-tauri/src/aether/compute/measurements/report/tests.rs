use super::*;
use rusqlite::Connection;
use std::path::PathBuf;

fn store() -> Store {
    Store { conn: Connection::open_in_memory().unwrap(), dir: PathBuf::new(), read_only: false }
}

fn schema(db: &Store) {
    db.conn.execute_batch(
        "CREATE TABLE compute_local_measurements (
            observation_id TEXT NOT NULL,
            step_index INTEGER NOT NULL CHECK(step_index >= 0),
            kind TEXT NOT NULL,
            observed_at_ms INTEGER NOT NULL,
            duration_ms INTEGER NOT NULL,
            status TEXT NOT NULL,
            exit_code INTEGER,
            peak_memory_bytes INTEGER,
            memory_state TEXT NOT NULL,
            memory_reason TEXT NOT NULL,
            PRIMARY KEY(observation_id, step_index)
        ) WITHOUT ROWID;",
    ).unwrap();
}

fn row(db: &Store, obs: &str, index: i64, kind: &str, at: i64, duration: i64,
    status: &str, peak: Option<i64>, state: &str, reason: &str)
{
    db.conn.execute(
        "INSERT INTO compute_local_measurements VALUES(?1,?2,?3,?4,?5,?6,0,?7,?8,?9)",
        rusqlite::params![obs,index,kind,at,duration,status,peak,state,reason],
    ).unwrap();
}

#[test]
fn missing_or_older_measurement_schema_is_read_without_creating_or_migrating_tables() {
    let db = store();
    let answer = summary(&db).unwrap();
    assert!(answer.contains("sin mediciones locales"));
    let exists: bool = db.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='compute_local_measurements')", [], |r| r.get(0),
    ).unwrap();
    assert!(!exists);

    db.conn.execute_batch("CREATE TABLE compute_local_measurements (observation_id TEXT)").unwrap();
    let answer = summary(&db).unwrap();
    assert!(answer.contains("esquema antiguo o incompleto"));
    let columns: i64 = db.conn.query_row("SELECT count(*) FROM pragma_table_info('compute_local_measurements')", [], |r| r.get(0)).unwrap();
    assert_eq!(columns, 1, "read-only summary must not migrate an older schema");
}

#[test]
fn latest_per_kind_shows_recorded_steps_failures_and_only_complete_memory_peaks() {
    let db = store();
    schema(&db);
    row(&db,"quick-old",0,"quick",10,999,"passed",Some(900),"measured","windows_job_peak");
    row(&db,"quick-new",0,"quick",20,100,"passed",Some(100),"measured","private text must not be displayed");
    row(&db,"quick-new",1,"quick",20,200,"failed",Some(200),"measured","windows_job_peak");
    row(&db,"full-new",0,"full",30,300,"timed-out",Some(64),"measured","windows_job_peak");
    row(&db,"full-new",1,"full",30,400,"passed",None,"unknown","measurement_unavailable");
    let answer = summary(&db).unwrap();
    assert!(answer.contains("quick"));
    assert!(answer.contains("2 pasos registrados") && answer.contains("300 ms"));
    assert!(answer.contains("Pico real medido de todos los pasos: 200 B"));
    assert!(answer.contains("1 falló"));
    assert!(answer.contains("full"));
    assert!(answer.contains("Pico parcial observado: 64 B") && answer.contains("no es el máximo total"));
    assert!(answer.contains("1 desconocido"));
    assert!(answer.contains("build: sin mediciones"));
    assert!(answer.contains("no identifican un proyecto"));
    assert!(!answer.contains("private text"));
    assert!(!answer.contains("quick-old"));
}

#[test]
fn malformed_or_oversized_observation_ids_are_never_rendered() {
    let db = store();
    schema(&db);
    row(&db,&"s".repeat(10_000),0,"quick",40,10,"passed",Some(10),"measured","windows_job_peak");
    let answer = summary(&db).unwrap();
    assert!(answer.contains("quick: registro incompleto o inválido"));
    assert!(!answer.contains(&"s".repeat(40)));
}

#[test]
fn bounded_row_read_and_malformed_values_never_claim_a_complete_peak() {
    let db = store();
    schema(&db);
    for i in 0..(MAX_STEPS + 1) {
        row(&db,"large",i,"build",1,i,"passed",Some(1),"measured","windows_job_peak");
    }
    row(&db,"bad",0,"quick",2,-1,"unexpected",Some(-4),"measured","windows_job_peak");
    let answer = summary(&db).unwrap();
    assert!(answer.contains("lectura parcial"));
    assert!(!answer.contains("Pico real medido de todos los pasos"));
    assert!(answer.contains("dato no válido"));
}
