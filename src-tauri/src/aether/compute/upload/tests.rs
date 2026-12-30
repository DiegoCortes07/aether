use super::*;
use crate::aether::workspace::Runner;
use super::super::machines::Machine;
use std::{cell::RefCell,path::Path,sync::atomic::{AtomicU8,Ordering}};

const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
pub(super) struct Local(pub(super) AtomicU8);

impl Runner for Local {
    fn run(&self, _: &str, _: &[String], _: &Path) -> Result<(i32,String),String> {
        panic!("only the narrow pack and read-only Git interfaces are permitted")
    }
    fn run_readonly_git(&self, args:&[String], _: &Path) -> Result<(i32,String),String> {
        let has = |s:&str| args.iter().any(|arg|arg==s);
        if has("grep") { return Ok((1,String::new())); }
        if has("rev-list") { return Ok((0,HEAD.into())); }
        if has("--is-shallow-repository") { return Ok((0,"false".into())); }
        if has("rev-parse") { return Ok((0,HEAD.into())); }
        assert!(has("log") || has("status") || has("merge-base"));
        Ok((0,String::new()))
    }
    fn local_compute_pack(&self,_:&Path,commit:&str,_:Option<&str>)->Result<Vec<u8>,String>{
        assert_eq!(commit,HEAD);
        let mut bytes = b"PACK\0\0\0\x02\0\0\0\x01".to_vec();
        bytes.resize(CHUNK+1,self.0.load(Ordering::Relaxed));
        Ok(bytes)
    }
}

pub(super) fn no_ssh(_: &Path, _: &Machine, _: &Value) -> Result<Value,String> {
    panic!("unapproved transfer")
}

pub(super) fn ack(request:&Value,offset:usize) -> Value {
    let u = &request["upload"];
    json!({"rid":request["rid"],"ok":true,"result":{
        "project":u["project"],"commit":u["commit"],"run":u["run"],"sha256":u["sha256"],
        "bytes":u["bytes"],"next_offset":offset,"complete":u["bytes"]==offset as u64
    }})
}

#[cfg(unix)]
#[test]
fn a_duplicate_descriptor_cannot_keep_a_finished_upload_locked() {
    let (temp, mut db, project) = remote::tests::fixture(Role::Build);
    let runner = Local(AtomicU8::new(41));
    let repo = Checkout::new(&runner, &temp.0);
    command(&mut db, &repo, &project, "lab", || 10, &no_ssh).unwrap();
    let run = db.list(Some(&project)).unwrap().remove(0);
    let held = exclusive(&db, &run).unwrap();
    // dup and fork share the same open file description until exec.
    let inherited = held.0.try_clone().unwrap();
    assert_eq!(exclusive(&db, &run).err().as_deref(), Some("otra ventana está enviando este paquete"));
    drop(held);
    let resumed = exclusive(&db, &run).unwrap();
    drop(inherited);
    assert!(exclusive(&db, &run).is_err());
    drop(resumed);
    assert!(exclusive(&db, &run).is_ok());
}

#[test]
fn exact_upload_rechecks_approval_before_data_and_uses_the_remote_offset_after_a_cut() {
    let (temp,mut db,p) = remote::tests::fixture(Role::Build);
    let runner = Local(AtomicU8::new(41));
    let repo = Checkout::new(&runner,&temp.0);
    let card = command(&mut db,&repo,&p,"lab",||10,&no_ssh).unwrap();
    let r = db.list(Some(&p)).unwrap().remove(0);
    let confirm = format!("confirmar {} {} builder historial",r.id(),r.challenge());
    for text in ["historial", HEAD, "SHA-256", "1 commit", &confirm] { assert!(card.contains(text),"{text}: {card}"); }
    assert_eq!(r.phase,Phase::Proposed);
    assert!(!r.body.contains("PACK"));
    assert!(command(&mut db,&repo,&p,&confirm.replace("builder","root"),||11,&no_ssh).is_err());
    runner.0.store(99, Ordering::Relaxed);
    assert!(command(&mut db,&repo,&p,&confirm,||11,&no_ssh).is_err());
    assert_eq!(db.lookup(&p,r.id()).unwrap().phase,Phase::Proposed);
    runner.0.store(41, Ordering::Relaxed);
    let calls = RefCell::new(Vec::new());
    let mut_payload = |_:&Path,_:&Machine,request:&Value| {
        assert_eq!(request["op"],"put");
        let u=&request["upload"];
        assert_eq!(u["role"],"build");
        assert_eq!(u["project"],p);
        assert!(!request.to_string().contains("identity reference"));
        let n = u["data"].as_str().unwrap();
        let bytes = if n.is_empty() { vec![] } else { machines::b64_decode(n).unwrap() };
        assert_eq!(u["chunk_sha256"],sha256(&bytes));
        calls.borrow_mut().push((u["offset"].as_u64().unwrap(),bytes.len()));
        match calls.borrow().len() {
            1 => Ok(ack(request,0)),
            2 => Err("ack lost".into()),
            3 => Ok(ack(request,CHUNK)),
            4 => Ok(ack(request,CHUNK+1)),
            _ => panic!("unexpected replay"),
        }
    };
    let first = command(&mut db,&repo,&p,&confirm,||12,&mut_payload).unwrap();
    assert!(first.contains("reanudar"));
    assert_eq!(db.lookup(&p,r.id()).unwrap().phase,Phase::Uncertain);
    let held = route(&r).unwrap().target;
    assert!(held.busy(&db.conn).unwrap());
    assert!(command(&mut db,&repo,&p,&confirm,||13,&no_ssh).is_err());
    let resume=confirm.replace("confirmar","reanudar");
    let last=command(&mut db,&repo,&p,&resume,||14,&mut_payload).unwrap();
    assert!(last.contains("recibido"));
    assert_eq!(*calls.borrow(),vec![(0,0),(0,CHUNK),(0,0),(CHUNK as u64,1)]);
    assert_eq!(db.lookup(&p,r.id()).unwrap().outcome,Some(Outcome::Passed));
    assert!(!held.busy(&db.conn).unwrap());
    assert!(command(&mut db,&repo,&p,&resume,||15,&no_ssh).is_err());
}

#[test]
fn imports_are_never_github_publication_and_a_bad_probe_does_not_send_history() {
    let (temp,mut db,p) = remote::tests::fixture(Role::Agent);
    let runner = Local(AtomicU8::new(9));
    let repo = Checkout::new(&runner,&temp.0);
    for alias in ["github","pc","local","lab aabb","lab main"] {
        assert!(command(&mut db,&repo,&p,alias,||10,&no_ssh).is_err());
    }
    let card = command(&mut db,&repo,&p,"lab",||10,&no_ssh).unwrap();
    assert!(card.contains("agent"));
    let list = command(&mut db, &repo, &p, "lista", || 10, &no_ssh).unwrap();
    assert!(list.contains("propuesta") && !list.contains("builder"));
    let r = db.list(Some(&p)).unwrap().remove(0);
    let confirm = format!("confirmar {} {} builder historial",r.id(),r.challenge());
    let mismatch = |_:&Path,_:&Machine,request:&Value| {
        assert_eq!(request["upload"]["data"],"");
        let mut value=ack(request,0);
        value["result"]["sha256"]=json!("b".repeat(64));
        Ok(value)
    };
    command(&mut db,&repo,&p,&confirm,||11,&mismatch).unwrap();
    assert_eq!(db.lookup(&p,r.id()).unwrap().phase,Phase::Uncertain);
    machines::set_grant(&db.conn,"lab",&p,Role::Agent,false,1,12).unwrap();
    let resume=confirm.replace("confirmar","reanudar");
    assert!(command(&mut db,&repo,&p,&resume,||13,&no_ssh).is_err());
    command(&mut db,&repo,&p,&format!("cancelar {} {}",r.id(),r.challenge()),||14,&no_ssh).unwrap();
    assert_eq!(db.lookup(&p,r.id()).unwrap().outcome,Some(Outcome::Incomplete));
}

#[test]
fn a_node_without_an_import_grant_receives_only_the_empty_preflight() {
    let (temp, mut db, project) = remote::tests::fixture(Role::Build);
    let runner = Local(AtomicU8::new(8));
    let repo = Checkout::new(&runner, &temp.0);
    command(&mut db, &repo, &project, "lab", || 10, &no_ssh).unwrap();
    let record = db.list(Some(&project)).unwrap().remove(0);
    let confirm = format!("confirmar {} {} builder historial", record.id(), record.challenge());
    let denied = |_: &Path, _: &Machine, msg: &Value| {
        assert_eq!(msg["upload"]["data"], "");
        Ok(json!({"rid":msg["rid"],"ok":false,"error":{"code":"denied","reason":"import_not_allowed"}}))
    };
    let view = command(&mut db, &repo, &project, &confirm, || 11, &denied).unwrap();
    assert!(view.contains("allowImport"));
    assert_eq!(db.lookup(&project, record.id()).unwrap().outcome, Some(Outcome::Refused));
    assert!(command(&mut db, &repo, &project, &confirm, || 12, &no_ssh).is_err());
}

#[test]
fn other_registry_denial_on_first_probe_sends_no_history_and_is_not_an_import_grant_error() {
    for (reason, hint) in [("other_registry", "otro registro"), ("clock_doubtful", "reloj"), ("state_changed", "estado persistente")] {
        let (temp, mut db, project) = remote::tests::fixture(Role::Build);
        let runner = Local(AtomicU8::new(8));
        let repo = Checkout::new(&runner, &temp.0);
        command(&mut db, &repo, &project, "lab", || 10, &no_ssh).unwrap();
        let r = db.list(Some(&project)).unwrap().remove(0);
        let confirm = format!("confirmar {} {} builder historial", r.id(), r.challenge());
        let view = command(&mut db, &repo, &project, &confirm, || 11, &|_, _, msg| {
            assert_eq!(msg["upload"]["data"], "");
            Ok(json!({"rid":msg["rid"],"ok":false,"error":{"code":"denied","reason":reason}}))
        }).unwrap();
        assert!(view.contains(hint) && !view.contains("allowImport"));
        assert_eq!(db.lookup(&project, r.id()).unwrap().outcome, Some(Outcome::Refused));
        assert!(command(&mut db, &repo, &project, &confirm, || 12, &no_ssh).is_err());
    }
}

#[test]
fn propose_surfaces_structured_safety_diagnostics_with_commit_and_path() {
    struct SensitivePathRunner;
    impl Runner for SensitivePathRunner {
        fn run(&self, _: &str, _: &[String], _: &Path) -> Result<(i32, String), String> {
            panic!("only read-only git is permitted")
        }
        fn run_readonly_git(&self, args: &[String], _: &Path) -> Result<(i32, String), String> {
            let has = |s: &str| args.iter().any(|arg| arg == s);
            if has("rev-list") { return Ok((0, HEAD.into())); }
            if has("--is-shallow-repository") { return Ok((0, "false".into())); }
            if has("rev-parse") { return Ok((0, HEAD.into())); }
            if has("--name-only") { return Ok((0, format!("COMMIT:{HEAD}\0\nsecrets/.env\0"))); }
            Ok((0, String::new()))
        }
    }
    let (temp, mut db, project) = remote::tests::fixture(Role::Build);
    let runner = SensitivePathRunner;
    let repo = Checkout::new(&runner, &temp.0);
    let err = command(&mut db, &repo, &project, "lab", || 10, &no_ssh).unwrap_err();
    assert!(err.contains(&HEAD[..8]) && err.contains("secrets/.env"), "{err}");
    assert!(!err.contains("revisa la base, los límites"), "must surface exact cause instead of generic string: {err}");
}

#[test]
fn concurrent_probe_revision_bump_does_not_abort_upload_on_concurrent_node() {
    let (temp, mut db, project) = remote::tests::fixture(Role::Build);
    machines::record_caps(&db.conn, "lab", &[aether_run::BUILD_QUEUE_CAPABILITY.into()]).unwrap();
    let runner = Local(AtomicU8::new(55));
    let repo = Checkout::new(&runner, &temp.0);
    command(&mut db, &repo, &project, "lab", || 10, &no_ssh).unwrap();
    let r = db.list(Some(&project)).unwrap().remove(0);
    let confirm = format!("confirmar {} {} builder historial", r.id(), r.challenge());
    let calls = RefCell::new(0usize);
    let transport = |_: &Path, machine: &Machine, request: &Value| {
        let mut n = calls.borrow_mut();
        *n += 1;
        if *n == 1 {
            // Simulate a concurrent probe incrementing machine.revision mid-upload.
            let other = Store::open(&temp.0).unwrap();
            machines::record_verified_probe(&other.conn, "lab", &machines::Probe {
                state_id: machine.state_id.clone().unwrap(),
                boot_id: "b".repeat(64),
                stops_ms: None,
                host_key: machine.pinned_host_key.clone(),
                role: Some(Role::Build),
                projects: vec![project.clone()],
                linux: true,
                x64: true,
                systemd_persistent: true,
                memory_mib: 15_900,
                tools: machine.tools.clone(),
            }, &machines::Agents::new(), None, 11).unwrap();
            // Concurrent before_probe on another handle must not reject while this upload is active.
            let mut probe_db = Store::open(&temp.0).unwrap();
            assert!(before_probe(&mut probe_db, "lab", 12).is_ok());
            return Ok(ack(request, 0));
        }
        let offset = request["upload"]["offset"].as_u64().unwrap() as usize;
        let data = request["upload"]["data"].as_str().unwrap();
        let bytes = if data.is_empty() { vec![] } else { machines::b64_decode(data).unwrap() };
        Ok(ack(request, offset + bytes.len()))
    };
    let done = command(&mut db, &repo, &project, &confirm, || 13, &transport).unwrap();
    assert!(done.contains("recibido"), "{done}");
    assert_eq!(db.lookup(&project, r.id()).unwrap().outcome, Some(Outcome::Passed));
}
