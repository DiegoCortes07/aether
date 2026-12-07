use super::*;

const SCOUT: &str = r#"{"say":"","calls":[{"tool":"list_workspaces","args":{}}]}"#;
const MESSAGE: &str = r#"{"say":"","calls":[{"tool":"message_agent","args":{"target":"t-gs1","text":"continúa"}}]}"#;

#[test]
fn radar_step_recovery_final_slot_only_proposes_agent_actions() {
    let final_reply = r#"{"say":"","calls":[{"tool":"list_workspaces","args":{}},{"tool":"message_agent","args":{"target":"t-gs1","text":"continúa"}},{"tool":"stop_agent","args":{"target":"t-gs1"}}]}"#;
    let mut replies = vec![SCOUT; MAX_STEPS - 1];
    replies.push(final_reply);
    let r = rig(&replies, AutonomySettings { enabled: true, auto_message: true, auto_kill: true, ..none() });
    let reply = r.aether.say("Dile al agente que continúe").unwrap().reply;
    assert!(reply.starts_with("Para esto necesito tu OK:"), "{reply}");
    assert!(r.host.log.lock().unwrap().is_empty());
    assert_eq!(r.prompts().len(), MAX_STEPS);
    let events = r.events.lock().unwrap();
    assert_eq!(events.iter().filter(|event| matches!(event, AetherEvent::ToolStart { tool, .. } if tool == "list_workspaces")).count(), MAX_STEPS - 1);
    assert!(!events.iter().any(|event| matches!(event, AetherEvent::ToolStart { tool, .. } if tool == "stop_agent")));
    assert_eq!(events.iter().filter(|event| matches!(event, AetherEvent::Confirm { .. })).count(), 1);
}

#[test]
fn radar_step_recovery_final_slot_start_and_dispatch_do_not_run_under_autonomy() {
    let repo = dispatch::worktree_tests::temp_repo();
    let settings = AutonomySettings { enabled: true, auto_spawn: true, auto_message: true, ..none() };
    for tool in ["start_agent", "dispatch_mission"] {
        let r = rig(&[SCOUT], settings.clone());
        save_root(&r, &repo.root);
        r.aether.mock_mission_spawn.store(true, Ordering::SeqCst);
        let launch = one_call(tool, serde_json::json!({
            "folder": repo.repo, "repo": repo.repo, "program": "claude", "slug": "final-slot",
            "task": "Organiza el recomendador por familias y proveedores"
        }));
        let mut replies = VecDeque::from(vec![SCOUT.to_owned(); MAX_STEPS - 1]);
        replies.push_back(launch);
        *r.seq.replies.lock().unwrap() = replies;
        let reply = r.aether.say("Organiza el recomendador por familias y proveedores").unwrap().reply;
        assert!(reply.starts_with("Para esto necesito tu OK:"), "{tool}: {reply}");
        assert!(r.host.log.lock().unwrap().is_empty(), "{tool}");
        assert!(r.aether.question_expires().is_some(), "{tool}");
    }
}

#[test]
fn radar_step_recovery_named_file_precedes_recon_and_bounds_model_steps() {
    let r = rig(&[SCOUT], none());
    std::fs::write(r.folder.join("request.md"), "synthetic-request-evidence").unwrap();
    std::fs::write(r.folder.join("README.md"), "unrelated-readme").unwrap();
    r.aether.set_prefetch(true);
    let reply = r.aether.say("Explícame en detalle request.md y qué hace el agente Claude").unwrap().reply;
    let prompts = r.prompts();
    assert_eq!(prompts.len(), 3);
    assert!(prompts[0].contains("[0.1] already read (request.md):") && prompts[0].contains("synthetic-request-evidence"));
    assert!(!prompts[0].contains("unrelated-readme"));
    assert!(reply.contains("Lectura de archivos"), "{reply}");
    let events = r.events.lock().unwrap();
    assert!(matches!(events.iter().find(|event| matches!(event, AetherEvent::ToolStart { .. })), Some(AetherEvent::ToolStart { tool, .. }) if tool == "read_file"));
    assert!(!events.iter().any(|event| matches!(event, AetherEvent::ToolStart { tool, .. } if tool == "session_list")));
}

#[test]
fn radar_step_recovery_repeated_request_uses_fresh_reads_and_no_action_replay() {
    let r = rig(&[MESSAGE, r#"{"say":"Solo una vez."}"#],
        AutonomySettings { enabled: true, auto_message: true, ..none() });
    let file = r.folder.join("request.md");
    std::fs::write(&file, "old-local-evidence").unwrap();
    r.aether.set_prefetch(true);
    let request = "Lee request.md y dile al agente que continúe";
    r.aether.say(request).unwrap();
    let original_writes = r.host.log.lock().unwrap().clone();
    assert_eq!(original_writes, ["gs1:continúa", "gs1:\r"], "normal first-step autonomy is preserved");
    std::fs::write(&file, "fresh-local-evidence").unwrap();
    let prior_calls = r.prompts().len();
    // Replace the script without changing the provider or conversation.
    *r.seq.replies.lock().unwrap() = VecDeque::from([MESSAGE.to_owned(), r#"{"say":"No repetí la acción."}"#.to_owned()]);
    let reply = r.aether.say(request).unwrap().reply;
    let prompts = r.prompts();
    assert_eq!(prompts.len(), prior_calls + 2);
    assert!(prompts[prior_calls].contains("Resume the previous read-only plan: read_file."));
    assert!(prompts[prior_calls].contains("fresh-local-evidence") && !prompts[prior_calls].contains("old-local-evidence"));
    assert!(reply.starts_with("No repetí la acción."), "{reply}");
    assert_eq!(*r.host.log.lock().unwrap(), original_writes);
    assert!(!r.events.lock().unwrap().iter().any(|event| matches!(event, AetherEvent::Confirm { .. })));
}

#[test]
fn radar_step_recovery_written_approval_does_not_allow_replay_of_the_request() {
    let done = r#"{"say":"No repetí la acción."}"#;
    let r = rig(&[MESSAGE], none());
    let request = "Dile al agente que continúe";
    let reply = r.aether.say(request).unwrap().reply;
    assert!(reply.starts_with("Para esto necesito tu OK:"), "{reply}");
    assert!(r.host.log.lock().unwrap().is_empty());
    let approved = r.aether.say("sí").unwrap().reply;
    assert!(approved.starts_with("Hecho."), "{approved}");
    assert_eq!(*r.host.log.lock().unwrap(), ["gs1:continúa", "gs1:\r"]);
    let before = r.prompts().len();
    *r.seq.replies.lock().unwrap() = VecDeque::from([MESSAGE.to_owned(), done.to_owned()]);
    let repeated = r.aether.say(request).unwrap().reply;
    assert!(repeated.starts_with("No repetí la acción."), "{repeated}");
    assert!(r.prompts()[before].contains("[Radar: repeated request."));
    assert!(r.aether.question_expires().is_none());
    assert_eq!(*r.host.log.lock().unwrap(), ["gs1:continúa", "gs1:\r"]);
    assert_eq!(r.events.lock().unwrap().iter().filter(|event| matches!(event, AetherEvent::Confirm { .. })).count(), 1);

    // Identical chat wording does not make a different payload the already-executed action.
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"calls":[{"tool":"message_agent","args":{"target":"t-gs1","text":"adelante"}}]}"#.to_owned()]);
    let new_question = r.aether.say(request).unwrap().reply;
    assert!(new_question.starts_with("Para esto necesito tu OK:") && new_question.contains("«adelante»"), "{new_question}");
    assert_eq!(*r.host.log.lock().unwrap(), ["gs1:continúa", "gs1:\r"]);
    assert_eq!(r.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
}

#[test]
fn radar_private_typed_research_has_no_prompt_save_or_inference_history() {
    let r = rig(&[r#"{"say":"Respuesta posterior."}"#], none());
    let prompt_save = std::sync::OnceLock::new();
    let request = "Investiga ./README.md";
    let history = r.aether.history().len();
    assert!(research_input_is_private(request));
    let refused = r.aether.say_scoped_with_origin(request, false, None, Some(&prompt_save)).unwrap().reply;
    assert_eq!(refused, "La consulta sería: «./README.md». Contiene una ruta local; quítala o edítala.");
    assert_eq!(prompt_save.get(), Some(&false));
    assert_eq!(r.aether.history().len(), history);
    assert!(r.prompts().is_empty());
    assert!(r.aether.question_expires().is_none());
    assert_eq!(r.aether.say("Hola").unwrap().reply, "Respuesta posterior.");
    assert!(!r.prompts()[0].contains(request));
    assert!(!r.prompts()[0].contains(&refused));
}

#[test]
fn radar_step_recovery_repeated_chat_keeps_history_without_entering_recovery() {
    let r = rig(&[r#"{"say":"Primer saludo."}"#], none());
    assert_eq!(r.aether.say("hola").unwrap().reply, "Primer saludo.");
    assert_eq!(r.aether.say("hola").unwrap().reply, "Primer saludo.");
    let prompts = r.prompts();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].contains("aether: Primer saludo."));
    assert!(!prompts[1].contains("[Radar: repeated request."));
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.aether.question_expires().is_none());
}

#[test]
fn radar_step_recovery_repeated_refusal_still_explains_the_problem_and_allows_correction() {
    let invalid = r#"{"calls":[{"tool":"message_agent","args":{"target":"t-gs1","text":"Vuelve a mirar los fallos"}}]}"#;
    let done = r#"{"say":"Listo."}"#;
    let r = rig(&[invalid, done], none());
    let request = "Dile al agente que continúe";
    let expected = "Listo.\n\nNo se ejecutó: message_agent — Para delegar o dar seguimiento usa instruction con un objetivo concreto; text es solo para respuestas directas breves.";
    for _ in 0..2 {
        *r.seq.replies.lock().unwrap() = VecDeque::from([invalid.to_owned(), done.to_owned()]);
        assert_eq!(r.aether.say(request).unwrap().reply, expected);
        assert!(r.host.log.lock().unwrap().is_empty());
        assert!(r.aether.question_expires().is_none());
    }
    *r.seq.replies.lock().unwrap() = VecDeque::from([MESSAGE.to_owned()]);
    assert!(r.aether.say(request).unwrap().reply.starts_with("Para esto necesito tu OK:"));
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.aether.question_expires().is_some());
}

#[test]
fn radar_step_recovery_same_request_in_another_conversation_does_not_resume() {
    let r = rig(&[SCOUT, r#"{"say":"Primera lectura."}"#], none());
    let request = "Lista los espacios";
    r.aether.say(request).unwrap();
    r.aether.bind_conversation("step-recovery-other");
    let before = r.prompts().len();
    assert_eq!(r.aether.say(request).unwrap().reply, "Primera lectura.");
    assert!(!r.prompts()[before].contains("Resume the previous read-only plan"));
}
