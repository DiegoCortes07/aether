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
