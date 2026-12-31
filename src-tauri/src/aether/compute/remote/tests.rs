use super::*;
use crate::aether::compute::{machines::{MachineTrust, Probe}, node};
use std::{cell::Cell, fs, path::PathBuf};

pub(crate) struct Temp(pub PathBuf);
impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

fn codex() -> machines::Agents {
    [("codex".to_owned(), machines::AgentProfile {
        session_alias:"work".into(),codex_version:"codex-cli 1.2".into(),model:"pinned".into(),
    })].into()
}

pub(crate) fn fixture(role: Role) -> (Temp, Store, String) {
    fixture_for(role, "aether-remote-test")
}

pub(crate) fn fixture_for(role: Role, location: &str) -> (Temp, Store, String) {
    fixture_with_trust(role, location, MachineTrust::Own)
}

pub(crate) fn fixture_with_trust(role: Role, location: &str, trust: MachineTrust) -> (Temp, Store, String) {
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
    machines::begin_pairing(&store.conn, "lab", "lab.invalid", "builder",22,trust,
        &pin, key.to_str(),1).unwrap();
    machines::record_verified_probe(&store.conn,"lab",&Probe {
        state_id: "a".repeat(64), boot_id: "b".repeat(64), stops_ms: None,
        host_key:pin, role:Some(role), projects:vec![project.clone()], linux:true, x64:true, systemd_persistent:true,
        memory_mib:15900, tools:["node","cargo","aether-node","rustc","git","npm","codex"].into_iter().map(String::from).collect(),
    },&if role == Role::Agent { codex() } else { machines::Agents::new() },None,2).unwrap();
    machines::set_grant(&store.conn,"lab",&project,role,true,0,3).unwrap();
    (temp,store,project)
}

fn pin(fill: u8) -> String {
    let mut blob = 11u32.to_be_bytes().to_vec();
    blob.extend(b"ssh-ed25519");
    blob.extend(32u32.to_be_bytes());
    blob.extend([fill; 32]);
    format!("ssh-ed25519 {}", machines::b64_encode(&blob))
}

fn add_build_alias(db: &Store, projects: &[String], alias: &str, user: &str, fill: u8, now: u64) {
    let host_key = pin(fill);
    let identity = db.dir.join(format!("{alias}-identity-reference")).to_string_lossy().into_owned();
    machines::begin_pairing(
        &db.conn,
        alias,
        "lab.invalid",
        user,
        22,
        MachineTrust::Own,
        &host_key,
        Some(&identity),
        now,
    )
    .unwrap();
    machines::record_verified_probe(
        &db.conn,
        alias,
        &Probe {
            state_id: format!("{:02x}", fill).repeat(32),
            boot_id: "b".repeat(64),
            stops_ms: None,
            host_key,
            role: Some(Role::Build),
            projects: projects.to_vec(),
            linux: true,
            x64: true,
            systemd_persistent: true,
            memory_mib: 16_384,
            tools: ["node", "npm", "git", "cargo", "rustc", "aether-node"]
                .into_iter()
                .map(String::from)
                .collect(),
        },
        &machines::Agents::new(),
        None,
        now + 1,
    )
    .unwrap();
    for project in projects {
        machines::set_grant(
            &db.conn,
            alias,
            project,
            Role::Build,
            true,
            0,
            now + 2,
        )
        .unwrap();
    }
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
fn immutable_attempt_target_keeps_alias_slot_occupied_after_pin_and_role_rotation() {
    let (_tmp, mut db, project) = fixture(Role::Build);
    let occupied = node::propose(&mut db, &project, &"a".repeat(40), "full", "lab", 4).unwrap();
    let uncertain = node::execute(
        &mut db,
        &occupied,
        Action::Start(occupied.challenge()),
        || 5,
        |_, _, _| Err("response lost".into()),
    )
    .unwrap();
    assert_eq!(uncertain.phase, Phase::Uncertain);

    // A different pin and SSH user on the same endpoint must not free the build slot.
    let other_project = db.project("capacity-other-project").unwrap();
    add_build_alias(&db, &[project.clone(), other_project.clone()], "lab-next", "builder-two", 77, 6);

    // A confirmed replacement pin permits a fresh role probe. The frozen attempt
    // must retain its original build reservation despite that registry change.
    let original = machines::get(&db.conn, "lab").unwrap().unwrap();
    let blocked = machines::block_pin(&db.conn, "lab", original.revision, 10).unwrap();
    let replacement_key = pin(88);
    let pairing = machines::confirm_new_pin(
        &db.conn,
        "lab",
        blocked.revision,
        &replacement_key,
        11,
    )
    .unwrap();
    machines::record_verified_probe(
        &db.conn,
        "lab",
        &Probe {
            state_id: "a".repeat(64),
            boot_id: "b".repeat(64),
            stops_ms: None,
            host_key: replacement_key,
            role: Some(Role::Agent),
            projects: vec![project.clone()],
            linux: true,
            x64: true,
            systemd_persistent: true,
            memory_mib: 15_900,
            tools: ["git", "codex"].into_iter().map(String::from).collect(),
        },
        &codex(),
        Some(pairing.revision),
        12,
    )
    .unwrap();
    assert_eq!(machines::role(&db.conn, "lab").unwrap(), Some(Role::Agent));

    let same_project = node::propose(
        &mut db,
        &project,
        &"c".repeat(40),
        "release",
        "lab-next",
        13,
    )
    .unwrap();
    let target = node::target(&same_project).unwrap();
    assert!(target.busy(&db.conn).unwrap());
    assert!(matches!(target.capacity(&db.conn, &project), Ok(Capacity::SameProject(id)) if id == occupied.id()));

    let other = node::propose(
        &mut db,
        &other_project,
        &"d".repeat(40),
        "full",
        "lab-next",
        14,
    )
    .unwrap();
    let other_target = node::target(&other).unwrap();
    assert!(matches!(other_target.capacity(&db.conn, &other_project), Ok(Capacity::OtherProject)));
    assert!(other_target.busy(&db.conn).unwrap());

    // A proven terminal receipt frees the slot; unrelated project guidance stays generic.
    let wire_sha = node::target(&occupied).unwrap().wire_sha;
    let receipt = serde_json::json!({
        "run": occupied.id(),
        "attempt": 1,
        "epoch": occupied.plan.run.epoch,
        "spec_sha": wire_sha,
        "state": "ended",
        "outcome": "ok",
        "exit_code": 0,
        "platform": "linux-x64",
        "recipe": "full",
        "tested_on": false
    });
    let terminal = finish(
        &mut db,
        &uncertain,
        super::super::store::Outcome::Passed,
        &receipt,
        15,
    )
    .unwrap();
    assert_eq!(terminal.phase, Phase::Ended);
    assert!(!other_target.busy(&db.conn).unwrap());
    assert!(matches!(other_target.capacity(&db.conn, &other_project), Ok(Capacity::Clear)));
}

#[test]
fn never_send_source_to_an_agent_account_or_implicitly_choose_the_pc() {
    let (_tmp,mut db,project) = fixture(Role::Agent);
    for alias in ["lab","pc","github","missing"] {
        assert!(node::propose(&mut db,&project,&"a".repeat(40),"full",alias,5).is_err());
    }
    assert!(db.list(None).unwrap().is_empty());
}

fn google_review(db: &mut Store, revision: u64, cutoff: u64, state: &str) {
    let verb = if revision == 0 { "crear" } else { "revisar" };
    let review = format!("manual confirmar {verb} vm1 {revision} {cutoff} {state} active reserved open");
    super::super::spending::command(db, &review, 4 + revision).unwrap();
}

fn link_google(db: &mut Store, revision: u64) {
    use super::super::spending;
    let preview = spending::command(db, &format!("manual vincular vm1 {revision} lab"), 6 + revision).unwrap();
    let confirm = preview.lines().find_map(|line| line.trim().strip_prefix("/gasto manual confirmar ")).unwrap();
    spending::command(db, &format!("manual confirmar {confirm}"), 7 + revision).unwrap();
}

#[test]
fn google_window_is_required_and_bound_without_blocking_status_after_review() {
    let (_tmp, mut db, project) = fixture_with_trust(Role::Build, "project", MachineTrust::Google);
    let commit = "a".repeat(40);
    let propose = |db: &mut Store| node::propose(db, &project, &commit, "full", "lab", 10);
    assert!(propose(&mut db).is_err());
    google_review(&mut db, 0, 50_000_000, "running");
    google_review(&mut db, 1, 5_000_000, "running");
    // A textual match, or an adequate balance elsewhere, cannot grant a window.
    assert!(propose(&mut db).is_err());
    link_google(&mut db, 2);
    assert!(propose(&mut db).is_err()); // too short for approval + 150 minutes
    google_review(&mut db, 2, 50_000_000, "running");
    assert!(propose(&mut db).is_err()); // each manual revision is confirmed independently
    link_google(&mut db, 3);
    let old = propose(&mut db).unwrap();
    let target = node::target(&old).unwrap();
    assert!(target.describe().contains("vm1"));
    assert_eq!(target.manual_window.as_ref().unwrap().revision, 3);
    google_review(&mut db, 3, 60_000_000, "running");
    link_google(&mut db, 4);
    assert!(node::execute(&mut db, &old, Action::Start(old.challenge()), ||11, |_,_,_| panic!("stale operator proof")).is_err());
    assert_eq!(db.lookup(&project, old.id()).unwrap().phase, Phase::Proposed);
    assert!(propose(&mut db).is_err(), "an outstanding stale proposal still blocks duplicate offers");
    let cancelled = db.request_stop(&old, 11).unwrap();
    assert_eq!(cancelled.outcome, Some(crate::aether::compute::store::Outcome::Cancelled));
    let fresh = propose(&mut db).unwrap();
    let sent = node::execute(&mut db, &fresh, Action::Start(fresh.challenge()), ||12, |_, _, message| {
        assert_eq!(message["op"], "start");
        assert!(!message.to_string().contains("vm1"));
        Err("response lost".into())
    }).unwrap();
    assert_eq!(sent.phase, Phase::Uncertain);
    google_review(&mut db, 4, 60_000_000, "stopped");
    assert!(propose(&mut db).is_err());
    assert!(node::target(&sent).unwrap().for_upload(&db.conn, &sent.plan.run).is_err());
    let calls = Cell::new(0);
    let current = node::execute(&mut db, &sent, Action::Status, ||13, |_, _, message| {
        assert_eq!(message["op"], "status");
        calls.set(calls.get() + 1);
        Err("response lost".into())
    }).unwrap();
    assert_eq!(calls.get(), 1);
    assert_eq!(current.phase, Phase::Uncertain);
}

#[test]
fn another_label_cannot_turn_a_google_host_into_a_free_machine() {
    let (_tmp, mut db, project) = fixture(Role::Build);
    let commit = "a".repeat(40);
    let old = node::propose(&mut db, &project, &commit, "release", "lab", 4).unwrap();
    // Existing non-Google target bytes must stay stable for status and cancellation.
    assert!(old.plan.route.get("manual_window").is_none());
    let original = machines::get(&db.conn, "lab").unwrap().unwrap();
    machines::begin_pairing(
        &db.conn, "billing", "lab.invalid", "agent", 22, MachineTrust::Google,
        &original.pinned_host_key, None, 5,
    ).unwrap();
    assert!(node::propose(&mut db, &project, &commit, "release", "lab", 6).is_err());
    assert!(node::execute(&mut db, &old, Action::Start(old.challenge()), ||7,
        |_, _, _| panic!("conflicting trust must not reach SSH")).is_err());
    assert_eq!(db.lookup(&project, old.id()).unwrap().phase, Phase::Proposed);
}

#[test]
fn a_different_state_directory_never_inherits_a_launch_or_a_query() {
    let (_temp, mut db, project) = fixture(Role::Build);
    let draft = node::propose(&mut db, &project, &"c".repeat(40), "full", "lab", 8).unwrap();
    let target = node::target(&draft).unwrap();
    assert_eq!(target.state_id, Some("a".repeat(64)));
    let run = &draft.plan.run;
    db.conn.execute("UPDATE compute_machine_observations SET boot_id=?1", ["f".repeat(64)]).unwrap();
    assert!(target.current(&db.conn, run).is_ok(), "boot identity alone is not authority");
    db.conn.execute("UPDATE compute_machine_observations SET state_id=?1", ["e".repeat(64)]).unwrap();
    assert!(target.current(&db.conn, run).is_err());
    let never = |_: &Path, _: &Machine, _: &Value| panic!("unexpected SSH transport");
    assert!(node::execute(&mut db, &draft, Action::Start(draft.challenge()), || 9, never).is_err());
    assert_eq!(db.lookup(&project, draft.id()).unwrap().phase, Phase::Proposed);
    db.conn.execute("DELETE FROM compute_machine_observations", []).unwrap();
    assert!(node::propose(&mut db, &project, &run.source_sha, "full", "lab", 10).is_err());
}

#[test]
fn an_old_route_remains_readable_but_cannot_adopt_the_new_state() {
    let (_temp, db, project) = fixture(Role::Agent);
    let run = aether_run::agent::AgentSpec::new(&"c".repeat(32), &project, &"f".repeat(40), "lab",
        aether_run::agent::PROFILE_CODEX, "Resume without secrets", 8_000_000).unwrap().run;
    let mut target = Target::bind(&db.conn, &run, Role::Agent, "test").unwrap();
    target.state_id = None;
    let legacy = encode(&target).unwrap();
    assert!(!legacy.contains("state_id"));
    let restored: Target = serde_json::from_str(&legacy).unwrap();
    assert_eq!(encode(&restored).unwrap(), legacy, "preserve historical route digests");
    assert!(restored.current(&db.conn, &run).is_err());
}

fn report_stop(db: &Store, stops_ms: Option<u64>, boot: &str) {
    let machine = machines::get(&db.conn, "lab").unwrap().unwrap();
    machines::record_verified_probe(&db.conn, "lab", &Probe {
        state_id: machine.state_id.unwrap(), boot_id: boot.repeat(64), stops_ms, host_key: machine.pinned_host_key,
        role: Some(Role::Build), projects: machines::projects(&db.conn, "lab").unwrap(), linux: true, x64: true,
        systemd_persistent: true, memory_mib: 15900, tools: machine.tools,
    }, &machines::Agents::new(), None, 5).unwrap();
}

#[test]
fn a_machine_that_stops_by_itself_needs_no_declared_window_and_its_jobs_end_before() {
    const MINUTE: u64 = 60_000;
    let (_tmp, mut db, project) = fixture_with_trust(Role::Build, "project", MachineTrust::Google);
    let commit = |n: u8| format!("{n:040x}");
    let usual = 10 + EXPIRY + 9_000_000;
    assert!(node::propose(&mut db, &project, &commit(1), "full", "lab", 10).is_err(), "nobody said when it stops");

    report_stop(&db, Some(480 * MINUTE), "b");
    let draft = node::propose(&mut db, &project, &commit(2), "full", "lab", 10).unwrap();
    let target = node::target(&draft).unwrap();
    assert_eq!((target.stops_ms, target.manual_window.is_none()), (Some(480 * MINUTE), true));
    assert_eq!(draft.plan.run.permit.deadline_ms, usual);
    assert!(target.describe().contains("se apaga sola"));
    // The next answer of the same start works it out again some milliseconds apart.
    report_stop(&db, Some(480 * MINUTE + 900), "b");
    assert_eq!(machines::stops_ms(&db.conn, "lab").unwrap(), Some(480 * MINUTE));

    report_stop(&db, Some(100 * MINUTE), "c");
    let short = node::propose(&mut db, &project, &commit(3), "full", "lab", 10).unwrap();
    assert_eq!(short.plan.run.permit.deadline_ms, 95 * MINUTE);
    report_stop(&db, Some(49 * MINUTE + 10), "d");
    let why = node::propose(&mut db, &project, &commit(4), "full", "lab", 10).unwrap_err();
    assert!(why.contains("44 minutos") && why.contains("hacen falta 45"), "{why}");

    // Without its timer it is again a machine that someone has to remember.
    report_stop(&db, None, "d");
    assert!(node::propose(&mut db, &project, &commit(5), "full", "lab", 10).is_err());
    assert!(node::execute(&mut db, &draft, Action::Start(draft.challenge()), || 11,
        |_, _, _| panic!("the stop it was approved with is gone")).is_err());
}

#[test]
fn an_own_machine_with_a_timer_also_ends_its_jobs_before_it_stops() {
    let (_tmp, mut db, project) = fixture(Role::Build);
    report_stop(&db, Some(6_000_000), "b");
    let run = node::propose(&mut db, &project, &"a".repeat(40), "release", "lab", 10).unwrap().plan.run;
    assert_eq!(run.permit.deadline_ms, 6_000_000 - 5 * 60_000);
}

#[test]
fn concurrent_agents_and_queued_builds_unlock_when_capabilities_are_recorded() {
    use crate::aether::compute::{continuity::{self, Task}, source::Checkout};
    use crate::aether::workspace::Runner;

    struct FixedHead(&'static str);
    impl Runner for FixedHead {
        fn run(&self, _: &str, _: &[String], _: &Path) -> Result<(i32, String), String> {
            panic!("only read-only git expected")
        }
        fn run_readonly_git(&self, args: &[String], _: &Path) -> Result<(i32, String), String> {
            if args.iter().any(|a| a == "--is-shallow-repository") {
                return Ok((0, "false\n".into()));
            }
            if args.iter().any(|a| a == "cat-file") {
                return Ok((0, "commit\n".into()));
            }
            Ok((0, format!("{}\n", self.0)))
        }
    }

    // 1. Agent concurrency: two runs on the same project & same commit + one on another project.
    let (tmp, mut db, project_a) = fixture(Role::Agent);
    let project_b = db.project("aether-remote-other").unwrap();
    let machine = machines::get(&db.conn, "lab").unwrap().unwrap();
    machines::record_verified_probe(&db.conn, "lab", &Probe {
        state_id: machine.state_id.unwrap(),
        boot_id: "b".repeat(64),
        stops_ms: None,
        host_key: machine.pinned_host_key,
        role: Some(Role::Agent),
        projects: vec![project_a.clone(), project_b.clone()],
        linux: true,
        x64: true,
        systemd_persistent: true,
        memory_mib: 15_900,
        tools: machine.tools,
    }, &codex(), None, 4).unwrap();
    machines::set_grant(&db.conn, "lab", &project_b, Role::Agent, true, 0, 5).unwrap();
    machines::record_caps(&db.conn, "lab", &[aether_run::agent::CONCURRENCY_CAPABILITY.into()]).unwrap();

    const COMMIT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let runner = FixedHead(COMMIT);
    let repo = Checkout::new(&runner, &tmp.0);
    let t1 = Task { machine: "lab", profile: "codex", commit: COMMIT, summary: "First agent task", handoff: None, repair: false, model: None, effort: None, mode: None };
    let t2 = Task { machine: "lab", profile: "codex", commit: COMMIT, summary: "Second agent task", handoff: None, repair: false, model: None, effort: None, mode: None };
    let t3 = Task { machine: "lab", profile: "codex", commit: COMMIT, summary: "Other project task", handoff: None, repair: false, model: None, effort: None, mode: None };
    let r1 = continuity::propose(&mut db, &repo, &project_a, &t1, 10).unwrap();
    let r2 = continuity::propose(&mut db, &repo, &project_a, &t2, 11).unwrap();
    let r3 = continuity::propose(&mut db, &repo, &project_b, &t3, 12).unwrap();
    let accept_agent = |_: &Path, _: &Machine, body: &Value| {
        Ok(json!({"rid": body["rid"], "ok": true, "result": {
            "run": body["run"], "attempt": 1, "epoch": 1, "spec_sha": body["spec_sha"],
            "state": "accepted", "reason": null, "quota_until_ms": null, "exit_code": null
        }}))
    };
    let s1 = continuity::execute(&mut db, &repo, &r1, Action::Start(r1.challenge()), &|| 13, &accept_agent).unwrap();
    let s2 = continuity::execute(&mut db, &repo, &r2, Action::Start(r2.challenge()), &|| 14, &accept_agent).unwrap();
    let s3 = continuity::execute(&mut db, &repo, &r3, Action::Start(r3.challenge()), &|| 15, &accept_agent).unwrap();
    assert_eq!((s1.phase, s2.phase, s3.phase), (Phase::Active, Phase::Active, Phase::Active));
    assert_eq!(continuity::target(&s1).unwrap().active_count(&db.conn).unwrap(), 3);

    // 2. Build queue: build_queue cap sends `"queue": true` and allows multiple concurrent/queued builds.
    let (_tmp_b, mut db_b, project) = fixture(Role::Build);
    let legacy = node::propose(&mut db_b, &project, &"1".repeat(40), "full", "lab", 20).unwrap();
    let saw_queue = Cell::new(false);
    let legacy_res = node::execute(&mut db_b, &legacy, Action::Start(legacy.challenge()), || 21, |_, _, body| {
        saw_queue.set(body.get("queue").is_some());
        Ok(json!({"rid": body["rid"], "ok": true, "result": {"run": legacy.id(), "attempt": 1, "state": "accepted", "duplicate": false}}))
    }).unwrap();
    assert!(!saw_queue.get(), "legacy build node must not receive queue=true");
    assert_eq!(legacy_res.phase, Phase::Active);

    machines::record_caps(&db_b.conn, "lab", &[aether_run::BUILD_QUEUE_CAPABILITY.into()]).unwrap();
    let second = node::propose(&mut db_b, &project, &"2".repeat(40), "release", "lab", 22).unwrap();
    let second_res = node::execute(&mut db_b, &second, Action::Start(second.challenge()), || 23, |_, _, body| {
        saw_queue.set(body["queue"] == true);
        Ok(json!({"rid": body["rid"], "ok": true, "result": {"run": second.id(), "attempt": 1, "state": "accepted", "duplicate": false}}))
    }).unwrap();
    assert!(saw_queue.get(), "build_queue node must receive queue=true");
    assert_eq!(second_res.phase, Phase::Active);
    assert_eq!(node::target(&second_res).unwrap().active_count(&db_b.conn).unwrap(), 2);
}
