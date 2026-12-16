use super::*;

fn roster() -> Rig {
    let seq = Arc::new(Seq {
        replies: Mutex::new(VecDeque::from([r#"{"say":"full turn"}"#.to_owned()])),
        prompts: Mutex::new(vec![]),
    });
    let r = rig_events(seq.clone(), seq, none(), |store, _| {
        let now = crate::collector::now_ms();
        let mut edit = ev(Agent::Codex, "editing", Kind::ToolStart, now - 4_000, Some("C:/demo/Atlas"), None);
        edit.tool = Some("Edit".into());
        edit.detail = Some("PRIVATE_ARGUMENT".into());
        store.push(edit);
        store.push(ev(Agent::Opencode, "waiting", Kind::PermissionRequest, now - 8_000, Some("C:/demo/Luna"), Some("PRIVATE_REQUEST")));
        store.push(ev(Agent::Claude, "old", Kind::Prompt, now - crate::assistant::LIVE_WINDOW_MS - 1, Some("Ancient"), None));
        store.push(ev(Agent::Claude, "done", Kind::SessionEnd, now, Some("Over"), None));
        store.push(ev(Agent::Codex, "invisible", Kind::Prompt, now, Some("Hidden"), None));
    });
    r.memory.hide_agent("invisible", 5).unwrap();
    r
}

#[test]
fn observed_agents_and_projects_reach_chat_without_a_model_or_tool_round() {
    let r = roster();
    r.aether.set_prefetch(true);
    let answer = r.aether.say("¿Qué agentes están activos y en qué proyectos?").unwrap().reply;
    for fact in ["OpenCode", "Luna", "esperando tu permiso", "Codex", "Atlas", "Edit", "hace", "Claude Code"] {
        assert!(answer.contains(fact), "{fact}: {answer}");
    }
    for excluded in ["Ancient", "Over", "Hidden", "PRIVATE_", "C:/demo"] {
        assert!(!answer.contains(excluded), "{answer}");
    }
    assert_eq!(r.says(), [answer.clone()]);
    assert_eq!(r.aether.history().last().unwrap().text, answer);
    let timing = r.aether.latency().unwrap();
    assert!(timing.call_chains.is_empty() && timing.first_visible_event_ms.is_some());
    assert!(r.prompts().is_empty() && r.host.tail_calls().is_empty());
    assert!(!r.events().iter().any(|e| matches!(e, AetherEvent::Tool { .. })));
}

#[test]
fn current_edit_names_only_a_safe_observed_file_not_the_command_or_folder() {
    let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::new()), prompts: Mutex::new(vec![]) });
    let r = rig_events(seq.clone(), seq, none(), |store, _| {
        for (id, tool, detail) in [("edit", "Edit", "drafts/index.md"), ("hidden", "Write", ".private/note.md"),
            ("shell", "Bash", "release.sh"), ("absolute", "Edit", "C:/private/config.rs")] {
            let mut e = ev(Agent::Claude, id, Kind::ToolStart, crate::collector::now_ms(), Some("Atlas"), None);
            e.tool = Some(tool.into());
            e.detail = Some(detail.into());
            e.source = Some("gentle-shell".into());
            store.push(e);
        }
    });
    let answer = r.aether.say("¿Cómo van mis agentes?").unwrap().reply;
    assert!(answer.contains("Gentle Shell (Claude) · Atlas") && answer.contains("index.md"), "{answer}");
    assert!(["drafts", "note.md", "release.sh", "config.rs"].iter().all(|s| !answer.contains(s)), "{answer}");
    assert!(r.prompts().is_empty());
}

#[test]
fn permission_and_work_questions_select_different_observations() {
    let r = roster();
    let waits = r.aether.say("Que agentes esperan mi permiso?").unwrap().reply;
    assert!(waits.contains("Luna") && !waits.contains("Atlas"), "{waits}");
    let projects = r.aether.say("¿En qué proyectos están trabajando mis agentes?").unwrap().reply;
    assert!(projects.contains("Atlas") && !projects.contains("Luna"), "{projects}");
    assert!(r.prompts().is_empty());
}

#[test]
fn only_a_fresh_host_snapshot_answers_the_terminal_inventory() {
    let r = rig(&[r#"{"say":"full turn"}"#], none());
    assert!(r.aether.freeze_snapshot_for_test(Duration::from_secs(5)));
    let question = "¿Qué terminales tengo abiertas en Aether?";
    let mut data = r.aether.snapshot.get();
    data.host_observed = Some((crate::collector::now_ms(), std::time::Instant::now()));
    let mut hidden = data.terminals[0].clone();
    hidden.id = "hidden".into();
    hidden.linked_session_id = Some("invisible".into());
    r.memory.hide_agent("invisible", 7).unwrap();
    data.terminals.push(hidden);
    r.aether.snapshot.set_for_test(data.clone());
    let answer = r.aether.say(question).unwrap().reply;
    assert!(answer.contains("t-gs1") && answer.contains("gentle-shell") && answer.contains("Aether"), "{answer}");
    assert!(!answer.contains("t-hidden"), "{answer}");
    assert!(r.prompts().is_empty() && r.host.tail_calls().is_empty());
    data.host_failed = true;
    r.aether.snapshot.set_for_test(data.clone());
    assert_eq!(r.aether.say(question).unwrap().reply, "full turn");
    data.host_failed = false;
    data.host_observed = Some((1, std::time::Instant::now() - Duration::from_secs(30)));
    r.aether.snapshot.set_for_test(data);
    assert_eq!(r.aether.say(question).unwrap().reply, "full turn");
    assert_eq!(r.prompts().len(), 2);
}

#[test]
fn missing_evidence_modifiers_actions_and_scoped_questions_keep_the_full_turn() {
    let r = rig(&[r#"{"say":"full turn"}"#], none());
    for question in ["¿Qué agentes esperan mi permiso?", "¿Cómo van mis agentes desde ayer?",
        "¿Cómo van mis agentes? Detén a Codex.", "¿Cómo van mis agentes en Atlas?"] {
        assert_eq!(r.aether.say(question).unwrap().reply, "full turn", "{question}");
    }
    let q = "¿Cómo van mis agentes?";
    assert_eq!(r.aether.say_scoped(q, false, Some("radar-1")).unwrap().reply, "full turn");
    assert_eq!(r.aether.say_with(q, true).unwrap().reply, "full turn");
    r.aether.set_plan_mode(true);
    assert_eq!(r.aether.say(q).unwrap().reply, "full turn");
    assert_eq!(r.prompts().len(), 7);
}
