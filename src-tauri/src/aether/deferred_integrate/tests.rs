use super::*;
use crate::aether::dispatch::tools::{Mission, MissionRequest};
use crate::aether::dispatch::watch::Settled;
use crate::aether::dispatch::worktree::Plan;
use crate::aether::dispatch::worktree_tests::{git, temp_repo, TempRepo};
use crate::aether::stages::Stage;
use crate::aether::workspace::SystemRunner;
use crate::aether::{ConsoleEvent, ConsoleMessage};
use aether_worktrees::{config, integrate};
use std::path::{Path, PathBuf};

mod awaiting;
mod batch;
mod kept;
mod order;
mod wakes;

fn expected(id: &str, slug: &str, branch: &str, wt: &Path) -> Expected {
    Expected {
        mission: id.into(),
        slug: slug.into(),
        branch: branch.into(),
        worktree: wt.to_path_buf(),
        tip: None,
    }
}

fn mission(id: &str, slug: &str, branch: &str, repo: &Path, wt: &Path) -> Mission {
    Mission {
        request: MissionRequest {
            web_policy: crate::aether::mission_web::Policy::No,
            id: id.into(),
            plan: Plan {
                repo: repo.to_path_buf(),
                path: wt.to_path_buf(),
                branch: branch.into(),
                slug: slug.into(),
                commit_base: "deadbee".into(),
                source_branch: Some("main".into()),
                folder_reason: None,
            },
            program: "claude".into(),
            label: "Claude Code".into(),
            reason: "r".into(),
            task: "t".into(),
            note: None,
            launch: Default::default(),
            recommended: None,
            in_words: false,
            motive: None,
            shared_images: Vec::new(),
        },
        hosted: format!("h-{id}"),
        started_ms: 1,
        settled: None,
        failed: None,
        merged: None,
        discarded: false,
        settled_ms: None,
        ready: None,
    }
}

fn sample_schedule(repo: &Path, missions: Vec<Expected>, mode: Mode) -> DeferredIntegration {
    let mut d = DeferredIntegration::new(
        repo.to_path_buf(),
        "main".into(),
        missions,
        config::Strategy::Merge,
        100,
    );
    d.mode = mode;
    d
}

fn repo_with_verify() -> TempRepo {
    let t = temp_repo();
    std::fs::create_dir_all(t.repo.join(".aether")).unwrap();
    std::fs::write(
        t.repo.join(".aether/project.json"),
        r#"{"base":"main","verify":{"full":[{"run":"git status"}]}}"#,
    )
    .unwrap();
    git(&t.repo, &["add", "-A"]);
    git(&t.repo, &["commit", "-q", "-m", "add project config"]);
    t
}

fn add_mission_worktree(t: &TempRepo, slug: &str, branch: &str) -> PathBuf {
    let wt = t.root.join("proj-worktrees").join(slug);
    std::fs::create_dir_all(wt.parent().unwrap()).unwrap();
    git(&t.repo, &["worktree", "add", "-q", "-b", branch, &wt.to_string_lossy(), "main"]);
    wt
}

#[test]
fn defaults_are_confirm_when_ready_full_verify_and_no_rebuild() {
    let d = DeferredIntegration::new(
        PathBuf::from("/tmp/repo"),
        "main".into(),
        vec![expected("m1", "uno", "aether/uno-1", Path::new("/tmp/wt1"))],
        config::Strategy::Merge,
        42,
    );
    assert!(d.id.starts_with("int-"));
    assert_eq!(d.id.len(), 10);
    assert_eq!(d.mode, Mode::ConfirmWhenReady);
    assert_eq!(d.mode.token(), "confirm_when_ready");
    assert_eq!(d.verify, integrate::VerifyChoice::Full);
    assert!(!d.rebuild);
    assert_eq!(d.status, Status::Waiting);
    let req = d.request();
    assert_eq!(req.base.as_deref(), Some("main"));
    assert_eq!(req.strategy, Some(config::Strategy::Merge));
    assert_eq!(req.verify, integrate::VerifyChoice::Full);
    assert_eq!(req.only, vec!["aether/uno-1"]);
    assert!(!req.all_branches);
    assert!(!req.keep);
    assert!(!req.discard_ignored);
    assert!(!d.summary().is_empty());
    assert_eq!(d.json()["mode"], "confirm_when_ready");
    assert_eq!(d.json()["verify"], "full");
    assert_eq!(d.json()["rebuild"], false);
    assert_eq!(d.json()["status"], "waiting");
}

#[test]
fn decide_waits_for_two_missions_until_both_settle() {
    let repo = Path::new("/tmp/repo");
    let wt1 = Path::new("/tmp/wt1");
    let wt2 = Path::new("/tmp/wt2");
    let item = sample_schedule(
        repo,
        vec![
            expected("m1", "uno", "aether/uno-1", wt1),
            expected("m2", "dos", "aether/dos-2", wt2),
        ],
        Mode::ConfirmWhenReady,
    );
    let mut m1 = mission("m1", "uno", "aether/uno-1", repo, wt1);
    let mut m2 = mission("m2", "dos", "aether/dos-2", repo, wt2);

    m1.settled = Some("el agente terminó (código 0)".into());
    assert_eq!(decide(&item, &[m1.clone(), m2.clone()]), Decision::Wait(vec!["dos".into()]));

    m2.settled = Some("el agente terminó (código 0)".into());
    assert_eq!(decide(&item, &[m1, m2]), Decision::Due);
}

#[test]
fn decide_cancels_when_a_mission_is_discarded_and_asks_nothing_of_one_it_does_not_know() {
    let repo = Path::new("/tmp/repo");
    let wt1 = Path::new("/tmp/wt1");
    let wt2 = Path::new("/tmp/wt2");
    let item = sample_schedule(
        repo,
        vec![
            expected("m1", "uno", "aether/uno-1", wt1),
            expected("m2", "dos", "aether/dos-2", wt2),
        ],
        Mode::ConfirmWhenReady,
    );
    let mut m1 = mission("m1", "uno", "aether/uno-1", repo, wt1);
    let mut m2 = mission("m2", "dos", "aether/dos-2", repo, wt2);
    m2.discarded = true;

    match decide(&item, &[m1.clone(), m2]) {
        Decision::Cancel(why) => assert!(why.contains("/discard"), "{why}"),
        other => panic!("expected Cancel for discarded mission, got {other:?}"),
    }

    // A mission of an earlier run is in no list: its branch, read when the batch is due, is what counts.
    assert_eq!(decide(&item, &[m1.clone()]), Decision::Wait(vec!["uno".into()]));
    m1.settled = Some("el agente terminó (código 0)".into());
    assert_eq!(decide(&item, &[m1]), Decision::Due);
}

#[test]
fn decide_blocks_immediately_when_a_mission_fails_even_while_another_runs() {
    let repo = Path::new("/tmp/repo");
    let wt1 = Path::new("/tmp/wt1");
    let wt2 = Path::new("/tmp/wt2");
    let item = sample_schedule(
        repo,
        vec![
            expected("m1", "uno", "aether/uno-1", wt1),
            expected("m2", "dos", "aether/dos-2", wt2),
        ],
        Mode::Preauthorized,
    );
    let m1 = mission("m1", "uno", "aether/uno-1", repo, wt1); // still running (settled: None)
    let mut m2 = mission("m2", "dos", "aether/dos-2", repo, wt2);
    m2.settled = Some("el agente terminó (código 1)".into());
    m2.failed = Some("el agente terminó (código 1)".into());

    match decide(&item, &[m1, m2]) {
        Decision::Block(why) => {
            assert!(why.contains("terminó con error"), "{why}");
            assert!(why.contains("código 1"), "{why}");
        }
        other => panic!("expected Block for failed mission, got {other:?}"),
    }
}

#[test]
fn an_end_from_before_the_batch_was_asked_for_does_not_stop_it() {
    let (repo, wt) = (Path::new("/tmp/repo"), Path::new("/tmp/wt1"));
    let item = sample_schedule(repo, vec![expected("m1", "uno", "aether/uno-1", wt)], Mode::Preauthorized);
    let mut m = mission("m1", "uno", "aether/uno-1", repo, wt);
    m.settled = Some("el agente terminó (código 1)".into());
    m.failed = m.settled.clone();
    m.settled_ms = Some(item.created_ms);
    assert_eq!(decide(&item, &[m.clone()]), Decision::Due);
    m.settled_ms = Some(item.created_ms + 1);
    assert!(matches!(decide(&item, &[m]), Decision::Block(_)));
}

#[test]
fn a_linked_abort_blocks_a_waiting_integration_even_on_successful_process_exit() {
    let (repo, wt) = (Path::new("/tmp/repo"), Path::new("/tmp/wt1"));
    let item = sample_schedule(repo, vec![expected("m1", "uno", "aether/uno-1", wt)], Mode::Preauthorized);
    let mut m = mission("m1", "uno", "aether/uno-1", repo, wt);
    m.failed = failure_of(&Settled::Interrupted(Some(0)));
    m.settled = m.failed.clone();
    m.settled_ms = Some(item.created_ms + 1);
    assert!(matches!(decide(&item, &[m]), Decision::Block(why) if why.contains("turn aborted")));
}

#[test]
fn failure_of_flags_nonzero_exit_interruption_and_timeout() {
    assert!(failure_of(&Settled::Exited(Some(1))).is_some());
    assert!(failure_of(&Settled::TimedOut).is_some());
    assert!(failure_of(&Settled::Exited(Some(0))).is_none());
    assert!(failure_of(&Settled::Exited(None)).is_none());
    assert!(failure_of(&Settled::Idle).is_none());
}

#[test]
fn registry_transitions_only_waiting_cancels_by_id_or_repo_and_caps_at_16() {
    let t = temp_repo();
    let reg = Schedules::default();
    let mut s1 = sample_schedule(&t.repo, vec![], Mode::ConfirmWhenReady);
    s1.id = "int-000001".into();
    let mut s2 = sample_schedule(&t.repo, vec![], Mode::ConfirmWhenReady);
    s2.id = "int-000002".into();
    let mut s3 = sample_schedule(&t.root, vec![], Mode::ConfirmWhenReady);
    s3.id = "int-000003".into();

    reg.add(s1);
    reg.add(s2);
    reg.add(s3);

    // Transition only out of Waiting.
    assert!(reg.transition("int-000001", Status::Ready("lista".into())));
    assert!(!reg.transition("int-000001", Status::Blocked("tarde".into())));

    // cancel_by_id ignores already-Ready items.
    assert!(reg.cancel_by_id("int-000001", "cancelada").unwrap().is_empty());

    // cancel_by_repo matches same folder however spelled (e.g. with trailing dot) and only Waiting ones.
    let alt_spelling = t.repo.join(".");
    let cancelled = reg.cancel_by_repo(&alt_spelling, "cancelada por repo").unwrap();
    assert_eq!(cancelled.len(), 1);
    assert_eq!(cancelled[0].id, "int-000002");

    // cancel_by_id on remaining waiting item.
    let cancelled_3 = reg.cancel_by_id("int-000003", "por id").unwrap();
    assert_eq!(cancelled_3.len(), 1);
    assert_eq!(cancelled_3[0].id, "int-000003");

    // Cap at 16: drops oldest finished ones first, keeping Waiting ones.
    let reg_cap = Schedules::default();
    for i in 0..10 {
        let mut s = sample_schedule(&t.repo, vec![], Mode::ConfirmWhenReady);
        s.id = format!("int-fin{i:03}");
        s.status = Status::Cancelled("old".into());
        reg_cap.add(s);
    }
    for i in 0..10 {
        let mut s = sample_schedule(&t.repo, vec![], Mode::ConfirmWhenReady);
        s.id = format!("int-wai{i:03}");
        reg_cap.add(s);
    }
    let kept = reg_cap.list();
    assert_eq!(kept.len(), 16);
    assert_eq!(kept.iter().filter(|x| x.status.is_waiting()).count(), 10, "all waiting schedules preserved");
    assert!(!kept.iter().any(|x| x.id == "int-fin000"), "oldest finished dropped first");
}

#[test]
fn prepare_rejects_uncommitted_changes_without_mutating_git() {
    let t = repo_with_verify();
    let wt = add_mission_worktree(&t, "sucia", "aether/sucia-1");
    std::fs::write(wt.join("dirty.txt"), "sin commitear\n").unwrap();

    let base_before = git(&t.repo, &["rev-parse", "refs/heads/main"]);
    let branch_before = git(&t.repo, &["rev-parse", "refs/heads/aether/sucia-1"]);
    let status_before = git(&t.repo, &["status", "--porcelain"]);

    let item = sample_schedule(
        &t.repo,
        vec![expected("m1", "sucia", "aether/sucia-1", &wt)],
        Mode::ConfirmWhenReady,
    );
    let err = prepare(&SystemRunner, &item).unwrap_err();
    assert!(err.contains("sin commitear"), "{err}");

    assert_eq!(git(&t.repo, &["rev-parse", "refs/heads/main"]), base_before);
    assert_eq!(git(&t.repo, &["rev-parse", "refs/heads/aether/sucia-1"]), branch_before);
    assert_eq!(git(&t.repo, &["status", "--porcelain"]), status_before);
}

#[test]
fn prepare_preauthorized_rejects_branch_with_no_commits() {
    let t = repo_with_verify();
    let wt = add_mission_worktree(&t, "vacia", "aether/vacia-1");

    let item = sample_schedule(
        &t.repo,
        vec![expected("m1", "vacia", "aether/vacia-1", &wt)],
        Mode::Preauthorized,
    );
    let err = prepare(&SystemRunner, &item).unwrap_err();
    assert!(err.contains("no tiene commits") || err.contains("commits"), "{err}");
}

#[test]
fn prepare_preauthorized_detects_pairwise_conflict_between_mission_branches_without_mutating_git() {
    let t = repo_with_verify();
    let wt1 = add_mission_worktree(&t, "rama1", "aether/rama1-1");
    let wt2 = add_mission_worktree(&t, "rama2", "aether/rama2-2");

    // Both branches modify README.md cleanly against main, so each merges cleanly into main alone,
    // but together they conflict on README.md.
    std::fs::write(wt1.join("README.md"), "# proj\nfrom rama1\n").unwrap();
    git(&wt1, &["add", "-A"]);
    git(&wt1, &["commit", "-q", "-m", "edit readme in rama1"]);

    std::fs::write(wt2.join("README.md"), "# proj\nfrom rama2\n").unwrap();
    git(&wt2, &["add", "-A"]);
    git(&wt2, &["commit", "-q", "-m", "edit readme in rama2"]);

    let base_before = git(&t.repo, &["rev-parse", "refs/heads/main"]);
    let b1_before = git(&t.repo, &["rev-parse", "refs/heads/aether/rama1-1"]);
    let b2_before = git(&t.repo, &["rev-parse", "refs/heads/aether/rama2-2"]);
    let status_before = git(&t.repo, &["status", "--porcelain"]);

    let item = sample_schedule(
        &t.repo,
        vec![
            expected("m1", "rama1", "aether/rama1-1", &wt1),
            expected("m2", "rama2", "aether/rama2-2", &wt2),
        ],
        Mode::Preauthorized,
    );
    let err = prepare(&SystemRunner, &item).unwrap_err();
    assert!(err.contains("conflicto"), "{err}");
    assert!(err.contains("README.md"), "{err}");
    assert!(err.contains("resolve_worktree_conflicts"), "{err}");
    assert!(err.contains("Agente pendiente"), "{err}");

    assert_eq!(git(&t.repo, &["rev-parse", "refs/heads/main"]), base_before);
    assert_eq!(git(&t.repo, &["rev-parse", "refs/heads/aether/rama1-1"]), b1_before);
    assert_eq!(git(&t.repo, &["rev-parse", "refs/heads/aether/rama2-2"]), b2_before);
    assert_eq!(git(&t.repo, &["status", "--porcelain"]), status_before);
}

#[test]
fn prepare_clean_two_branch_batch_succeeds_without_mutating_base() {
    let t = repo_with_verify();
    let wt1 = add_mission_worktree(&t, "uno", "aether/uno-1");
    let wt2 = add_mission_worktree(&t, "dos", "aether/dos-2");

    std::fs::write(wt1.join("one.txt"), "uno\n").unwrap();
    git(&wt1, &["add", "-A"]);
    git(&wt1, &["commit", "-q", "-m", "add one"]);

    std::fs::write(wt2.join("two.txt"), "dos\n").unwrap();
    git(&wt2, &["add", "-A"]);
    git(&wt2, &["commit", "-q", "-m", "add two"]);

    let base_before = git(&t.repo, &["rev-parse", "refs/heads/main"]);
    let status_before = git(&t.repo, &["status", "--porcelain"]);

    let item = sample_schedule(
        &t.repo,
        vec![
            expected("m1", "uno", "aether/uno-1", &wt1),
            expected("m2", "dos", "aether/dos-2", &wt2),
        ],
        Mode::Preauthorized,
    );
    let prepared = prepare(&SystemRunner, &item).unwrap();
    assert!(prepared.conflicts.is_empty());
    assert!(prepared.op.to_integrate.iter().any(|b| b == "aether/uno-1"), "{:?}", prepared.op.to_integrate);
    assert!(prepared.op.to_integrate.iter().any(|b| b == "aether/dos-2"), "{:?}", prepared.op.to_integrate);
    assert_eq!(prepared.op.to_integrate.len(), 2);

    assert_eq!(git(&t.repo, &["rev-parse", "refs/heads/main"]), base_before);
    assert_eq!(git(&t.repo, &["status", "--porcelain"]), status_before);
}

#[test]
fn prepare_takes_a_named_branch_that_is_checked_out_nowhere() {
    let t = repo_with_verify();
    let wt = add_mission_worktree(&t, "suelta", "aether/suelta-1");
    std::fs::write(wt.join("one.txt"), "uno\n").unwrap();
    git(&wt, &["add", "-A"]);
    git(&wt, &["commit", "-q", "-m", "add one"]);
    git(&t.repo, &["worktree", "remove", &wt.to_string_lossy()]);

    let item = sample_schedule(&t.repo, vec![expected("", "suelta", "aether/suelta-1", Path::new(""))], Mode::Preauthorized);
    let prepared = prepare(&SystemRunner, &item).unwrap();
    assert_eq!(prepared.op.to_integrate, ["aether/suelta-1"]);
}

// --- Block 2 (T2): chat tools, Radar confirmation for preauthorized, RULES ---

#[test]
fn rules_list_deferred_integration_tools_and_preserve_worktree_phrases() {
    use crate::aether::RULES;
    for tool in [
        "schedule_worktree_integration",
        "list_scheduled_integrations",
        "cancel_scheduled_integration",
    ] {
        assert!(RULES.contains(&format!("\"tool\":\"{tool}\"")), "missing tool in RULES: {tool}");
    }
    for phrase in [
        "worktrees_status",
        "worktrees_integrate_plan",
        "worktrees_integrate_apply",
        "one batch via integrate_agent_projects",
        "A recommendation is not a selected resolver",
        "resolve_worktree_conflicts",
        "Never push and never discard uncommitted user work.",
        "cuando terminen",
        "preauthorized",
        "publish_branches",
    ] {
        assert!(RULES.contains(phrase), "missing phrase in RULES: {phrase}");
    }
}

#[test]
fn every_engine_learns_that_the_whole_order_is_one_call() {
    use crate::aether::{native_tools, RULES};
    let native = native_tools::turn_rules();
    for rules in [RULES, native.as_str()] {
        let line = rules.lines().find(|l| l.contains("ramas cuando terminen y recompila")).expect("the order in the user's words");
        for piece in ["ONE schedule_worktree_integration call", "already finished", "stopped", "rebuild true", "mode preauthorized"] {
            assert!(line.contains(piece), "missing «{piece}»: {line}");
        }
    }
    let tools = native_tools::tools_for(false, "");
    let schema = &tools.iter().find(|t| t["name"] == "schedule_worktree_integration").unwrap()["inputSchema"];
    for names in ["branches", "wait_for"] {
        assert_eq!(schema["properties"][names]["items"]["type"], "string", "{names}: {schema}");
    }
    assert!(schema.get("required").is_none(), "naming nothing means every pending branch: {schema}");
}

#[test]
fn schedule_refuses_invalid_inputs_and_registers_nothing() {
    use crate::aether::worktree_tools::tests::{add_worktree, commit_file, harness, write_project_config};
    use crate::aether::Call;

    let repo = temp_repo();
    write_project_config(&repo.repo, json!([{ "run": ["git", "status"] }]), json!([]));
    let wt1 = add_worktree(&repo, "wt-1", "aether/uno-1");
    commit_file(&wt1, "a.txt", "a\n");

    let other_repo = temp_repo();
    write_project_config(&other_repo.repo, json!([{ "run": ["git", "status"] }]), json!([]));
    let wt_other = add_worktree(&other_repo, "wt-other", "aether/otra-2");
    commit_file(&wt_other, "b.txt", "b\n");

    let h = harness(&[], &repo.root);
    h.aether.missions.lock().unwrap().push(mission("m1", "uno", "aether/uno-1", &repo.repo, &wt1));
    h.aether.missions.lock().unwrap().push(mission("m2", "otra", "aether/otra-2", &other_repo.repo, &wt_other));

    let run = |args: Value| match h.aether.run_tool(&Call { tool: "schedule_worktree_integration".into(), args }, 16_000) {
        ToolOutcome::Result(r) => r,
        ToolOutcome::Ask(q) => panic!("expected refusal, got Ask: {q}"),
    };

    // Unknown mission.
    let res = run(json!({ "missions": ["no-existe"] }));
    assert!(res.starts_with("refused:") && res.contains("no-existe"), "{res}");

    // Mission of another repository.
    let res = run(json!({ "missions": ["m1", "m2"] }));
    assert!(res.starts_with("refused:") && (res.contains("mismo repositorio") || res.contains("repositorio")), "{res}");

    // `repo` that is not the missions' repository.
    let res = run(json!({ "missions": ["m1"], "repo": other_repo.repo.to_string_lossy() }));
    assert!(res.starts_with("refused:") && res.contains("repositorio"), "{res}");

    // Bad mode, bad strategy, bad verify.
    let res = run(json!({ "missions": ["m1"], "mode": "yolo" }));
    assert!(res.starts_with("refused:") && res.contains("yolo"), "{res}");

    let res = run(json!({ "missions": ["m1"], "strategy": "squash" }));
    assert!(res.starts_with("refused:") && res.contains("squash"), "{res}");

    let res = run(json!({ "missions": ["m1"], "verify": "mega" }));
    assert!(res.starts_with("refused:") && res.contains("mega"), "{res}");

    // Disallowed folder (other_repo is outside h's allowed root).
    let res = run(json!({ "missions": ["m2"] }));
    assert!(res.starts_with("refused:"), "{res}");

    assert!(h.aether.scheduled.list().is_empty(), "no refusal may register a schedule");
}

#[test]
fn schedule_confirm_when_ready_registers_without_pending_or_confirm_event() {
    use crate::aether::worktree_tools::tests::{add_worktree, commit_file, harness, write_project_config};
    use crate::aether::Call;

    let repo = temp_repo();
    write_project_config(&repo.repo, json!([{ "run": ["git", "status"] }]), json!([]));
    let wt1 = add_worktree(&repo, "wt-1", "aether/uno-1");
    commit_file(&wt1, "a.txt", "a\n");

    let h = harness(&[], &repo.root);
    h.aether.missions.lock().unwrap().push(mission("m1", "uno", "aether/uno-1", &repo.repo, &wt1));

    let outcome = h.aether.run_tool(
        &Call {
            tool: "schedule_worktree_integration".into(),
            args: json!({ "missions": ["uno"] }),
        },
        16_000,
    );
    let ToolOutcome::Result(text) = outcome else {
        panic!("confirm_when_ready must register without asking");
    };
    assert!(!text.starts_with("refused:"), "{text}");
    assert!(text.contains("uno") && text.contains("push"), "{text}");

    let list = h.aether.scheduled.list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].mode, Mode::ConfirmWhenReady);
    assert_eq!(list[0].status, Status::Waiting);
    assert_eq!(list[0].base, "main");
    assert!(h.aether.pending.lock().unwrap().is_none(), "no pending question");
    assert!(
        !h.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })),
        "no Confirm event emitted for confirm_when_ready"
    );
}

#[test]
fn schedule_preauthorized_requires_radar_confirm_registers_on_yes_and_not_on_no() {
    use crate::aether::worktree_tools::tests::{add_worktree, commit_file, harness, one_call, write_project_config};

    let repo = temp_repo();
    write_project_config(&repo.repo, json!([{ "run": ["git", "status"] }]), json!([]));
    let wt1 = add_worktree(&repo, "wt-1", "aether/uno-1");
    commit_file(&wt1, "a.txt", "a\n");

    let call = one_call(
        "schedule_worktree_integration",
        json!({ "missions": ["uno"], "mode": "preauthorized" }),
    );

    // First: reject with «no» -> registers nothing.
    let h_no = harness(&[&call], &repo.root);
    h_no.aether.missions.lock().unwrap().push(mission("m1", "uno", "aether/uno-1", &repo.repo, &wt1));
    let q = h_no.aether.say("cuando termine uno intégrala preautorizada").unwrap().reply;
    assert!(q.contains("main") && q.contains("publish_branches"), "{q}");
    assert!(h_no.aether.scheduled.list().is_empty(), "must not register before confirmation");
    assert!(
        h_no.events.lock().unwrap().iter().any(|e| matches!(
            e,
            AetherEvent::Confirm { title, .. } if title == "aether_schedule_integration"
        )),
        "must emit Confirm event with title aether_schedule_integration"
    );
    let rejected = h_no.aether.say("no").unwrap().reply;
    assert!(rejected.contains("Cancelado"), "{rejected}");
    assert!(h_no.aether.scheduled.list().is_empty(), "must not register after «no»");

    // Second: approve with «sí» -> registers as Preauthorized.
    let h_yes = harness(&[&call], &repo.root);
    h_yes.aether.missions.lock().unwrap().push(mission("m1", "uno", "aether/uno-1", &repo.repo, &wt1));
    let _q = h_yes.aether.say("cuando termine uno intégrala preautorizada").unwrap().reply;
    assert!(h_yes.aether.scheduled.list().is_empty(), "still not registered before «sí»");
    // Voice must never confirm it.
    assert!(
        !h_yes.aether.pending.lock().unwrap().as_ref().unwrap().voice_ok(),
        "voice must never confirm preauthorized registration"
    );
    let ok = h_yes.aether.say("sí").unwrap().reply;
    assert!(ok.starts_with("Hecho."), "{ok}");
    let list = h_yes.aether.scheduled.list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].mode, Mode::Preauthorized);
    assert_eq!(list[0].status, Status::Waiting);
    assert!(
        h_yes.memory.audit_list(10).iter().any(|a| a.action_kind == "aether_schedule_integration" && a.approved_by_user && a.execution_status == "ok"),
        "registration must be audited"
    );
}

#[test]
fn list_scheduled_integrations_works_in_read_only_host_and_returns_rows() {
    use crate::aether::worktree_tools::tests::{add_worktree, commit_file, harness, one_call, write_project_config};

    let repo = temp_repo();
    write_project_config(&repo.repo, json!([{ "run": ["git", "status"] }]), json!([]));
    let wt1 = add_worktree(&repo, "wt-1", "aether/uno-1");
    commit_file(&wt1, "a.txt", "a\n");

    let list_call = one_call("list_scheduled_integrations", json!({}));
    let h = harness(&[&list_call, r#"{"say":"Listadas."}"#], &repo.root);
    let sched = sample_schedule(
        &repo.repo,
        vec![expected("m1", "uno", "aether/uno-1", &wt1)],
        Mode::ConfirmWhenReady,
    );
    let id = sched.id.clone();
    h.aether.scheduled.add(sched);

    h.aether.restrict_fixture(true);
    let reply = h.aether.say("lista las integraciones programadas").unwrap().reply;
    assert_eq!(reply, "Listadas.");
    assert!(
        h.events.lock().unwrap().iter().any(|e| matches!(
            e,
            AetherEvent::Tool { tool, ok: true, .. } if tool == "list_scheduled_integrations"
        )),
        "list_scheduled_integrations must succeed in read-only access"
    );

    let ToolOutcome::Result(raw) = h.aether.run_tool(
        &crate::aether::Call { tool: "list_scheduled_integrations".into(), args: json!({}) },
        16_000,
    ) else {
        panic!("expected ToolOutcome::Result");
    };
    let parsed: Value = serde_json::from_str(&raw).expect("valid JSON");
    assert_eq!(parsed["count"], 1);
    assert_eq!(parsed["schedules"][0]["id"], id);
    assert!(parsed["note"].as_str().unwrap_or("").contains("no confiables"), "{parsed}");
}

#[test]
fn cancel_scheduled_integration_by_id_and_repo_cancels_only_waiting_and_refuses_second_cancel() {
    use crate::aether::worktree_tools::tests::{add_worktree, harness};
    use crate::aether::Call;

    let repo1 = temp_repo();
    let wt1 = add_worktree(&repo1, "wt-1", "aether/uno-1");
    let repo2 = temp_repo();
    let wt2 = add_worktree(&repo2, "wt-2", "aether/dos-2");

    let h = harness(&[], &repo1.root);

    let mut s_done = sample_schedule(&repo1.repo, vec![expected("m0", "cero", "aether/cero-0", &wt1)], Mode::ConfirmWhenReady);
    s_done.status = Status::Ready("ya lista".into());
    let done_id = s_done.id.clone();

    let s1 = sample_schedule(&repo1.repo, vec![expected("m1", "uno", "aether/uno-1", &wt1)], Mode::ConfirmWhenReady);
    let id1 = s1.id.clone();

    let s2 = sample_schedule(&repo2.repo, vec![expected("m2", "dos", "aether/dos-2", &wt2)], Mode::ConfirmWhenReady);
    let id2 = s2.id.clone();

    h.aether.scheduled.add(s_done);
    h.aether.scheduled.add(s1);
    h.aether.scheduled.add(s2);

    let cancel = |args: Value| match h.aether.run_tool(&Call { tool: "cancel_scheduled_integration".into(), args }, 16_000) {
        ToolOutcome::Result(r) => r,
        ToolOutcome::Ask(q) => panic!("cancel must not ask: {q}"),
    };

    // Missing both id and repo, or providing both -> refused.
    assert!(cancel(json!({})).starts_with("refused:"));
    assert!(cancel(json!({ "id": id1, "repo": repo1.repo.to_string_lossy() })).starts_with("refused:"));

    // Cancel by id.
    let ok1 = cancel(json!({ "id": id1 }));
    assert!(!ok1.starts_with("refused:") && ok1.contains(&id1) && ok1.to_lowercase().contains("no toqué git"), "{ok1}");

    // Second cancel of same id -> refused.
    let again1 = cancel(json!({ "id": id1 }));
    assert!(again1.starts_with("refused:"), "{again1}");

    // Cancel by repo on repo1: s_done is Ready (not Waiting) -> refused, s_done untouched.
    let none_left = cancel(json!({ "repo": repo1.repo.to_string_lossy() }));
    assert!(none_left.starts_with("refused:"), "{none_left}");
    assert_eq!(
        h.aether.scheduled.list().into_iter().find(|s| s.id == done_id).unwrap().status,
        Status::Ready("ya lista".into())
    );

    // Cancel by repo on repo2 -> cancels s2.
    let ok2 = cancel(json!({ "repo": repo2.repo.to_string_lossy() }));
    assert!(!ok2.starts_with("refused:") && ok2.contains(&id2) && ok2.to_lowercase().contains("no toqué git"), "{ok2}");

    // Second cancel by repo on repo2 -> refused.
    let again2 = cancel(json!({ "repo": repo2.repo.to_string_lossy() }));
    assert!(again2.starts_with("refused:"), "{again2}");
}

// --- Block 3 (T3): deterministic end-to-end tests (S4, S5) ---

#[derive(Debug, PartialEq, Eq)]
struct GitSnapshot {
    base_head: String,
    branch_tips: Vec<(String, String)>,
    refs: String,
    worktrees: String,
    base_status: String,
    worktree_statuses: Vec<(PathBuf, String)>,
}

impl GitSnapshot {
    fn capture(repo: &Path, base: &str, branches: &[(&str, &Path)]) -> Self {
        let base_head = git(repo, &["rev-parse", &format!("refs/heads/{base}")]);
        let branch_tips = branches
            .iter()
            .map(|(b, _)| ((*b).to_owned(), git(repo, &["rev-parse", &format!("refs/heads/{b}")])))
            .collect();
        let refs = git(repo, &["for-each-ref"]);
        let worktrees = git(repo, &["worktree", "list", "--porcelain"]);
        let base_status = git(repo, &["status", "--porcelain"]);
        let worktree_statuses = branches
            .iter()
            .map(|(_, wt)| (wt.to_path_buf(), git(wt, &["status", "--porcelain"])))
            .collect();
        Self {
            base_head,
            branch_tips,
            refs,
            worktrees,
            base_status,
            worktree_statuses,
        }
    }
}

fn fast_verify_config(repo: &Path) {
    use crate::aether::worktree_tools::tests::write_project_config;
    write_project_config(
        repo,
        json!([{ "run": ["git", "rev-parse", "--is-inside-work-tree"] }]),
        json!([]),
    );
}

fn list_schedules_public(h: &crate::aether::worktree_tools::tests::Harness) -> Value {
    let ToolOutcome::Result(raw) = h.aether.run_tool(
        &crate::aether::Call {
            tool: "list_scheduled_integrations".into(),
            args: json!({}),
        },
        16_000,
    ) else {
        panic!("list_scheduled_integrations must not ask for confirmation");
    };
    serde_json::from_str(&raw).expect("list_scheduled_integrations must return valid JSON")
}

fn settle_mission(
    h: &crate::aether::worktree_tools::tests::Harness,
    id: &str,
    settled: &str,
    failed: Option<&str>,
) {
    let mut missions = h.aether.missions.lock().unwrap();
    let m = missions
        .iter_mut()
        .find(|m| m.request.id == id)
        .unwrap_or_else(|| panic!("mission {id} not found"));
    m.settled = Some(settled.to_owned());
    m.failed = failed.map(str::to_owned);
}

fn wait_background_outcome(
    h: &crate::aether::worktree_tools::tests::Harness,
    within: std::time::Duration,
) -> String {
    let end = std::time::Instant::now() + within;
    loop {
        let said = h.events.lock().unwrap().iter().rev().find_map(|e| match e {
            AetherEvent::Say { text, is_final: true } if text.starts_with("Terminó la ") => {
                Some(text.clone())
            }
            _ => None,
        });
        if let Some(text) = said {
            let at = ["(en segundo plano). Hecho. ", "(en segundo plano). No pude hacerlo: "]
                .iter()
                .find_map(|mark| text.find(mark).map(|at| at + "(en segundo plano). ".len()))
                .unwrap_or_else(|| panic!("an outcome says how it ended: {text}"));
            return text[at..].to_owned();
        }
        assert!(std::time::Instant::now() < end, "no background outcome within {within:?}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn mission_review_in_chat_shows_findings_then_rejects_a_changed_tip() {
    use crate::aether::worktree_tools::tests::{add_worktree, commit_file, git_head, harness, one_call, write_project_config};

    let repo = temp_repo();
    write_project_config(&repo.repo, json!([{ "run": ["git", "rev-parse", "HEAD"] }]), json!([]));
    let base = git_head(&repo.repo);
    let branch = "aether/uno-1";
    let wt = add_worktree(&repo, "wt-one", branch);
    commit_file(&wt, "feature.txt", "first version");
    let reviewed = git_head(&wt);
    let call = one_call("worktrees_integrate_apply", json!({ "folder": repo.repo.to_string_lossy(), "keep": true }));
    let finding = "Falta cubrir el caso vacío en feature.txt";
    let h = harness(&[&call, finding], &repo.root);
    let mut m = mission("abc123", "uno", branch, &repo.repo, &wt);
    m.request.plan.commit_base = base.clone();
    m.request.task = "Cover empty input".into();
    h.aether.missions.lock().unwrap().push(m);

    let console = h.aether.console_events();
    let question = h.aether.say("integra la misión uno").unwrap().reply;
    assert!(question.contains(finding), "{question}");
    let told: Vec<ConsoleMessage> = console.try_iter().collect();
    // What comes later is read from the events again.
    *h.aether.console_events.lock().unwrap() = None;
    assert!(told.iter().any(|message| matches!(message, ConsoleMessage::Event(ConsoleEvent { event:
        AetherEvent::Confirm { parts, .. }, .. }) if parts.iter().any(|p|
            p.label == "Revisión independiente" && p.text.contains(finding))
    )), "the structured TUI card must show the actual finding");
    let reviews = told.iter().filter(|message| matches!(message, ConsoleMessage::Stage { stage: Stage::Review { mission, engine }, .. } if mission == "uno" && engine == "AGY")).count();
    assert_eq!(reviews, 1, "the chat says who reads the changes, and of which mission");
    assert_eq!(git_head(&repo.repo), base);
    assert_eq!(git_head(&wt), reviewed);

    commit_file(&wt, "later.txt", "not reviewed");
    let started = h.aether.say("sí").unwrap().reply;
    assert!(started.contains("en segundo plano"), "{started}");
    let result = wait_background_outcome(&h, std::time::Duration::from_secs(60));
    assert!(result.contains("cambió") && result.contains("confirmación"), "{result}");
    assert_eq!(git_head(&repo.repo), base);
    assert!(wt.join("later.txt").exists());
}

#[test]
fn e2e_s4_1_wait_for_two_missions_does_not_fire_with_one_and_fires_with_two() {
    use crate::aether::worktree_tools::tests::{add_worktree, commit_file, harness, one_call};

    let repo = temp_repo();
    fast_verify_config(&repo.repo);
    let wt1 = add_worktree(&repo, "wt-1", "aether/uno-1");
    let wt2 = add_worktree(&repo, "wt-2", "aether/dos-2");
    commit_file(&wt1, "one.txt", "uno\n");
    commit_file(&wt2, "two.txt", "dos\n");

    let sched_call = one_call(
        "schedule_worktree_integration",
        json!({ "missions": ["m1", "m2"] }),
    );
    let h = harness(&[&sched_call, r#"{"say":"Programada para cuando terminen ambas."}"#], &repo.root);
    {
        let mut ms = h.aether.missions.lock().unwrap();
        ms.push(mission("m1", "uno", "aether/uno-1", &repo.repo, &wt1));
        ms.push(mission("m2", "dos", "aether/dos-2", &repo.repo, &wt2));
    }

    let reply = h.aether.say("cuando terminen uno y dos, intégralas en main").unwrap().reply;
    assert_eq!(reply, "Programada para cuando terminen ambas.");

    let list0 = list_schedules_public(&h);
    assert_eq!(list0["count"], 1, "{list0}");
    assert_eq!(list0["waiting"], 1, "{list0}");
    assert_eq!(list0["schedules"][0]["status"], "waiting", "{list0}");

    // Settle only the first mission and tick -> must NOT fire.
    let events_before = h.events.lock().unwrap().len();
    let history_before = h.aether.history().len();
    settle_mission(&h, "m1", "el agente terminó (código 0)", None);
    h.aether.scheduled_tick();

    {
        let evs = h.events.lock().unwrap();
        assert!(
            !evs.iter().any(|e| matches!(e, AetherEvent::Confirm { .. })),
            "must not emit Confirm after only 1 of 2 missions settled: {evs:?}"
        );
        assert!(
            !evs[events_before..].iter().any(|e| matches!(e, AetherEvent::Say { .. })),
            "must not emit a chat Say after only 1 of 2 missions settled: {:?}",
            &evs[events_before..]
        );
    }
    assert_eq!(
        h.aether.history().len(),
        history_before,
        "no chat message recorded after 1 settled mission"
    );
    let list1 = list_schedules_public(&h);
    assert_eq!(list1["waiting"], 1, "{list1}");
    assert_eq!(list1["schedules"][0]["status"], "waiting", "{list1}");

    // Settle the second mission and tick -> MUST fire with a Confirm card naming both branches.
    settle_mission(&h, "m2", "el agente terminó (código 0)", None);
    h.aether.scheduled_tick();

    let (confirm_what, confirm_question) = {
        let evs = h.events.lock().unwrap();
        evs.iter()
            .find_map(|e| match e {
                AetherEvent::Confirm { title, what, question, .. }
                    if title == "aether_worktrees_integrate" =>
                {
                    Some((what.clone(), question.clone()))
                }
                _ => None,
            })
            .expect("expected Confirm event for aether_worktrees_integrate once both missions settled")
    };
    assert!(confirm_what.contains("aether/uno-1"), "Confirm card must name branch 1: {confirm_what}");
    assert!(confirm_what.contains("aether/dos-2"), "Confirm card must name branch 2: {confirm_what}");
    assert!(!confirm_question.is_empty(), "Confirm card must have a question");

    let new_say = h
        .events
        .lock()
        .unwrap()
        .iter()
        .skip(events_before)
        .find_map(|e| match e {
            AetherEvent::Say { text, is_final: true } => Some(text.clone()),
            _ => None,
        })
        .expect("expected final Say event announcing ready integration");
    assert!(new_say.contains(&confirm_question), "Say must include card question: {new_say}");
    assert!(
        h.aether
            .history()
            .iter()
            .any(|t| t.role == "aether" && t.text.contains(&confirm_question)),
        "stored history must record the ready chat message"
    );

    let list2 = list_schedules_public(&h);
    assert_eq!(list2["waiting"], 0, "{list2}");
    assert_eq!(list2["schedules"][0]["status"], "ready", "{list2}");
}

#[test]
fn e2e_s4_2_confirm_when_ready_plans_without_mutating_git_and_no_changes_nothing() {
    use crate::aether::worktree_tools::tests::{add_worktree, commit_file, harness, one_call};

    let repo = temp_repo();
    fast_verify_config(&repo.repo);
    let wt1 = add_worktree(&repo, "wt-1", "aether/uno-1");
    let wt2 = add_worktree(&repo, "wt-2", "aether/dos-2");
    commit_file(&wt1, "one.txt", "uno\n");
    commit_file(&wt2, "two.txt", "dos\n");

    let snap_before = GitSnapshot::capture(
        &repo.repo,
        "main",
        &[("aether/uno-1", &wt1), ("aether/dos-2", &wt2)],
    );

    let sched_call = one_call(
        "schedule_worktree_integration",
        json!({ "missions": ["m1", "m2"], "mode": "confirm_when_ready" }),
    );
    let h = harness(&[&sched_call, r#"{"say":"Programada en confirm_when_ready."}"#], &repo.root);
    {
        let mut ms = h.aether.missions.lock().unwrap();
        ms.push(mission("m1", "uno", "aether/uno-1", &repo.repo, &wt1));
        ms.push(mission("m2", "dos", "aether/dos-2", &repo.repo, &wt2));
    }

    h.aether.say("cuando terminen, prepara el plan").unwrap();
    let events_after_reg = h.events.lock().unwrap().len();

    settle_mission(&h, "m1", "el agente terminó (código 0)", None);
    settle_mission(&h, "m2", "el agente terminó (código 0)", None);
    h.aether.scheduled_tick();

    let (confirm_what, confirm_question) = {
        let evs = h.events.lock().unwrap();
        evs.iter()
            .find_map(|e| match e {
                AetherEvent::Confirm { title, what, question, .. }
                    if title == "aether_worktrees_integrate" =>
                {
                    Some((what.clone(), question.clone()))
                }
                _ => None,
            })
            .expect("expected Confirm card for aether_worktrees_integrate")
    };
    assert!(confirm_what.contains("aether/uno-1") && confirm_what.contains("aether/dos-2"), "{confirm_what}");

    let say_text = h
        .events
        .lock()
        .unwrap()
        .iter()
        .skip(events_after_reg)
        .find_map(|e| match e {
            AetherEvent::Say { text, is_final: true } => Some(text.clone()),
            _ => None,
        })
        .expect("expected Say message with card question");
    assert!(say_text.contains(&confirm_question), "chat message must carry card question: {say_text}");
    assert!(
        h.aether
            .history()
            .iter()
            .any(|t| t.role == "aether" && t.text.contains(&confirm_question)),
        "stored conversation must carry the card question"
    );

    let snap_after_card = GitSnapshot::capture(
        &repo.repo,
        "main",
        &[("aether/uno-1", &wt1), ("aether/dos-2", &wt2)],
    );
    assert_eq!(snap_after_card, snap_before, "confirm_when_ready must not mutate Git when card is raised");
    assert!(!repo.repo.join("one.txt").exists() && !repo.repo.join("two.txt").exists());

    // Answering «no» must still change nothing in Git and produce no approved integration audit row.
    let no_reply = h.aether.say("no").unwrap().reply;
    assert!(!no_reply.starts_with("Empecé") && !no_reply.starts_with("Hecho."), "{no_reply}");

    let snap_after_no = GitSnapshot::capture(
        &repo.repo,
        "main",
        &[("aether/uno-1", &wt1), ("aether/dos-2", &wt2)],
    );
    assert_eq!(snap_after_no, snap_before, "answering «no» must leave Git completely untouched");
    assert!(
        !h.memory
            .audit_list(20)
            .iter()
            .any(|a| a.action_kind == "aether_worktrees_integrate" && a.approved_by_user),
        "declining card must not create an approved integrate audit row"
    );
}

#[test]
fn e2e_s4_3_preauthorized_declined_at_registration_registers_nothing() {
    use crate::aether::worktree_tools::tests::{add_worktree, commit_file, harness, one_call};

    let repo = temp_repo();
    fast_verify_config(&repo.repo);
    let wt1 = add_worktree(&repo, "wt-1", "aether/uno-1");
    let wt2 = add_worktree(&repo, "wt-2", "aether/dos-2");
    commit_file(&wt1, "one.txt", "uno\n");
    commit_file(&wt2, "two.txt", "dos\n");
    let snap_before = GitSnapshot::capture(
        &repo.repo,
        "main",
        &[("aether/uno-1", &wt1), ("aether/dos-2", &wt2)],
    );

    let sched_call = one_call(
        "schedule_worktree_integration",
        json!({ "missions": ["m1", "m2"], "mode": "preauthorized" }),
    );
    let h = harness(&[&sched_call], &repo.root);
    {
        let mut ms = h.aether.missions.lock().unwrap();
        ms.push(mission("m1", "uno", "aether/uno-1", &repo.repo, &wt1));
        ms.push(mission("m2", "dos", "aether/dos-2", &repo.repo, &wt2));
    }

    h.aether.say("preautoriza integrar m1 y m2").unwrap();
    assert!(
        h.events.lock().unwrap().iter().any(|e| matches!(
            e,
            AetherEvent::Confirm { title, .. } if title == "aether_schedule_integration"
        )),
        "preauthorized must emit Confirm for aether_schedule_integration"
    );
    assert_eq!(
        list_schedules_public(&h)["count"],
        0,
        "list must stay empty before user confirms"
    );

    let declined = h.aether.say("no").unwrap().reply;
    assert!(!declined.starts_with("Hecho."), "{declined}");
    assert_eq!(
        list_schedules_public(&h)["count"],
        0,
        "declining preauthorized registration must register nothing"
    );

    // Even when both missions settle and tick runs, nothing happens.
    settle_mission(&h, "m1", "el agente terminó (código 0)", None);
    settle_mission(&h, "m2", "el agente terminó (código 0)", None);
    h.aether.scheduled_tick();

    assert_eq!(
        GitSnapshot::capture(&repo.repo, "main", &[("aether/uno-1", &wt1), ("aether/dos-2", &wt2)]),
        snap_before
    );
    assert!(
        !h.memory
            .audit_list(20)
            .iter()
            .any(|a| a.action_kind == "aether_worktrees_integrate"),
        "no integration audit row when registration was declined"
    );
}

#[test]
fn e2e_s4_3_preauthorized_confirms_integrates_into_base_and_never_pushes() {
    use crate::aether::worktree_tools::tests::{add_worktree, commit_file, harness, one_call};

    let repo = temp_repo();
    fast_verify_config(&repo.repo);

    // Local bare origin under the test's temp root; base pushed once during setup.
    let origin = repo.root.join("origin.git");
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "--bare", "-q"]);
    git(&repo.repo, &["remote", "add", "origin", &origin.to_string_lossy()]);
    git(&repo.repo, &["push", "-q", "-u", "origin", "main"]);

    let wt1 = add_worktree(&repo, "wt-1", "aether/uno-1");
    let wt2 = add_worktree(&repo, "wt-2", "aether/dos-2");
    commit_file(&wt1, "one.txt", "uno\n");
    commit_file(&wt2, "two.txt", "dos\n");

    let origin_before = git(&repo.repo, &["ls-remote", "origin"]);
    assert!(origin_before.contains("refs/heads/main"), "{origin_before}");
    assert!(!origin_before.contains("aether/uno-1") && !origin_before.contains("aether/dos-2"));

    let sched_call = one_call(
        "schedule_worktree_integration",
        json!({ "missions": ["m1", "m2"], "mode": "preauthorized" }),
    );
    let h = harness(&[&sched_call], &repo.root);
    {
        let mut ms = h.aether.missions.lock().unwrap();
        ms.push(mission("m1", "uno", "aether/uno-1", &repo.repo, &wt1));
        ms.push(mission("m2", "dos", "aether/dos-2", &repo.repo, &wt2));
    }

    h.aether.say("cuando terminen uno y dos, intégralas con preautorización").unwrap();
    assert!(
        h.events.lock().unwrap().iter().any(|e| matches!(
            e,
            AetherEvent::Confirm { title, .. } if title == "aether_schedule_integration"
        )),
        "expected Confirm event aether_schedule_integration"
    );
    assert_eq!(list_schedules_public(&h)["count"], 0, "list must be empty until «sí»");

    let confirmed = h.aether.say("sí").unwrap().reply;
    assert!(confirmed.starts_with("Hecho."), "{confirmed}");
    let list_waiting = list_schedules_public(&h);
    assert_eq!(list_waiting["count"], 1, "{list_waiting}");
    assert_eq!(list_waiting["schedules"][0]["mode"], "preauthorized");
    assert_eq!(list_waiting["schedules"][0]["status"], "waiting");

    // Settle both missions cleanly and tick -> background integration starts and completes.
    settle_mission(&h, "m1", "el agente terminó (código 0)", None);
    settle_mission(&h, "m2", "el agente terminó (código 0)", None);
    h.aether.scheduled_tick();

    let list_started = list_schedules_public(&h);
    assert_eq!(list_started["schedules"][0]["status"], "started", "{list_started}");

    let outcome = wait_background_outcome(&h, std::time::Duration::from_secs(120));
    assert!(
        outcome.starts_with("Hecho. Integración completada"),
        "expected completed integration outcome, got: {outcome}"
    );
    assert!(outcome.contains("aether/uno-1") && outcome.contains("aether/dos-2"), "{outcome}");

    assert_eq!(
        std::fs::read_to_string(repo.repo.join("one.txt")).unwrap().replace("\r\n", "\n"),
        "uno\n"
    );
    assert_eq!(
        std::fs::read_to_string(repo.repo.join("two.txt")).unwrap().replace("\r\n", "\n"),
        "dos\n"
    );

    assert!(
        h.memory.audit_list(20).iter().any(|a| {
            a.action_kind == "aether_worktrees_integrate"
                && a.approved_by_user
                && a.execution_status == "ok"
        }),
        "expected approved ok audit row for aether_worktrees_integrate: {:?}",
        h.memory.audit_list(20)
    );
    assert!(
        h.aether
            .history()
            .iter()
            .any(|t| t.role == "aether" && t.text.contains("Hecho. Integración completada")),
        "stored history must record the background integration completion"
    );

    // Must NEVER push: origin is byte-identical before and after, with no mission branch.
    let origin_after = git(&repo.repo, &["ls-remote", "origin"]);
    assert_eq!(origin_after, origin_before, "preauthorized integration must never push to origin");
    assert!(!origin_after.contains("aether/uno-1") && !origin_after.contains("aether/dos-2"));
}

#[test]
fn e2e_s4_4a_preauthorized_safe_brake_when_mission_fails() {
    use crate::aether::worktree_tools::tests::{add_worktree, commit_file, harness, one_call};

    let repo = temp_repo();
    fast_verify_config(&repo.repo);
    let wt1 = add_worktree(&repo, "wt-1", "aether/uno-1");
    let wt2 = add_worktree(&repo, "wt-2", "aether/dos-2");
    commit_file(&wt1, "one.txt", "uno\n");
    commit_file(&wt2, "two.txt", "dos\n");

    let sched_call = one_call(
        "schedule_worktree_integration",
        json!({ "missions": ["m1", "m2"], "mode": "preauthorized" }),
    );
    let h = harness(&[&sched_call], &repo.root);
    {
        let mut ms = h.aether.missions.lock().unwrap();
        ms.push(mission("m1", "uno", "aether/uno-1", &repo.repo, &wt1));
        ms.push(mission("m2", "dos", "aether/dos-2", &repo.repo, &wt2));
    }

    h.aether.say("preautoriza integrar m1 y m2").unwrap();
    assert!(h.aether.say("sí").unwrap().reply.starts_with("Hecho."));

    let snap_before = GitSnapshot::capture(
        &repo.repo,
        "main",
        &[("aether/uno-1", &wt1), ("aether/dos-2", &wt2)],
    );
    let events_before = h.events.lock().unwrap().len();

    settle_mission(&h, "m1", "el agente terminó (código 0)", None);
    settle_mission(
        &h,
        "m2",
        "el agente terminó (código 2)",
        Some("el agente terminó (código 2)"),
    );
    h.aether.scheduled_tick();

    let list = list_schedules_public(&h);
    assert_eq!(list["schedules"][0]["status"], "blocked", "{list}");

    let say_text = h
        .events
        .lock()
        .unwrap()
        .iter()
        .skip(events_before)
        .find_map(|e| match e {
            AetherEvent::Say { text, is_final: true } => Some(text.clone()),
            _ => None,
        })
        .expect("expected blocked Say message");
    assert!(say_text.contains("código 2") && say_text.contains("terminó con error"), "{say_text}");
    assert!(say_text.contains("No toqué Git"), "{say_text}");
    assert!(
        h.aether.history().iter().any(|t| t.role == "aether" && t.text.contains("código 2") && t.text.contains("No toqué Git")),
        "history must record the blocked message"
    );
    assert!(
        !h.events.lock().unwrap().iter().any(|e| matches!(
            e,
            AetherEvent::Say { text, .. } if text.contains("Empecé la integración")
        )),
        "no background integration may start"
    );
    assert!(
        !h.memory
            .audit_list(20)
            .iter()
            .any(|a| a.action_kind == "aether_worktrees_integrate"),
        "no integrate audit row on safe brake"
    );
    assert_eq!(
        GitSnapshot::capture(&repo.repo, "main", &[("aether/uno-1", &wt1), ("aether/dos-2", &wt2)]),
        snap_before
    );
}

#[test]
fn e2e_s4_4b_preauthorized_safe_brake_when_worktree_has_uncommitted_changes() {
    use crate::aether::worktree_tools::tests::{add_worktree, commit_file, harness, one_call};

    let repo = temp_repo();
    fast_verify_config(&repo.repo);
    let wt1 = add_worktree(&repo, "wt-1", "aether/uno-1");
    let wt2 = add_worktree(&repo, "wt-2", "aether/dos-2");
    commit_file(&wt1, "one.txt", "uno\n");
    commit_file(&wt2, "two.txt", "dos\n");

    let sched_call = one_call(
        "schedule_worktree_integration",
        json!({ "missions": ["m1", "m2"], "mode": "preauthorized" }),
    );
    let h = harness(&[&sched_call], &repo.root);
    {
        let mut ms = h.aether.missions.lock().unwrap();
        ms.push(mission("m1", "uno", "aether/uno-1", &repo.repo, &wt1));
        ms.push(mission("m2", "dos", "aether/dos-2", &repo.repo, &wt2));
    }

    h.aether.say("preautoriza integrar m1 y m2").unwrap();
    assert!(h.aether.say("sí").unwrap().reply.starts_with("Hecho."));

    // Uncommitted file left in wt2 before missions settle.
    let dirty_file = wt2.join("wip.txt");
    std::fs::write(&dirty_file, "trabajo sin commitear\n").unwrap();

    let snap_before = GitSnapshot::capture(
        &repo.repo,
        "main",
        &[("aether/uno-1", &wt1), ("aether/dos-2", &wt2)],
    );
    let events_before = h.events.lock().unwrap().len();

    settle_mission(&h, "m1", "el agente terminó (código 0)", None);
    settle_mission(&h, "m2", "el agente terminó (código 0)", None);
    h.aether.scheduled_tick();

    let list = list_schedules_public(&h);
    assert_eq!(list["schedules"][0]["status"], "blocked", "{list}");

    let say_text = h
        .events
        .lock()
        .unwrap()
        .iter()
        .skip(events_before)
        .find_map(|e| match e {
            AetherEvent::Say { text, is_final: true } => Some(text.clone()),
            _ => None,
        })
        .expect("expected blocked Say message");
    assert!(say_text.contains("sin commitear"), "{say_text}");
    assert!(say_text.contains("No toqué Git"), "{say_text}");
    assert!(
        h.aether.history().iter().any(|t| t.role == "aether" && t.text.contains("sin commitear")),
        "history must record the blocked message"
    );
    assert_eq!(
        std::fs::read_to_string(&dirty_file).unwrap(),
        "trabajo sin commitear\n",
        "uncommitted file must be preserved untouched"
    );
    assert!(
        !h.events.lock().unwrap().iter().any(|e| matches!(
            e,
            AetherEvent::Say { text, .. } if text.contains("Empecé la integración")
        )),
        "no background integration may start"
    );
    assert!(
        !h.memory
            .audit_list(20)
            .iter()
            .any(|a| a.action_kind == "aether_worktrees_integrate"),
        "no integrate audit row on safe brake"
    );
    assert_eq!(
        GitSnapshot::capture(&repo.repo, "main", &[("aether/uno-1", &wt1), ("aether/dos-2", &wt2)]),
        snap_before
    );
}

#[test]
fn e2e_s4_4c_preauthorized_safe_brake_when_mission_branches_conflict() {
    use crate::aether::worktree_tools::tests::{add_worktree, commit_file, harness, one_call};

    let repo = temp_repo();
    fast_verify_config(&repo.repo);
    commit_file(&repo.repo, "shared.txt", "linea base\n");

    let wt1 = add_worktree(&repo, "wt-1", "aether/uno-1");
    let wt2 = add_worktree(&repo, "wt-2", "aether/dos-2");
    // Each branch is clean against main, but they conflict with each other on shared.txt.
    commit_file(&wt1, "shared.txt", "cambio de uno\n");
    commit_file(&wt2, "shared.txt", "cambio de dos\n");

    let sched_call = one_call(
        "schedule_worktree_integration",
        json!({ "missions": ["m1", "m2"], "mode": "preauthorized" }),
    );
    let h = harness(&[&sched_call], &repo.root);
    {
        let mut ms = h.aether.missions.lock().unwrap();
        ms.push(mission("m1", "uno", "aether/uno-1", &repo.repo, &wt1));
        ms.push(mission("m2", "dos", "aether/dos-2", &repo.repo, &wt2));
    }

    h.aether.say("preautoriza integrar m1 y m2").unwrap();
    assert!(h.aether.say("sí").unwrap().reply.starts_with("Hecho."));

    let snap_before = GitSnapshot::capture(
        &repo.repo,
        "main",
        &[("aether/uno-1", &wt1), ("aether/dos-2", &wt2)],
    );
    let events_before = h.events.lock().unwrap().len();

    settle_mission(&h, "m1", "el agente terminó (código 0)", None);
    settle_mission(&h, "m2", "el agente terminó (código 0)", None);
    h.aether.scheduled_tick();

    let list = list_schedules_public(&h);
    assert_eq!(list["schedules"][0]["status"], "blocked", "{list}");

    let say_text = h
        .events
        .lock()
        .unwrap()
        .iter()
        .skip(events_before)
        .find_map(|e| match e {
            AetherEvent::Say { text, is_final: true } => Some(text.clone()),
            _ => None,
        })
        .expect("expected blocked Say message");
    assert!(say_text.contains("conflicto") && say_text.contains("shared.txt"), "{say_text}");
    assert!(say_text.contains("resolve_worktree_conflicts"), "{say_text}");
    assert!(say_text.contains("No toqué Git"), "{say_text}");
    assert!(
        h.aether
            .history()
            .iter()
            .any(|t| t.role == "aether" && t.text.contains("resolve_worktree_conflicts")),
        "history must record the conflict block"
    );
    assert!(
        !h.events.lock().unwrap().iter().any(|e| matches!(
            e,
            AetherEvent::Say { text, .. } if text.contains("Empecé la integración")
        )),
        "no background integration may start"
    );
    assert!(
        !h.memory
            .audit_list(20)
            .iter()
            .any(|a| a.action_kind == "aether_worktrees_integrate"),
        "no integrate audit row on conflict safe brake"
    );
    assert_eq!(
        GitSnapshot::capture(&repo.repo, "main", &[("aether/uno-1", &wt1), ("aether/dos-2", &wt2)]),
        snap_before
    );
}

#[test]
fn e2e_s4_5_list_and_cancel_by_id_prevents_firing_when_missions_settle() {
    use crate::aether::worktree_tools::tests::{add_worktree, commit_file, harness, one_call};

    let repo = temp_repo();
    fast_verify_config(&repo.repo);
    let wt1 = add_worktree(&repo, "wt-1", "aether/uno-1");
    let wt2 = add_worktree(&repo, "wt-2", "aether/dos-2");
    commit_file(&wt1, "one.txt", "uno\n");
    commit_file(&wt2, "two.txt", "dos\n");
    let snap_before = GitSnapshot::capture(
        &repo.repo,
        "main",
        &[("aether/uno-1", &wt1), ("aether/dos-2", &wt2)],
    );

    let sched_call = one_call(
        "schedule_worktree_integration",
        json!({ "missions": ["m1", "m2"], "mode": "confirm_when_ready" }),
    );
    let list_call = one_call("list_scheduled_integrations", json!({}));
    let h = harness(
        &[
            &sched_call,
            r#"{"say":"Programada."}"#,
            &list_call,
            r#"{"say":"Aquí está tu lista."}"#,
        ],
        &repo.root,
    );
    {
        let mut ms = h.aether.missions.lock().unwrap();
        ms.push(mission("m1", "uno", "aether/uno-1", &repo.repo, &wt1));
        ms.push(mission("m2", "dos", "aether/dos-2", &repo.repo, &wt2));
    }

    assert_eq!(h.aether.say("programa integrar m1 y m2").unwrap().reply, "Programada.");
    assert_eq!(h.aether.say("qué hay programado").unwrap().reply, "Aquí está tu lista.");

    let list_before = list_schedules_public(&h);
    assert_eq!(list_before["count"], 1, "{list_before}");
    let row = &list_before["schedules"][0];
    let id = row["id"].as_str().expect("id string").to_owned();
    assert_eq!(row["status"], "waiting");
    assert_eq!(row["mode"], "confirm_when_ready");
    assert_eq!(row["base"], "main");
    let branches: Vec<&str> = row["branches"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(branches, vec!["aether/uno-1", "aether/dos-2"]);

    // Cancel by id through the public tool.
    let ToolOutcome::Result(cancel_msg) = h.aether.run_tool(
        &crate::aether::Call {
            tool: "cancel_scheduled_integration".into(),
            args: json!({ "id": id }),
        },
        16_000,
    ) else {
        panic!("cancel_scheduled_integration must not ask");
    };
    assert!(!cancel_msg.starts_with("refused:") && cancel_msg.contains(&id), "{cancel_msg}");

    let list_after_cancel = list_schedules_public(&h);
    assert_eq!(list_after_cancel["waiting"], 0, "{list_after_cancel}");
    assert_eq!(list_after_cancel["schedules"][0]["status"], "cancelled", "{list_after_cancel}");

    // Both missions settle and tick runs -> no Confirm, no new Say/history, no audit row, Git unchanged.
    let events_before_tick = h.events.lock().unwrap().len();
    let history_before_tick = h.aether.history().len();
    settle_mission(&h, "m1", "el agente terminó (código 0)", None);
    settle_mission(&h, "m2", "el agente terminó (código 0)", None);
    h.aether.scheduled_tick();

    {
        let evs = h.events.lock().unwrap();
        assert!(
            !evs.iter().any(|e| matches!(e, AetherEvent::Confirm { .. })),
            "cancelled schedule must not emit Confirm: {evs:?}"
        );
        assert!(
            !evs[events_before_tick..].iter().any(|e| matches!(e, AetherEvent::Say { .. })),
            "cancelled schedule must not emit a new chat Say: {:?}",
            &evs[events_before_tick..]
        );
    }
    assert_eq!(h.aether.history().len(), history_before_tick);
    assert!(
        !h.memory
            .audit_list(20)
            .iter()
            .any(|a| a.action_kind == "aether_worktrees_integrate"),
        "cancelled schedule must not create an integrate audit row"
    );
    assert_eq!(
        GitSnapshot::capture(&repo.repo, "main", &[("aether/uno-1", &wt1), ("aether/dos-2", &wt2)]),
        snap_before
    );
}

#[test]
fn e2e_s4_5_list_and_cancel_by_repo_prevents_firing_when_missions_settle() {
    use crate::aether::worktree_tools::tests::{add_worktree, commit_file, harness, one_call};

    let repo = temp_repo();
    fast_verify_config(&repo.repo);
    let wt1 = add_worktree(&repo, "wt-1", "aether/uno-1");
    let wt2 = add_worktree(&repo, "wt-2", "aether/dos-2");
    commit_file(&wt1, "one.txt", "uno\n");
    commit_file(&wt2, "two.txt", "dos\n");
    let snap_before = GitSnapshot::capture(
        &repo.repo,
        "main",
        &[("aether/uno-1", &wt1), ("aether/dos-2", &wt2)],
    );

    let sched_call = one_call(
        "schedule_worktree_integration",
        json!({ "missions": ["m1", "m2"], "mode": "confirm_when_ready" }),
    );
    let list_call = one_call("list_scheduled_integrations", json!({}));
    let cancel_call = one_call(
        "cancel_scheduled_integration",
        json!({ "repo": repo.repo.to_string_lossy() }),
    );
    let h = harness(
        &[
            &sched_call,
            r#"{"say":"Programada."}"#,
            &list_call,
            r#"{"say":"Listada."}"#,
            &cancel_call,
            r#"{"say":"Cancelada por repo."}"#,
        ],
        &repo.root,
    );
    {
        let mut ms = h.aether.missions.lock().unwrap();
        ms.push(mission("m1", "uno", "aether/uno-1", &repo.repo, &wt1));
        ms.push(mission("m2", "dos", "aether/dos-2", &repo.repo, &wt2));
    }

    assert_eq!(h.aether.say("programa m1 y m2").unwrap().reply, "Programada.");
    assert_eq!(h.aether.say("lista").unwrap().reply, "Listada.");
    let list_before = list_schedules_public(&h);
    assert_eq!(list_before["schedules"][0]["status"], "waiting");
    assert_eq!(list_before["schedules"][0]["mode"], "confirm_when_ready");
    assert_eq!(list_before["schedules"][0]["base"], "main");

    assert_eq!(h.aether.say("cancela la del repo").unwrap().reply, "Cancelada por repo.");
    let list_after_cancel = list_schedules_public(&h);
    assert_eq!(list_after_cancel["waiting"], 0, "{list_after_cancel}");
    assert_eq!(list_after_cancel["schedules"][0]["status"], "cancelled", "{list_after_cancel}");

    let events_before_tick = h.events.lock().unwrap().len();
    let history_before_tick = h.aether.history().len();
    settle_mission(&h, "m1", "el agente terminó (código 0)", None);
    settle_mission(&h, "m2", "el agente terminó (código 0)", None);
    h.aether.scheduled_tick();

    {
        let evs = h.events.lock().unwrap();
        assert!(!evs.iter().any(|e| matches!(e, AetherEvent::Confirm { .. })), "{evs:?}");
        assert!(
            !evs[events_before_tick..].iter().any(|e| matches!(e, AetherEvent::Say { .. })),
            "{:?}",
            &evs[events_before_tick..]
        );
    }
    assert_eq!(h.aether.history().len(), history_before_tick);
    assert!(
        !h.memory
            .audit_list(20)
            .iter()
            .any(|a| a.action_kind == "aether_worktrees_integrate")
    );
    assert_eq!(
        GitSnapshot::capture(&repo.repo, "main", &[("aether/uno-1", &wt1), ("aether/dos-2", &wt2)]),
        snap_before
    );
}

#[test]
fn e2e_automatic_path_attached_aether_fires_when_missions_already_settled() {
    use crate::aether::worktree_tools::tests::{add_worktree, commit_file, harness, one_call};

    let repo = temp_repo();
    fast_verify_config(&repo.repo);
    let wt1 = add_worktree(&repo, "wt-1", "aether/uno-1");
    let wt2 = add_worktree(&repo, "wt-2", "aether/dos-2");
    commit_file(&wt1, "one.txt", "uno\n");
    commit_file(&wt2, "two.txt", "dos\n");

    let sched_call = one_call(
        "schedule_worktree_integration",
        json!({ "missions": ["m1", "m2"], "mode": "confirm_when_ready" }),
    );
    let h = harness(&[&sched_call, r#"{"say":"Programada."}"#], &repo.root);
    h.aether.attach();
    {
        let mut ms = h.aether.missions.lock().unwrap();
        let mut m1 = mission("m1", "uno", "aether/uno-1", &repo.repo, &wt1);
        let mut m2 = mission("m2", "dos", "aether/dos-2", &repo.repo, &wt2);
        m1.settled = Some("el agente terminó (código 0)".into());
        m2.settled = Some("el agente terminó (código 0)".into());
        ms.push(m1);
        ms.push(m2);
    }

    assert_eq!(h.aether.say("programa m1 y m2").unwrap().reply, "Programada.");

    // Poll h.events with a bounded timeout for the Confirm card spawned by registration's own thread.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let (confirm_what, confirm_question) = loop {
        let found = h.events.lock().unwrap().iter().find_map(|e| match e {
            AetherEvent::Confirm { title, what, question, .. }
                if title == "aether_worktrees_integrate" =>
            {
                Some((what.clone(), question.clone()))
            }
            _ => None,
        });
        if let Some(pair) = found {
            break pair;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "attached Aether did not emit Confirm card from registration thread within 30s"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    };

    assert!(confirm_what.contains("aether/uno-1") && confirm_what.contains("aether/dos-2"), "{confirm_what}");
    assert!(!confirm_question.is_empty());

    // Wait briefly for the transition to Ready and the Say event right after ask_op.
    let say_deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let has_say = h.events.lock().unwrap().iter().any(|e| matches!(
            e,
            AetherEvent::Say { text, is_final: true } if text.contains(&confirm_question)
        ));
        let list = list_schedules_public(&h);
        if has_say && list["schedules"][0]["status"] == "ready" {
            break;
        }
        assert!(
            std::time::Instant::now() < say_deadline,
            "expected ready status and Say with question; list={list}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// Cancels every waiting schedule whenever git is asked for a `merge-tree`, which `prepare` runs while it reads git: a
/// cancel that lands while a due schedule prepares. Asking for the batch runs one too, with nothing waiting yet.
struct CancelWhilePreparing {
    schedules: Schedules,
}

impl Runner for CancelWhilePreparing {
    fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        if args.iter().any(|a| a == "merge-tree") {
            self.schedules.cancel_all("cancelada por el usuario").unwrap();
        }
        SystemRunner.run(program, args, cwd)
    }
}

/// S2/S5: a pre-authorized schedule cancelled (or stopped by «parar todo») while it prepares never starts: the cancel
/// wins, nothing is integrated and no integration is audited.
#[test]
fn a_preauthorized_schedule_cancelled_while_it_prepares_never_starts_the_integration() {
    use crate::aether::worktree_tools::tests::{add_worktree, commit_file, harness, one_call};

    let repo = temp_repo();
    fast_verify_config(&repo.repo);
    let wt1 = add_worktree(&repo, "wt-1", "aether/uno-1");
    let wt2 = add_worktree(&repo, "wt-2", "aether/dos-2");
    commit_file(&wt1, "one.txt", "uno\n");
    commit_file(&wt2, "two.txt", "dos\n");

    let sched_call = one_call(
        "schedule_worktree_integration",
        json!({ "missions": ["m1", "m2"], "mode": "preauthorized" }),
    );
    let mut h = harness(&[&sched_call], &repo.root);
    let schedules = h.aether.scheduled.clone();
    std::sync::Arc::get_mut(&mut h.aether).expect("the fixture owns the engine").runner =
        std::sync::Arc::new(CancelWhilePreparing { schedules });
    {
        let mut ms = h.aether.missions.lock().unwrap();
        ms.push(mission("m1", "uno", "aether/uno-1", &repo.repo, &wt1));
        ms.push(mission("m2", "dos", "aether/dos-2", &repo.repo, &wt2));
    }
    h.aether.say("preautoriza integrar m1 y m2").unwrap();
    assert!(h.aether.say("sí").unwrap().reply.starts_with("Hecho."));

    let snap_before = GitSnapshot::capture(&repo.repo, "main", &[("aether/uno-1", &wt1), ("aether/dos-2", &wt2)]);
    let events_before = h.events.lock().unwrap().len();
    settle_mission(&h, "m1", "el agente terminó (código 0)", None);
    settle_mission(&h, "m2", "el agente terminó (código 0)", None);
    h.aether.scheduled_tick();

    let list = list_schedules_public(&h);
    assert_eq!(list["schedules"][0]["status"], "cancelled", "{list}");
    assert!(
        !h.events.lock().unwrap().iter().skip(events_before).any(|e| matches!(
            e,
            AetherEvent::Say { text, .. } if text.contains("Empecé la integración") || text.contains("iniciada")
        )),
        "a cancelled schedule never starts"
    );
    assert!(h.aether.background.running().is_empty(), "no background job");
    assert!(
        !h.memory.audit_list(20).iter().any(|a| a.action_kind == "aether_worktrees_integrate"),
        "no integration audited"
    );
    assert_eq!(GitSnapshot::capture(&repo.repo, "main", &[("aether/uno-1", &wt1), ("aether/dos-2", &wt2)]), snap_before);
}
