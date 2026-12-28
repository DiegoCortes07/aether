use super::*;
use crate::aether::compute::{
    equipos, machines::Role, remote::{self, Action}, store::Observation,
};
use serde_json::json;

fn lost(db: &mut Store, project: &str) -> Record {
    let draft = node::propose(db, project, &"a".repeat(40), "full", "lab", 10).unwrap();
    let r = node::execute(db, &draft, Action::Start(draft.challenge()), || 11, |_,_,_| {
        Err("no reply".into())
    }).unwrap();
    assert_eq!(r.phase, Phase::Uncertain);
    r
}

fn next_line(card: &str) -> &str {
    card.lines().find_map(|line| line.strip_prefix("/equipos ")).unwrap()
}

#[test]
fn losing_contact_is_not_termination_or_authority_to_retire_a_machine() {
    let (_tmp, mut db, project) = remote::tests::fixture(Role::Build);
    let r = lost(&mut db, &project);
    let at = r.plan.run.permit.deadline_ms + 120_001;
    let preview = format!("perdida lab {}", r.id());
    let run = |db: &mut Store, text: &str, now: u64| equipos::command(db, Some(&project), text, now);
    assert!(run(&mut db, "baja lab", at).unwrap().contains("/equipos perdida"));
    assert!(run(&mut db, &preview, at - 2).is_err());
    assert!(run(&mut db, &format!("perdida lab {}", &r.id()[..12]), at).is_err());
    assert!(run(&mut db, &format!("perdida otro {}",r.id()), at).is_err());
    assert!(equipos::command(&mut db, None, &preview, at).is_err());
    assert!(equipos::command(&mut db, Some("another-project"), &preview, at).is_err());

    let card = run(&mut db, &preview, at).unwrap();
    assert!(card.contains("puede seguir") && !card.contains("identity reference"));
    let declare = next_line(&card);
    assert!(declare.ends_with(" puede-seguir"));
    assert!(run(&mut db, &declare.replace("puede-seguir", "verifique-fin"), at).is_err());
    assert!(run(&mut db, declare, at + remote::EXPIRY).is_err());
    assert_eq!(db.lookup(&project, r.id()).unwrap().revision, r.revision);

    let decision = run(&mut db, declare, at + 1).unwrap();
    assert!(decision.contains("no libera") && decision.contains("no demuestra"));
    assert!(run(&mut db, declare, at + 2).is_err());
    let pending = db.lookup(&project,r.id()).unwrap();
    assert_eq!(pending.phase, Phase::Uncertain);
    assert_eq!(pending.outcome, None);
    assert_eq!(pending.receipt, r.receipt);
    assert!(node::target(&pending).unwrap().busy(&db.conn).unwrap());
    assert!(run(&mut db,"baja lab",at + 2).unwrap().contains("Baja bloqueada"));

    // Even a fresh proposal cannot displace the original on the same project.
    let other = node::propose(&mut db, &project, &r.plan.run.source_sha, "release", "lab", at + 3).unwrap();
    let mut alternate = other.plan.run.clone();
    alternate.destination = "another-host".into();
    assert!(allow_offer(&db.conn, &alternate).is_err());
    assert!(node::execute(&mut db, &other, Action::Start(other.challenge()), || at + 4, |_,_,_| {
        panic!("no replacement")
    }).is_err());

    let second = run(&mut db, &preview, at + 5).unwrap();
    let close = next_line(&second);
    assert!(close.ends_with(" verifique-fin") && !close.contains("puede-seguir"));
    assert!(run(&mut db, &close.replace("verifique-fin", "puede-seguir"), at + 6).is_err());
    assert!(run(&mut db, close, at + 6).unwrap().contains("incompleto"));
    let closed = db.lookup(&project, r.id()).unwrap();
    assert!(closed_by_user(&closed));
    assert_eq!(closed.outcome, Some(Outcome::Incomplete));
    assert_eq!(closed.handle, r.handle);
    assert!(!node::target(&closed).unwrap().busy(&db.conn).unwrap());
    assert!(allow_offer(&db.conn, &alternate).is_ok());
    assert!(run(&mut db, close, at + 7).is_err());
    let machine = machines::get(&db.conn, "lab").unwrap().unwrap();
    assert_eq!(machine.state,"active");
    assert!(machines::get_grant(&db.conn, "lab", &project).unwrap().build);
    assert!(run(&mut db, "baja lab", at + 7).unwrap().contains(" confirmar "));
}

#[test]
fn fresh_receipt_or_changed_machine_invalidates_the_operator_card() {
    let (_tmp, mut db, project) = remote::tests::fixture(Role::Build);
    let r = lost(&mut db, &project);
    let at = r.plan.run.permit.deadline_ms + 120_001;
    let preview = format!("perdida lab {}", r.id());
    let run = |db: &mut Store, text: &str| equipos::command(db, Some(&project), text, at);
    let old = run(&mut db, &preview).unwrap();
    let machine = machines::get(&db.conn, "lab").unwrap().unwrap();
    machines::pause(&db.conn, "lab", machine.revision, at).unwrap();
    assert!(run(&mut db, next_line(&old)).is_err());
    let current = run(&mut db, &preview).unwrap();
    run(&mut db, next_line(&current)).unwrap();
    let close = run(&mut db, &preview).unwrap();
    let pending = db.lookup(&project,r.id()).unwrap();
    let target = node::target(&pending).unwrap();
    let ended = node::execute(&mut db, &pending, Action::Status, || at, |_,_,q| {
        assert_eq!(q["op"], "status");
        Ok(json!({"rid":q["rid"],"ok":true,"result":{
            "state":"ended","run":pending.id(),"epoch":1,"attempt":1,
            "spec_sha":target.wire_sha,"exit_code":0,"outcome":"ok"
        }}))
    }).unwrap();
    assert_eq!(ended.outcome, Some(Outcome::Passed));
    assert!(run(&mut db, next_line(&close)).is_err());
    assert!(history(&db.conn,&ended).unwrap().contains("posterior"));
    assert_eq!(db.lookup(&project,r.id()).unwrap().receipt, ended.receipt);
}

#[test]
fn stale_unknown_is_not_enough_to_apply_the_same_close_twice() {
    let (_tmp, mut db, project) = remote::tests::fixture(Role::Build);
    let r = lost(&mut db, &project);
    let at = r.plan.run.permit.deadline_ms + 120_001;
    let preview = format!("perdida lab {}", r.id());
    let run = |db: &mut Store, text: &str| equipos::command(db, Some(&project), text, at);
    let card = run(&mut db,&preview).unwrap();
    run(&mut db,next_line(&card)).unwrap();
    let close = run(&mut db,&preview).unwrap();
    let old = db.lookup(&project,r.id()).unwrap();
    db.observe(&old, Observation::Unknown, at).unwrap();
    assert!(run(&mut db,next_line(&close)).is_err());
    assert!(node::target(&old).unwrap().busy(&db.conn).unwrap());
}

#[test]
fn in_flight_status_and_stop_receipts_take_precedence_over_local_retirement() {
    for stopping in [false, true] {
        let (tmp, mut db, project) = remote::tests::fixture(Role::Build);
        let r = lost(&mut db, &project);
        let at = r.plan.run.permit.deadline_ms + 120_001;
        let preview = format!("perdida lab {}", r.id());
        let run = |db: &mut Store, args: &str| equipos::command(db, Some(&project), args, at);
        let declare = run(&mut db, &preview).unwrap();
        run(&mut db, next_line(&declare)).unwrap();
        let pending = db.lookup(&project, r.id()).unwrap();
        let card = run(&mut db, &preview).unwrap();
        let target = node::target(&pending).unwrap();
        let action = if stopping { Action::Stop(pending.challenge()) } else { Action::Status };
        let ended = node::execute(&mut db, &pending, action, || at, |_, _, request| {
            let mut other = Store::open(&tmp.0).unwrap();
            // This window must not close over a valid reply held by the first.
            let before = other.lookup(&project, pending.id()).unwrap();
            let error = run(&mut other, next_line(&card)).unwrap_err();
            assert!(error.contains("intercambio"), "{error}");
            assert_eq!(other.lookup(&project, pending.id()).unwrap().revision, before.revision);
            // A normal update never occupies the stop lane (or vice versa).
            let _independent = remote::exchange_guard(&other, &before, !stopping).unwrap();
            Ok(json!({"rid":request["rid"],"ok":true,"result":{
                "state":"ended","run":pending.id(),"epoch":1,"attempt":1,
                "spec_sha":target.wire_sha,"exit_code":0,"outcome":"ok"
            }}))
        }).unwrap();
        assert_eq!(ended.phase, Phase::Ended);
        assert!(!closed_by_user(&ended));
        assert!(history(&db.conn,&ended).unwrap().contains("posterior"));
        assert!(run(&mut db, next_line(&card)).is_err());
        let saved = db.lookup(&project, r.id()).unwrap();
        assert_eq!(saved.receipt.as_ref().unwrap()["outcome"], "ok");
        assert_eq!(saved.stop_requested, stopping);
    }
}
