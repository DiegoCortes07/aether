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
    assert!(draft.plan.route.get("handoff").is_none(), "a typed task is stored as before");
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
    assert!(super::super::briefing::overview(&db, Some(&p), 15, false, "").contains("cuota"));
    assert!(!super::super::briefing::overview(&db, None, 15, false, "").contains("Corregir el parser"));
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
fn explicit_preflight_is_closed_read_only_and_does_not_send_the_summary() {
    let (tmp,mut db,p) = remote::tests::fixture(Role::Agent);
    let repo = Checkout::new(&Local,&tmp.0);
    command(&mut db,&repo,&p,"lab codex -- Private task text",||1,&none,||Ok(())).unwrap();
    let draft = db.list(Some(&p)).unwrap().remove(0);
    let before = db.lookup(&p,draft.id()).unwrap();
    let line = format!("comprobar {} {} builder work sin-pago",draft.id(),draft.challenge());
    let card = command(&mut db,&repo,&p,&format!("ver {}",draft.id()),||2,&none,||Ok(())).unwrap();
    assert!(card.contains(&format!("/llevar {line}")));
    assert!(command(&mut db,&repo,&p,&line,||0,&none,||Ok(())).is_err());
    let transport = |_: &Path, machine: &Machine, request: &Value| {
        assert_eq!(request["op"],"agent_preflight");
        assert_eq!(request["run"],draft.id());
        assert_eq!(request["source_sha"],HEAD);
        assert_eq!(request["session_alias"],"work");
        assert_eq!(request["codex_version"],"codex-cli 1.2");
        assert_eq!(request["model"],"pinned");
        assert_eq!(request.as_object().unwrap().len(),11);
        assert!(!request.to_string().contains("Private task text"));
        assert!(!request.to_string().contains("approval"));
        for key in ["spec","spec_sha","summary","session","approval","token"] {
            assert!(request.get(key).is_none());
        }
        Ok(json!({"rid":request["rid"],"ok":true,"result":{
            "run":draft.id(),"attempt":1,"epoch":1,"machine":machine.id,"project":p,"source_sha":HEAD,
            "session_alias":"work","codex_version":"codex-cli 1.2","model":"pinned",
            "systemd":true,"codex":true,"source":true,"busy":false
        }}))
    };
    let text = command(&mut db,&repo,&p,&line,||2,&transport,||Ok(())).unwrap();
    assert!(text.contains("Comprobación explícita") && text.contains("no envió el resumen ni inició"));
    let after = db.lookup(&p,draft.id()).unwrap();
    assert_eq!(after.revision,before.revision);
    assert_eq!(after.digest,before.digest);
    assert_eq!(after.phase,Phase::Proposed);
    assert!(after.account.is_none());
    let denied = command(&mut db,&repo,&p,&line,||3,&|_,_,_| {
        Err("host_key_rejected: not a match".to_owned())
    },||Ok(())).unwrap_err();
    assert!(denied.contains("bloqueado"));
    assert_eq!(machines::get(&db.conn,"lab").unwrap().unwrap().state,"blocked");
    assert!(command(&mut db,&repo,&p,&line,||4,&none,||Ok(())).is_err());
}

#[test]
fn preflight_rejects_stale_challenges_profiles_and_expiry_after_transport() {
    let (tmp,mut db,p) = remote::tests::fixture(Role::Agent);
    let repo = Checkout::new(&Local,&tmp.0);
    command(&mut db,&repo,&p,"lab codex -- Private task",||1,&none,||Ok(())).unwrap();
    let draft = db.list(Some(&p)).unwrap().remove(0);
    let bad = format!("comprobar {} {} builder other sin-pago",draft.id(),draft.challenge());
    let calls = Cell::new(0);
    assert!(command(&mut db,&repo,&p,&bad,||2,&|_,_,_| { calls.set(calls.get()+1); panic!("profile mismatch must not contact node") },||Ok(())).is_err());
    assert_eq!(calls.get(),0);
    let stale = format!("comprobar {} {} builder work sin-pago",draft.id(),"invalid");
    assert!(command(&mut db,&repo,&p,&stale,||2,&none,||Ok(())).is_err());

    let now = Cell::new(2_u64);
    let late = command(&mut db,&repo,&p,&format!("comprobar {} {} builder work sin-pago",draft.id(),draft.challenge()),
        ||now.get(),&|_,machine,q| {
            now.set(draft.plan.expires_ms);
            Ok(json!({"rid":q["rid"],"ok":true,"result":{
                "run":draft.id(),"attempt":1,"epoch":1,"machine":machine.id,"project":p,"source_sha":HEAD,
                "session_alias":"work","codex_version":"codex-cli 1.2","model":"pinned",
                "systemd":true,"codex":true,"source":true,"busy":false
            }}))
        },||Ok(()));
    assert!(late.is_err());
    assert_eq!(db.lookup(&p,draft.id()).unwrap().phase,Phase::Proposed);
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
    for bad in ["lab codex", "lab claude -- continuar", "lab gemini -- continuar", "lab codex -- token=dummy", "lab codex --  ", "lab codex -- a\nb"] {
        assert!(command(&mut db,&repo,&p,bad,||4,&none,||Ok(())).is_err());
    }
    let valid = "lab codex -- Revisar informe";
    assert!(command(&mut db,&repo,&p,valid,||4,&none,||Err("ocupado".into())).is_err());
    assert!(db.list(None).unwrap().is_empty());
    let (_other,mut builds,project) = remote::tests::fixture(Role::Build);
    assert!(command(&mut builds,&repo,&project,valid,||4,&none,||Ok(())).is_err());
    assert!(builds.list(None).unwrap().is_empty());
}

/// The same account, with these agents answering its probe.
fn probe(db: &Store, project: &str, agents: &[(&str, &str, &str)]) {
    let machine = machines::get(&db.conn, "lab").unwrap().unwrap();
    let found = agents.iter().map(|(id, version, model)| ((*id).to_owned(), machines::AgentProfile {
        session_alias: "work".into(), codex_version: (*version).into(), model: (*model).into(),
    })).collect();
    machines::record_verified_probe(&db.conn, "lab", &machines::Probe {
        state_id: "a".repeat(64), boot_id: "b".repeat(64), stops_ms: None, host_key: machine.pinned_host_key, role: Some(Role::Agent),
        projects: vec![project.into()], linux: true, x64: true, systemd_persistent: true, memory_mib: 15_900,
        tools: ["git", "aether-node"].into_iter().chain(agents.iter().map(|agent| agent.0)).map(String::from).collect(),
    }, &found, None, 5).unwrap();
}

#[test]
fn every_agent_of_the_account_can_take_a_task_and_is_named_as_itself() {
    let claude = ("claude", "2.1.358 (Claude Code)", "opus");
    for (word, id, name) in [("claude", "claude", "Claude"), ("antigravity", "agy", "Antigravity"),
        ("agy", "agy", "Antigravity"), ("gentle", "gentle-shell", "Gentle Shell"), ("gentle-shell", "gentle-shell", "Gentle Shell")] {
        let (temp,mut db,p) = remote::tests::fixture(Role::Agent);
        let repo = Checkout::new(&Local,&temp.0);
        let task = format!("lab {word} -- Revisar informe");
        let missing = command(&mut db,&repo,&p,&task,||4,&none,||Ok(())).unwrap_err();
        assert!(missing.contains(name) && missing.contains("Codex"), "it says which one is missing and which are ready: {missing}");
        probe(&db,&p,&[claude, ("agy","1.6.4","gemini-4-neon-high"), ("gentle-shell","gentle-shell 5.5.0 pi 1.6.0","claude-bridge/opus")]);
        let view = command(&mut db,&repo,&p,&task,||6,&none,||Ok(())).unwrap();
        assert!(view.starts_with(name) && !view.contains("Codex"), "{view}");
        let draft = db.list(Some(&p)).unwrap().remove(0);
        assert_eq!(draft.agent(), Some(id));
        let accept = |_: &Path, _: &Machine, r: &Value| {
            let spec = AgentSpec::parse(r["spec"].as_str().unwrap().as_bytes()).unwrap();
            assert_eq!((spec.profile.as_str(), spec.run.recipe.steps[0].run[0].as_str()), (id, id));
            Ok(reply(r,"accepted",None,None))
        };
        command(&mut db,&repo,&p,&format!("confirmar {} {} builder work sin-pago",draft.id(),draft.challenge()),||7,&accept,||Ok(())).unwrap();
        // One writer per project, whichever the agent is.
        let other = if id == "claude" { "agy" } else { "claude" };
        command(&mut db,&repo,&p,&format!("lab {other} -- Otra tarea"),||8,&none,||Ok(())).unwrap();
        let second = db.list(Some(&p)).unwrap().into_iter().find(|r| r.phase == Phase::Proposed).unwrap();
        assert!(command(&mut db,&repo,&p,&format!("confirmar {} {} builder work sin-pago",second.id(),second.challenge()),||9,&none,||Ok(())).is_err());
        let done = |_: &Path, _: &Machine, r: &Value| Ok(reply(r,"ended",Some("completed"),Some(0)));
        let text = command(&mut db,&repo,&p,&format!("actualizar {}",draft.id()),||10,&done,||Ok(())).unwrap();
        assert!(text.contains(&format!("{name} terminó")), "{text}");
        assert!(super::super::briefing::overview(&db, Some(&p), 11, true, "").contains(name));
    }
}

#[test]
fn a_program_that_updates_itself_never_loses_its_open_run_but_another_model_does_not_inherit_it() {
    let (temp,mut db,p) = remote::tests::fixture(Role::Agent);
    let repo = Checkout::new(&Local,&temp.0);
    probe(&db,&p,&[("claude", "2.1.358", "opus")]);
    command(&mut db,&repo,&p,"lab claude -- Revisar informe",||6,&none,||Ok(())).unwrap();
    let draft = db.list(Some(&p)).unwrap().remove(0);
    let start = format!("confirmar {} {} builder work sin-pago",draft.id(),draft.challenge());
    probe(&db,&p,&[("claude", "2.1.360", "opus")]);
    assert!(command(&mut db,&repo,&p,&start,||7,&none,||Ok(())).is_err(), "what was shown is what starts");
    command(&mut db,&repo,&p,&format!("cancelar {} {}",draft.id(),draft.challenge()),||7,&none,||Ok(())).unwrap();
    probe(&db,&p,&[("claude", "2.1.358", "opus")]);
    command(&mut db,&repo,&p,"lab claude -- Revisar informe",||8,&none,||Ok(())).unwrap();
    let draft = db.list(Some(&p)).unwrap().into_iter().find(|r| r.id() != draft.id()).unwrap();
    command(&mut db,&repo,&p,&format!("confirmar {} {} builder work sin-pago",draft.id(),draft.challenge()),||9,
        &|_,_,r| Ok(reply(r,"accepted",None,None)),||Ok(())).unwrap();
    let status = format!("actualizar {}",draft.id());
    let running = |_: &Path, _: &Machine, r: &Value| Ok(reply(r,"running",None,None));
    probe(&db,&p,&[("claude", "2.1.360", "opus")]);
    command(&mut db,&repo,&p,&status,||10,&running,||Ok(())).unwrap();
    probe(&db,&p,&[("agy", "1.6.4", "gemini-4-neon-high")]);
    command(&mut db,&repo,&p,&status,||11,&running,||Ok(())).unwrap();
    probe(&db,&p,&[("claude", "2.1.360", "haiku")]);
    assert!(command(&mut db,&repo,&p,&status,||12,&none,||Ok(())).is_err());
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

fn event(seq: u64, state: &str, reason: Option<&str>, exit: Option<i32>) -> Value {
    json!({"seq":seq,"at_ms":1000*seq,"state":state,"reason":reason,"exit_code":exit})
}

fn activity_page(q:&Value, events:&[Value], complete:bool) -> Value {
    assert_eq!(q.as_object().unwrap().len(),8);
    assert_eq!(q["op"],"agent_events");
    assert_eq!(q["after"],0);
    json!({"rid":q["rid"],"ok":true,"result":{
        "run":q["run"],"attempt":1,"epoch":1,"spec_sha":q["spec_sha"],
        "after":0,"events":events,"complete":complete
    }})
}

#[test]
fn activity_is_opt_in_persists_without_replay_and_never_advances_or_retries_the_attempt() {
    let (temp,mut db,p) = remote::tests::fixture(Role::Agent);
    let repo = Checkout::new(&Local, &temp.0);
    command(&mut db,&repo,&p,"lab codex -- Fix the parser",||10,&none,||Ok(())).unwrap();
    let draft = db.list(Some(&p)).unwrap().remove(0);
    let local = format!("actividad {}",draft.id());
    let update = format!("{local} actualizar");
    assert!(command(&mut db,&repo,&p,&update,||11,&none,||Ok(())).is_err());
    let start = format!("confirmar {} {} builder work sin-pago",draft.id(),draft.challenge());
    let response = command(&mut db,&repo,&p,&start,||12,&|_,_,_|Err("lost".into()),||Ok(())).unwrap();
    assert!(response.contains("actividad"));
    let pending = db.lookup(&p,draft.id()).unwrap();
    assert_eq!(pending.phase,Phase::Uncertain);
    let events = [event(1,"accepted",None,None),event(2,"running",None,None),
        event(3,"waiting",Some("quota"),Some(1))];
    let first = command(&mut db,&repo,&p,&update,||13,&|_,_,q|
        Ok(activity_page(q,&events[..2],true)),||Ok(())).unwrap();
    assert!(first.contains("#1") && first.contains("#2") && !first.contains("#3"));
    drop(db);
    let mut db = Store::open(&temp.0).unwrap();
    let next = command(&mut db,&repo,&p,&update,||14,&|_,_,q|
        Ok(activity_page(q,&events,true)),||Ok(())).unwrap();
    assert!(!next.contains("#1") && !next.contains("#2") && next.contains("#3") && next.contains("cuota"));
    let repeated = command(&mut db,&repo,&p,&update,||15,&|_,_,q|
        Ok(activity_page(q,&events,true)),||Ok(())).unwrap();
    assert!(repeated.contains("Sin sucesos nuevos") && !repeated.contains("#3"));
    for which in 0..6 {
        let result = command(&mut db,&repo,&p,&update,||16,&|_,_,q| {
            let mut bad = activity_page(q,&events,true);
            let value = &mut bad["result"];
            match which {
                0 => value["events"][1]["at_ms"] = json!(1199),
                1 => value["events"][1]["raw"] = json!("private material"),
                2 => value["events"] = json!(events[..2].to_vec()),
                3 => value["spec_sha"] = json!(pending.digest),
                4 => value["events"][0].as_object_mut().unwrap().remove("reason").map(|_|()).unwrap(),
                _ => value["after"] = json!(1),
            }
            Ok(bad)
        },||Ok(())).unwrap_err();
        assert!(!result.contains("private material"));
    }
    let mut saved = events.to_vec();
    saved.push(event(4,"suspended",Some("quota_checkpoint"),Some(1)));
    let observed = command(&mut db,&repo,&p,&update,||17,&|_,_,q|
        Ok(activity_page(q,&saved,true)),||Ok(())).unwrap();
    assert!(observed.contains("suspendido") && !observed.contains("/llevar recoger"));
    machines::set_grant(&db.conn,"lab",&p,Role::Agent,false,1,17).unwrap();
    assert!(command(&mut db,&repo,&p,&update,||18,&none,||Ok(())).is_err());
    let local = command(&mut db,&repo,&p,&local,||19,&none,||Ok(())).unwrap();
    assert!(local.contains("#1") && local.contains("#2") && local.contains("#3") && local.contains("sin reintento"));
    assert!(!local.contains("Fix the parser"));
    let same = db.lookup(&p,draft.id()).unwrap();
    assert_eq!((same.revision,same.phase,same.receipt),(pending.revision,pending.phase,pending.receipt));
}

#[test]
fn incomplete_history_never_announces_an_authoritative_outcome() {
    let (temp,mut db,p) = remote::tests::fixture(Role::Agent);
    let repo = Checkout::new(&Local,&temp.0);
    command(&mut db,&repo,&p,"lab codex -- Continue parsing",||10,&none,||Ok(())).unwrap();
    let draft = db.list(Some(&p)).unwrap().remove(0);
    let start = format!("confirmar {} {} builder work sin-pago",draft.id(),draft.challenge());
    command(&mut db,&repo,&p,&start,||12,&|_,_,q| Ok(reply(q,"accepted",None,None)),||Ok(())).unwrap();
    let update = format!("actividad {} actualizar",draft.id());
    let shown = command(&mut db,&repo,&p,&update,||13,&|_,_,q|
        Ok(activity_page(q,&[event(1,"ended",Some("completed"),Some(0))],false)),||Ok(())).unwrap();
    assert!(shown.contains("incompleto") && shown.contains("no es un recibo"));
    assert_eq!(db.lookup(&p,draft.id()).unwrap().phase,Phase::Active);
}

#[test]
fn quota_checkpoint_needs_its_own_confirmed_intent_and_reconciles_without_resending() {
    let (tmp, mut db, project) = remote::tests::fixture(Role::Agent);
    let repo = Checkout::new(&Local, &tmp.0);
    command(&mut db,&repo,&project,"lab codex -- Finish the parser",||10,&none,||Ok(())).unwrap();
    let draft = db.list(Some(&project)).unwrap().remove(0);
    let id = draft.id();
    let start = format!("confirmar {id} {} builder work sin-pago",draft.challenge());
    let provisional = format!("suspender {id} {}",draft.challenge());
    assert!(command(&mut db,&repo,&project,&provisional,||11,&none,||Ok(())).is_err());

    let held = command(&mut db,&repo,&project,&start,||12,&|_,_,q|
        Ok(reply(q,"waiting",Some("quota"),Some(7))),||Ok(())).unwrap();
    let suspend = held.lines().find_map(|line| line.strip_prefix("/llevar ").filter(|line|
        line.starts_with("suspender "))).expect("separate suspension command");
    assert!(suspend.starts_with(&format!("suspender {id} pausa-")));
    assert!(command(&mut db,&repo,&project,&provisional,||13,&none,||Ok(())).is_err());
    let status = format!("actualizar {id}");
    let unsolicited = command(&mut db,&repo,&project,&status,||14,&|_,_,q|
        Ok(reply(q,"suspended",Some("quota_checkpoint"),Some(7))),||Ok(())).unwrap();
    assert!(unsolicited.contains("no se sabe"));
    assert!(command(&mut db,&repo,&project,suspend,||15,&none,||Ok(())).is_err());
    command(&mut db,&repo,&project,&status,||16,&|_,_,q|
        Ok(reply(q,"waiting",Some("quota"),Some(7))),||Ok(())).unwrap();
    let stale = db.lookup(&project,id).unwrap();
    let lost = command(&mut db,&repo,&project,suspend,||17,&|_,_,q| {
        assert_eq!(q["op"],"agent_suspend");
        assert_eq!(q["exit_code"],7);
        assert_eq!(q["spec_sha"],draft.plan.route["target"]["wire_sha"]);
        assert_eq!(q.as_object().unwrap().len(),8);
        let observer = Store::open(&tmp.0).unwrap();
        let pending = observer.lookup(&project,id).unwrap();
        assert_eq!(pending.phase,Phase::Uncertain);
        assert!(suspension::requested(&observer,&pending,7).unwrap());
        Err("lost response".into())
    },||Ok(())).unwrap();
    assert!(lost.contains("no se sabe"));
    assert!(db.observe(&stale,Observation::Unknown,18).is_err());
    drop(db);
    let mut db = Store::open(&tmp.0).unwrap();
    assert!(command(&mut db,&repo,&project,suspend,||19,&none,||Ok(())).is_err());
    for (state,reason,code) in [("suspended","quota_checkpoint",8),("ended","completed",0),("waiting","quota",8)] {
        let view = command(&mut db,&repo,&project,&status,||20,&|_,_,q|
            Ok(reply(q,state,Some(reason),Some(code))),||Ok(())).unwrap();
        assert!(view.contains("no se sabe"),"{view}");
    }
    let confirmed = command(&mut db,&repo,&project,&status,||21,&|_,_,q| {
        assert_eq!(q["op"],"agent_status");
        Ok(reply(q,"suspended",Some("quota_checkpoint"),Some(7)))
    },||Ok(())).unwrap();
    assert!(confirmed.contains("suspendido") && confirmed.contains("parcial"),"{confirmed}");
    assert!(!confirmed.contains("/llevar resultado") && !confirmed.contains("/llevar cancelar"));
    let closed = db.lookup(&project,id).unwrap();
    assert_eq!((closed.phase,closed.outcome),(Phase::Ended,Some(Outcome::Incomplete)));
    assert!(result_target(&closed).is_err());
    assert!(suspension::target(&db,&closed).is_ok());
    assert!(command(&mut db,&repo,&project,suspend,||22,&none,||Ok(())).is_err());
    db.conn.execute("DELETE FROM run_events WHERE run_id=?1 AND kind LIKE 'quota-suspend:%'",[id]).unwrap();
    assert!(suspension::target(&db,&closed).is_err(),"a terminal receipt alone grants no access");
}

#[test]
fn typed_admission_failures_do_not_reuse_an_agent_confirmation() {
    for (reason, hint) in [
        ("other_registry", "otro registro"), ("clock_doubtful", "reloj"),
        ("state_changed", "estado persistente"), ("agent_source_limits", "64 MiB"),
        ("invalid_agent_spec", "actualízalo con el instalador"),
    ] {
        let (temp, mut db, project) = remote::tests::fixture(Role::Agent);
        let repo = Checkout::new(&Local, &temp.0);
        command(&mut db, &repo, &project, "lab codex -- Revisar el parser", || 10, &none, || Ok(())).unwrap();
        let draft = db.list(Some(&project)).unwrap().remove(0);
        let approve = format!("confirmar {} {} builder work sin-pago", draft.id(), draft.challenge());
        let view = command(&mut db, &repo, &project, &approve, || 11, &|_, _, request| {
            assert_eq!(request["op"], "agent_start");
            Ok(json!({"rid":request["rid"],"ok":false,"error":{"code":"denied","reason":reason}}))
        }, || Ok(())).unwrap();
        assert!(view.contains(hint));
        assert_eq!(db.lookup(&project, draft.id()).unwrap().outcome, Some(Outcome::Refused));
        assert!(command(&mut db, &repo, &project, &approve, || 12, &none, || Ok(())).is_err());
    }
}

#[test]
fn declaring_an_expired_codex_attempt_lost_preserves_the_single_writer_and_hides_task_text() {
    use crate::aether::compute::equipos;
    let (tmp, mut db, p) = remote::tests::fixture(Role::Agent);
    let repo = Checkout::new(&Local,&tmp.0);
    command(&mut db, &repo, &p, "lab codex -- Example private assignment", ||1, &none, ||Ok(())).unwrap();
    let draft = db.list(Some(&p)).unwrap().remove(0);
    let launch = format!("confirmar {} {} builder work sin-pago", draft.id(), draft.challenge());
    command(&mut db, &repo, &p, &launch, ||2, &|_,_,_| Err("lost".into()), ||Ok(())).unwrap();
    let at = draft.plan.run.permit.deadline_ms + 120_001;
    let args = format!("perdida lab {}",draft.id());
    let card = equipos::command(&mut db, Some(&p), &args, at).unwrap();
    assert!(!card.contains("Example private assignment") && card.contains("Codex"));
    let declare = card.lines().find_map(|s| s.strip_prefix("/equipos ")).unwrap();
    equipos::command(&mut db, Some(&p), declare, at).unwrap();
    let status = format!("ver {}",draft.id());
    let report = command(&mut db, &repo, &p, &status, ||at, &none, ||Ok(())).unwrap();
    assert!(report.contains("pérdida") && report.contains("no libera"));
    let held = db.lookup(&p,draft.id()).unwrap();
    assert!(bound_target(&held).unwrap().busy(&db.conn).unwrap());
    let next = equipos::command(&mut db, Some(&p), &args, at).unwrap();
    let close = next.lines().find_map(|s| s.strip_prefix("/equipos ")).unwrap();
    equipos::command(&mut db, Some(&p), close, at).unwrap();
    let end = db.lookup(&p,draft.id()).unwrap();
    assert_eq!(end.outcome, Some(Outcome::Incomplete));
    assert!(result_target(&end).is_err() && suspension::target(&db,&end).is_err());
    let report = command(&mut db, &repo, &p, &status, ||at, &none, ||Ok(())).unwrap();
    assert!(report.contains("declaración del operador") && !report.contains("/llevar suspender"));
    let activity = format!("actividad {}", draft.id());
    let local = command(&mut db, &repo, &p, &activity, ||at, &none, ||Ok(())).unwrap();
    assert!(!local.contains("actualizar"));
    assert!(command(&mut db, &repo, &p, &format!("{activity} actualizar"), ||at, &none, ||Ok(())).is_err());
}

#[test]
fn permit_elapsed_receipt_and_activity_close_agent_without_exit_code() {
    let (temp, mut db, p) = remote::tests::fixture(Role::Agent);
    let repo = Checkout::new(&Local, &temp.0);
    command(&mut db, &repo, &p, "lab codex -- Revisar pruebas", || 10, &none, || Ok(())).unwrap();
    let draft = db.list(Some(&p)).unwrap().remove(0);
    let start = format!("confirmar {} {} builder work sin-pago", draft.id(), draft.challenge());
    command(&mut db, &repo, &p, &start, || 11, &|_, _, r| Ok(reply(r, "accepted", None, None)), || Ok(())).unwrap();

    // A malformed permit_elapsed carrying an exit code is rejected as Uncertain.
    let status = format!("actualizar {}", draft.id());
    command(&mut db, &repo, &p, &status, || 12, &|_, _, r| Ok(reply(r, "ended", Some("permit_elapsed"), Some(1))), || Ok(())).unwrap();
    assert_eq!(db.lookup(&p, draft.id()).unwrap().phase, Phase::Uncertain);

    // A valid permit_elapsed (exit_code: null) closes the run as Failed and marks permit_timeout.
    let view = command(&mut db, &repo, &p, &status, || 13, &|_, _, r| Ok(reply(r, "ended", Some("permit_elapsed"), None)), || Ok(())).unwrap();
    assert!(view.contains("límite de 4 h"), "{view}");
    let saved = db.lookup(&p, draft.id()).unwrap();
    assert_eq!((saved.phase, saved.outcome), (Phase::Ended, Some(Outcome::Failed)));
    assert!(permit_timeout(&saved));

    let events = [
        event(1, "accepted", None, None),
        event(2, "running", None, None),
        event(3, "ended", Some("permit_elapsed"), None),
    ];
    let log = command(&mut db, &repo, &p, &format!("actividad {} actualizar", draft.id()), || 14, &|_, _, q| {
        Ok(activity_page(q, &events, true))
    }, || Ok(())).unwrap();
    assert!(log.contains("límite de tiempo del encargo agotado (4 h)"), "{log}");
}
