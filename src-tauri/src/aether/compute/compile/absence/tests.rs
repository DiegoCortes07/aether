use super::*;
use crate::aether::compute::{node, remote, store::{Observation, Outcome, Record, Store}};
use serde_json::json;
use std::{fs, path::PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("compute-absence-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn open(&self) -> Store { Store::open(&self.0).unwrap() }
}
impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

fn proposed(db: &mut Store, project: &str, destination: &str, now: u64) -> Record {
    let commit = format!("{now:040x}");
    if destination == github::DESTINATION {
        let source = crate::aether::compute::source::GithubSource {
            slug: "example/project".into(), default: "main".into(), control: "d".repeat(40),
            branch: "topic".into(), tip: commit.clone(), base: None,
        };
        return github::propose(db, project, &commit, &source, now).unwrap();
    }
    let run = node::plan(&db.conn, project, &commit, "full", destination, now).unwrap();
    let wire = remote::encode(&run).unwrap();
    let target = json!({
        "role":"build", "machine":destination, "user":"builder", "host":"builder.invalid", "port":22,
        "trust":"own", "fingerprint":"fixture", "identity":"fixture-key-reference",
        "machine_revision":1, "grant_revision":1,
        "wire_sha":aether_run::sha256(wire.as_bytes())
    });
    db.propose(run, target, now, now + 10_000).unwrap()
}

#[test]
fn no_builds_is_a_bounded_local_answer_and_empty_project_scope_stays_empty() {
    let temp = Temp::new();
    let mut db = temp.open();
    let project = db.project("absence-one").unwrap();
    let other = db.project("absence-two").unwrap();
    let draft = proposed(&mut db, &other, github::DESTINATION, 10);

    let selected = absence(&db, Some(&project), 20, false).unwrap();
    assert!(selected.contains("Sin compilaciones pendientes"), "{selected}");
    assert!(!selected.contains(&draft.id()[..12]), "a different selected project is not shown");
    assert!(selected.contains("no se ha consultado"), "{selected}");
}

#[test]
fn approval_pending_and_expired_drafts_are_not_reported_as_off_pc_runs() {
    let temp = Temp::new();
    let mut db = temp.open();
    let project = db.project("absence-approval").unwrap();
    let draft = proposed(&mut db, &project, github::DESTINATION, 10);

    let waiting = absence(&db, Some(&project), 11, false).unwrap();
    assert!(waiting.contains("confirmación pendiente") && waiting.contains(&draft.id()[..12]), "{waiting}");
    let expired = absence(&db, Some(&project), draft.plan.expires_ms, false).unwrap();
    assert!(expired.contains("propuesta vencida") && expired.contains("no se envió"), "{expired}");
    assert!(!expired.contains("Última aceptación externa"), "expired draft was never accepted off-PC");
}

#[test]
fn linux_and_actions_pending_ack_stop_and_finished_states_are_distinct() {
    let temp = Temp::new();
    let mut db = temp.open();
    let project = db.project("absence-states").unwrap();
    let linux = proposed(&mut db, &project, "linux-builder", 10);
    let linux = db.claim(&linux, linux.challenge(), "test-user", 11).unwrap();
    let actions = proposed(&mut db, &project, github::DESTINATION, 12);
    let actions = db.claim(&actions, actions.challenge(), "test-user", 13).unwrap();
    let stopped = db.request_stop(&actions, 14).unwrap();
    let failed = proposed(&mut db, &project, github::DESTINATION, 15);
    let failed = db.claim(&failed, failed.challenge(), "test-user", 16).unwrap();
    let failed = db.observe(&failed, Observation::Finished(Outcome::Failed, &json!({"state":"failed"})), 17).unwrap();

    let current = absence(&db, Some(&project), 20, false).unwrap();
    assert!(current.contains("Linux") && current.contains(&linux.id()[..12]), "{current}");
    assert!(current.contains("GitHub Actions") && current.contains(&actions.id()[..12]), "{current}");
    assert!(current.contains("sin acuse") && current.contains("parada solicitada"), "{current}");
    assert!(!current.contains(&failed.id()[..12]), "normal absence excludes ended history");

    let report = absence(&db, Some(&project), 20, true).unwrap();
    assert!(report.contains(&failed.id()[..12]) && report.contains("falló"), "{report}");
    assert!(report.contains(&stopped.id()[..12]), "stop requests remain visible in the non-report view too");
}

#[test]
fn github_receipt_gaps_are_reported_without_claiming_completion() {
    let temp = Temp::new();
    let mut db = temp.open();
    let project = db.project("absence-receipt").unwrap();
    let draft = proposed(&mut db, &project, github::DESTINATION, 10);
    let offered = db.claim(&draft, draft.challenge(), "test-user", 11).unwrap();
    let receipt = json!({
        "state":"success", "prepare":null,
        "parts":[
            {"platform":"windows-x64","job":null,"artifact":null,"evidence":null},
            {"platform":"linux-x64","job":null,"artifact":null,"evidence":null}
        ]
    });
    let active = db.observe(&offered, Observation::Progress("123", &receipt), 12).unwrap();
    let expired_draft = proposed(&mut db, &project, github::DESTINATION, 13);
    let expired_offer = db.claim(&expired_draft, expired_draft.challenge(), "test-user", 14).unwrap();
    let expired_receipt = json!({
        "state":"success", "prepare":"success",
        "parts":[
            {"platform":"windows-x64","job":"success","artifact":{"id":1,"digest":format!("sha256:{}", "a".repeat(64)),"bytes":1,"expired":true},"evidence":null},
            {"platform":"linux-x64","job":"success","artifact":{"id":2,"digest":format!("sha256:{}", "b".repeat(64)),"bytes":1,"expired":true},"evidence":null}
        ]
    });
    db.observe(&expired_offer, Observation::Progress("124", &expired_receipt), 15).unwrap();
    let output = absence(&db, Some(&project), 16, false).unwrap();
    assert!(output.contains(&active.id()[..12]) && output.contains("recibos"), "{output}");
    assert!(output.contains("artefactos vencidos: 2"), "{output}");
    assert!(!output.contains("verificada") && !output.contains("completada"), "missing receipts never become a pass: {output}");
}

#[test]
fn invalid_target_is_visible_as_unknown_instead_of_an_empty_or_accepted_view() {
    let temp = Temp::new();
    let mut db = temp.open();
    let project = db.project("invalid-route").unwrap();
    let run = node::plan(&db.conn, &project, &"a".repeat(40), "release", "lab", 10).unwrap();
    db.propose(run, json!({"untrusted":"never shown"}), 10, 20).unwrap();
    let view = absence(&db, None, 11, false).unwrap();
    assert!(view.contains("destino sin validar") && !view.contains("never shown"));
    assert!(!view.contains("Sin compilaciones pendientes"));
}

#[test]
fn queued_linux_build_shows_last_observed_queue_position() {
    let temp = Temp::new();
    let mut db = temp.open();
    let project = db.project("absence-queue").unwrap();
    let draft = proposed(&mut db, &project, "linux-builder", 10);
    let offered = db.claim(&draft, draft.challenge(), "test-user", 11).unwrap();
    let queued = db.observe(
        &offered,
        Observation::Progress(
            offered.id(),
            &json!({"state": "queued", "queue_position": 2, "active_builds": 2, "max_builds": 2}),
        ),
        12,
    ).unwrap();
    let view = absence(&db, Some(&project), 20, false).unwrap();
    assert!(
        view.contains(&queued.id()[..12])
            && view.contains("último estado observado: en cola (posición 2, 2/2 en curso)"),
        "{view}"
    );
}
