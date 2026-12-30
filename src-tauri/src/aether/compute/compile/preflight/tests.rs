use super::*;
use crate::aether::compute::{machines::{Machine, Role}, remote::tests::fixture};
use std::{cell::Cell, path::Path};

fn ready(request: &Value) -> Value {
    let run: aether_run::Run = serde_json::from_str(request["spec"].as_str().unwrap()).unwrap();
    json!({"rid":request["rid"],"ok":true,"result":{
        "run":run.id, "attempt":1, "epoch":run.epoch, "spec_sha":request["spec_sha"],
        "machine":run.destination, "project":run.project, "commit":run.source_sha, "recipe":run.recipe.name,
        "environment":"ok", "systemd":true, "space":true, "source":true, "busy":false
    }})
}

#[test]
fn a_probe_sends_one_frozen_spec_without_approval_or_checkout_and_keeps_the_draft() {
    let (_temp, mut db, project) = fixture(Role::Build);
    let draft = node::propose(&mut db,&project,&"a".repeat(40),"full","lab",1).unwrap();
    let calls = Cell::new(0);
    let send = |_: &Path, machine: &Machine, request: &Value| {
        calls.set(calls.get() + 1);
        assert_eq!(machine.user, "builder");
        assert_eq!(machine.state_id, Some("a".repeat(64)));
        let wire = remote::encode(&draft.plan.run).unwrap();
        assert_eq!(request, &json!({
            "v":1, "op":"preflight", "rid":draft.revision, "attempt":1, "epoch":draft.plan.run.epoch,
            "run":draft.id(), "spec":wire, "spec_sha":aether_run::sha256(wire.as_bytes())
        }));
        Ok(ready(request))
    };
    for (key, now) in [("not-approved", 2), (draft.challenge(), draft.plan.expires_ms)] {
        assert!(inspect(&db, &draft, key, || now, &send).is_err());
    }
    assert_eq!(calls.get(), 0);
    let card = inspect(&db, &draft, draft.challenge(), || 2, &send).unwrap();
    assert!(card.contains("Sin impedimentos") && card.contains("No se inició") && card.contains("40 GiB"));
    assert!(!card.contains("/compilar confirmar"));
    assert_eq!(calls.get(), 1);
    let still = db.lookup(&project, draft.id()).unwrap();
    assert_eq!(still.phase, Phase::Proposed);
    assert_eq!(still.revision, draft.revision);
    assert!(still.account.is_none() && still.receipt.is_none());
    machines::set_grant(&db.conn,"lab",&project,Role::Build,false,1,3).unwrap();
    assert!(inspect(&db, &draft, draft.challenge(), || 4, &send).is_err());
    assert_eq!(calls.get(), 1);
}

#[test]
fn reports_independent_blockers_without_certifying_ambiguous_evidence() {
    let (_temp, mut db, project) = fixture(Role::Build);
    let draft = node::propose(&mut db,&project,&"f".repeat(40),"release","lab",1).unwrap();
    let card = inspect(&db, &draft, draft.challenge(), || 2, &|_, _, request| {
        let mut answer = ready(request);
        let result = &mut answer["result"];
        result["environment"] = json!("toolchain_changed");
        result["space"] = json!(false);
        result["source"] = json!(false);
        result["busy"] = json!(true);
        result["systemd"] = json!(false);
        Ok(answer)
    }).unwrap();
    for hint in ["herramientas", "40 GiB", "commit", "ocupado", "systemd"] {
        assert!(card.contains(hint), "{card}");
    }
    assert!(!card.contains("Sin impedimentos"));
    for field in ["spec_sha", "machine", "epoch", "attempt", "run", "recipe", "project",
                  "commit", "environment", "space", "systemd", "busy", "source", "unexpected"] {
        let error = inspect(&db, &draft, draft.challenge(), || 3, &|_, _, request| {
            let mut answer = ready(request);
            answer["result"][field] = json!("arbitrary remote diagnostics");
            Ok(answer)
        }).unwrap_err();
        assert!(!error.contains("arbitrary"), "{field}: {error}");
    }
    let rejected = inspect(&db, &draft, draft.challenge(), || 4, &|_,_,_| Err("host_key_rejected: detail".into())).unwrap_err();
    assert!(rejected.contains("bloqueado") && !rejected.contains("detail"));
    assert_eq!(machines::get(&db.conn, "lab").unwrap().unwrap().state, "blocked");
    assert_eq!(db.lookup(&project, draft.id()).unwrap().phase, Phase::Proposed);
}

#[test]
fn queue_capable_preflight_reports_slot_usage_and_fifo_queue_without_false_busy_blocker() {
    let (_temp, mut db, project) = fixture(Role::Build);
    let draft = node::propose(&mut db, &project, &"b".repeat(40), "full", "lab", 1).unwrap();

    let with_slots = |request: &Value, active: u64, queued: u64, max: u64, busy: bool| {
        let mut answer = ready(request);
        let result = &mut answer["result"];
        result["busy"] = json!(busy);
        result["active_builds"] = json!(active);
        result["queued_builds"] = json!(queued);
        result["max_builds"] = json!(max);
        answer
    };

    let open = inspect(&db, &draft, draft.challenge(), || 2, &|_, _, req| {
        Ok(with_slots(req, 1, 0, 2, false))
    }).unwrap();
    assert!(open.contains("Sin impedimentos") && open.contains("Capacidad en la VM: 1/2 en curso · 0 en cola."), "{open}");
    assert!(!open.contains("Equipo ocupado") && !open.contains("cola FIFO"), "{open}");

    let queued = inspect(&db, &draft, draft.challenge(), || 3, &|_, _, req| {
        Ok(with_slots(req, 2, 1, 2, true))
    }).unwrap();
    assert!(queued.contains("Al confirmar entrará en cola FIFO") && queued.contains("Capacidad en la VM: 2/2 en curso · 1 en cola."), "{queued}");
    assert!(!queued.contains("Equipo ocupado"), "{queued}");

    let corrupt = inspect(&db, &draft, draft.challenge(), || 4, &|_, _, req| {
        Ok(with_slots(req, 0, 0, 2, true))
    }).unwrap();
    assert!(corrupt.contains("Equipo ocupado"), "{corrupt}");

    assert!(inspect(&db, &draft, draft.challenge(), || 5, &|_, _, req| {
        Ok(with_slots(req, 0, 0, 0, false))
    }).is_err());
}
