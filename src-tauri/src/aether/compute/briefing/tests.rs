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

    let report = summary(&db, Some(&project), base + 400).unwrap();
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
    let selected_report = summary(&db, Some(&project), 9_000_100).unwrap();
    assert!(selected_report.contains("proyecto seleccionado"));
    assert!(selected_report.contains(selected.id()));
    assert!(!selected_report.contains(outside.id()));
    let all_report = summary(&db, None, 9_000_100).unwrap();
    assert!(all_report.contains("todos los proyectos locales"));
    assert!(all_report.contains(outside.id()));
    assert!(all_report.contains(&other[..12]) && all_report.contains(&project[..12]));
}

#[test]
fn report_is_read_only_and_future_local_timestamps_are_not_misreported_as_recent() {
    let (_temp, mut db, project) = store();
    let record = proposed(&mut db, &project, 20_000_000, serde_json::json!({}));
    let before = db.lookup(&project, record.id()).unwrap();
    let report = summary(&db, Some(&project), 10_000_000).unwrap();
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
    let report = summary(&db, Some(&project), 9_000_003).unwrap();
    assert!(report.contains("estado de espera sin confirmar"));
    assert!(!report.contains("En espera por cuota"));
    assert!(!report.contains("must not classify"));
}
