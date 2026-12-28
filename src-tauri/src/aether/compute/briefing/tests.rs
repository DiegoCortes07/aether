use super::summary;
use crate::aether::compute::{
    machines::{AgentProfile, MachineTrust, Role},
    remote::{self, Target},
    store::{Observation, Outcome, Record, Store},
};
use aether_run::agent::{AgentSpec, PROFILE_CODEX};
use std::{fs, path::PathBuf};

struct Temp(PathBuf);
impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

fn store() -> (Temp, Store, String) {
    let temp = Temp(std::env::temp_dir().join(format!("compute-absence-{}", uuid::Uuid::new_v4())));
    fs::create_dir_all(&temp.0).unwrap();
    let mut db = Store::open(&temp.0).unwrap();
    let project = db.project("test-briefing-project").unwrap();
    (temp, db, project)
}

fn proposed(db: &mut Store, project: &str, now: u64, route: serde_json::Value) -> Record {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let commit = format!("{:040x}", now + 1);
    let spec = AgentSpec::new(&id, project, &commit, "test-machine", PROFILE_CODEX, "private operator task", now + 4 * 60 * 60 * 1000).unwrap();
    db.propose(spec.run, route, now, now + 60_000).unwrap()
}

fn successful(db: &mut Store, project: &str, now: u64) -> Record {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let commit = format!("{:040x}", now + 2);
    let spec = AgentSpec::new(&id, project, &commit, "test-machine", PROFILE_CODEX, "private operator task", now + 4 * 60 * 60 * 1000).unwrap();
    let wire = remote::encode(&spec).unwrap();
    let target = Target {
        role: Role::Agent,
        machine: "test-machine".into(),
        user: "operator".into(),
        host: "machine.invalid".into(),
        port: 22,
        trust: MachineTrust::Own,
        manual_window: None,
        stops_ms: None,
        registry: None,
        state_id: None,
        fingerprint: "SHA256:test".into(),
        identity: "test-key-reference".into(),
        machine_revision: 1,
        grant_revision: 1,
        wire_sha: aether_run::sha256(wire.as_bytes()),
        profile: Some(AgentProfile { session_alias: "work".into(), codex_version: "1.0".into(), model: "test-model".into() }),
    };
    let account = aether_run::sha256(remote::encode(&target).unwrap().as_bytes());
    let route = serde_json::json!({"target":target,"workspace":"local-test","summary":"private operator task"});
    let row = db.propose(spec.run, route, now, now + 60_000).unwrap();
    let offered = db.claim(&row, row.challenge(), &account, now + 1).unwrap();
    let active = db.observe(&offered, Observation::Active(&id), now + 2).unwrap();
    let receipt = serde_json::json!({
        "state":"ended", "reason":"completed", "exit_code":0,
        "attempt":1, "spec_sha":target.wire_sha,
    });
    db.observe(&active, Observation::Finished(Outcome::Passed, &receipt), now + 3).unwrap()
}

#[test]
fn report_groups_local_proposal_unknown_quota_and_valid_completed_result_without_secrets() {
    let (_temp, mut db, project) = store();
    let base = 9_000_000;
    let pending = proposed(&mut db, &project, base, serde_json::json!({"summary":"private operator task"}));
    let wire_sha = "c".repeat(64);
    let waiting = proposed(&mut db, &project, base + 100, serde_json::json!({"target":{"wire_sha":wire_sha}}));
    let offer = db.claim(&waiting, waiting.challenge(), "account", base + 101).unwrap();
    let quota = serde_json::json!({
        "state":"waiting", "reason":"quota", "exit_code":1,
        "spec_sha":wire_sha, "attempt":1,
    });
    let quota = db.observe(&offer, Observation::Progress(offer.id(), &quota), base + 102).unwrap();
    let unknown = proposed(&mut db, &project, base + 200, serde_json::json!({"target":{"wire_sha":"d".repeat(64)}}));
    let offer = db.claim(&unknown, unknown.challenge(), "account", base + 201).unwrap();
    let uncertain = db.observe(&offer, Observation::Unknown, base + 202).unwrap();
    let completed = successful(&mut db, &project, base + 300);

    let report = summary(&db, Some(&project), base + 400, true).unwrap();
    for text in ["propuesta local · no enviada", "respuesta incierta", "no relanzar", "cuota", "sin reintento", "proceso finalizado · comprueba los cambios", "/llevar resultado"] {
        assert!(report.contains(text), "missing {text:?} in {report}");
    }
    assert!(report.contains(pending.id()));
    assert!(report.contains(quota.id()));
    assert!(report.contains(uncertain.id()));
    assert!(report.contains(completed.id()));
    assert!(!report.contains("private operator task"));
    assert!(!report.contains("machine.invalid"));
    assert!(report.contains("no se consultó ningún equipo"));
}

#[test]
fn project_scope_is_explicit_and_other_projects_do_not_leak_into_selected_report() {
    let (_temp, mut db, project) = store();
    let other = db.project("test-briefing-other").unwrap();
    let selected = proposed(&mut db, &project, 9_000_000, serde_json::json!({}));
    let outside = proposed(&mut db, &other, 9_000_001, serde_json::json!({}));
    let selected_report = summary(&db, Some(&project), 9_000_100, true).unwrap();
    assert!(selected_report.contains("proyecto seleccionado"));
    assert!(selected_report.contains(selected.id()));
    assert!(!selected_report.contains(outside.id()));
    let all_report = summary(&db, None, 9_000_100, true).unwrap();
    assert!(all_report.contains("todos los proyectos locales"));
    assert!(all_report.contains(outside.id()));
    assert!(all_report.contains(&other[..12]) && all_report.contains(&project[..12]));
}

#[test]
fn report_is_read_only_and_future_local_timestamps_are_not_misreported_as_recent() {
    let (_temp, mut db, project) = store();
    let record = proposed(&mut db, &project, 20_000_000, serde_json::json!({}));
    let before = db.lookup(&project, record.id()).unwrap();
    let report = summary(&db, Some(&project), 10_000_000, true).unwrap();
    let after = db.lookup(&project, record.id()).unwrap();
    assert_eq!((before.revision, before.phase, before.changed_ms), (after.revision, after.phase, after.changed_ms));
    assert!(report.contains("hora local posterior"));
}

#[test]
fn quota_classification_requires_the_exact_local_receipt_shape() {
    let (_temp, mut db, project) = store();
    let wire_sha = "c".repeat(64);
    let proposed = proposed(&mut db, &project, 9_000_000, serde_json::json!({
        "target": {"wire_sha": wire_sha},
    }));
    let offered = db.claim(&proposed, proposed.challenge(), "account", 9_000_001).unwrap();
    let receipt = serde_json::json!({
        "state":"waiting", "reason":"quota", "exit_code":1,
        "spec_sha":wire_sha, "attempt":1, "untrusted":"must not classify",
    });
    db.observe(&offered, Observation::Progress(offered.id(), &receipt), 9_000_002).unwrap();
    let report = summary(&db, Some(&project), 9_000_003, true).unwrap();
    assert!(report.contains("estado de espera sin confirmar"));
    assert!(!report.contains("En espera por cuota"));
    assert!(!report.contains("must not classify"));
}

#[test]
fn absence_combines_local_observations_without_leaking_global_obligations_or_tasks() {
    use crate::aether::compute::{node, spending};
    let (_temp, mut db, project) = store();
    let other = db.project("outside").unwrap();
    let external = proposed(&mut db, &other, 1, serde_json::json!({}));
    let run = node::plan(&db.conn, &project, &"c".repeat(40), "full", "lab", 10).unwrap();
    let build = db.propose(run, serde_json::json!({"untrusted":"no echo"}), 10, 100).unwrap();
    spending::command(&mut db, "manual confirmar crear privatelynamed 0 50 unknown unknown unknown unknown", 20).unwrap();
    let read = super::overview(&db, Some(&project), 80, false, "Local snapshot");
    assert!(read.contains("Local snapshot") && read.contains("destino sin validar"));
    assert!(read.contains(&build.id()[..12]) && !read.contains(&external.id()[..12]));
    assert!(read.contains("No hay transferencias locales pendientes") && read.contains("Avisos de Compute sin leer: 0"));
    assert!(read.contains("/gasto manual lista") && !read.contains("con corte vencido"));
    let all = super::overview(&db, None, 80, true, "Local snapshot");
    assert!(all.contains(external.id()) && all.contains("1 con corte vencido"));
    for output in [&read, &all] {
        assert!(!output.contains("privatelynamed") && !output.contains("no echo"));
        assert!(!output.contains("private operator task") && !output.contains("puedes apagar"));
    }
    assert_eq!(db.lookup(&project, build.id()).unwrap().revision, build.revision);
}

#[test]
fn an_unreadable_section_cannot_hide_other_actionable_sections_or_suggest_all_clear() {
    let (_temp, db, project) = store();
    db.conn.execute_batch("ALTER TABLE runs RENAME TO deliberately_unavailable").unwrap();
    let view = super::overview(&db, Some(&project), 80, false, "Local data");
    assert!(view.contains("Local data") && view.contains("Compilaciones: estado desconocido"));
    assert!(view.contains("Transferencias: estado desconocido") && view.contains("Agentes: estado desconocido"));
    assert!(!view.contains("Sin compilaciones pendientes") && !view.contains("deliberately_unavailable"));
}
