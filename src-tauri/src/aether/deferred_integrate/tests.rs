use super::*;
use crate::aether::dispatch::tools::{Mission, MissionRequest};
use crate::aether::dispatch::watch::Settled;
use crate::aether::dispatch::worktree::Plan;
use crate::aether::dispatch::worktree_tests::{git, temp_repo, TempRepo};
use crate::aether::workspace::SystemRunner;
use aether_worktrees::{config, integrate};
use std::path::{Path, PathBuf};

fn expected(id: &str, slug: &str, branch: &str, wt: &Path) -> Expected {
    Expected {
        mission: id.into(),
        slug: slug.into(),
        branch: branch.into(),
        worktree: wt.to_path_buf(),
    }
}

fn mission(id: &str, slug: &str, branch: &str, repo: &Path, wt: &Path) -> Mission {
    Mission {
        request: MissionRequest {
            id: id.into(),
            plan: Plan {
                repo: repo.to_path_buf(),
                path: wt.to_path_buf(),
                branch: branch.into(),
                slug: slug.into(),
                commit_base: "deadbee".into(),
                source_branch: Some("main".into()),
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
        },
        hosted: format!("h-{id}"),
        started_ms: 1,
        settled: None,
        failed: None,
        merged: None,
        discarded: false,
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
fn decide_cancels_when_a_mission_is_discarded_or_removed() {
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
    let m1 = mission("m1", "uno", "aether/uno-1", repo, wt1);
    let mut m2 = mission("m2", "dos", "aether/dos-2", repo, wt2);
    m2.discarded = true;

    match decide(&item, &[m1.clone(), m2]) {
        Decision::Cancel(why) => assert!(why.contains("/discard"), "{why}"),
        other => panic!("expected Cancel for discarded mission, got {other:?}"),
    }

    match decide(&item, &[m1]) {
        Decision::Cancel(why) => assert!(why.contains("ya no está registrada"), "{why}"),
        other => panic!("expected Cancel for missing mission, got {other:?}"),
    }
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
fn failure_of_flags_only_nonzero_exit_and_timeout() {
    assert!(failure_of(&Settled::Exited(Some(1))).is_some());
    assert!(failure_of(&Settled::TimedOut).is_some());
    assert!(failure_of(&Settled::Exited(Some(0))).is_none());
    assert!(failure_of(&Settled::Exited(None)).is_none());
    assert!(failure_of(&Settled::Gone).is_none());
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
    assert!(reg.cancel_by_id("int-000001", "cancelada").is_empty());

    // cancel_by_repo matches same folder however spelled (e.g. with trailing dot) and only Waiting ones.
    let alt_spelling = t.repo.join(".");
    let cancelled = reg.cancel_by_repo(&alt_spelling, "cancelada por repo");
    assert_eq!(cancelled.len(), 1);
    assert_eq!(cancelled[0].id, "int-000002");

    // cancel_by_id on remaining waiting item.
    let cancelled_3 = reg.cancel_by_id("int-000003", "por id");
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
fn list_scheduled_integrations_works_in_plan_mode_and_returns_rows() {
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

    h.aether.set_plan_mode(true);
    let reply = h.aether.say("lista las integraciones programadas").unwrap().reply;
    assert_eq!(reply, "Listadas.");
    assert!(
        h.events.lock().unwrap().iter().any(|e| matches!(
            e,
            AetherEvent::Tool { tool, ok: true, .. } if tool == "list_scheduled_integrations"
        )),
        "list_scheduled_integrations must succeed in plan mode"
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
