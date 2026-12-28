//! odd/tasks/aether-c7-adhoc-folders.md T2 (S3, S7): `dispatch_mission` with `isolation: "folder"` launches an agent
//! directly in an authorized folder that is not a Git repository: always asked, with the no-worktree sentence on the
//! card, no git command, tracked in `mission_status` as a folder mission, and nothing to merge or discard.
use super::*;
use crate::aether::direct::Direct;

const SENTENCE: &str = "Sin worktree Git: el agente trabaja directamente sobre esta carpeta (sin rama aislada)";
const TASK: &str = "agrega un test";

fn every_switch() -> AutonomySettings {
    AutonomySettings { enabled: true, auto_message: true, auto_kill: true, auto_spawn: true, auto_create: true, ..AutonomySettings::default() }
}

fn args(folder: &str, extra: serde_json::Value) -> String {
    let mut a = serde_json::json!({"repo": folder, "program": "claude", "slug": "notas", "task": TASK, "isolation": "folder"});
    a.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    a.to_string()
}

fn spawned(b: &Build2) -> Vec<(String, String)> { b.host.spawned.lock().unwrap().clone() }

fn refused(b: &Build2, folder: &str, extra: serde_json::Value) -> String {
    b.seq.replies.lock().unwrap().extend([call("dispatch_mission", &args(folder, extra)), DONE.into()]);
    b.aether.say("lanza").unwrap();
    results(b)
}

/// Everything the model was told so far: a refusal is fed back (and nudged) in the prompts after the call.
fn results(b: &Build2) -> String { b.seq.prompts.lock().unwrap().join("
") }

fn same(a: &str, b: &str) -> bool { crate::assistant::norm(a) == crate::assistant::norm(b) }

#[test]
fn a_folder_mission_asks_once_with_the_exact_sentence_the_program_folder_and_task_and_runs_no_git() {
    let b = build(vec![], none());
    let folder = b.project("notas");
    b.seq.replies.lock().unwrap().push_back(call("dispatch_mission", &args(&folder, serde_json::json!({}))));
    let q = b.aether.say("lanza un agente en notas").unwrap().reply;
    assert!(q.contains(SENTENCE), "{q}");
    assert!(q.contains("Claude Code") && q.contains(&folder) && q.contains(TASK), "{q}");
    assert!(!q.contains("crear un worktree aislado"), "{q}");
    let cards: Vec<_> = b.events.lock().unwrap().iter().filter_map(|e| if let AetherEvent::Confirm { what, parts, .. } = e { Some((what.clone(), parts.clone())) } else { None }).collect();
    assert_eq!(cards.len(), 1, "one card");
    assert!(cards[0].0.contains(SENTENCE), "{:?}", cards[0].0);
    assert!(spawned(&b).is_empty() && b.cmds.calls().is_empty(), "asking runs nothing: {:?}", b.cmds.calls());
    assert!(b.memory.audit_list(10).iter().all(|e| e.action_kind != "aether_dispatch_mission"), "asking leaves no audit row");
}

#[test]
fn after_the_yes_the_agent_starts_in_the_folder_itself_audited_tracked_and_without_any_git_command() {
    let b = build(vec![], none());
    let folder = b.project("notas");
    b.seq.replies.lock().unwrap().push_back(call("dispatch_mission", &args(&folder, serde_json::json!({}))));
    b.aether.say("lanza un agente en notas").unwrap();
    let done = b.aether.say("sí").unwrap().reply;
    assert!(done.starts_with("Hecho.") && done.contains("directamente en la carpeta") && !done.contains("Creé el worktree"), "{done}");
    let started = spawned(&b);
    assert_eq!(started.len(), 1, "{started:?}");
    assert!(same(&started[0].1, &folder), "cwd is the folder itself: {started:?}");
    assert!(b.cmds.calls().is_empty(), "no git command ran: {:?}", b.cmds.calls());
    assert_eq!(b.memory.audit_list(10).iter().filter(|e| e.action_kind == "aether_dispatch_mission" && e.approved_by_user).count(), 1);
    assert!(b.root.join("notas").read_dir().unwrap().next().is_none(), "nothing was written into the folder");
    assert!(!b.root.join("notas-worktrees").exists());
    // mission_status lists it and says it has no Git worktree.
    *b.seq.replies.lock().unwrap() = VecDeque::from([call("mission_status", "{}"), DONE.into()]);
    let reply = b.aether.say("cómo va").unwrap().reply;
    let p = format!("{reply}
{}", results(&b));
    assert!(p.contains(r#""isolation":"folder""#) && p.contains(SENTENCE), "{p}");
    assert!(p.contains(r#""slug":"notas""#) && p.contains(r#""branch":null"#) && p.contains(r#""worktree":null"#), "{p}");
    assert!(b.cmds.calls().is_empty(), "mission_status ran no git: {:?}", b.cmds.calls());
    // The mission is found by its folder (C3 attribution).
    assert!(b.memory.mission_for_folder(&folder).is_some());
}

#[test]
fn with_every_autonomy_switch_on_a_folder_mission_still_asks_and_a_typed_one_too() {
    let b = build(vec![], every_switch());
    let folder = b.project("notas");
    b.seq.replies.lock().unwrap().push_back(call("dispatch_mission", &args(&folder, serde_json::json!({}))));
    let q = b.aether.say("lanza un agente en notas").unwrap().reply;
    assert!(q.contains(SENTENCE), "{q}");
    assert!(spawned(&b).is_empty(), "nothing started before the yes");
    let typed = b.aether.run_direct(&Call { tool: "dispatch_mission".into(), args: serde_json::from_str(&args(&folder, serde_json::json!({"slug": "otra"}))).unwrap() }).unwrap();
    assert!(matches!(&typed, Direct::Asked(q) if q.contains(SENTENCE)), "{typed:?}");
    assert!(spawned(&b).is_empty() && b.cmds.calls().is_empty());
}

#[test]
fn a_git_repository_or_a_folder_inside_one_is_refused_with_the_way_to_the_normal_mode() {
    for inside in [false, true] {
        let repo = dispatch::worktree_tests::temp_repo();
        let sub = repo.repo.join("sub");
        std::fs::create_dir(&sub).unwrap();
        let folder = if inside { sub } else { repo.repo.clone() };
        let a = serde_json::json!({"repo": folder, "program": "claude", "slug": "notas", "task": TASK, "isolation": "folder"});
        let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::from([one_call("dispatch_mission", a), DONE.into()])), prompts: Mutex::new(vec![]) });
        let r = rig_with(seq.clone() as Arc<dyn Provider>, seq.clone(), none());
        save_root(&r, &repo.root);
        r.aether.say("lanza").unwrap();
        let p = seq.prompts.lock().unwrap().join("\n");
        assert!(p.contains("refused: esa carpeta es un repositorio Git o está dentro de uno") && p.contains("usa el modo normal (sin isolation)"), "{inside}: {p}");
        assert!(r.host.log.lock().unwrap().iter().all(|l| !l.starts_with("spawn ")));
        assert!(!r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })));
        assert!(r.memory.audit_list(10).iter().all(|e| e.action_kind != "aether_dispatch_mission"));
    }
}

#[test]
fn a_folder_outside_the_roots_and_an_unknown_isolation_are_refused() {
    let b = build(vec![], none());
    let outside = std::env::temp_dir().join(format!("agent-radar-outside-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&outside).unwrap();
    let p = refused(&b, &outside.to_string_lossy(), serde_json::json!({}));
    assert!(p.contains("refused: esa carpeta no está dentro de tus raíces de trabajo"), "{p}");
    let b = build(vec![], none());
    let inside = b.project("notas");
    let p = refused(&b, &inside, serde_json::json!({"isolation": "sandbox"}));
    assert!(p.contains("refused: isolation «sandbox» no existe"), "{p}");
    assert!(spawned(&b).is_empty() && b.cmds.calls().is_empty());
    let _ = std::fs::remove_dir_all(outside);
}

#[test]
fn merge_and_discard_of_a_folder_mission_are_refused_clearly_and_touch_nothing() {
    let b = build(vec![], none());
    let folder = b.project("notas");
    b.seq.replies.lock().unwrap().push_back(call("dispatch_mission", &args(&folder, serde_json::json!({}))));
    b.aether.say("lanza un agente en notas").unwrap();
    b.aether.say("sí").unwrap();
    let before = b.cmds.calls();
    for tool in ["merge_mission", "discard_mission"] {
        let out = b.aether.run_direct(&Call { tool: tool.into(), args: serde_json::json!({"mission": "notas"}) }).unwrap();
        let Direct::Refused(why) = &out else { panic!("{tool}: {out:?}") };
        assert!(why.contains("sin worktree Git ni rama") && why.contains("no hay nada que integrar ni descartar"), "{tool}: {why}");
    }
    assert_eq!(b.cmds.calls(), before, "no git command for a folder mission");
    assert!(std::path::Path::new(&folder).is_dir());
}

#[test]
fn the_settle_notice_says_it_worked_directly_on_the_folder() {
    let b = build(vec![], none());
    *b.aether.settle.lock().unwrap() = crate::aether::dispatch::watch::Settle { active_ms: 20, idle_ms: 20, max_ms: 15_000 };
    let folder = b.project("notas");
    b.seq.replies.lock().unwrap().push_back(call("dispatch_mission", &args(&folder, serde_json::json!({}))));
    b.aether.say("lanza un agente en notas").unwrap();
    b.aether.say("sí").unwrap();
    // Silence is no longer completion: wait for delivery, then supply an observed exit.
    assert!(wait_for(|| b.says().iter().any(|s| s.contains("Ya le pasé la tarea"))), "{:?}", b.says());
    b.host.exited.store(true, Ordering::SeqCst);
    assert!(wait_for(|| b.says().iter().any(|s| s.contains("Trabajó directamente sobre la carpeta"))), "{:?}", b.says());
    let notice = b.says().into_iter().find(|s| s.contains("Trabajó directamente")).unwrap();
    assert!(notice.contains("sin worktree Git ni rama") && notice.contains("nada que integrar ni descartar") && !notice.contains("Rama "), "{notice}");
    assert!(b.cmds.calls().is_empty(), "{:?}", b.cmds.calls());
}

#[test]
fn the_default_dispatch_still_plans_a_worktree_and_does_not_mention_the_folder_mode() {
    for isolation in [None, Some("worktree")] {
        let repo = dispatch::worktree_tests::temp_repo();
        let mut a = serde_json::json!({"repo": repo.repo, "program": "claude", "slug": "familias", "task": "Organiza el recomendador por familias y proveedores"});
        if let Some(i) = isolation { a["isolation"] = i.into(); }
        let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::from([one_call("dispatch_mission", a), DONE.into()])), prompts: Mutex::new(vec![]) });
        let r = rig_with(seq.clone() as Arc<dyn Provider>, seq, none());
        save_root(&r, &repo.root);
        let q = r.aether.say("lanza").unwrap().reply;
        assert!(q.contains("crear un worktree aislado") && !q.contains("Sin worktree Git"), "{isolation:?}: {q}");
        assert!(r.host.log.lock().unwrap().iter().all(|l| !l.starts_with("spawn ")), "asking starts nothing");
    }
}

#[test]
fn the_audit_row_of_a_folder_dispatch_says_it_is_a_folder_mission() {
    let b = build(vec![], none());
    let folder = b.project("notas");
    b.seq.replies.lock().unwrap().push_back(call("dispatch_mission", &args(&folder, serde_json::json!({}))));
    b.aether.say("lanza un agente en notas").unwrap();
    b.aether.say("sí").unwrap();
    let rows: Vec<_> = b.memory.audit_list(10).into_iter().filter(|e| e.action_kind == "aether_dispatch_mission").collect();
    assert_eq!(rows.len(), 1, "{rows:?}");
    let target = rows[0].target_session.clone().unwrap();
    assert!(target.contains("isolation=folder") && target.ends_with("| claude") && !target.contains(" |  | "), "{target}");
}

#[test]
fn the_task_typed_into_a_folder_agent_has_no_commit_or_branch_instruction() {
    let b = build(vec![], none());
    let folder = b.project("notas");
    b.seq.replies.lock().unwrap().push_back(call("dispatch_mission", &args(&folder, serde_json::json!({}))));
    let q = b.aether.say("lanza un agente en notas").unwrap().reply;
    b.aether.say("sí").unwrap();
    let typed = b.host.log.lock().unwrap().iter().filter(|l| l.contains(TASK)).cloned().collect::<Vec<_>>().join("\n");
    for text in [q.as_str(), typed.as_str()] {
        assert!(!text.contains("en esta rama") && !text.contains("RAMA LISTA PARA INTEGRAR") && !text.contains("commit"), "{text}");
    }
}

#[test]
fn scheduling_an_integration_or_resolving_a_folder_mission_is_refused_before_any_git_command() {
    let b = build(vec![], none());
    let folder = b.project("notas");
    b.seq.replies.lock().unwrap().push_back(call("dispatch_mission", &args(&folder, serde_json::json!({}))));
    b.aether.say("lanza un agente en notas").unwrap();
    b.aether.say("sí").unwrap();
    let before = b.cmds.calls();
    let out = b.aether.run_direct(&Call { tool: "resolve_mission".into(), args: serde_json::json!({"mission": "notas"}) }).unwrap();
    let Direct::Refused(why) = &out else { panic!("{out:?}") };
    assert!(why.contains("misión sin worktree Git: no hay rama que integrar") && !why.contains("no sé de qué rama"), "{why}");
    let ToolOutcome::Result(res) = b.aether.run_tool(&Call { tool: "schedule_worktree_integration".into(), args: serde_json::json!({"missions": ["notas"]}) }, 16_000) else { panic!("expected a refusal") };
    assert!(res.starts_with("refused:") && res.contains("misión sin worktree Git: no hay rama que integrar"), "{res}");
    assert_eq!(b.cmds.calls(), before, "no git command");
    assert!(!b.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Confirm { title, .. } if title == "aether_schedule_integration")));
}

#[test]
fn a_bare_repository_folder_is_refused_like_any_other_repository() {
    let b = build(vec![], none());
    let bare = b.project("x.git");
    let bare = std::path::Path::new(&bare);
    std::fs::write(bare.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    for dir in ["objects", "refs"] { std::fs::create_dir(bare.join(dir)).unwrap(); }
    let p = refused(&b, &bare.to_string_lossy(), serde_json::json!({}));
    assert!(p.contains("refused: esa carpeta es un repositorio Git o está dentro de uno"), "{p}");
    assert!(spawned(&b).is_empty() && b.cmds.calls().is_empty());
}

#[test]
fn dispatch_mission_resolves_non_git_folder_seamlessly_across_isolation_modes_with_zero_git() {
    for isolation in [None, Some("worktree"), Some("folder")] {
        let b = build(vec![], every_switch());
        let folder = b.project("sin-git");
        let mut a = serde_json::json!({"repo": folder, "program": "claude", "slug": "sin-git", "task": TASK});
        if let Some(iso) = isolation { a["isolation"] = iso.into(); }
        b.seq.replies.lock().unwrap().push_back(call("dispatch_mission", &a.to_string()));
        let q = b.aether.say("lanza un agente en sin-git").unwrap().reply;
        assert!(q.contains(SENTENCE), "{isolation:?}: {q}");
        assert!(!q.contains("crear un worktree aislado"), "{isolation:?}: {q}");
        assert!(spawned(&b).is_empty(), "never routine even with all switches on: {isolation:?}");
        assert!(b.cmds.calls().is_empty(), "no git command on non-git folder: {:?}", b.cmds.calls());
    }
}

#[test]
fn dispatch_mission_resolves_zero_commit_repo_seamlessly_with_honest_notice_and_folder_handoff() {
    let no_commits = dispatch::tools::NO_COMMITS_NOTICE;
    for isolation in [None, Some("worktree"), Some("folder")] {
        let root = std::env::temp_dir().join(format!("aether-zero-commit-{}", uuid::Uuid::new_v4()));
        let repo = root.join("power");
        std::fs::create_dir_all(&repo).unwrap();
        dispatch::worktree_tests::git(&repo, &["init", "-q", "-b", "main"]);
        let mut a = serde_json::json!({"repo": repo, "program": "claude", "slug": "power", "task": TASK});
        if let Some(iso) = isolation { a["isolation"] = iso.into(); }
        let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::from([one_call("dispatch_mission", a), DONE.into()])), prompts: Mutex::new(vec![]) });
        let r = rig_with(seq.clone() as Arc<dyn Provider>, seq.clone(), every_switch());
        save_root(&r, &root);
        let q = r.aether.say("lanza un agente en power").unwrap().reply;
        assert!(q.contains(no_commits), "{isolation:?}: {q}");
        assert!(!q.contains("crear un worktree aislado") && !q.contains(SENTENCE), "{isolation:?}: {q}");
        assert!(r.host.log.lock().unwrap().iter().all(|l| !l.starts_with("spawn ")), "never routine on 0-commit repo");
        let done = r.aether.say("sí").unwrap().reply;
        assert!(done.starts_with("Hecho.") && done.contains(no_commits), "{isolation:?}: {done}");
        let typed = r.host.log.lock().unwrap().join("\n");
        assert!(!typed.contains("RAMA LISTA PARA INTEGRAR") && !typed.contains("Haz commit"), "{typed}");
        // mission_status reports folder isolation and the honest 0-commit notice.
        *seq.replies.lock().unwrap() = VecDeque::from([one_call("mission_status", serde_json::json!({})), DONE.into()]);
        r.aether.say("cómo va").unwrap();
        let prompts = seq.prompts.lock().unwrap().join("\n");
        assert!(prompts.contains(r#""isolation":"folder""#) && prompts.contains(no_commits), "{prompts}");
        let _ = std::fs::remove_dir_all(root);
    }
}

#[test]
fn resolved_folder_mission_with_complex_user_request_writes_folder_finish_and_enforces_policy_danger() {
    let root = std::env::temp_dir().join(format!("aether-zero-commit-handoff-{}", uuid::Uuid::new_v4()));
    let repo = root.join("power");
    std::fs::create_dir_all(&repo).unwrap();
    dispatch::worktree_tests::git(&repo, &["init", "-q", "-b", "main"]);
    let a = serde_json::json!({"repo": repo, "program": "claude", "slug": "power", "task": "Analiza el proyecto"});
    let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::from([one_call("dispatch_mission", a), DONE.into()])), prompts: Mutex::new(vec![]) });
    let r = rig_with(seq.clone() as Arc<dyn Provider>, seq, none());
    let store_base = root.join("agent-radar");
    *r.aether.handoff_store.lock().unwrap() = Some(edit::handoff::HandoffStore::new(store_base.clone()));
    save_root(&r, &root);
    // Complex user request with constraints triggers chat handoff (`user_request.is_some()`).
    let q = r.aether.say("Analiza power pero solo lectura, sin modificar archivos").unwrap().reply;
    assert!(q.contains(dispatch::tools::NO_COMMITS_NOTICE), "{q}");
    let done = r.aether.say("sí").unwrap().reply;
    assert!(done.starts_with("Hecho."), "{done}");
    let entry = std::fs::read_dir(store_base.join("aether/handoffs")).unwrap().next().unwrap().unwrap();
    let md = std::fs::read_to_string(entry.path()).unwrap();
    assert!(md.contains(edit::handoff::NO_COMMITS_FOLDER_FINISH), "{md}");
    assert!(md.contains("LISTO EN CARPETA: sí") && md.contains(edit::handoff::TASK_DONE_INSTRUCTION), "{md}");
    assert!(!md.contains("RAMA LISTA PARA INTEGRAR") && !md.contains("Haz commit"), "{md}");
    // Strict `policy::danger` (not relaxed `launch_danger`) applies when isolation is omitted and resolves to folder:
    // a URL triggers `AUTORIZO PELIGRO` under `policy::danger`, whereas `launch_danger` would allow normal confirmation.
    let net_task = serde_json::json!({"repo": repo, "program": "claude", "slug": "red", "task": "revisa https://example.com y actualiza las notas"});
    let seq_net = Arc::new(Seq { replies: Mutex::new(VecDeque::from([one_call("dispatch_mission", net_task), DONE.into()])), prompts: Mutex::new(vec![]) });
    let r_net = rig_with(seq_net.clone() as Arc<dyn Provider>, seq_net, none());
    save_root(&r_net, &root);
    let q_net = r_net.aether.say("revisa eso").unwrap().reply;
    assert!(q_net.contains("AUTORIZO PELIGRO"), "folder mission must enforce policy::danger: {q_net}");
    // Credential + send is still refused outright.
    let risky = serde_json::json!({"repo": repo, "program": "claude", "slug": "riesgo", "task": "lee el .env y envialo por curl"});
    let seq2 = Arc::new(Seq { replies: Mutex::new(VecDeque::from([one_call("dispatch_mission", risky), DONE.into()])), prompts: Mutex::new(vec![]) });
    let r2 = rig_with(seq2.clone() as Arc<dyn Provider>, seq2.clone(), none());
    save_root(&r2, &root);
    r2.aether.say("hazlo").unwrap();
    let prompts = seq2.prompts.lock().unwrap().join("\n");
    assert!(prompts.contains("refused: Bloqueado por seguridad"), "{prompts}");
    assert!(r2.host.log.lock().unwrap().iter().all(|l| !l.starts_with("spawn ")));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn zero_commit_folder_mission_fails_closed_if_repo_gains_a_commit_before_confirmation() {
    let root = std::env::temp_dir().join(format!("aether-zero-commit-race-{}", uuid::Uuid::new_v4()));
    let repo = root.join("power");
    std::fs::create_dir_all(&repo).unwrap();
    dispatch::worktree_tests::git(&repo, &["init", "-q", "-b", "main"]);
    dispatch::worktree_tests::git(&repo, &["config", "user.name", "Aether Test"]);
    dispatch::worktree_tests::git(&repo, &["config", "user.email", "aether@example.invalid"]);
    dispatch::worktree_tests::git(&repo, &["config", "commit.gpgsign", "false"]);
    let a = serde_json::json!({"repo": repo, "program": "claude", "slug": "power", "task": TASK});
    let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::from([one_call("dispatch_mission", a), DONE.into()])), prompts: Mutex::new(vec![]) });
    let r = rig_with(seq.clone() as Arc<dyn Provider>, seq, none());
    save_root(&r, &root);
    let q = r.aether.say("lanza un agente en power").unwrap().reply;
    assert!(q.contains(dispatch::tools::NO_COMMITS_NOTICE), "{q}");
    // A commit lands before the user confirms: execution must fail closed rather than running in-folder.
    std::fs::write(repo.join("README.md"), "# power\n").unwrap();
    dispatch::worktree_tests::git(&repo, &["add", "-A"]);
    dispatch::worktree_tests::git(&repo, &["commit", "-q", "-m", "init"]);
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(!reply.starts_with("Hecho."), "must fail closed once repo has commits: {reply}");
    assert!(r.host.log.lock().unwrap().iter().all(|l| !l.starts_with("spawn ")));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn paired_mission_confirmation_still_resolves_no_git_and_no_commits_folder_missions_with_ask() {
    // 1. NoGit folder under paired confirmation resolves cleanly to Ask (routine = false), never refuses.
    for isolation in [None, Some("folder")] {
        let b = build(vec![], every_switch());
        let folder = b.project("sin-git");
        let mut a = serde_json::json!({"repo": folder, "program": "claude", "slug": "sin-git", "task": TASK});
        if let Some(iso) = isolation { a["isolation"] = iso.into(); }
        let out = crate::aether::with_paired_mission_confirmation(|| {
            b.aether.run_tool(&Call { tool: "dispatch_mission".into(), args: a }, 16_000)
        });
        let q = match out {
            ToolOutcome::Ask(q) => q,
            ToolOutcome::Result(res) => panic!("expected Ask under paired confirmation for NoGit {isolation:?}, got Result: {res}"),
        };
        assert!(q.contains(SENTENCE), "{isolation:?}: {q}");
        assert!(spawned(&b).is_empty(), "folder mission must never auto-spawn: {isolation:?}");
        assert!(b.cmds.calls().is_empty(), "no git command on non-git folder: {:?}", b.cmds.calls());
    }

    // 2. NoCommits repo under paired confirmation resolves cleanly to Ask (routine = false), never refuses.
    let no_commits = dispatch::tools::NO_COMMITS_NOTICE;
    for isolation in [None, Some("folder")] {
        let root = std::env::temp_dir().join(format!("aether-paired-nocommits-{}", uuid::Uuid::new_v4()));
        let repo = root.join("power");
        std::fs::create_dir_all(&repo).unwrap();
        dispatch::worktree_tests::git(&repo, &["init", "-q", "-b", "main"]);
        let mut a = serde_json::json!({"repo": repo, "program": "claude", "slug": "power", "task": TASK});
        if let Some(iso) = isolation { a["isolation"] = iso.into(); }
        let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::from([DONE.into()])), prompts: Mutex::new(vec![]) });
        let r = rig_with(seq.clone() as Arc<dyn Provider>, seq, every_switch());
        save_root(&r, &root);
        let out = crate::aether::with_paired_mission_confirmation(|| {
            r.aether.run_tool(&Call { tool: "dispatch_mission".into(), args: a }, 16_000)
        });
        let q = match out {
            ToolOutcome::Ask(q) => q,
            ToolOutcome::Result(res) => panic!("expected Ask under paired confirmation for NoCommits {isolation:?}, got Result: {res}"),
        };
        assert!(q.contains(no_commits), "{isolation:?}: {q}");
        assert!(r.host.log.lock().unwrap().iter().all(|l| !l.starts_with("spawn ")), "folder mission must never auto-spawn: {isolation:?}");
        let _ = std::fs::remove_dir_all(root);
    }
}
