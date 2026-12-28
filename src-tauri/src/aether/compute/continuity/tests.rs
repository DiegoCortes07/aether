use super::*;
use crate::aether::workspace::Runner;
use super::super::machines::Machine;
use std::{cell::Cell, path::Path};

const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

struct Local;
impl Runner for Local {
    fn run(&self, _: &str, _: &[String], _: &Path) -> Result<(i32,String),String> {
        panic!("no ambient provider or shell")
    }
    fn run_readonly_git(&self, args: &[String], _: &Path) -> Result<(i32,String),String> {
        match args.get(3).map(String::as_str) {
            Some("status") => Ok((0, String::new())),
            Some("rev-parse") => Ok((0, HEAD.into())),
            _ => panic!("unexpected local query"),
        }
    }
}

fn none(_: &Path, _: &Machine, _: &Value) -> Result<Value,String> {
    panic!("no transport without a matching explicit instruction")
}

fn reply(request: &Value, state: &str, reason: Option<&str>, code: Option<i32>) -> Value {
    json!({"ok":true,"rid":request["rid"],"result":{
        "run":request["run"],"attempt":1,"epoch":1,"spec_sha":request["spec_sha"],
        "state":state,"reason":reason,"exit_code":code,"quota_until_ms":null
    }})
}

#[test]
fn fresh_handoff_binds_project_host_account_model_summary_and_never_retries_quota() {
    let (temp,mut db,p) = remote::tests::fixture(Role::Agent);
    let repo = Checkout::new(&Local, &temp.0);
    let args = "lab codex -- Corregir el parser";
    let view = command(&mut db,&repo,&p,args,||10,&none,||Ok(())).unwrap();
    let draft = db.list(Some(&p)).unwrap().remove(0);
    let start = format!("confirmar {} {} builder work sin-pago",draft.id(),draft.challenge());
    for text in ["Corregir el parser", HEAD, "Codex", "pinned", "work", "4 h", &start] {
        assert!(view.contains(text),"{text}: {view}");
    }
    assert_eq!(draft.phase,Phase::Proposed);
    for bad in [start.replace("builder", "otro"), start.replace("work", "sesion2"), start.replace("sin-pago", "pago")] {
        assert!(command(&mut db,&repo,&p,&bad,||11,&none,||Ok(())).is_err());
    }
    assert!(command(&mut db,&repo,&p,&start,||11,&none,||Err("autor activo".into())).is_err());
    let calls = Cell::new(0);
    let transport = |_: &Path, _: &Machine, request: &Value| {
        calls.set(calls.get()+1);
        assert_eq!(request["op"],"agent_start");
        assert_eq!(request["session_alias"],"work");
        assert_eq!(request["model"],"pinned");
        assert_eq!(request["codex_version"],"codex-cli 1.2");
        let bytes = request["spec"].as_str().unwrap().as_bytes();
        let spec = AgentSpec::parse(bytes).unwrap();
        assert_eq!(spec.summary,"Corregir el parser");
        assert_eq!(spec.run.project,p);
        assert_eq!(request["spec_sha"],aether_run::sha256(bytes));
        let approval: aether_run::Approval = serde_json::from_value(request["approval"].clone()).unwrap();
        assert!(approval.matches(bytes,&spec.approval_binding().unwrap(),12));
        assert!(!request.to_string().contains("identity reference"));
        Ok(reply(request,"accepted",None,None))
    };
    command(&mut db,&repo,&p,&start,||12,&transport,||Ok(())).unwrap();
    assert!(command(&mut db,&repo,&p,&start,||13,&none,||Ok(())).is_err());
    assert_eq!(calls.get(),1);
    let status = format!("actualizar {}",draft.id());
    let wait = |_: &Path, _: &Machine, r: &Value| {
        assert_eq!(r["op"],"agent_status");
        assert_eq!(r.as_object().unwrap().len(),7);
        assert_eq!(r["spec_sha"], draft.plan.route["target"]["wire_sha"]);
        Ok(reply(r,"waiting",Some("quota"),Some(1)))
    };
    let text = command(&mut db,&repo,&p,&status,||14,&wait,||Ok(())).unwrap();
    assert!(text.contains("cuota"));
    assert!(absence(&db,Some(&p),15).unwrap().contains("cuota"));
    assert!(!absence(&db,None,15).unwrap().contains("Corregir el parser"));
    let paused = db.lookup(&p,draft.id()).unwrap();
    assert_eq!(paused.phase,Phase::Active);
    assert_eq!(paused.outcome,None);
    let cancel = format!("cancelar {} {}",draft.id(),draft.challenge());
    let stop = |_: &Path, _: &Machine, r: &Value| {
        assert_eq!(r["op"],"agent_cancel");
        assert_eq!(r.as_object().unwrap().len(),7);
        assert_eq!(r["spec_sha"],draft.plan.route["target"]["wire_sha"]);
        Ok(reply(r,"ended",Some("quota_stopped_by_user"),Some(1)))
    };
    command(&mut db,&repo,&p,&cancel,||16,&stop,||Ok(())).unwrap();
    assert_eq!(db.lookup(&p,draft.id()).unwrap().outcome,Some(Outcome::Cancelled));
}

#[test]
fn ambiguous_ack_cannot_claim_success_or_restart_and_only_exact_status_recovers() {
    let (tmp,mut db,p) = remote::tests::fixture(Role::Agent);
    let repo = Checkout::new(&Local,&tmp.0);
    command(&mut db,&repo,&p,"lab codex -- Explicar el parser",||1,&none,||Ok(())).unwrap();
    let draft = db.list(Some(&p)).unwrap().remove(0);
    let start = format!("confirmar {} {} builder work sin-pago",draft.id(),draft.challenge());
    let wrong = |_: &Path, _: &Machine, r: &Value| {
        let mut bad = reply(r,"ended",Some("completed"),Some(0));
        bad["result"]["spec_sha"] = json!("0".repeat(64));
        bad["result"]["log"] = json!("do not show");
        Ok(bad)
    };
    let unknown = command(&mut db,&repo,&p,&start,||2,&wrong,||Ok(())).unwrap();
    assert!(unknown.contains("no se sabe") && !unknown.contains("do not show"));
    assert_eq!(db.lookup(&p,draft.id()).unwrap().phase,Phase::Uncertain);
    assert!(command(&mut db,&repo,&p,&start,||3,&none,||Ok(())).is_err());
    let query = format!("actualizar {}",draft.id());
    let done = |_: &Path, _: &Machine, r: &Value| Ok(reply(r,"ended",Some("completed"),Some(0)));
    command(&mut db,&repo,&p,&query,||4,&done,||Ok(())).unwrap();
    let mut saved = db.lookup(&p, draft.id()).unwrap();
    assert_eq!(saved.outcome,Some(Outcome::Passed));
    let target = result_target(&saved).unwrap();
    assert_eq!(target.wire_sha, draft.plan.route["target"]["wire_sha"]);
    assert_ne!(target.wire_sha, saved.digest, "wire spec is not the PC storage envelope");
    saved.receipt.as_mut().unwrap()["spec_sha"] = json!(saved.digest);
    assert!(result_target(&saved).is_err());
}

#[test]
fn agent_needs_an_idle_checkout_an_explicit_safe_summary_and_a_dedicated_role() {
    let (temp,mut db,p) = remote::tests::fixture(Role::Agent);
    let repo = Checkout::new(&Local,&temp.0);
    for bad in ["lab codex", "lab claude -- continuar", "lab codex -- token=dummy", "lab codex --  ", "lab codex -- a\nb"] {
        assert!(command(&mut db,&repo,&p,bad,||4,&none,||Ok(())).is_err());
    }
    let valid = "lab codex -- Revisar informe";
    assert!(command(&mut db,&repo,&p,valid,||4,&none,||Err("ocupado".into())).is_err());
    assert!(db.list(None).unwrap().is_empty());
    let (_other,mut builds,project) = remote::tests::fixture(Role::Build);
    assert!(command(&mut builds,&repo,&project,valid,||4,&none,||Ok(())).is_err());
    assert!(builds.list(None).unwrap().is_empty());
}

#[test]
fn another_agent_offer_on_a_different_host_still_owns_this_project() {
    let (temp,mut db,p) = remote::tests::fixture(Role::Agent);
    let repo = Checkout::new(&Local,&temp.0);
    command(&mut db,&repo,&p,"lab codex -- Revisa el resumen",||1,&none,||Ok(())).unwrap();
    let draft = db.list(Some(&p)).unwrap().remove(0);
    // Simulate another window publishing its offer between preview and consent.
    let task = AgentSpec::new(&"0".repeat(32),&p,&"b".repeat(40),"other","codex","Review tests",1000).unwrap();
    let other = db.propose(task.run,json!({}),2,900).unwrap();
    db.claim(&other,other.challenge(),"already approved",3).unwrap();
    let start = format!("confirmar {} {} builder work sin-pago",draft.id(),draft.challenge());
    let err = command(&mut db,&repo,&p,&start,||4,&none,||Ok(())).unwrap_err();
    assert!(err.contains("agente remoto"));
    assert_eq!(db.lookup(&p,draft.id()).unwrap().phase,Phase::Proposed);
}
