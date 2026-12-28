use super::*;
use crate::aether::compute::{
    machines::{self, Role}, node, remote::{self, tests::fixture}, store::{Outcome, Phase},
};
use serde_json::json;
use std::fs;

#[test]
fn controller_is_per_install_and_endpoint_but_survives_a_new_probe() {
    let (_one, db, _) = fixture(Role::Build);
    let (_two, other, _) = fixture(Role::Build);
    let m = machines::get(&db.conn, "lab").unwrap().unwrap();
    let id = for_machine(&db.dir, &m).unwrap();
    assert_eq!(id.len(), 64);
    assert_eq!(id, for_db(&db.conn, &m).unwrap());
    assert_ne!(id, for_machine(&other.dir, &m).unwrap());
    let mut changed = m.clone();
    changed.revision += 1;
    assert_eq!(id, for_machine(&db.dir, &changed).unwrap());
    changed.user = "another".into();
    assert_ne!(id, for_machine(&db.dir, &changed).unwrap());

    fs::remove_file(db.dir.join(FILE)).unwrap();
    assert!(for_machine(&db.dir, &m).is_err());
    assert!(!db.dir.join(FILE).exists(), "reads do not regenerate a lost controller");
    fs::write(db.dir.join(FILE), b"bad").unwrap();
    assert!(for_db(&db.conn, &m).is_err());
}

#[test]
fn changing_the_local_controller_voids_a_proposal_before_transport() {
    let (_tmp, mut db, project) = fixture(Role::Build);
    let plan = node::propose(&mut db, &project, &"c".repeat(40), "full", "lab", 10).unwrap();
    let changed = "d".repeat(32);
    fs::write(db.dir.join(FILE), changed).unwrap();
    assert!(node::execute(&mut db, &plan, remote::Action::Start(plan.challenge()), || 11,
        |_,_,_| panic!("a different controller cannot inherit a signed destination")).is_err());
    let saved = db.lookup(&project, plan.id()).unwrap();
    assert_eq!(saved.phase, Phase::Proposed);
    assert!(saved.account.is_none());
}

#[test]
fn a_gate_denial_only_closes_the_exact_initial_offer_not_a_status_query() {
    for (reason, hint) in [("other_registry", "otro registro"), ("clock_doubtful", "reloj"), ("state_changed", "estado persistente")] {
        for refusal_on_start in [false, true] {
            let (_tmp, mut db, project) = fixture(Role::Build);
            let plan = node::propose(&mut db, &project, &"d".repeat(40), "release", "lab", 1).unwrap();
            let send = |_: &Path, _: &Machine, body: &serde_json::Value| {
                if !refusal_on_start && body["op"] == "start" {
                    return Ok(json!({"rid":body["rid"],"ok":true,"result":{
                        "run":plan.id(),"attempt":1,"state":"accepted","duplicate":false}}));
                }
                Ok(json!({"rid":body["rid"],"ok":false,"error":{"code":"denied","reason":reason}}))
            };
            let offered = node::execute(&mut db, &plan, remote::Action::Start(plan.challenge()), || 2, send).unwrap();
            if refusal_on_start {
                assert_eq!(offered.outcome, Some(Outcome::Refused));
                assert_eq!(offered.receipt.unwrap()["reason"], reason);
            } else {
                assert_eq!(offered.phase, Phase::Active);
                assert!(node::execute(&mut db, &offered, remote::Action::Status, || 3, send)
                    .unwrap_err().contains(hint));
                assert_eq!(db.lookup(&project, plan.id()).unwrap().phase, Phase::Uncertain);
            }
        }
    }
}
