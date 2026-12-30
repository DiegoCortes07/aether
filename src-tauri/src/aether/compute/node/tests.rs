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
    let resources = crate::aether::compute::compile::resources::summary(&db, &saved).unwrap();
    assert!(resources.contains("137 s") && resources.contains("sin muestreo"));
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

#[test]
fn only_validated_linux_build_progress_is_saved_and_displayed() {
    let (_temp,mut db,project) = fixture(Role::Build);
    let draft = propose(&mut db,&project,&"d".repeat(40),"full","lab",100).unwrap();
    let started = execute(&mut db,&draft,Action::Start(draft.challenge()),||101,ack).unwrap();
    let progress = json!({"step":"cargo_fetch_2","log_bytes":1234,"capped":false,"silence_secs":9});
    let live = execute(&mut db,&started,Action::Status,||102,|_,_,body| Ok(json!({
        "rid":body["rid"],"ok":true,"result":{"run":draft.id(),"attempt":1,"epoch":1,
            "spec_sha":draft.plan.route["wire_sha"],"state":"running","outcome":null,"exit_code":null,
            "progress":progress}
    }))).unwrap();
    let summary = progress_summary(&live).unwrap();
    assert!(summary.contains("Cargo"));
    assert!(summary.contains("1234"));
    assert!(summary.contains("9 s"));
    assert!(!summary.contains("/tmp"));
    use crate::aether::{compute::{compile, source::Checkout}, workspace::SystemRunner};
    let repo = Checkout::new(&SystemRunner, &_temp.0);
    let inspect = format!("ver {}", live.id());
    let card = compile::command(&mut db, &repo, &project, &inspect, || 4102).unwrap();
    assert!(card.contains("Consulta de hace 4 s") && card.contains(&summary));
    let lost = execute(&mut db, &live, Action::Status, || 5102, |_, _, _| Err("offline".into())).unwrap();
    assert_eq!(lost.phase, Phase::Uncertain);
    let card = compile::command(&mut db, &repo, &project, &inspect, || 5103).unwrap();
    assert!(!card.contains("Paso observado"));
    assert!(!card.contains("1234 bytes"));
}

#[test]
fn old_or_malformed_progress_keeps_the_previous_no_detail_behavior() {
    let (_temp,mut db,project) = fixture(Role::Build);
    let draft = propose(&mut db,&project,&"e".repeat(40),"release","lab",100).unwrap();
    let started = execute(&mut db,&draft,Action::Start(draft.challenge()),||101,ack).unwrap();
    let old_node = execute(&mut db,&started,Action::Status,||102,|_,_,body| Ok(json!({
        "rid":body["rid"],"ok":true,"result":{"run":draft.id(),"attempt":1,"epoch":1,
            "spec_sha":draft.plan.route["wire_sha"],"state":"running","outcome":null,"exit_code":null}
    }))).unwrap();
    assert!(progress_summary(&old_node).is_none());
    let malformed = execute(&mut db,&old_node,Action::Status,||103,|_,_,body| Ok(json!({
        "rid":body["rid"],"ok":true,"result":{"run":draft.id(),"attempt":1,"epoch":1,
            "spec_sha":draft.plan.route["wire_sha"],"state":"running","outcome":null,"exit_code":null,
            "progress":{"step":"/private/path","log_bytes":"large","capped":"no","silence_secs":999999}}
    }))).unwrap();
    assert!(progress_summary(&malformed).is_none());
}

#[test]
fn capped_log_has_no_inferred_silence_or_failure() {
    let (_temp,mut db,project) = fixture(Role::Build);
    let draft = propose(&mut db,&project,&"f".repeat(40),"release","lab",100).unwrap();
    let started = execute(&mut db,&draft,Action::Start(draft.challenge()),||101,ack).unwrap();
    let bytes = u64::from(draft.plan.run.permit.limits.log_mb.min(draft.plan.run.recipe.limits.log_mb)) * 1024 * 1024;
    let live = execute(&mut db,&started,Action::Status,||102,|_,_,body| Ok(json!({
        "rid":body["rid"],"ok":true,"result":{"run":draft.id(),"attempt":1,"epoch":1,
            "spec_sha":draft.plan.route["wire_sha"],"state":"running","outcome":null,"exit_code":null,
            "progress":{"step":"verify_release","log_bytes":bytes,"capped":true,"silence_secs":null}}
    }))).unwrap();
    let summary = progress_summary(&live).unwrap();
    assert!(summary.contains("límite alcanzado"));
    assert!(summary.contains("silencio desconocido"));
    assert_eq!(live.phase,Phase::Active);
    assert!(live.outcome.is_none());
}

#[test]
fn loopback_preflight_is_not_a_passing_test_or_a_release_step() {
    let (_temp, mut db, project) = fixture(Role::Build);
    let draft = propose(&mut db, &project, &"d".repeat(40), "full", "lab", 100).unwrap();
    let started = execute(&mut db, &draft, Action::Start(draft.challenge()), || 101, ack).unwrap();
    let progress = json!({"step":"full_loopback_probe","log_bytes":0,"capped":false,"silence_secs":null});
    let live = execute(&mut db, &started, Action::Status, || 102, |_,_,body| Ok(json!({
        "rid":body["rid"],"ok":true,"result":{"run":draft.id(),"attempt":1,"epoch":1,
            "spec_sha":draft.plan.route["wire_sha"],"state":"running","outcome":null,"exit_code":null,
            "progress":progress}
    }))).unwrap();
    assert!(progress_summary(&live).unwrap().contains("red privada"));
    assert_eq!(live.outcome, None);
    let mut release = live;
    release.plan.run.recipe.name = "release".into();
    assert!(progress_summary(&release).is_none());
}

#[test]
fn build_timeout_requires_approved_inactivity_and_an_explicit_null_exit() {
    use crate::aether::{compute::{compile, source::Checkout}, workspace::SystemRunner};
    let (dir, mut db, project) = fixture(Role::Build);
    let repo = Checkout::new(&SystemRunner, &dir.0);
    for name in ["full", "release"] {
        let draft = propose(&mut db, &project, &"e".repeat(40), name, "lab", 100).unwrap();
        assert_eq!(draft.plan.run.recipe.limits.idle_secs, Some(900));
        assert_eq!(draft.plan.run.permit.limits.idle_secs, Some(900));
        let inspect = format!("ver {}", draft.id());
        let card = compile::command(&mut db, &repo, &project, &inspect, || 101).unwrap();
        assert!(card.contains("15 min sin salida ni avance de CPU"));
        let mut prev = execute(&mut db, &draft, Action::Start(draft.challenge()), || 102, ack).unwrap();
        let mut result = json!({"run":draft.id(),"attempt":1,"epoch":1,"spec_sha":draft.plan.route["wire_sha"],
            "state":"ended","outcome":"timed_out"});
        for code in [None, Some(json!(0)), Some(json!(1)), Some(json!("null"))] {
            if let Some(code) = code { result["exit_code"] = code; }
            prev = execute(&mut db, &prev, Action::Status, || 103, |_,_,body|
                Ok(json!({"rid":body["rid"],"ok":true,"result":result}))).unwrap();
            assert_eq!(prev.phase, Phase::Uncertain);
        }
        result["exit_code"] = Value::Null;
        let end = execute(&mut db, &prev, Action::Status, || 104, |_,_,body|
            Ok(json!({"rid":body["rid"],"ok":true,"result":result}))).unwrap();
        assert_eq!(end.outcome, Some(Outcome::Failed));
        let saved = db.lookup(&project, draft.id()).unwrap().receipt.unwrap();
        assert_eq!(saved["outcome"], "timed_out");
        assert_eq!(saved.get("exit_code"), Some(&Value::Null));
        let card = compile::command(&mut db, &repo, &project, &inspect, || 105).unwrap();
        assert!(card.contains("Detenida por inactividad") && !card.contains("Código de salida:"));
        assert!(!card.contains("/compilar recoger"));
        let report = compile::absence(&db, Some(&project), 106, true).unwrap();
        assert!(report.contains("detenida por inactividad"));
    }
}

#[test]
fn previous_node_cannot_silently_downgrade_an_idle_limited_build() {
    let (_temp, mut db, project) = fixture(Role::Build);
    let draft = propose(&mut db, &project, &"c".repeat(40), "release", "lab", 100).unwrap();
    let reason = "node_disallows_retries_effects_and_unsupported_limits";
    let end = execute(&mut db, &draft, Action::Start(draft.challenge()), || 101, |_,_,body|
        Ok(json!({"rid":body["rid"],"ok":false,"error":{"code":"denied","reason":reason}}))).unwrap();
    assert_eq!(end.outcome, Some(Outcome::Refused));
    assert_eq!(end.receipt.unwrap()["reason"], reason);
}

#[test]
fn permit_expiry_is_not_blame_for_idle_work_or_failed_assertions() {
    use crate::aether::{compute::{compile, source::Checkout}, workspace::SystemRunner};
    let (dir, mut db, project) = fixture(Role::Build);
    let repo = Checkout::new(&SystemRunner, &dir.0);
    let draft = propose(&mut db, &project, &"e".repeat(40), "full", "lab", 100).unwrap();
    let started = execute(&mut db, &draft, Action::Start(draft.challenge()), || 102, ack).unwrap();
    let mut result = json!({"run":draft.id(),"attempt":1,"epoch":1,"spec_sha":draft.plan.route["wire_sha"],
        "state":"ended","outcome":"permit_elapsed","exit_code":0});
    let ambiguous = execute(&mut db, &started, Action::Status, || 103, |_,_,body|
        Ok(json!({"rid":body["rid"],"ok":true,"result":result}))).unwrap();
    assert_eq!(ambiguous.phase, Phase::Uncertain);
    result["exit_code"] = Value::Null;
    let end = execute(&mut db, &ambiguous, Action::Status, || 104, |_,_,body|
        Ok(json!({"rid":body["rid"],"ok":true,"result":result}))).unwrap();
    assert_eq!(end.outcome, Some(Outcome::Failed));
    assert_eq!(db.lookup(&project, draft.id()).unwrap().receipt.unwrap()["outcome"], "permit_elapsed");
    let card = compile::command(&mut db, &repo, &project, &format!("ver {}", draft.id()), || 105).unwrap();
    assert!(card.contains("Venció el plazo del permiso") && !card.contains("detenida por inactividad"));
    assert!(!card.contains("Código de salida:") && !card.contains("/compilar recoger"));
    let report = compile::absence(&db, Some(&project), 106, true).unwrap();
    assert!(report.contains("venció el plazo del permiso"));
}

#[test]
fn queued_build_lifecycle_tracks_position_extends_deadline_and_handles_queue_full() {
    use crate::aether::{compute::{compile, source::Checkout}, workspace::SystemRunner};
    let (dir, mut db, project) = fixture(Role::Build);
    let repo = Checkout::new(&SystemRunner, &dir.0);

    let legacy = propose(&mut db, &project, &"a".repeat(40), "full", "lab", 100).unwrap();
    assert_eq!(legacy.plan.run.permit.deadline_ms, 100 + remote::EXPIRY + 9000 * 1000);

    machines::record_caps(&db.conn, "lab", &[aether_run::BUILD_QUEUE_CAPABILITY.into()]).unwrap();
    let draft = propose(&mut db, &project, &"b".repeat(40), "release", "lab", 200).unwrap();
    assert_eq!(
        draft.plan.run.permit.deadline_ms,
        200 + remote::EXPIRY + 9000 * 1000 + MAX_QUEUE_WAIT_MS
    );
    let wire_sha = draft.plan.route["wire_sha"].clone();

    let queued = execute(&mut db, &draft, Action::Start(draft.challenge()), || 201, |_, _, body| {
        assert_eq!(body["op"], "start");
        assert_eq!(body["queue"], true);
        Ok(json!({
            "rid": body["rid"], "ok": true, "result": {
                "run": draft.id(), "attempt": 1, "epoch": 1, "spec_sha": wire_sha,
                "state": "queued", "duplicate": false,
                "queue_position": 2, "active_builds": 2, "max_builds": 2
            }
        }))
    }).unwrap();
    assert_eq!(queued.phase, Phase::Active);
    assert_eq!(queue_label(&queued).as_deref(), Some("en cola (posición 2, 2/2 en curso)"));

    let moved = execute(&mut db, &queued, Action::Status, || 202, |_, _, body| {
        Ok(json!({
            "rid": body["rid"], "ok": true, "result": {
                "run": draft.id(), "attempt": 1, "epoch": 1, "spec_sha": wire_sha,
                "state": "queued", "outcome": null, "exit_code": null,
                "queue_position": 1, "active_builds": 2, "max_builds": 2
            }
        }))
    }).unwrap();
    assert_eq!(queue_label(&moved).as_deref(), Some("en cola (posición 1, 2/2 en curso)"));
    let card = compile::command(&mut db, &repo, &project, &format!("ver {}", moved.id()), || 203).unwrap();
    assert!(card.contains("en cola (posición 1, 2/2 en curso)"), "{card}");

    let running = execute(&mut db, &moved, Action::Status, || 204, |_, _, body| {
        Ok(json!({
            "rid": body["rid"], "ok": true, "result": {
                "run": draft.id(), "attempt": 1, "epoch": 1, "spec_sha": wire_sha,
                "state": "running", "outcome": null, "exit_code": null
            }
        }))
    }).unwrap();
    assert!(queue_label(&running).is_none());

    let done = execute(&mut db, &running, Action::Status, || 205, |_, _, body| {
        Ok(json!({
            "rid": body["rid"], "ok": true, "result": {
                "run": draft.id(), "attempt": 1, "epoch": 1, "spec_sha": wire_sha,
                "state": "ended", "outcome": "ok", "exit_code": 0, "active_secs": 42
            }
        }))
    }).unwrap();
    assert_eq!(done.outcome, Some(Outcome::Passed));

    let full_draft = propose(&mut db, &project, &"c".repeat(40), "full", "lab", 210).unwrap();
    let refused = execute(&mut db, &full_draft, Action::Start(full_draft.challenge()), || 211, |_, _, body| {
        Ok(json!({
            "rid": body["rid"], "ok": false,
            "error": {"code": "refused", "reason": "build_queue_full"}
        }))
    }).unwrap();
    assert_eq!(refused.outcome, Some(Outcome::Refused));
    assert_eq!(refused.receipt.as_ref().unwrap()["reason"], "build_queue_full");
    let refused_card = compile::command(&mut db, &repo, &project, &format!("ver {}", refused.id()), || 212).unwrap();
    assert!(refused_card.contains("cola de compilaciones"), "{refused_card}");
}
