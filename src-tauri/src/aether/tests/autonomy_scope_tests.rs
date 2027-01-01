//! odd/tasks/aether-c1-autonomy-control.md T2 (S3, S9, S10): AETHER's automatic decisions read the autonomy of the
//! project they act on, and no preset or switch can ever automate an action that needs «AUTORIZO PELIGRO».
use super::*;
use crate::persistence::autonomy::{Preset, Scope};

fn all_on() -> AutonomySettings {
    AutonomySettings { enabled: true, investigate: true, proactive: true, auto_message: true, auto_spawn: true, auto_kill: true, auto_create: true, edits: true, auto_verify: true }
}

fn set_project(memory: &Memory, folder: &str, flags: AutonomySettings) {
    memory.set_autonomy(&Scope::Project(folder.to_owned()), flags, "test", 10).unwrap();
}

fn spawns(r: &Rig) -> usize { r.host.log.lock().unwrap().iter().filter(|l| l.starts_with("spawn ")).count() }

/// A rig whose model asks for one routine mission in `repo`.
fn mission_rig(repo: &dispatch::worktree_tests::TempRepo, global: AutonomySettings) -> Rig {
    let call = one_call("dispatch_mission", serde_json::json!({"repo": repo.repo, "program": "claude", "slug": "familias", "task": "Organiza el recomendador por familias y proveedores"}));
    let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::from([call, r#"{"say":"Listo."}"#.into()])), prompts: Mutex::new(vec![]) });
    let r = rig_with(seq.clone() as Arc<dyn Provider>, seq, global);
    save_root(&r, &repo.root);
    r.aether.mock_mission_spawn.store(true, Ordering::SeqCst);
    r
}

const ROUTINE: &str = "organiza el recomendador por familias y proveedores";

/// The user's own chat, about the project of an agent: each gate that closes something, and what opens it again.
#[test]
fn what_holds_the_interactive_chat_back_has_a_line_of_its_own() {
    use crate::persistence::budgets::BudgetKind;
    let repo = dispatch::worktree_tests::temp_repo();
    let folder = repo.repo.to_string_lossy().into_owned();
    let mut r = rig(&[], AutonomySettings { enabled: true, edits: true, ..none() });
    Arc::get_mut(&mut r.aether).unwrap().host_access = HostAccess::Interactive;
    let terminals = [SessionInfo {
        id: "gs2".into(), program: "claude".into(), title: "t".into(), cwd: folder.clone(), linked_session_id: Some("radar-2".into()),
        started_ms: 2, alive: true, exit_code: None, idle_ms: None, agents: vec![],
    }];
    let now = || r.aether.freedom(Some("t-gs2"), &terminals).unwrap();
    assert!(now().contains(&format!("{folder} está fuera de las carpetas de trabajo: añádela con /roots add {folder}")), "{}", now());
    save_root(&r, &repo.root);
    let free = now();
    for closed in ["/roots add", "fuera de este PC", "Antes de lanzar", "No edito", "Este turno", "eliges el modelo"] {
        assert!(!free.contains(closed), "{closed}: {free}");
    }

    r.aether.enable_launch_selection();
    assert!(now().contains("Al lanzar un solo agente, tú eliges el modelo en su pantalla."), "{}", now());
    r.memory.cloud_enable_for_test(&repo.repo);
    assert!(now().contains("van fuera de este PC, salvo que pidas hacerlas aquí."), "{}", now());
    r.memory.budget_set(BudgetKind::GlobalDailyUsd, None, 1.0, "test", 10).unwrap();
    budget_gate_tests::spend(&r, &repo, "a", Some(1.01));
    assert!(now().contains("Antes de lanzar un agente pregunto. Presupuesto agotado: global gastó US$1.01 de US$1.00"), "{}", now());
    set_project(&r.memory, &folder, AutonomySettings { edits: false, ..r.memory.settings() });
    assert!(now().contains("No edito archivos ni ejecuto comandos: este proyecto lo tiene apagado; enciéndelo con /autonomy set edits on --project "), "{}", now());
    r.aether.mark_web_taint();
    assert!(now().contains("Este turno leyó la web: hasta que termine no uso herramientas de este PC."), "{}", now());
    assert!(r.aether.as_nobodys(now).contains("Este turno se abrió solo: puedo consultar; para actuar pregunto antes."));
}

#[test]
fn a_strict_project_override_makes_a_routine_mission_ask_while_another_repo_still_runs_alone() {
    let a = dispatch::worktree_tests::temp_repo();
    let b = dispatch::worktree_tests::temp_repo();
    let global = AutonomySettings { enabled: true, auto_spawn: true, auto_message: true, ..none() };
    let ra = mission_rig(&a, global);
    set_project(&ra.memory, &a.repo.to_string_lossy(), Preset::Strict.flags());
    let reply = ra.aether.say(ROUTINE).unwrap().reply;
    assert!(reply.starts_with("Para esto necesito tu OK"), "{reply}");
    assert_eq!(spawns(&ra), 0, "asking starts nothing");
    let rb = mission_rig(&b, global);
    set_project(&rb.memory, &a.repo.to_string_lossy(), Preset::Strict.flags());
    let reply = rb.aether.say(ROUTINE).unwrap().reply;
    assert_eq!(reply, "Listo.", "a repo with no override keeps the global autonomy");
    assert_eq!(spawns(&rb), 1);
}

#[test]
fn a_project_override_cannot_switch_on_what_the_global_master_switch_keeps_off() {
    let repo = dispatch::worktree_tests::temp_repo();
    let r = mission_rig(&repo, AutonomySettings { enabled: false, auto_spawn: true, auto_message: true, ..none() });
    set_project(&r.memory, &repo.repo.to_string_lossy(), Preset::Dev.flags());
    let reply = r.aether.say(ROUTINE).unwrap().reply;
    assert!(reply.starts_with("Para esto necesito tu OK"), "{reply}");
    assert_eq!(spawns(&r), 0);
}

#[test]
fn an_all_on_project_override_cannot_dispatch_alone_while_the_master_switch_is_off() {
    // Unlike dev, every switch the mission needs is on in the project: only the master switch can be what stops it.
    let repo = dispatch::worktree_tests::temp_repo();
    let r = mission_rig(&repo, AutonomySettings { enabled: false, auto_spawn: true, auto_message: true, ..none() });
    set_project(&r.memory, &repo.repo.to_string_lossy(), all_on());
    let reply = r.aether.say(ROUTINE).unwrap().reply;
    assert!(reply.starts_with("Para esto necesito tu OK"), "{reply}");
    assert_eq!(spawns(&r), 0);
}

#[test]
fn a_project_override_decides_whether_a_project_is_created_alone() {
    let create = |name: &str| call("create_project", &format!(r#"{{"name":"{name}"}}"#));
    // Strict override beneath a global that would create alone: asks.
    let global = AutonomySettings { enabled: true, auto_create: true, ..none() };
    let b = build(vec![create("blog")], global);
    set_project(&b.memory, &b.root.to_string_lossy(), Preset::Strict.flags());
    let q = b.aether.say("crea blog").unwrap().reply;
    assert!(q.starts_with("Para esto necesito tu OK"), "{q}");
    assert!(!b.root.join("blog").exists());
    // Master switch off: even a dev override asks.
    let b = build(vec![create("blog")], AutonomySettings { enabled: false, auto_create: true, ..none() });
    set_project(&b.memory, &b.root.to_string_lossy(), Preset::Dev.flags());
    assert!(b.aether.say("crea blog").unwrap().reply.starts_with("Para esto necesito tu OK"));
    assert!(!b.root.join("blog").exists());
    // Master switch on, global auto_create off, dev override for the root: created alone.
    let b = build(vec![create("blog"), DONE.into()], AutonomySettings { enabled: true, ..none() });
    set_project(&b.memory, &b.root.to_string_lossy(), Preset::Dev.flags());
    // Created alone, and the reply ends with the offer to prepare the new project for Cloud.
    let reply = b.aether.say("crea blog").unwrap().reply;
    assert!(reply.starts_with("Listo.\n\nFalta .aether/cloud.json en ") && reply.ends_with("No se activará Cloud."), "{reply}");
    assert!(b.root.join("blog/README.md").exists());
}

fn ceiling_build() -> Build2 {
    let b = build(vec![], all_on());
    set_project(&b.memory, &b.root.to_string_lossy(), all_on());
    b
}

fn assert_phrase_needed(b: &Build2, q: &str) {
    assert!(q.starts_with("⚠ Esto es peligroso") && q.contains("AUTORIZO PELIGRO"), "{q}");
    assert!(b.aether.say("sí").unwrap().reply.contains("escribe exactamente AUTORIZO PELIGRO"));
}

#[test]
fn with_every_switch_on_globally_and_in_the_project_a_first_push_still_needs_the_phrase() {
    let b = ceiling_build();
    let folder = b.project("blog");
    b.cmds.answer("git remote get-url", 0, "https://github.com/DiegoCortes07/blog.git\n");
    b.cmds.answer("git rev-parse --verify HEAD^{commit}", 0, "1111111111111111111111111111111111111111\n");
    b.cmds.answer("git rev-parse --verify refs/heads/main^{commit}", 0, "1111111111111111111111111111111111111111\n");
    b.cmds.answer("git rev-parse --is-shallow-repository", 0, "false\n");
    b.cmds.answer("git symbolic-ref --quiet --short HEAD", 0, "main\n");
    b.cmds.answer("git rev-list --max-count=257", 0, "1111111111111111111111111111111111111111\n");
    b.cmds.answer("git rev-list --objects", 0, "1111111111111111111111111111111111111111\n");
    b.cmds.answer("git cat-file -t", 0, "commit\n");
    b.cmds.answer("git cat-file -p", 0, "tree 2222222222222222222222222222222222222222\n\ninitial\n");
    *b.seq.replies.lock().unwrap() = VecDeque::from([call("push_initial", &format!(r#"{{"folder":"{}"}}"#, esc(&folder)))]);
    let q = b.aether.say("sube el código").unwrap().reply;
    assert_phrase_needed(&b, &q);
    assert!(!b.cmds.calls().iter().any(|c| c.starts_with("git push")));
}

#[test]
fn with_every_switch_on_globally_and_in_the_project_a_public_repository_still_needs_the_phrase() {
    let b = ceiling_build();
    let folder = b.project("open");
    *b.seq.replies.lock().unwrap() = VecDeque::from([call("create_github_repo", &format!(r#"{{"folder":"{}","visibility":"public"}}"#, esc(&folder)))]);
    let q = b.aether.say("hazlo público").unwrap().reply;
    assert!(q.contains("PÚBLICO"), "{q}");
    assert_phrase_needed(&b, &q);
    assert!(!b.cmds.calls().iter().any(|c| c.starts_with("gh ")));
}

#[test]
fn with_every_switch_on_globally_and_in_the_project_a_private_repository_is_still_asked() {
    let b = ceiling_build();
    let folder = b.project("blog");
    *b.seq.replies.lock().unwrap() = VecDeque::from([call("create_github_repo", &format!(r#"{{"folder":"{}"}}"#, esc(&folder)))]);
    let q = b.aether.say("súbelo a GitHub").unwrap().reply;
    assert!(q.starts_with("Para esto necesito tu OK") && q.contains("repositorio privado"), "{q}");
    assert!(!b.cmds.calls().iter().any(|c| c.starts_with("gh ")));
}

#[test]
fn with_every_switch_on_globally_and_in_the_project_a_new_root_still_needs_the_phrase() {
    let b = ceiling_build();
    let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("added-root-{}", uuid::Uuid::new_v4()));
    *b.seq.replies.lock().unwrap() = VecDeque::from([call("add_root", &format!(r#"{{"path":"{}"}}"#, esc(&base.to_string_lossy())))]);
    let q = b.aether.say("también guarda cosas en esa carpeta").unwrap().reply;
    assert!(q.contains("como carpeta raíz de trabajo"), "{q}");
    assert_phrase_needed(&b, &q);
    assert!(!b.aether.roots().iter().any(|r| r.contains("added-root-")));
}

#[test]
fn with_every_switch_on_globally_and_in_the_project_publishing_is_still_asked_and_main_still_needs_the_phrase() {
    use crate::aether::git_tools::publish::tests::{branch, commit, published_under, Hybrid};
    let (repo, _bare) = published_under(&std::env::current_dir().unwrap().join(".tmp"));
    branch(&repo.repo, "feat/a", 2);
    let h = Hybrid::new();
    h.github();
    let folder = repo.repo.to_string_lossy().into_owned();
    let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::from([one_call("publish_branches", serde_json::json!({ "folder": folder, "branches": ["feat/a"] }))])), prompts: Mutex::new(vec![]) });
    let r = rig_events_runner_in(seq.clone() as Arc<dyn Provider>, seq, all_on(), h.clone(), repo.repo.clone(), |_, _| {});
    set_project(&r.memory, &folder, all_on());
    let q = r.aether.say("sube feat/a y abre su PR").unwrap().reply;
    assert!(q.starts_with("Para esto necesito tu OK") && q.contains("¿Lo hago?"), "{q}");
    assert!(!h.calls().iter().any(|c| c.starts_with("git push") || c.starts_with("gh pr create")), "nothing before the yes");
    commit(&repo.repo, "main.txt", "on main\n");
    *r.seq.replies.lock().unwrap() = VecDeque::from([one_call("publish_branches", serde_json::json!({ "folder": folder, "branches": ["main"] }))]);
    let warning = r.aether.say("sube main directo").unwrap().reply;
    assert!(warning.starts_with("⚠ Esto es peligroso (sube commits directamente a «main»"), "{warning}");
    assert!(r.aether.say("sí").unwrap().reply.contains("escribe exactamente AUTORIZO PELIGRO"));
    assert!(!h.calls().iter().any(|c| c.starts_with("git push") && c.contains(":refs/heads/main")));
}

#[test]
fn with_every_switch_on_globally_and_in_the_project_deleting_an_agent_is_still_asked() {
    let call = one_call("delete_agent", serde_json::json!({"session": "radar-1"}));
    let r = rig(&[call.as_str()], all_on());
    set_project(&r.memory, &r.folder.to_string_lossy(), all_on());
    let q = r.aether.say("borra ese agente").unwrap().reply;
    assert!(q.starts_with("Para esto necesito tu OK"), "{q}");
    assert!(r.host.log.lock().unwrap().is_empty(), "nothing stopped or deleted before the yes");
    assert!(!r.memory.audit_list(20).iter().any(|a| a.action_kind.contains("delete") && a.execution_status.starts_with("auto")));
}
