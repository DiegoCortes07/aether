use super::*;
use crate::aether::compute::{machines::{MachineTrust, Probe}, node};
use std::{cell::Cell, fs, path::PathBuf};

pub(crate) struct Temp(pub PathBuf);
impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

pub(crate) fn fixture(role: Role) -> (Temp, Store, String) {
    fixture_for(role, "aether-remote-test")
}

pub(crate) fn fixture_for(role: Role, location: &str) -> (Temp, Store, String) {
    let temp = Temp(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    fs::create_dir(&temp.0).unwrap();
    let mut store = Store::open(&temp.0).unwrap();
    machines::initialize(&store.conn).unwrap();
    let project = store.project(location).unwrap();
    let mut blob = 11u32.to_be_bytes().to_vec();
    blob.extend(b"ssh-ed25519");
    blob.extend(32u32.to_be_bytes());
    blob.extend([42;32]);
    let pin = format!("ssh-ed25519 {}", machines::b64_encode(&blob));
    let key = temp.0.join("identity reference");
    machines::begin_pairing(&store.conn, "lab", "lab.invalid", "builder",22,MachineTrust::Google,
        &pin, key.to_str(),1).unwrap();
    let info = machines::AgentProfile { session_alias:"work".into(),codex_version:"codex-cli 1.2".into(),model:"pinned".into() };
    machines::record_verified_probe(&store.conn,"lab",&Probe {
        host_key:pin, role:Some(role), projects:vec![project.clone()], linux:true, x64:true, systemd_persistent:true,
        memory_mib:15900, tools:["node","cargo","aether-node","rustc","git","npm","codex"].into_iter().map(String::from).collect(),
    },(role == Role::Agent).then_some(&info),None,2).unwrap();
    machines::set_grant(&store.conn,"lab",&project,role,true,0,3).unwrap();
    (temp,store,project)
}

#[test]
fn pinned_route_requires_the_original_project_permission_and_a_new_grant_is_not_a_replay() {
    let (_tmp, mut db, project) = fixture(Role::Build);
    let draft = node::propose(&mut db,&project,&"a".repeat(40),"full","lab",5).unwrap();
    let stop = |_: &Path, _: &Machine, _: &Value| panic!("must not reach SSH");
    assert!(node::execute(&mut db, &draft, Action::Start("wrong"), ||6, stop).is_err());
    machines::set_grant(&db.conn,"lab",&project,Role::Build,false,1,7).unwrap();
    machines::set_grant(&db.conn,"lab",&project,Role::Build,true,2,8).unwrap();
    assert!(node::execute(&mut db,&draft,Action::Start(draft.challenge()),||9,stop).is_err());
    assert_eq!(db.lookup(&project,draft.id()).unwrap().phase,Phase::Proposed);
}

#[test]
fn concurrent_jobs_share_one_physical_build_slot_until_the_outcome_is_proven() {
    let (_tmp,mut db,project) = fixture(Role::Build);
    let a = node::propose(&mut db,&project,&"a".repeat(40),"full","lab",4).unwrap();
    let b = node::propose(&mut db,&project,&"b".repeat(40),"release","lab",4).unwrap();
    let calls = Cell::new(0);
    let lost = |_:&Path, _: &Machine, request:&Value| {
        assert_eq!(request["op"], "start");
        calls.set(calls.get()+1);
        Err("no connection".to_string())
    };
    let r = node::execute(&mut db, &a, Action::Start(a.challenge()),||5,lost).unwrap();
    assert_eq!(r.phase,Phase::Uncertain);
    assert!(node::execute(&mut db, &a, Action::Start(a.challenge()),||6,lost).is_err());
    assert!(node::execute(&mut db, &b, Action::Start(b.challenge()),||6,lost).is_err());
    assert_eq!(calls.get(),1);
    assert_eq!(db.lookup(&project,b.id()).unwrap().phase,Phase::Proposed);
}

#[test]
fn never_send_source_to_an_agent_account_or_implicitly_choose_the_pc() {
    let (_tmp,mut db,project) = fixture(Role::Agent);
    for alias in ["lab","pc","github","missing"] {
        assert!(node::propose(&mut db,&project,&"a".repeat(40),"full",alias,5).is_err());
    }
    assert!(db.list(None).unwrap().is_empty());
}
