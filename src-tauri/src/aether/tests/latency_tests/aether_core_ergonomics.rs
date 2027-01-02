use super::*;
use super::super::operations::interactive;
use crate::aether::dispatch::worktree_tests::{git, temp_repo};
use serde_json::{json, Value};

struct TempWorkspace(PathBuf);
impl TempWorkspace {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("aether-core-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn rules_promote_direct_dispatch_budgeted_reads_and_bounded_retries() {
    for text in [RULES, native_tools::turn_rules().as_str()] {
        assert!(text.contains("call dispatch_mission directly in Round 1"), "missing Round-1 direct dispatch guidance");
        assert!(text.contains("outcome-focused handoff"), "missing rich outcome-focused handoff guidance");
        assert!(text.contains("without calling recommend_agent first"), "must not require recommend_agent before picker");
        assert!(text.contains("budgeted 1–2 step read strategy"), "missing budgeted 1-2 step read strategy");
        assert!(!text.contains("keep reading over as many steps as it takes"), "unbounded read loop directive still present");
        assert!(!text.contains("búsqueda sin terminar"), "exhaustive search paging directive still present");
        assert!(text.contains("stop after at most 2 failures"), "missing 2-failure retry brake");
        assert!(text.contains("never use run_operation/PowerShell for basic PC metrics"), "missing pc_status vs PowerShell guidance");
    }
    assert!(RULES.contains(r#""tool":"git_status","args":{"folder":"absolute repo path","fetch":false,"includePrs":false}"#));
}

#[test]
fn projects_and_active_roots_indexes_one_level_child_git_repos_under_saved_container() {
    let ws = TempWorkspace::new("child-repos");
    let voybus = ws.0.join("voybus");
    let bruma = ws.0.join("bruma");
    let notas = ws.0.join("notas");
    let hidden = ws.0.join(".hidden-repo");
    for repo in [&voybus, &bruma, &hidden] {
        std::fs::create_dir_all(repo.join(".git")).unwrap();
    }
    std::fs::create_dir_all(&notas).unwrap();

    let r = rig(&[], none());
    save_root(&r, &ws.0);
    let roots = r.aether.roots();
    let (recognized, active) = r.aether.projects_and_active_roots(&[], &roots);
    let settled_voybus = settled(&voybus);
    let settled_bruma = settled(&bruma);
    assert!(recognized.contains(&settled_voybus), "voybus missing: {recognized:?}");
    assert!(recognized.contains(&settled_bruma), "bruma missing: {recognized:?}");
    assert!(!recognized.contains(&settled(&ws.0)), "container root should be replaced by child repos: {recognized:?}");
    assert!(!recognized.contains(&settled(&notas)), "non-git folder should not be auto-indexed as git repo: {recognized:?}");
    assert!(!recognized.contains(&settled(&hidden)), "dot-prefixed directory must be skipped: {recognized:?}");
    assert!(active.contains(&settled_voybus) && active.contains(&settled_bruma), "child git repos under saved root stay active: {active:?}");
    // Explicitly saved container roots without events keep `recognized_projects_with` free of scanned child repos
    // so comparison flows still ask which repository to use when only the container root is saved.
    let explicit_only = r.aether.recognized_projects_with(&[], &roots);
    assert_eq!(explicit_only, vec![settled(&ws.0)], "recognized_projects_with must not auto-select unscoped child repos");

    // Named project resolves immediately on Turn 1 with zero prior agent events.
    let target = resolve_code_target("¿cómo está voybus en git?", &recognized, &[], &[], None, None, &active);
    assert_eq!(target, CodeTarget::Resolved { target: settled_voybus.clone(), via: Via::User, actor: None });

    // A saved root that IS ITSELF a git repo must NOT be replaced by nested `.git` subfolders.
    let nested_ws = TempWorkspace::new("self-git");
    std::fs::create_dir_all(nested_ws.0.join(".git")).unwrap();
    std::fs::create_dir_all(nested_ws.0.join("sub-fixture").join(".git")).unwrap();
    let r2 = rig(&[], none());
    save_root(&r2, &nested_ws.0);
    let roots2 = r2.aether.roots();
    let (rec2, _) = r2.aether.projects_and_active_roots(&[], &roots2);
    assert_eq!(rec2, vec![settled(&nested_ws.0)], "git root must not descend into nested repos");

    // Dotfiles and loose files must be skipped BEFORE `.take(MAX_CHILD_SCAN)` so they never crowd out child repos (#35 A5).
    let noisy_ws = TempWorkspace::new("noisy-root");
    for i in 0..140 {
        std::fs::write(noisy_ws.0.join(format!("00-file-{i:03}.txt")), "x").unwrap();
        std::fs::create_dir_all(noisy_ws.0.join(format!(".dot-{i:03}"))).unwrap();
    }
    let zrepo = noisy_ws.0.join("zzz-real-repo");
    std::fs::create_dir_all(zrepo.join(".git")).unwrap();
    let r3 = rig(&[], none());
    save_root(&r3, &noisy_ws.0);
    let roots3 = r3.aether.roots();
    let (rec3, _) = r3.aether.projects_and_active_roots(&[], &roots3);
    assert!(rec3.contains(&settled(&zrepo)), "dotfiles/files crowded out child git repo: {rec3:?}");
}

#[test]
fn resolve_code_target_isolates_aether_self_repo_unless_explicitly_asked() {
    let ws = TempWorkspace::new("self-target");
    let aether_repo = ws.0.join("Aether");
    std::fs::create_dir_all(aether_repo.join("src-tauri").join("src")).unwrap();
    std::fs::create_dir_all(aether_repo.join("crates").join("aether-worktrees")).unwrap();
    std::fs::write(aether_repo.join("src-tauri").join("src").join("aether.rs"), "// self marker\n").unwrap();
    std::fs::write(aether_repo.join("crates").join("aether-worktrees").join("Cargo.toml"), "[package]\nname = \"aether-worktrees\"\n").unwrap();

    let voybus = ws.0.join("voybus");
    std::fs::create_dir_all(&voybus).unwrap();

    let fake_aether = ws.0.join("fake").join("Aether");
    std::fs::create_dir_all(&fake_aether).unwrap();

    assert!(is_aether_self_repo(&aether_repo));
    assert!(!is_aether_self_repo(&voybus));
    assert!(!is_aether_self_repo(&fake_aether), "synthetic folder without Aether workspace files is not tagged");
    // A nested non-git subfolder inside an Aether checkout (e.g. `src-tauri/target/<test>/other`) must NOT
    // inherit Aether's self-repo tag even when `aether_repo` is itself a worktree or checkout (#38 #13).
    let nested_non_git = aether_repo.join("src-tauri").join("target").join("it-sandbox").join("other");
    std::fs::create_dir_all(&nested_non_git).unwrap();
    assert!(!is_aether_self_repo(&nested_non_git), "nested non-git subfolder inside Aether checkout must not be tagged");

    let stale_aether = thread::Destination { worktree: aether_repo.clone(), label: "Aether".into(), actor: None };
    let both = [aether_repo.clone(), voybus.clone()];

    // Stale Via::Thread pointing at Aether's own repo must NOT hijack an unrelated question.
    let target = resolve_code_target("¿cómo funciona el carrito?", &both, &[], &[], None, Some(&stale_aether), &both);
    assert_eq!(target, CodeTarget::Resolved { target: voybus.clone(), via: Via::Unique, actor: None });

    // When ONLY Aether's own repo is recognized and the user does not ask about Aether, stay Unresolved.
    let only_aether = [aether_repo.clone()];
    let unresolved = resolve_code_target("¿cómo funciona el carrito?", &only_aether, &[], &[], None, Some(&stale_aether), &only_aether);
    assert_eq!(unresolved, CodeTarget::Unresolved);

    // Vocative addressing ("Oye Aether, ...", "Aether, ...") must NOT target Aether's source repo.
    for vocative in [
        "Oye Aether, ¿cómo funciona el carrito?",
        "Aether, ¿cómo está el rendimiento de mi pc?",
        "Hola Aether, revisa este repositorio",
        "¿cómo funciona el carrito, Aether?",
    ] {
        let got = resolve_code_target(vocative, &both, &[], &[], None, Some(&stale_aether), &both);
        assert_eq!(
            got,
            CodeTarget::Resolved { target: voybus.clone(), via: if vocative.contains("este repositorio") { Via::User } else { Via::Unique }, actor: None },
            "vocative hijacked target for: {vocative}"
        );
    }

    // Deictic "este repositorio" ignores Aether's own checkout when one user project is active.
    let deictic = resolve_code_target("¿cómo está este repositorio en git?", &both, &[], &[], None, None, &both);
    assert_eq!(deictic, CodeTarget::Resolved { target: voybus.clone(), via: Via::User, actor: None });

    // Explicit questions about Aether's own code or repo DO still resolve to Aether.
    for explicit_aether in [
        "¿cómo funcionan los frenos de seguridad de Aether?",
        "¿cómo está Aether en git?",
        "Oye Aether, ¿cómo funciona Aether internamente?",
    ] {
        let got = resolve_code_target(explicit_aether, &both, &[], &[], None, None, &both);
        assert_eq!(got, CodeTarget::Resolved { target: aether_repo.clone(), via: Via::User, actor: None }, "{explicit_aether}");
    }
}

#[test]
fn deep_detection_handles_spanish_without_question_mark_and_keeps_concise_queries_fast() {
    // Ordinary concise explanation queries (with or without `?`) must NOT force `deep` (which disables low effort & Focus).
    for concise in [
        "como funciona el carrito",
        "¿cómo funciona el dispatcher?",
        "como funciona el login",
        "¿qué base de datos usamos en este proyecto?",
        "¿cómo está implementado el cache?",
    ] {
        assert!(!asks_deep_analysis(concise), "ordinary concise query must not force deep: {concise}");
    }

    // Explicit deep/exhaustive/step-by-step/multi-subsystem requests work WITH or WITHOUT `?`.
    for deep in [
        "como funciona el carrito en detalle",
        "explicame a fondo como funciona el observador",
        "como funciona el dispatcher paso a paso",
        "explícame la arquitectura completa de cómo funciona el router",
        "¿Cómo funcionan los frenos de seguridad, permisos y auditoría de acciones del asistente AETHER?",
    ] {
        assert!(asks_deep_analysis(deep), "explicit deep query should enable deep: {deep}");
    }

    // Agent activity reports never trigger code deep mode.
    assert!(!asks_deep_analysis("¿Qué hizo en detalle el último agente de Bruma, qué archivo modificó, qué probó y cuánto tardó?"));
}

#[test]
fn local_git_status_passes_routine_hint_while_remote_options_remain_refused() {
    let repo = temp_repo();
    let r = rig(&[], every_switch());
    save_root(&r, &repo.root);

    // Default (includePrs omitted -> local-only) and explicit local-only succeed under routine hints.
    for local_args in [
        json!({"folder": repo.repo}),
        json!({"folder": repo.repo, "fetch": false, "includePrs": false}),
    ] {
        let call = Call { tool: "git_status".into(), args: local_args };
        let ToolOutcome::Result(text) = r.aether.dispatch_call(&call, "Trae los cambios de Git", None, None, 8000, None) else {
            panic!("expected local git_status result");
        };
        let parsed: Value = serde_json::from_str(&text).expect("valid git_status JSON");
        assert_eq!(parsed["state"], "available", "{text}");
    }

    // Explicit remote/GitHub options remain refused when preparing a local project_process.
    for remote_args in [
        json!({"folder": repo.repo, "fetch": true}),
        json!({"folder": repo.repo, "includePrs": true}),
    ] {
        let call = Call { tool: "git_status".into(), args: remote_args };
        let ToolOutcome::Result(text) = r.aether.dispatch_call(&call, "Trae los cambios de Git", None, None, 8000, None) else {
            panic!("expected refusal result");
        };
        assert!(text.starts_with("refused: ") && text.contains("GitHub") && text.contains("project_process"), "{text}");
    }
}

#[test]
fn unknown_tool_refusal_checks_turn_tools_and_hints_dormant_more_tools_groups() {
    let r = rig(&[], none());

    // TURN_TOOLS suggestion (was previously missed by native_tools::names_for).
    let bg = r.aether.unknown_tool_refusal("background_stat");
    assert!(bg.starts_with("refused: unknown tool background_stat") && bg.contains("background_status"), "{bg}");

    // Dormant group tool suggestion names both the tool and the exact `more_tools` group.
    let pr = r.aether.unknown_tool_refusal("pr_stat");
    assert!(pr.contains("pr_status") && pr.contains(r#"more_tools {"group":"github"}"#), "{pr}");

    let resume = r.aether.unknown_tool_refusal("resume_agen");
    assert!(resume.contains("resume_agent") && resume.contains(r#"more_tools {"group":"sesiones"}"#), "{resume}");

    // Direct group / English alias guesses point directly to the exact `more_tools` group.
    let cloud = r.aether.unknown_tool_refusal("cloud");
    assert!(cloud.contains(r#"more_tools {"group":"nube"}"#), "{cloud}");
    let worktrees = r.aether.unknown_tool_refusal("worktrees");
    assert!(worktrees.contains(r#"more_tools {"group":"integracion"}"#), "{worktrees}");

    // Read-only host never leaks mutating tools or mutating-only groups.
    r.aether.restrict_fixture(true);
    let ro_resume = r.aether.unknown_tool_refusal("resume_agen");
    assert!(!ro_resume.contains("resume_agent") && !ro_resume.contains("sesiones"), "{ro_resume}");
    let ro_pr = r.aether.unknown_tool_refusal("pr_stat");
    assert!(ro_pr.contains("pr_status") && ro_pr.contains(r#"more_tools {"group":"github"}"#), "{ro_pr}");
}

#[test]
fn mission_handoff_explains_schema_errors_while_keeping_security_refusals_opaque() {
    let r = rig(&[], none());
    let run = |args: Value, budget: usize| match r.aether.run_tool(&Call { tool: "mission_handoff".into(), args }, budget) {
        ToolOutcome::Result(text) => text,
        ToolOutcome::Ask(_) => panic!("mission_handoff is read-only"),
    };

    // Missing `mission` or wrong key name returns actionable reason without echoing caller values.
    for args in [json!({}), json!({"id": "secret-val-99"}), json!({"slug": "secret-val-99"})] {
        let out = run(args, 4096);
        let parsed: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(parsed["state"], "refused");
        assert!(parsed["reason"].as_str().is_some_and(|s| s.contains("mission")), "{out}");
        assert!(!out.contains("secret-val-99"), "must not echo untrusted values: {out}");
    }

    // Extra non-path key returns actionable reason.
    let extra = run(json!({"mission": "abc123", "limit": 5}), 4096);
    let parsed: Value = serde_json::from_str(&extra).unwrap();
    assert_eq!(parsed["state"], "refused");
    assert!(parsed["reason"].as_str().is_some_and(|s| s.contains("mission")), "{extra}");

    // Security-sensitive path probing and invalid mission values remain strictly opaque `{"state":"refused"}`.
    assert_eq!(run(json!({"mission": "abc123", "path": r"C:\secret\handoff.md"}), 4096), r#"{"state":"refused"}"#);
    assert_eq!(run(json!({"mission": "../escape"}), 4096), r#"{"state":"refused"}"#);

    // Tiny budget still fits cleanly by falling back to compact `{"state":"refused"}`.
    assert_eq!(run(json!({}), 25), r#"{"state":"refused"}"#);
}

#[test]
fn bare_agent_request_works_with_chat_history_while_task_request_reaches_model() {
    let r = interactive(&[]);
    save_root(&r, &r.folder);
    // Match real desktop interactive chat (launch picker enabled) so `start_agent` stages a `Pending::Selection`
    // (`ToolOutcome::Ask`) in 1 model step instead of auto-executing under `direct_chat()` and looping `Seq`'s tail reply.
    r.aether.enable_launch_selection();
    *r.aether.launch_fixture.lock().unwrap() = Some(vec![
        crate::terminal::launch_models::Choice { id: "claude-opus-5-6".into(), efforts: None },
    ]);
    let start_call = json!({
        "say": "",
        "calls": [{"tool": "start_agent", "args": {"program": "claude", "folder": r.folder, "task": "Arregla el login"}}]
    }).to_string();
    *r.seq.replies.lock().unwrap() = VecDeque::from([
        r#"{"say":"Hola, ¿en qué te ayudo?"}"#.to_owned(),
        r#"{"say":"¿Quieres que lance un agente para el bug que acabamos de revisar?"}"#.to_owned(),
        start_call,
    ]);
    // Populate chat history first.
    assert_eq!(r.aether.say("hola").unwrap().reply, "Hola, ¿en qué te ayudo?");
    assert_eq!(r.prompts().len(), 1);
    assert!(!r.aether.history().is_empty());

    // Strictly zero-context standalone creation with history AND selected session_id asks for the task locally (0 LLM rounds).
    let ask = r.aether.say_scoped("Créame un agente", false, Some("radar-1")).unwrap().reply;
    assert_eq!(ask, AGENT_TASK_QUESTION);
    assert_eq!(r.prompts().len(), 1, "standalone bare creation must not spend a model round even with history");

    // Contextual follow-up «Lanza un agente» in a non-empty thread reaches the model so it can build a rich handoff (#35 A4).
    let followup = r.aether.say_scoped("Lanza un agente", false, Some("radar-1")).unwrap().reply;
    assert!(followup.contains("bug"), "{followup}");
    assert_eq!(r.prompts().len(), 2, "contextual launch follow-up with history must reach the model");

    // Request WITH a concrete task MUST reach the model so the model composes an outcome-focused handoff.
    let with_task = r.aether.say_scoped("Créame un agente para arreglar el login", false, Some("radar-1")).unwrap().reply;
    assert!(!with_task.is_empty());
    assert_eq!(r.prompts().len(), 3, "agent request with a task must remain model-authored");
    assert!(r.aether.launch_selection().is_some(), "start_agent launch picker should be staged");
    assert!(r.aether.question_expires().is_some(), "start_agent proposal should be staged");
    r.aether.say("no").unwrap();
    assert!(r.aether.question_expires().is_none());
}

#[test]
fn execute_picked_launch_dispatches_accepted_approval_cleanly_in_named_chat() {
    let r = interactive(&[r#"{"say":"Respuesta previa."}"#]);
    save_root(&r, &r.folder);
    r.aether.enable_launch_selection();
    *r.aether.launch_fixture.lock().unwrap() = Some(vec![
        crate::terminal::launch_models::Choice { id: "claude-opus-5-6".into(), efforts: None },
    ]);
    // Seed chat history and a per-chat model override so `launch_chosen` routes through
    // `say_locked` -> `execute_picked_launch` -> `try_fast_picked_launch`.
    assert_eq!(r.aether.say("hola").unwrap().reply, "Respuesta previa.");
    assert_eq!(r.prompts().len(), 1);
    assert!(r.aether.set_chat_model_override("agy", Some("seq")));

    let launch = Call {
        tool: "start_agent".into(),
        args: json!({"program": "claude", "folder": r.folder, "task": "Revisa el dispatcher"}),
    };
    let task = "Crea un agente para revisar el dispatcher";
    {
        let _request = r.aether.enter_request(Some(task));
        let outcome = r.aether.dispatch_call(&launch, task, None, None, 4000, None);
        assert!(matches!(outcome, ToolOutcome::Ask(_)), "{outcome:?}");
    }
    let id = r.aether.launch_selection().expect("staged launch picker").id;
    let chosen = r.aether.choose_launch_model(&id, "claude-opus-5-6").expect("launch approval staged");
    assert_eq!(chosen.model, "claude-opus-5-6");

    let out = r.aether.launch_chosen(&id, &[], Some("radar-1")).expect("fast picked launch succeeded");
    assert!(out.reply.starts_with("Hecho."), "{}", out.reply);
    assert_eq!(r.prompts().len(), 1, "picker confirm must not call the LLM");
    assert!(r.host.log.lock().unwrap().iter().any(|entry| entry.starts_with("spawn claude ")), "{:?}", r.host.log.lock().unwrap());
    assert!(r.aether.question_expires().is_none());
    assert_eq!(r.aether.history().last().unwrap().text, out.reply);

    // Repeating with the now-consumed id returns `stale` without spawning a second agent.
    let stale = r.aether.launch_chosen(&id, &[], Some("radar-1")).unwrap_err();
    assert_eq!(stale.code, "stale");
}

#[test]
fn local_stop_agent_is_not_refused_for_generic_sent_phrasing_without_cloud_context() {
    let r = interactive(&[]);
    let stop_call = Call { tool: "stop_agent".into(), args: json!({"target": "t-gs1"}) };

    // Without active cloud jobs or VM context, "mata al agente que enviaste" must propose local stop_agent (not VM refusal).
    let local_outcome = r.aether.dispatch_call(&stop_call, "mata al agente que enviaste", None, None, 4000, None);
    assert!(matches!(local_outcome, ToolOutcome::Ask(_)), "local stop should not be refused without cloud context: {local_outcome:?}");
    r.aether.say("no").unwrap();

    // Explicit VM wording is always refused for local stop_agent.
    let vm_outcome = r.aether.dispatch_call(&stop_call, "mata al agente que estás enviando a la VM", None, None, 4000, None);
    assert!(matches!(vm_outcome, ToolOutcome::Result(ref text) if text.starts_with("refused:") && text.contains("cloud_machine")), "{vm_outcome:?}");
}

#[test]
fn prefetch_injects_pc_status_without_code_target_and_git_status_without_search_plus_grounded_how_hint() {
    let store = Arc::new(EventStore::new(100));
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let seq = Arc::new(Seq {
        replies: Mutex::new(VecDeque::from([
            r#"{"say":"Tu PC está respondiendo bien con CPU y RAM dentro de rango."}"#.to_owned(),
            r#"{"say":"alpha-git-prefetch está en main con pending_note.txt sin commitear y feat/canary-99 pendiente."}"#.to_owned(),
            r#"{"say":"dispatch_beacon_99 en src/dispatcher.rs devuelve BEACON_FAST_PATH."}"#.to_owned(),
        ])),
        prompts: Mutex::new(Vec::new()),
    });
    let assistant = Arc::new(Assistant::new(store, seq.clone() as Arc<dyn Provider>, None, Limits::default()));
    assistant.set_memory(memory.clone());
    let aether = Aether::for_host(
        assistant,
        Arc::new(Monitor::new(Arc::new(|_| {}))),
        Arc::new(|_| {}),
        Arc::new(workspace::SystemRunner),
        Duration::from_secs(60),
        HostAccess::Interactive,
    );
    aether.set_prefetch(true);
    aether.bind_conversation("prefetch-ergonomics");

    // 1. PC performance query with ZERO events and ZERO saved roots (`CodeTarget::Unresolved`) still prefetches `pc_status`
    // and injects the tailored 1-round PC synthesis hint into Turn 1.
    aether.say("¿Podrías decirme el rendimiento de mi PC?").unwrap();
    assert!(
        matches!(aether.code_target.lock().unwrap().as_ref().map(|t| &t.target), Some(CodeTarget::Unresolved)),
        "PC query with no roots/events must have CodeTarget::Unresolved"
    );
    let prompts = seq.prompts.lock().unwrap().clone();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].contains("already read (current PC performance"), "missing prefetched pc_status: {}", prompts[0]);
    assert!(prompts[0].contains("Current live pc_status metrics"), "missing tailored PC synthesis hint: {}", prompts[0]);
    assert!(!prompts[0].contains("already read (search"), "PC query must not trigger search prefetch: {}", prompts[0]);
    assert!(!prompts[0].contains("That is what Radar read before your first step"), "tailored hint should not be diluted by generic closing line");

    // 2. Hyphenated 1-level child Git repo under a saved container root: `git_status` prefetches cleanly with ZERO `search`.
    let ws = TempWorkspace::new("prefetch-child-repos");
    let root = workspace::real_path(&ws.0.canonicalize().unwrap()).unwrap();
    let init_repo = |dir: &Path| {
        std::fs::create_dir_all(dir).unwrap();
        git(dir, &["init", "-q", "-b", "main"]);
        git(dir, &["config", "user.name", "Aether Test"]);
        git(dir, &["config", "user.email", "test@example.invalid"]);
        git(dir, &["config", "commit.gpgsign", "false"]);
    };

    let alpha = root.join("alpha-git-prefetch");
    init_repo(&alpha);
    std::fs::write(alpha.join("README.md"), "# alpha-git-prefetch\n").unwrap();
    git(&alpha, &["add", "-A"]);
    git(&alpha, &["commit", "-q", "-m", "chore: init alpha"]);
    git(&alpha, &["checkout", "-q", "-b", "feat/canary-99"]);
    std::fs::write(alpha.join("canary.txt"), "canary\n").unwrap();
    git(&alpha, &["add", "-A"]);
    git(&alpha, &["commit", "-q", "-m", "feat: canary 99"]);
    git(&alpha, &["checkout", "-q", "main"]);
    std::fs::write(alpha.join("pending_note.txt"), "dirty\n").unwrap();

    let nova = root.join("nova-router-prefetch");
    init_repo(&nova);
    std::fs::create_dir_all(nova.join("src")).unwrap();
    std::fs::write(nova.join("README.md"), "# nova-router-prefetch\n\nRequest dispatcher lives in `src/dispatcher.rs`.\n").unwrap();
    std::fs::write(
        nova.join("src/dispatcher.rs"),
        "pub fn dispatch_beacon_99(code: u16) -> &'static str { if code == 200 { \"BEACON_FAST_PATH\" } else { \"BEACON_REJECTED\" } }\n",
    ).unwrap();
    git(&nova, &["add", "-A"]);
    git(&nova, &["commit", "-q", "-m", "feat: add dispatcher"]);

    memory.aether_add_root(&root.to_string_lossy(), 1).unwrap();

    aether.say("¿Cómo está el proyecto alpha-git-prefetch en git?").unwrap();
    let prompts = seq.prompts.lock().unwrap().clone();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].contains("already read (local git status"), "missing prefetched git_status: {}", prompts[1]);
    assert!(prompts[1].contains("pending_note.txt"), "missing dirty file in prefetched git_status: {}", prompts[1]);
    assert!(prompts[1].contains("feat/canary-99"), "missing unmerged branch in prefetched git_status: {}", prompts[1]);
    assert!(prompts[1].contains("Current local git_status"), "missing tailored git_status synthesis hint: {}", prompts[1]);
    assert!(!prompts[1].contains("already read (search"), "git status prefetch must not run search: {}", prompts[1]);

    // 3. Grounded `how_works` on a hyphenated child repo prefetches README + `src/dispatcher.rs` with tailored synthesis hint
    // and ZERO wasted search for the repo's own hyphenated folder name.
    aether.say("¿Cómo funciona el dispatcher del proyecto nova-router-prefetch?").unwrap();
    let prompts = seq.prompts.lock().unwrap().clone();
    assert_eq!(prompts.len(), 3);
    assert!(prompts[2].contains("already read (README.md)"), "missing prefetched README.md: {}", prompts[2]);
    assert!(prompts[2].contains("already read (src/dispatcher.rs)"), "missing prefetched src/dispatcher.rs: {}", prompts[2]);
    assert!(prompts[2].contains("BEACON_FAST_PATH"), "missing dispatcher code content: {}", prompts[2]);
    assert!(
        prompts[2].contains("without running extra list_dir or search calls"),
        "missing tailored how_works synthesis hint: {}", prompts[2]
    );
    assert!(
        !prompts[2].contains("already read (search for «nova-router-prefetch»)"),
        "must not waste a search on the repo's own hyphenated folder name: {}", prompts[2]
    );
}

#[test]
fn prefetch_seed_succeeded_rejects_unavailable_or_partial_json_envelopes() {
    assert!(!prefetch_seed_succeeded(
        "git_status",
        r#"{"origin":"local:git","state":"unavailable","note":"no es un repositorio git o git no respondió; sin datos"}"#
    ));
    assert!(!prefetch_seed_succeeded(
        "git_status",
        r#"{"origin":"local:git","state":"partial","note":"sin datos: el estado no cabe en el presupuesto de esta respuesta"}"#
    ));
    assert!(!prefetch_seed_succeeded(
        "git_status",
        r#"{"origin":"local:git","state":"available","note":"sin datos"}"#
    ));
    assert!(!prefetch_seed_succeeded("mission_handoff", r#"{"state":"refused"}"#));
    assert!(!prefetch_seed_succeeded("session_read", r#"{"state":"error","error":"not found"}"#));
    assert!(!prefetch_seed_succeeded("read_file", "refused: outside root"));
    assert!(!prefetch_seed_succeeded("read_file", "failed: permission denied"));

    // Valid live payloads continue to pass.
    assert!(prefetch_seed_succeeded(
        "git_status",
        r#"{"origin":"local:git","state":"available","branch":"main","note":"estado leído ahora del repositorio con git"}"#
    ));
    assert!(prefetch_seed_succeeded("pc_status", r#"{"cpu":{"usedPct":12.4},"memory":{"usedGb":8.1}}"#));
    assert!(prefetch_seed_succeeded("read_file", r#"{"name":"demo","version":"1.0.0"}"#));
}
