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
        let b = build(vec![], none());
        let repo = b.project("proyecto");
        std::fs::create_dir(std::path::Path::new(&repo).join(".git")).unwrap();
        let sub = std::path::Path::new(&repo).join("sub");
        std::fs::create_dir(&sub).unwrap();
        let folder = if inside { sub.to_string_lossy().into_owned() } else { repo };
        let p = refused(&b, &folder, serde_json::json!({}));
        assert!(p.contains("refused: esa carpeta es un repositorio Git o está dentro de uno") && p.contains("usa el modo normal (sin isolation)"), "{inside}: {p}");
        assert!(spawned(&b).is_empty() && b.cmds.calls().is_empty(), "{:?}", b.cmds.calls());
        assert!(!b.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })));
        assert!(b.memory.audit_list(10).iter().all(|e| e.action_kind != "aether_dispatch_mission"));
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
    *b.aether.settle.lock().unwrap() = crate::aether::dispatch::watch::Settle { active_ms: 20, idle_ms: 400, max_ms: 60_000 };
    let folder = b.project("notas");
    b.seq.replies.lock().unwrap().push_back(call("dispatch_mission", &args(&folder, serde_json::json!({}))));
    b.aether.say("lanza un agente en notas").unwrap();
    b.aether.say("sí").unwrap();
    assert!(wait_for(|| b.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))), "{:?}", b.says());
    // Simulate a successful listing after the delivered task's terminal disappears.
    assert_eq!(spawned(&b), [("n1".to_owned(), folder)]);
    b.host.spawned.lock().unwrap().clear();
    let close = || b.events.lock().unwrap().iter().find_map(|event| match event {
        AetherEvent::Say { text, is_final: true } if text.starts_with("Misión «notas»")
            && text.contains("RAMA LISTA PARA INTEGRAR: ") => Some(text.clone()),
        _ => None,
    });
    assert!(wait_for(|| close().is_some()), "{:?}", b.says());
    let notice = close().unwrap();
    assert!(notice.contains("la terminal del agente se cerró"), "{notice}");
    assert!(notice.contains("Rama: desconocido; HEAD: desconocido. Archivos cambiados: no disponibles. Verificación: no verificada. RAMA LISTA PARA INTEGRAR: no (misión sin worktree Git)."), "{notice}");
    assert!(notice.contains("La terminal se inició directamente en la carpeta, sin worktree Git ni rama; no hay rama que integrar ni descartar."), "{notice}");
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
