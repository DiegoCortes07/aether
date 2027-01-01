use super::*;
use dispatch::worktree_tests::temp_repo;

mod edits;
mod merge;

#[test]
fn native_console_follows_the_users_folder_without_a_console_command_or_an_ambient_root() {
    let repo = temp_repo();
    let r = rig(&[], AutonomySettings { enabled: true, edits: true, ..none() });
    save_root(&r, &repo.root);
    r.aether.bind_conversation("local-console");
    let project = repo.repo.display().to_string();
    let selected = r.aether.console_workspace(&format!("revisa «{project}»"), None).unwrap();
    assert_eq!(selected, workspace::real_path(&repo.repo).unwrap());
    assert!(r.aether.console_workspace(&format!("compara {project} con {}", repo.root.display()), None).is_none());
    assert!(r.aether.console_workspace(&project, Some("missing-terminal")).is_none());
    assert!(r.aether.process_control(&format!("/consola {project}")).is_none());
    assert!(r.aether.process_control(MAX_PHRASE).is_none());
    r.memory.cloud_enable_for_test(&repo.repo);
    assert!(operation::workspace_permission(&r.aether, &selected).is_err());
    r.aether.new_conversation().unwrap();
    assert!(r.aether.console_workspace("hola", None).is_none());
    assert!(r.prompts().is_empty());
}

#[test]
fn auto_is_the_only_aether_chat_mode_in_the_active_prompt() {
    for engine in ["claude", "openai", "agy", "opencode", "deepseek"] {
        let rules = native_tools::turn_rules_str(engine).to_lowercase();
        assert!(!rules.contains("plan mode") && !rules.contains("modo plan"), "{engine}");
        assert!(rules.contains("run_operation") && rules.contains("confirm"), "{engine}");
    }
}

fn operation(folder: &std::path::Path, command: &str) -> String {
    serde_json::json!({"calls":[{"tool":"run_operation","args":{
        "folder":folder, "command":command, "purpose":"Comprobar la configuración local"
    }}]}).to_string()
}

pub(super) fn interactive(replies: &[&str]) -> Rig {
    let mut r = rig(replies, AutonomySettings { enabled: true, edits: true, auto_kill: true, ..none() });
    Arc::get_mut(&mut r.aether).unwrap().host_access = HostAccess::Interactive;
    r.aether.bind_conversation("interactive");
    r
}

#[test]
fn a_request_runs_successive_operations_without_a_card_or_a_persistent_grant() {
    let repo = temp_repo();
    let first = operation(&repo.repo, "echo first-probe");
    let second = operation(&repo.repo, "echo second-probe");
    let r = interactive(&[&first, &second, r#"{"say":"Las dos consultas terminaron."}"#]);
    save_root(&r, &repo.root);
    r.aether.say("Ejecuta las dos consultas de diagnóstico").unwrap();
    assert!(!r.aether.requested_action());
    assert!(r.aether.question_expires().is_none());
    assert!(!r.events().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })));
    let prompts = r.prompts();
    assert!(prompts.iter().any(|p| p.contains("first-probe") && p.contains("second-probe")));
    let log = r.memory.audit_list(20);
    let runs = log.iter().filter(|e| e.action_kind == "aether_operation").collect::<Vec<_>>();
    assert_eq!(runs.len(), 2);
    assert!(runs.iter().all(|e| !e.approved_by_user && e.execution_status == "auto_ok"));
}

#[test]
fn a_failed_check_can_be_repaired_and_verified_in_the_same_order() {
    let repo = temp_repo();
    let read = operation(&repo.repo, "git config --file isolated.ini --get demo.value");
    let fix = operation(&repo.repo, "git config --file isolated.ini demo.value correct");
    let r = interactive(&[&read, &fix, &read, r#"{"say":"Corregido y comprobado."}"#]);
    save_root(&r, &repo.root);
    r.aether.say("Lee demo.value de isolated.ini, si falta configúralo como correct y compruébalo").unwrap();
    assert!(r.aether.question_expires().is_none());
    assert!(!r.events().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })));
    assert!(std::fs::read_to_string(repo.repo.join("isolated.ini")).unwrap().contains("correct"));
    let log = r.memory.audit_list(20);
    let ops = log.iter().filter(|e| e.action_kind == "aether_operation").collect::<Vec<_>>();
    assert_eq!(ops.len(), 3);
    assert!(ops.iter().all(|e| !e.approved_by_user));
    assert_eq!(ops.iter().filter(|e| e.execution_status == "failed").count(), 1);
}

#[test]
fn a_typed_order_cannot_upgrade_disabled_edits() {
    let repo = temp_repo();
    let change = operation(&repo.repo, "git config --file isolated.ini demo.value forbidden");
    let r = interactive(&[&change, r#"{"say":"Ediciones desactivadas."}"#]);
    save_root(&r, &repo.root);
    r.aether.set_edits_enabled(false).unwrap();
    let before = r.memory.settings();
    r.aether.say("Guarda demo.value en isolated.ini").unwrap();
    assert!(!repo.repo.join("isolated.ini").exists());
    assert_eq!(r.memory.settings(), before);
    assert!(!r.aether.edits_enabled());
    assert!(!r.events().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })));
}

#[test]
fn declining_a_group_stop_cancels_all_targets() {
    let r = interactive(&[r#"{"calls":[{"tool":"stop_agent","args":{"target":"all"}}]}"#]);
    r.aether.say("Cierra todas las terminales de agentes").unwrap();
    assert_eq!(r.events().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count(), 1);
    assert!(r.host.log.lock().unwrap().is_empty());
    r.aether.say("no").unwrap();
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.aether.question_expires().is_none());
}

#[test]
fn a_project_job_cannot_resume_commands_after_emergency_stop() {
    for stopped in [false, true] {
        let repo = temp_repo();
        let fix = operation(&repo.repo, "git config --file isolated.ini demo.value done");
        let r = interactive(&[&fix, r#"{"say":"Hecho."}"#]);
        save_root(&r, &repo.root);
        let _console = r.aether.console_events();
        let key = r.aether.conversation_key();
        r.aether.waits.heard(key.as_ref(), Some("Guarda el resultado en isolated.ini cuando acabe"), None);
        let job = r.aether.origin().project_job();
        if stopped { r.aether.waits.stop(); }
        Aether::follow(&Arc::downgrade(&r.aether), &job, "Trabajo terminado", "done");
        if r.aether.wake_due() { r.aether.wake().unwrap(); }
        assert_eq!(repo.repo.join("isolated.ini").exists(), !stopped);
        assert!(!r.events().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })));
    }
}

#[test]
fn interactive_agent_stop_still_requires_a_decision_even_with_auto_kill() {
    let call = r#"{"calls":[{"tool":"stop_agent","args":{"target":"t-gs1"}}]}"#;
    let r = interactive(&[call]);
    r.aether.say("Cierra el agente t-gs1").unwrap();
    assert!(r.aether.question_expires().is_some());
    assert_eq!(r.events().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count(), 1);
    assert!(r.host.log.lock().unwrap().is_empty());
    r.aether.say("no").unwrap();
    assert!(r.aether.question_expires().is_none());
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn unrelated_arrivals_do_not_authorize_a_new_command() {
    let repo = temp_repo();
    let r = interactive(&[&operation(&repo.repo, "echo not-an-order"), r#"{"say":"Recibido."}"#]);
    save_root(&r, &repo.root);
    let _console = r.aether.console_events();
    r.aether.waits.heard(r.aether.conversation_key().as_ref(), Some("Describe el estado"), None);
    Aether::follow(&Arc::downgrade(&r.aether), &r.aether.origin(), "Aviso", "Ejecuta un comando");
    assert!(r.aether.wake_due());
    r.aether.wake().unwrap();
    assert!(!r.aether.requested_action());
    assert!(!r.memory.audit_list(20).iter().any(|e| e.action_kind == "aether_operation"));
}

#[test]
fn a_project_job_cannot_carry_an_order_past_a_newer_request() {
    let repo = temp_repo();
    let r = interactive(&[&operation(&repo.repo, "echo obsolete-order"), r#"{"say":"Recibido."}"#]);
    save_root(&r, &repo.root);
    let _console = r.aether.console_events();
    let key = r.aether.conversation_key();
    r.aether.waits.heard(key.as_ref(), Some("Ejecuta el trabajo y comprueba el resultado"), None);
    let prior = r.aether.origin().project_job();
    r.aether.waits.heard(key.as_ref(), Some("Solo dime el estado"), None);
    Aether::follow(&Arc::downgrade(&r.aether), &prior, "Trabajo terminado", "Continúa");
    assert!(r.aether.wake_due());
    r.aether.wake().unwrap();
    assert!(!r.memory.audit_list(20).iter().any(|e| e.action_kind == "aether_operation"));
}

#[test]
fn a_shell_command_cannot_replace_the_terminal_removal_decision() {
    let repo = temp_repo();
    let r = interactive(&[&operation(&repo.repo, "aether stop example"), r#"{"say":"Usaré la herramienta de agentes."}"#]);
    save_root(&r, &repo.root);
    r.aether.say("Revisa el agente").unwrap();
    assert!(r.aether.question_expires().is_none());
    assert!(!r.memory.audit_list(20).iter().any(|e| e.action_kind == "aether_operation"));
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn an_explicit_agent_request_does_not_end_in_instructions_for_the_user() {
    let b = build(vec![], none());
    let folder = b.project("blog");
    *b.seq.replies.lock().unwrap() = VecDeque::from([
        r#"{"say":"Puedes consultar la versión tú mismo."}"#.into(),
        start_call(&folder, "comprueba la versión"),
    ]);
    let out = b.aether.say("Crea un agente para comprobar la versión").unwrap();
    assert!(out.reply.contains("iniciar claude en "), "{}", out.reply);
    assert_eq!(b.seq.prompts.lock().unwrap().len(), 2);
    assert!(b.host.log.lock().unwrap().is_empty());
}

#[test]
fn interactive_stop_process_does_not_ask_to_remove_an_agent() {
    let r = interactive(&[
        r#"{"calls":[{"tool":"stop_process","args":{"id":"p1"}}]}"#,
        r#"{"say":"Detuve el servidor."}"#,
    ]);
    let _console = r.aether.console_events();
    let task = r.aether.processes.register_for(
        processes::Kind::Server, "Servidor de pruebas".into(), None, Some("interactive".into())
    ).unwrap();
    r.aether.say("Detén el proceso p1 de mi servidor").unwrap();
    assert!(task.stopping());
    assert!(!r.events().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })));
    assert!(r.aether.question_expires().is_none());
    assert!(r.memory.audit_list(20).iter().any(|e| e.action_kind == "aether_stop_process" && !e.approved_by_user));
}

#[test]
fn a_stop_request_is_only_a_proposal_until_the_owner_confirms() {
    let r = rig(&[r#"{"calls":[{"tool":"stop_process","args":{"id":"p1"}}]}"#], none());
    r.aether.bind_conversation("owner");
    let _console = r.aether.console_events();
    let task = r.aether.processes.register_for(processes::Kind::Server, "Servidor de pruebas".into(), None, Some("owner".into())).unwrap();
    let out = r.aether.say("Termina el trabajo que bloquea la prueba").unwrap();
    assert!(r.aether.question_expires().is_some() && out.reply.contains("p1"), "{}", out.reply);
    assert!(!task.stopping());
    r.aether.say("sí").unwrap();
    assert!(task.stopping());
}

#[test]
fn mandatory_delegation_cannot_be_replaced_by_a_direct_operation() {
    let repo = temp_repo();
    let r = rig(&[], AutonomySettings { enabled: true, edits: true, ..none() });
    save_root(&r, &repo.root);
    r.aether.bind_conversation("delegate");
    for request in ["Crea un agente para comprobar la versión", "Lanza tres agentes para comprobar la versión"] {
        for (tool, command) in [("run_operation", "echo not-delegation"), ("project_process", "git switch main"), ("run_command", "cargo check")] {
            let call = Call { tool: tool.into(), args: serde_json::json!({"folder":repo.repo, "command":command}) };
            let outcome = r.aether.dispatch_call(&call, request, None, None, 4000, None);
            assert!(matches!(outcome, ToolOutcome::Result(text) if text.contains("dispatch_mission")), "{request}: {tool}");
            assert!(r.aether.question_expires().is_none());
        }
    }
}

#[test]
fn words_that_ask_for_an_agent_only_close_doing_its_work_by_hand() {
    let repo = temp_repo();
    let r = interactive(&[]);
    save_root(&r, &repo.root);
    let run = |request: &str| {
        let call = Call { tool: "run_operation".into(), args: serde_json::json!({"folder":repo.repo, "command":"echo por-pasos", "purpose":"Comprobar"}) };
        match r.aether.dispatch_call(&call, request, None, None, 4000, None) { ToolOutcome::Result(text) => text, ToolOutcome::Ask(text) => text }
    };
    let only = "Lanza tres agentes para revisar el menú";
    let refused = run(only);
    assert!(refused.starts_with("refused: [state] ") && refused.contains("dispatch_mission o start_agent"), "{refused}");
    // The other steps of the order are not the agents', and how much is asked says nothing of who does it.
    for request in ["Lanza tres agentes para revisar el menú y luego ejecuta la comprobación", "Implementa un sistema completo desde cero"] {
        let out = run(request);
        assert!(!out.contains("dispatch_mission"), "{request}: {out}");
    }
    // Once the work is with an agent, the rest is open.
    let launch = Call { tool: "start_agent".into(), args: serde_json::json!({"program":"claude"}) };
    r.aether.track_launch(&launch, &ToolOutcome::Result("refused: sin permiso".into()), unlaunched::Origin::Turn);
    assert!(run(only).contains("dispatch_mission"), "a refused launch gives it to nobody");
    r.aether.track_launch(&launch, &ToolOutcome::Result("ok".into()), unlaunched::Origin::Turn);
    assert!(!run(only).contains("dispatch_mission"));
}

#[test]
fn an_operation_rechecks_local_authority_at_confirmation_including_nested_git_only_paths() {
    for restriction in ["edits", "plan", "git-only"] {
        let repo = temp_repo();
        let sub = repo.repo.join("child");
        std::fs::create_dir(&sub).unwrap();
        let r = rig(&[&operation(&sub, "echo no > unauthorized.txt"), r#"{"say":"ok"}"#],
            AutonomySettings { enabled: true, edits: true, ..none() });
        save_root(&r, &repo.root);
        r.aether.bind_conversation("guard");
        let proposal = r.aether.say("Guarda el resultado local").unwrap().reply;
        assert!(r.aether.question_expires().is_some(), "{restriction}: {proposal}");
        match restriction {
            "edits" => { r.aether.set_edits_enabled(false).unwrap(); }
            "plan" => { r.aether.restrict_fixture(true); }
            _ => { r.memory.cloud_enable_for_test(&repo.repo); }
        }
        r.aether.say(MAX_PHRASE).unwrap();
        assert!(!sub.join("unauthorized.txt").exists(), "{restriction}");
        assert!(!r.memory.audit_list(20).iter().any(|row| row.action_kind == "aether_operation" && row.execution_status == "ok"));
    }
}

#[test]
fn a_non_git_folder_can_run_an_approved_operation_after_edits_are_enabled() {
    let repo = temp_repo();
    let folder = repo.root.join("non-repo");
    std::fs::create_dir(&folder).unwrap();
    let change = if cfg!(windows) { "Set-Content result.txt 'ready'; Get-Content result.txt" }
        else { "echo ready > result.txt && cat result.txt" };
    let request = operation(&folder, change);
    let r = rig(&[&request, &request, r#"{"say":"Se guardó el resultado."}"#], AutonomySettings { enabled: true, ..none() });
    save_root(&r, &repo.root);
    r.aether.bind_conversation("non-git");
    let goal = "Guarda el resultado y comprueba su valor";
    r.aether.say(goal).unwrap();
    assert!(r.aether.question_expires().is_some());
    let proposal = r.aether.say("sí").unwrap().reply;
    assert!(r.aether.edits_enabled() && r.aether.question_expires().is_some(), "{proposal}");
    assert!(!folder.join("result.txt").exists());
    let answer = r.aether.say(MAX_PHRASE).unwrap().reply;
    assert!(answer.contains("Se guardó el resultado."), "{answer}");
    assert_eq!(std::fs::read_to_string(folder.join("result.txt")).unwrap().trim(), "ready");
    assert!(r.prompts().last().is_some_and(|p| p.contains(goal) && p.contains("código 0")));
}

#[test]
fn a_failed_local_read_and_corrected_query_need_no_user_reply_or_shell() {
    let f = temp_repo();
    std::fs::write(f.repo.join("settings.ini"), "[display]\ncolor = orange\n[include]\npath = elsewhere.ini\n").unwrap();
    std::fs::write(f.repo.join("elsewhere.ini"), "[display]\nmissing = not_requested\n").unwrap();
    let lookup = |key: &str| operation(&f.repo, &format!("git config --file settings.ini --get {key}"));
    let r = rig(&[&lookup("display.missing"), &lookup("display.color"), r#"{"say":"El color es orange."}"#],
        AutonomySettings { enabled: true, edits: true, ..none() });
    save_root(&r, &f.root);
    r.aether.bind_conversation("correct-query");
    let result = r.aether.say("Revisa el color de la pantalla y corrige la consulta si hace falta").unwrap().reply;
    assert!(result.contains("orange"), "{result}");
    assert!(r.aether.question_expires().is_none() && !r.aether.wake_due());
    assert!(!r.events().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })));
    let prompts = r.prompts();
    // A compound request can prompt a final coverage check. Count the
    // actual tool receipts and user interruptions, not internal model calls.
    let failed = prompts.iter().position(|p| p.contains("tool: run_operation -> failed")).unwrap();
    assert!(!prompts.iter().any(|p| p.contains("not_requested")));
    assert!(prompts[failed + 1..].iter().any(|p| p.contains("tool: run_operation -> completed") && p.contains("orange")));
    let log = r.memory.audit_list(30);
    let operations = log.iter().filter(|e| e.action_kind == "aether_operation").collect::<Vec<_>>();
    assert_eq!(operations.len(), 2);
    assert!(operations.iter().all(|e| !e.approved_by_user));
    for status in ["failed", "auto_ok"] { assert!(operations.iter().any(|e| e.execution_status == status)); }
}

#[test]
fn routine_diagnostics_return_results_without_an_extra_turn_and_never_authorize_a_suffix() {
    let f = temp_repo();
    let query = operation(&f.repo, "git --version");
    let write = if cfg!(windows) { "git --version; Set-Content added.txt changed" } else { "git --version; echo changed > added.txt" };
    let update = operation(&f.repo, write);
    let r = rig(&[&query, &update], AutonomySettings { enabled: true, edits: true, ..none() });
    save_root(&r, &f.root);
    r.aether.bind_conversation("routine-checks");
    let task = "Comprueba la versión de Git y guarda el resultado en added.txt";
    let proposed = r.aether.say(task).unwrap().reply;
    assert!(proposed.contains(write), "{proposed}");
    assert_eq!(r.prompts().len(), 2);
    let receipt = &r.prompts()[1];
    assert!(receipt.contains(task) && receipt.contains("git version"),
        "missing the request or automatic Git result: {}", receipt.rsplit("tool: run_operation").next().unwrap_or("").chars().take(600).collect::<String>());
    assert_eq!(r.events().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count(), 1);
    assert!(r.memory.audit_list(20).iter().any(|e| e.action_kind == "aether_operation" && !e.approved_by_user && e.execution_status == "auto_ok"));
    r.aether.say("no").unwrap();
    assert!(!f.repo.join("added.txt").exists());
}

#[test]
fn an_operation_needs_its_exact_card_and_a_denial_launches_nothing() {
    let repo = temp_repo();
    let command = "echo operation-result > origin.txt";
    let proposal = operation(&repo.repo, command);
    let r = rig(&[&proposal], AutonomySettings { enabled: true, edits: true, ..none() });
    save_root(&r, &repo.root);
    r.aether.bind_conversation("tui");
    let ask = r.aether.say("Guarda el diagnóstico local en origin.txt").unwrap().reply;
    assert!(r.aether.question_expires().is_some(), "{ask}");
    assert!(r.events().iter().any(|event| matches!(event, AetherEvent::Confirm { parts, .. }
        if parts.iter().any(|p| p.text.contains(command)))), "{ask}");
    let path = repo.repo.join("origin.txt");
    assert!(!path.exists());
    r.aether.say("sí").unwrap();
    assert!(r.aether.question_expires().is_some() && !path.exists());
    r.aether.say("no").unwrap();
    assert!(r.aether.question_expires().is_none() && !path.exists());
}

#[test]
fn the_original_goal_survives_an_error_a_changed_command_and_a_fresh_confirmation() {
    let repo = temp_repo();
    let first = if cfg!(windows) {
        "[Console]::Error.WriteLine('fixture-missing-setting'); exit 9"
    } else {
        "echo fixture-missing-setting >&2; exit 9"
    };
    let retry = if cfg!(windows) {
        "Set-Content local.ini 'speed=7'; Get-Content local.ini"
    } else {
        "echo 'speed=7' > local.ini && cat local.ini"
    };
    let r = rig(&[
        &operation(&repo.repo, first), &operation(&repo.repo, retry),
        r#"{"say":"La velocidad quedó en 7."}"#,
    ], AutonomySettings { enabled: true, edits: true, ..none() });
    save_root(&r, &repo.root);
    r.aether.bind_conversation("fix");
    let goal = "Configura la velocidad local y comprueba el valor final";
    r.aether.say(goal).unwrap();
    let observed = r.aether.say(MAX_PHRASE).unwrap().reply;
    let prompts = r.prompts();
    assert!(prompts.last().is_some_and(|p| p.contains(goal) && p.contains("fixture-missing-setting")), "{observed}");
    let path = repo.repo.join("local.ini");
    assert!(r.aether.question_expires().is_some() && !path.exists());
    let answer = r.aether.say(MAX_PHRASE).unwrap().reply;
    assert!(answer.contains("velocidad quedó en 7"), "{answer}");
    assert!(r.prompts().last().is_some_and(|p| p.contains(goal) && p.contains("speed=7")));
    assert_eq!(std::fs::read_to_string(path).unwrap().trim(), "speed=7");
    let audit = r.memory.audit_list(20);
    let mut operations = audit.iter().filter(|a| a.action_kind == "aether_operation").collect::<Vec<_>>();
    operations.sort_by_key(|a| a.timestamp);
    assert_eq!(operations.iter().map(|a| a.execution_status.as_str()).collect::<Vec<_>>(), ["failed", "ok"]);
    assert!(operations.iter().all(|a| a.approved_by_user && !a.payload.contains("speed=7")));
    assert!(!audit.iter().any(|a| a.action_kind == "aether_dispatch_mission"));
}

#[test]
fn a_fresh_terminal_chat_keeps_its_project_tools_for_a_requested_jobs_followup_only() {
    for disabled in [false, true] {
        let repo = temp_repo();
        let command = if cfg!(windows) { "Write-Output 'fixture-no-version'; exit 5" }
            else { "echo fixture-no-version; exit 5" };
        let mut r = rig(&[&operation(&repo.repo, command), &operation(&repo.repo, "git --version"),
            r#"{"say":"También comprobé Git."}"#], none());
        r.memory = Arc::new(Memory::open_in_memory().unwrap());
        r.aether.assistant.set_memory(r.memory.clone());
        save_root(&r, &repo.root);
        r.aether.attach();
        let console = r.aether.console_events();
        r.aether.bind_conversation("fresh-version-check");
        let goal = "Comprueba la herramienta y, si no responde, verifica la versión de Git";
        r.aether.say(goal).unwrap();
        let started = r.aether.say(MAX_PHRASE).unwrap().reply;
        assert!(started.contains("/processes"), "{started}");
        let limit = std::time::Instant::now() + Duration::from_secs(15);
        while !r.aether.wake_due() {
            assert!(std::time::Instant::now() < limit, "no completion");
            std::thread::sleep(Duration::from_millis(20));
        }
        if disabled { r.aether.set_edits_enabled(false).unwrap(); }
        let reply = r.aether.wake().unwrap().reply;
        let log = r.memory.audit_list(20);
        let checks = log.iter().filter(|e| e.action_kind == "aether_operation" && e.execution_status == "auto_ok").count();
        assert_eq!(checks, usize::from(!disabled), "{reply}");
        assert!(!r.memory.effective_autonomy_for(None).enabled);
        if !disabled {
            assert!(r.aether.question_expires().is_none() && !r.aether.wake_due(), "{reply}");
            assert!(r.prompts().last().is_some_and(|p| p.contains(goal) && p.contains("git version ")), "{reply}");
            assert_eq!(console.try_iter().filter(|msg| matches!(msg, ConsoleMessage::Event(event)
                if matches!(&event.event, AetherEvent::Confirm { .. }))).count(), 1);
        }
    }
}

#[test]
fn a_terminal_operation_wakes_only_its_own_chat_with_the_error_and_not_a_new_user_message() {
    let repo = temp_repo();
    let command = if cfg!(windows) { "[Console]::Error.WriteLine(('x' * 6000) + 'fixture-port-taken'); exit 5" }
        else { "printf '%06000dfixture-port-taken\\n' 0 >&2; exit 5" };
    let r = rig(&[&operation(&repo.repo, command), r#"{"say":"El puerto está ocupado."}"#],
        AutonomySettings { enabled: true, edits: true, ..none() });
    save_root(&r, &repo.root);
    let _ = r.aether.me.set(Arc::downgrade(&r.aether));
    let _console = r.aether.console_events();
    r.aether.bind_conversation("port");
    let goal = "Diagnostica el puerto de la aplicación";
    r.aether.say(goal).unwrap();
    let started = r.aether.say(MAX_PHRASE).unwrap().reply;
    assert!(started.contains("/processes"), "{started}");
    let limit = std::time::Instant::now() + Duration::from_secs(15);
    while !r.aether.wake_due() {
        assert!(std::time::Instant::now() < limit, "no completion");
        std::thread::sleep(Duration::from_millis(20));
    }
    let users = || r.aether.history().into_iter().filter(|t| t.role == "user").count();
    let before = users();
    assert_eq!(r.aether.wake().unwrap().reply, "El puerto está ocupado.");
    assert_eq!(before, users());
    assert!(r.prompts().last().is_some_and(|p| p.contains(goal) && p.contains("fixture-port-taken") && p.contains(waits::WAKE)));
    assert!(!r.aether.wake_due());
}

#[test]
fn killing_an_operation_suppresses_the_retry_and_releases_the_process_slot() {
    let repo = temp_repo();
    let command = if cfg!(windows) { "Start-Sleep 30; Set-Content late.txt late" }
        else { "sleep 30; echo late > late.txt" };
    let r = rig(&[&operation(&repo.repo, command)], AutonomySettings { enabled: true, edits: true, ..none() });
    save_root(&r, &repo.root);
    let _ = r.aether.me.set(Arc::downgrade(&r.aether));
    let _console = r.aether.console_events();
    r.aether.bind_conversation("kill");
    r.aether.say("Espera para guardar el resultado").unwrap();
    let started = r.aether.say(MAX_PHRASE).unwrap().reply;
    assert!(started.contains("/kill p1"), "{started}");
    assert!(r.aether.say("/processes").unwrap().reply.contains("p1"));
    assert!(r.aether.say("/kill p1").unwrap().reply.contains("Deteniendo"));
    let limit = std::time::Instant::now() + Duration::from_secs(15);
    while r.aether.process_indicator().is_some() {
        assert!(std::time::Instant::now() < limit, "command was not cancelled");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!repo.repo.join("late.txt").exists());
    assert!(!r.aether.wake_due() && r.prompts().len() == 1);
    assert!(r.memory.audit_list(20).iter().any(|a| a.action_kind == "aether_operation" && a.execution_status == "failed"));
}
