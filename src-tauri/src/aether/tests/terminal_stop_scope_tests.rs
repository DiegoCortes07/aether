use super::*;

const STOP_ALL: &str = "Detén a todos los agentes";

fn agent(r: &Rig, id: &str, program: &str) -> SessionInfo {
    SessionInfo {
        id: id.into(), program: program.into(), title: "PRIVATE_TITLE".into(),
        cwd: r.host.cwd.clone(), linked_session_id: Some(format!("session-{id}")),
        started_ms: 2, alive: true, exit_code: None, idle_ms: Some(0), agents: vec![],
    }
}

#[test]
fn terminal_stop_scope_lists_visible_live_agents_and_never_offers_blanket_approval() {
    let r = rig(&[r#"{"say":"","calls":[{"tool":"stop_agent","args":{"target":"t-claude"}}]}"#], every_switch());
    let mut ended = agent(&r, "ended", "claude");
    ended.alive = false;
    let mut internal = agent(&r, "internal", "claude");
    internal.cwd = r.folder.join("integrator").to_string_lossy().into_owned();
    r.aether.assistant.hide_integrator_folder(&internal.cwd);
    r.memory.hide_agent("session-hidden", 5).unwrap();
    *r.host.extra.lock().unwrap() = vec![
        agent(&r, "claude", "claude"), agent(&r, "codex", "codex"), agent(&r, "hidden", "claude"), internal, ended,
    ];
    let reply = r.aether.say(STOP_ALL).unwrap().reply;
    assert!(reply.contains("¿A cuál incluyo?") && reply.contains("t-claude — Claude Code") && reply.contains("t-codex — Codex"), "{reply}");
    assert_eq!(reply.matches("trabajo en curso: desconocido; cambios sin commitear: desconocidos").count(), 2);
    for excluded in ["t-hidden", "t-internal", "t-ended", "PRIVATE_TITLE", "session-claude"] {
        assert!(!reply.contains(excluded), "{reply}");
    }
    for answer in ["sí", "todas"] {
        assert_eq!(r.aether.say(answer).unwrap().reply, "Un «sí» no autoriza detener a todos. Escribe «incluye t-ID» para elegir uno o «no» para cancelar.");
    }
    assert_eq!(r.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
    assert!(r.prompts().is_empty());
    assert!(r.host.tail_calls().is_empty());
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.memory.audit_list(20).iter().all(|a| a.action_kind != "term_kill"));
}

#[test]
fn terminal_stop_scope_common_bulk_forms_supersede_single_stop_and_require_new_selection() {
    let r = rig(&[], every_switch());
    r.host.extra.lock().unwrap().push(agent(&r, "claude", "claude"));
    for text in [
        "Detén también a todos los agentes", "¿Puedes parar a todos los agentes, por favor?",
        "Para todos los agentes también", "Deténlos a todos", "Quiero que detengas todas las terminales",
        "Cancela todos los agentes", "Stop all running agents", "Please stop all agents too",
        "Y ahora detén también a todos los demás", "Detenlos también",
    ] {
        let call = Call { tool: "stop_agent".into(), args: serde_json::json!({"target":"t-claude"}) };
        assert!(matches!(r.aether.run_direct(&call).unwrap(), crate::aether::direct::Direct::Asked(_)));
        let reply = r.aether.say(text).unwrap().reply;
        assert!(reply.starts_with("¿A cuál incluyo? No detuve ninguna terminal."), "{text}: {reply}");
        for answer in ["a todos", "todos también", "hazlo con todos", "sí"] {
            assert_eq!(r.aether.say(answer).unwrap().reply, crate::aether::terminal_stop_scope::CHOOSE);
        }
        assert_eq!(r.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
    }
    assert!(r.prompts().is_empty());
    assert!(r.host.tail_calls().is_empty());
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.memory.audit_list(20).iter().all(|a| a.action_kind != "term_kill"));
}

#[test]
fn terminal_stop_scope_reports_linked_activity_without_claiming_worktree_is_clean() {
    let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::new()), prompts: Mutex::new(vec![]) });
    let r = rig_events(seq.clone(), seq, every_switch(), |store, _| {
        store.push(AgentEvent::new(Agent::Claude, "session-claude", crate::collector::now_ms(), Kind::Prompt));
        store.push(AgentEvent::new(Agent::Codex, "session-codex", 1, Kind::Prompt));
    });
    r.host.extra.lock().unwrap().extend([agent(&r, "claude", "claude"), agent(&r, "codex", "codex")]);
    let reply = r.aether.say(STOP_ALL).unwrap().reply;
    assert!(reply.contains("t-claude — Claude Code (trabajo en curso: sí, según Radar; cambios sin commitear: desconocidos)"), "{reply}");
    assert!(reply.contains("t-codex — Codex (trabajo en curso: desconocido; cambios sin commitear: desconocidos)"), "{reply}");
    assert!(r.prompts().is_empty());
    assert!(r.host.tail_calls().is_empty());
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn terminal_stop_scope_only_selected_snapshot_id_can_receive_written_stop_confirmation() {
    let r = rig(&[], every_switch());
    r.host.extra.lock().unwrap().push(agent(&r, "claude", "claude"));
    r.aether.say(STOP_ALL).unwrap();
    r.host.extra.lock().unwrap().push(agent(&r, "new", "codex"));
    assert_eq!(r.aether.say("incluye t-new").unwrap().reply, "Esa terminal no estaba en la lista. No detuve ninguna terminal.");
    assert_eq!(r.aether.say_with("incluye t-claude", true).unwrap().reply, "Escribe «incluye t-ID» con el teclado. No detuve ninguna terminal.");
    assert!(r.aether.say("incluye t-claude").unwrap().reply.starts_with("Para esto necesito tu OK: voy a detener "));
    assert!(r.aether.say_with("sí", true).unwrap().reply.contains("teclado"));
    for answer in ["dale", "sí, a todos", "incluye t-claude y t-new"] {
        assert_eq!(r.aether.say(answer).unwrap().reply, "Escribe «sí» para confirmar la parada de la terminal elegida o «no» para cancelar. No detuve ninguna terminal.");
    }
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert_eq!(*r.host.log.lock().unwrap(), ["kill claude"]);
    assert_eq!(r.aether.say("incluye t-claude").unwrap().reply, "No hay una lista de parada pendiente. Pide de nuevo detener a todos los agentes.");
    assert_eq!(*r.host.log.lock().unwrap(), ["kill claude"]);
    assert!(r.prompts().is_empty());
}

#[test]
fn terminal_stop_scope_allows_a_new_typed_research_request_without_confirming_either_action() {
    let r = rig(&[], every_switch());
    let searches = web_research_tests::fake(&r, Ok(r#"{"evidence":[]}"#));
    r.host.extra.lock().unwrap().push(agent(&r, "claude", "claude"));
    r.aether.say(STOP_ALL).unwrap();
    r.aether.say("incluye t-claude").unwrap();
    let reply = r.aether.say("Investiga el calendario de eclipses").unwrap().reply;
    assert!(reply.contains("«el calendario de eclipses»"), "{reply}");
    assert_eq!(r.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
    assert!(searches.lock().unwrap().is_empty());
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.prompts().is_empty());
}

#[test]
fn terminal_stop_scope_preserves_single_stop_and_rechecks_owner_on_confirmation() {
    let r = rig(&[], none());
    r.host.extra.lock().unwrap().push(agent(&r, "claude", "claude"));
    let call = Call { tool: "stop_agent".into(), args: serde_json::json!({"target":"t-gs1"}) };
    assert!(matches!(r.aether.run_direct(&call).unwrap(), crate::aether::direct::Direct::Asked(_)));
    assert_eq!(r.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
    assert!(r.host.log.lock().unwrap().is_empty());

    r.aether.say(STOP_ALL).unwrap();
    r.aether.say("incluye t-claude").unwrap();
    r.host.extra.lock().unwrap()[0].linked_session_id = Some("replacement-owner".into());
    assert!(!r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.prompts().is_empty());
}
