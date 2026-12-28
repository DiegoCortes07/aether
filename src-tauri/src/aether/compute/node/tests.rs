use super::*;
use crate::aether::compute::remote::tests::fixture;
use crate::aether::compute::store::Phase;

fn ack(_: &Path, _: &Machine, body: &Value) -> Result<Value,String> {
    let wire = body["spec"].as_str().unwrap();
    let run: Run = serde_json::from_str(wire).unwrap();
    assert_eq!(run.destination,"lab");
    assert_eq!(body["run"],run.id);
    assert_eq!(body["spec_sha"],aether_run::sha256(wire.as_bytes()));
    assert_eq!(body["approval"]["frozenSha"], body["spec_sha"]);
    assert_eq!(run.recipe.steps[0].run,["node","scripts/verify.mjs",run.recipe.name.as_str()]);
    assert_eq!(run.permit.retries.infrastructure,0);
    assert_eq!(run.permit.retries.code,0);
    Ok(json!({"rid":body["rid"],"ok":true,"result":{"state":"accepted","attempt":1,"run":run.id,"duplicate":false}}))
}

#[test]
fn only_a_receipt_for_these_exact_bytes_can_end_a_release() {
    let (_temp,mut db,project) = fixture(Role::Build);
    let draft = propose(&mut db,&project,&"a".repeat(40),"release","lab",100).unwrap();
    let started = execute(&mut db,&draft,Action::Start(draft.challenge()),||101,ack).unwrap();
    assert_eq!(started.phase,Phase::Active);
    assert!(started.outcome.is_none());
    let valid = json!({"run":draft.id(),"attempt":1,"epoch":1,"spec_sha":draft.plan.route["wire_sha"],
        "state":"ended","outcome":"ok","exit_code":0,"active_secs":137});
    let mut prev = started;
    for (field,wrong) in [("attempt",json!(2)),("epoch",json!(2)),("spec_sha",json!("0".repeat(64))),
        ("run",json!("b".repeat(32))),("exit_code",json!(3)),("outcome",json!("maybe"))] {
        let mut edited = valid.clone();
        edited[field] = wrong;
        prev = execute(&mut db,&prev,Action::Status,||102,|_,_,body| {
            assert_eq!(body["op"],"status");
            assert!(body.get("spec").is_none());
            Ok(json!({"rid":body["rid"],"ok":true,"result":edited}))
        }).unwrap();
        assert_eq!(prev.phase,Phase::Uncertain);
        assert!(prev.outcome.is_none());
    }
    let end = execute(&mut db,&prev,Action::Status,||103,|_,_,body|
        Ok(json!({"rid":body["rid"],"ok":true,"result":valid}))).unwrap();
    assert_eq!(end.outcome,Some(Outcome::Passed));
    let saved = db.lookup(&project,draft.id()).unwrap();
    assert_eq!(saved.receipt.as_ref().unwrap()["tested_on"],false);
    assert_eq!(saved.receipt.as_ref().unwrap()["active_secs"],137);
    assert_eq!(saved.receipt.as_ref().unwrap()["spec_sha"],valid["spec_sha"]);
    assert_eq!(saved.handle.as_deref(),Some(draft.id()));
}

#[test]
fn a_stop_ack_is_not_a_terminal_receipt_and_a_tombstone_requires_stop_intent() {
    let (_temp,mut db,project) = fixture(Role::Build);
    let draft = propose(&mut db,&project,&"b".repeat(40),"full","lab",100).unwrap();
    let lost = execute(&mut db,&draft,Action::Start(draft.challenge()),||101,|_,_,_|Err("lost".into())).unwrap();
    let status = |_: &Path, _: &Machine, body: &Value| Ok(json!({"rid":body["rid"],"ok":true,
        "result":{"run":draft.id(),"attempt":1,"epoch":1,"spec_sha":null,"state":"ended","outcome":"refused","exit_code":null}}));
    let unproven = execute(&mut db,&lost,Action::Status,||102,status).unwrap();
    assert_eq!(unproven.phase,Phase::Uncertain);
    let stopping = execute(&mut db,&unproven,Action::Stop(draft.challenge()),||103,|_,_,body| {
        assert_eq!(body["op"],"cancel");
        assert!(body.get("spec").is_none());
        Ok(json!({"rid":body["rid"],"ok":true,"result":{"state":"refused"}}))
    }).unwrap();
    assert!(stopping.stop_requested && stopping.outcome.is_none());
    let ended = execute(&mut db,&stopping,Action::Status,||104,status).unwrap();
    assert_eq!(ended.outcome,Some(Outcome::Cancelled));
}

#[test]
fn denial_before_execution_has_no_retry_or_remote_text_in_the_receipt() {
    let (_temp,mut db,project) = fixture(Role::Build);
    let draft = propose(&mut db,&project,&"c".repeat(40),"full","lab",100).unwrap();
    let refused = execute(&mut db,&draft,Action::Start(draft.challenge()),||101,|_,_,body| Ok(json!({
        "rid":body["rid"],"ok":false,"error":{"code":"denied","reason":"commit_not_available_locally","detail":"private"}
    }))).unwrap();
    assert_eq!(refused.outcome,Some(Outcome::Refused));
    assert!(!refused.receipt.unwrap().to_string().contains("private"));
}

#[test]
fn low_or_unknown_node_disk_is_a_definite_denial_not_a_lost_launch() {
    let (_temp,mut db,project) = fixture(Role::Build);
    let draft = propose(&mut db,&project,&"c".repeat(40),"full","lab",100).unwrap();
    let refused = execute(&mut db,&draft,Action::Start(draft.challenge()),||101,|_,_,body|
        Ok(json!({"rid":body["rid"],"ok":false,
            "error":{"code":"denied","reason":"target_volume_below_safe_free_space"}}))).unwrap();
    assert_eq!(refused.phase,Phase::Ended);
    assert_eq!(refused.outcome,Some(Outcome::Refused));
    assert_eq!(refused.receipt.unwrap()["reason"],"target_volume_below_safe_free_space");
    assert!(propose(&mut db,&project,&"c".repeat(40),"full","lab",102).is_ok());
}
