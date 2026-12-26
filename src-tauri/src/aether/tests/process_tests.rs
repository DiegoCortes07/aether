use super::*;
use crate::aether::processes::Kind as ProcessKind;
use dispatch::worktree_tests::{temp_repo, TempRepo};

#[test]
fn process_controls_remain_available_while_chat_is_busy_and_do_not_consult_a_model() {
    let r = rig(&[], none());
    let process = r.aether.processes.register(ProcessKind::Server, "npm run dev".into(), None).unwrap();
    let _busy = r.aether.turn.lock().unwrap();
    assert!(r.aether.say("/processes").unwrap().reply.contains("npm run dev"));
    assert!(r.aether.say_with("mata el servidor", true).is_err());
    assert!(!process.stopping());
    assert!(r.aether.say("mata el servidor").unwrap().reply.contains("p1"));
    assert!(process.stopping());
    assert!(r.prompts().is_empty());
}

fn project_chat(command: &str) -> (Rig, TempRepo) {
    let repo = temp_repo();
    let call = serde_json::json!({"calls":[{"tool":"project_process","args":{
        "folder": repo.repo, "command":command
    }}]}).to_string();
    let seq = Arc::new(Seq { replies: Mutex::new([call].into_iter().collect()), prompts: Mutex::new(vec![]) });
    let r = rig_events_runner(seq.clone(), seq, AutonomySettings { enabled: true, edits: true, ..none() },
        Arc::new(workspace::SystemRunner), |_, _| {});
    save_root(&r, &repo.root);
    r.aether.bind_conversation("tui");
    (r, repo)
}

#[test]
fn a_misdirected_launch_is_corrected_to_a_proposal_in_the_same_chat() {
    let (r, repo) = project_chat("node server.js");
    std::fs::write(repo.repo.join("server.js"), "console.log('not yet')").unwrap();
    let launch = one_call("start_agent", serde_json::json!({
        "program":"claude", "folder":repo.repo, "task":"Run the server"
    }));
    r.seq.replies.lock().unwrap().push_front(launch);
    r.seq.replies.lock().unwrap().push_front(r#"{"say":"¿Quieres que inicie un agente para esto?"}"#.into());
    let reply = r.aether.say("Levanta el servidor de mi proyecto").unwrap().reply;
    assert!(reply.contains("node server.js"), "{reply}");
    assert!(r.prompts().iter().any(|p| p.contains(processes::NUDGE.trim())));
    assert!(r.prompts().iter().skip(1).any(|p| p.contains("sin iniciar otro agente") && p.contains("project_process")));
    assert!(r.aether.question_expires().is_some());
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.aether.process_indicator().is_none());
}

#[test]
fn routine_tools_remain_direct_even_when_the_model_asks_for_a_new_agent() {
    let r = rig(&[], every_switch());
    for (message, expected) in [
        ("¿Puedes compilar el proyecto?", "project_process"),
        ("Haz git pull", "project_process"),
        ("Cambia a la rama develop", "project_process"),
        ("Sube la rama a Git sin PR", "publish_branches"),
        ("Lee el archivo notes.md", "read_file"),
    ] {
        for name in ["recommend_agent", "start_agent", "dispatch_mission"] {
            let call = Call { tool: name.into(), args: serde_json::json!({"task":"do this"}) };
            let outcome = r.aether.dispatch_call(&call, message, None, None, 4000, None);
            assert!(matches!(outcome, ToolOutcome::Result(text)
                if text.starts_with("refused: ") && text.contains(expected)), "{name}: {message}");
        }
    }
    let call = Call { tool: "read_file".into(), args: serde_json::json!({"folder":r.folder,"path":"notes.md"}) };
    let result = r.aether.dispatch_call(&call, "Lee el archivo notes.md", None, None, 4000, None);
    assert!(matches!(result, ToolOutcome::Result(text) if text.contains("FOUND_ME")));
    for fetch in [false, true] {
        let status = Call { tool: "git_status".into(), args: serde_json::json!({"folder":r.folder,"fetch":fetch}) };
        let result = r.aether.dispatch_call(&status, "Trae los cambios de Git", None, None, 4000, None);
        assert!(matches!(result, ToolOutcome::Result(text) if text.contains("project_process") && text.contains("GitHub")));
    }
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.aether.question_expires().is_none());
}

#[test]
fn explicit_delegation_and_development_requests_keep_the_mission_path() {
    for request in [
        "Inicia un agente que compile la app",
        "Pídele a Codex que levante el servidor",
        "Implementa un servidor y crea una rama",
        "Cambia de rama y corrige el error de la API",
        "Compila el proyecto con un agente nuevo",
    ] {
        assert!(processes::direct_tool(request).is_none(), "{request}");
    }
}

#[test]
fn a_confirmed_server_runs_without_an_agent_and_can_be_stopped_by_the_user() {
    let (r, repo) = project_chat("node server.js");
    std::fs::write(repo.repo.join("server.js"), "console.log('READY'); setTimeout(() => {}, 60000);").unwrap();
    let ask = r.aether.say("Levanta el servidor de este proyecto con node server.js").unwrap().reply;
    assert!(ask.contains("node server.js") && r.aether.question_expires().is_some(), "{ask}");
    assert!(r.aether.process_indicator().is_none());
    r.aether.say_with("sí", true).unwrap();
    assert!(r.aether.process_indicator().is_none());
    let started = r.aether.say("sí").unwrap().reply;
    assert!(started.contains("PID") && started.contains("/kill p1"), "{started}");
    assert!(r.aether.say("/processes").unwrap().reply.contains("node server.js"));
    assert!(r.aether.say("mata el servidor").unwrap().reply.contains("p1"));
    let until = std::time::Instant::now() + Duration::from_secs(8);
    while r.aether.process_indicator().is_some() {
        assert!(std::time::Instant::now() < until, "the process did not stop");
        std::thread::sleep(Duration::from_millis(20));
    }
    let audit = r.memory.audit_list(100);
    assert!(audit.iter().any(|a| a.action_kind == "aether_project_process" && a.approved_by_user));
    assert!(!audit.iter().any(|a| a.action_kind.contains("spawn") || a.action_kind.contains("dispatch")));
    assert_eq!(r.prompts().len(), 1);
}

#[test]
fn changing_the_entry_point_or_revoking_permission_cancels_the_plan() {
    for revoke in [false, true] {
        let (r, repo) = project_chat("node server.js");
        let path = repo.repo.join("server.js");
        std::fs::write(&path, "console.log('original')").unwrap();
        r.aether.say("Inicia el servidor con node server.js").unwrap();
        assert!(r.aether.question_expires().is_some());
        if revoke {
            r.aether.set_edits_enabled(false).unwrap();
            assert!(r.aether.question_expires().is_none());
        } else {
            std::fs::write(path, "console.log('changed')").unwrap();
            let reply = r.aether.say("sí").unwrap().reply;
            assert!(reply.contains("cambió"), "{reply}");
        }
        assert!(r.aether.process_indicator().is_none());
        assert!(!r.memory.audit_list(100).iter().any(|a| a.action_kind == "aether_project_process"));
    }
}
