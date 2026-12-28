//! The lookout, the real event projection, local Git and the chat sink. Never a real agent.
use super::*;
use crate::aether::dispatch::worktree_tests::{git, temp_repo};
use crate::persistence::verify_receipts::ReceiptPolicy;

fn with_events(add: impl FnOnce(&EventStore, &str)) -> Rig {
    let seq = Arc::new(Seq { replies: Mutex::default(), prompts: Mutex::default() });
    let dir = std::env::temp_dir().join(format!("chat-attention-{}", uuid::Uuid::new_v4()));
    rig_events_runner_in(seq.clone(), seq, none(), Arc::new(workspace::SystemRunner), dir, add)
}

#[test]
fn an_unlinked_host_wait_surfaces_once_without_a_draft_or_a_synthetic_event() {
    let r = with_events(|_, _| {});
    let now = crate::collector::now_ms();
    let host = SessionInfo {
        linked_session_id: None, id: "agent1".into(), program: "agy".into(),
        title: "not part of the alert".into(), cwd: r.host.cwd.clone(), started_ms: now - 320_000,
        alive: true, exit_code: None, idle_ms: Some(310_000), agents: vec![],
    };
    r.host.extra.lock().unwrap().push(host.clone());
    *r.host.screen_for.lock().unwrap() = Some(host.id.clone());
    *r.host.screen.lock().unwrap() = Some(vec!["secret file".into(), "Allow this? (y/n)".into()]);
    let before = r.aether.assistant.events().len();
    r.aether.snapshot.observe_screens();
    assert!(r.aether.freeze_snapshot_for_test(std::time::Duration::from_secs(5)));
    let wait = r.aether.screen_waits().pop().expect("discovery reads unlinked hosted agents");
    assert!(wait.matches(&host));
    let fresh = std::time::Instant::now();
    let publish = |failed, waits| r.aether.snapshot.set_for_test(snapshot::Data {
        terminals: vec![host.clone()], waits, host_observed: Some((now, fresh)), host_failed: failed, ..Default::default()
    });
    let mut lookout = attention::Lookout::default();
    publish(true, vec![wait.clone()]);
    lookout.check(&r.aether, now);
    assert!(r.says().is_empty());
    publish(false, vec![wait.clone()]);
    lookout.check(&r.aether, now);
    lookout.check(&r.aether, now);
    assert_eq!(r.says().len(), 1);
    let line = &r.says()[0];
    assert!(line.contains("t-agent1") && line.contains("permiso") && line.contains("heurística PTY"), "{line}");
    assert!(!line.contains("secret") && !line.contains("not part"));
    assert!(!r.events().iter().any(|e| matches!(e, AetherEvent::Suggestions { .. })));
    assert!(r.host.log.lock().unwrap().is_empty());
    assert_eq!(r.aether.assistant.events().len(), before);
    publish(false, vec![]);
    lookout.check(&r.aether, now);
    publish(false, vec![wait]);
    lookout.check(&r.aether, now);
    assert_eq!(r.says().len(), 2);
}

#[test]
fn attention_question_surfaces_same_call_with_terminal_suggestion_as_an_editable_draft() {
    let now = crate::collector::now_ms();
    let r = with_events(|store, cwd| {
        emit(store, now - 100, "same-call-session", cwd, Kind::Prompt, None);
        emit(store, now, "same-call-session", cwd, Kind::Message,
            Some("¿Apostamos por Same Call y empiezo por esos 30 segundos?"));
        emit(store, now + 1, "same-call-session", cwd, Kind::TurnEnd, None);
        emit(store, now + 2, "same-call-session", cwd, Kind::SessionEnd, None);
    });
    r.aether.bind_conversation("tui");
    let mut lookout = attention::Lookout::default();
    lookout.check(&r.aether, now);
    lookout.check(&r.aether, now);
    attention::Lookout::default().check(&r.aether, now);
    let notices = r.says();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("Same Call") && notices[0].contains("30 segundos"), "{}", notices[0]);
    assert!(r.events().iter().any(|e| matches!(e, AetherEvent::Suggestions { suggestions } if suggestions.iter().any(|s| s.contains("¿Qué opción recomiendas y por qué?")))), "{:?}", r.events());
    assert!(r.host.log.lock().unwrap().is_empty(), "detection must never write to the terminal");
    assert!(notices[0].contains("¿Qué opción recomiendas y por qué?"), "persisted notice must retain the editable reply");
}

#[test]
fn attention_question_keeps_closed_session_evidence_and_confirmed_resume_option_together() {
    let now = crate::collector::now_ms();
    let id = "closed-question";
    let r = with_events(|store, cwd| {
        emit(store, now - 100, id, cwd, Kind::Prompt, None);
        emit(store, now, id, cwd, Kind::Message, Some("¿Qué opción prefieres?"));
        emit(store, now + 1, id, cwd, Kind::SessionEnd, None);
    });
    r.memory.verify_receipt_insert(&receipt(id, &r.host.cwd, "failed", "not chat content"), now + 2, ReceiptPolicy::default()).unwrap();
    r.aether.bind_conversation("tui");
    attention::Lookout::default().check(&r.aether, now + 3);
    let notice = r.says().pop().expect("the closed question and evidence share one notice");
    assert!(notice.contains("¿Qué opción prefieres?") && notice.contains("prueba registrada terminó con fallos"), "{notice}");
    assert!(r.events().iter().any(|e| matches!(e, AetherEvent::Suggestions { suggestions } if suggestions.iter().any(|s| s.starts_with("Reanuda la sesión ")))), "resume remains a confirmation-only action");
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn attention_question_reply_action_only_opens_the_existing_confirmation_for_the_exact_live_session() {
    let now = crate::collector::now_ms();
    let r = with_events(|store, cwd| emit(store, now, "same-call-session", cwd, Kind::Message,
        Some("¿Apostamos por Same Call y empiezo por esos 30 segundos?")));
    r.host.extra.lock().unwrap().push(SessionInfo {
        linked_session_id: Some("same-call-session".into()), id: "live1".into(),
        program: "claude".into(), title: "Same Call".into(), cwd: r.host.cwd.clone(),
        started_ms: now - 200, alive: true, exit_code: None, idle_ms: Some(1), agents: vec![],
    });
    *r.host.screen_for.lock().unwrap() = Some("live1".into());
    *r.host.screen.lock().unwrap() = Some(vec![
        "¿Apostamos por Same Call y empiezo por esos 30 segundos?".into(),
        "Respuesta sugerida: Revisa primero los datos públicos y luego recomienda el siguiente paso.".into(),
    ]);
    r.aether.bind_conversation("tui");
    attention::Lookout::default().check(&r.aether, now);
    let suggestion = r.events().into_iter().find_map(|e| match e {
        AetherEvent::Suggestions { suggestions } => suggestions.into_iter().next(), _ => None,
    }).expect("the detected reply must arrive through Suggestions");
    assert!(suggestion.starts_with("Responde a #"), "{suggestion}");
    let card = r.aether.say(&suggestion).unwrap().reply;
    assert_eq!(r.states().last(), Some(&"reposo"));
    assert!(card.contains("Para esto necesito tu OK") && card.contains("¿Lo hago?"), "{card}");
    let (title, what, parts) = r.events().into_iter().rev().find_map(|e| if let AetherEvent::Confirm { title, what, parts, .. } = e { Some((title, what, parts)) } else { None }).unwrap();
    assert_eq!(title, "Mensaje a un agente");
    assert!(what.contains("escribir en claude") && parts.iter().any(|part| part.text.contains("Revisa primero los datos públicos")), "{what}; {parts:?}");
    assert!(r.host.log.lock().unwrap().is_empty(), "the user's draft is not sent while offering the card");
    assert!(r.aether.say("no").unwrap().reply.contains("Cancelado"));
    assert!(r.host.log.lock().unwrap().is_empty(), "declining the card does not write to the terminal");
    *r.host.screen.lock().unwrap() = Some(vec!["Answer complete: compared the public options.".into()]);
    let stale = r.aether.say(&suggestion).unwrap().reply;
    assert!(stale.contains("ya no está pendiente") && r.host.log.lock().unwrap().is_empty(), "{stale}");
    r.host.extra.lock().unwrap().clear();
    let no_owner = r.aether.say(&suggestion).unwrap().reply;
    assert!(no_owner.contains("terminal") && !no_owner.contains("OK"), "{no_owner}");
    assert!(r.host.log.lock().unwrap().is_empty(), "a missing owner cannot receive a draft");
}

#[test]
fn attention_question_ignores_unmarked_terminal_text_and_permission_prompts() {
    let now = crate::collector::now_ms();
    let r = with_events(|store, cwd| {
        emit(store, now - 200, "screen-session", cwd, Kind::Prompt, None);
        emit(store, now - 100, "screen-session", cwd, Kind::Message, Some("¿Apostamos por Same Call?"));
        emit(store, now, "screen-session", cwd, Kind::Prompt, None);
    });
    r.host.extra.lock().unwrap().push(SessionInfo {
        linked_session_id: Some("screen-session".into()), id: "screen1".into(), program: "claude".into(),
        title: "Same Call".into(), cwd: r.host.cwd.clone(), started_ms: now - 300,
        alive: true, exit_code: None, idle_ms: Some(1), agents: vec![],
    });
    *r.host.screen_for.lock().unwrap() = Some("screen1".into());
    *r.host.screen.lock().unwrap() = Some(vec!["Unsaved draft: ¿Apostamos por Same Call?".into(), "maybe yes".into()]);
    r.aether.bind_conversation("tui");
    attention::Lookout::default().check(&r.aether, now);
    assert!(r.says().is_empty(), "an answered question and arbitrary current screen text are not pending");
    assert!(!r.events().iter().any(|e| matches!(e, AetherEvent::Suggestions { .. })));
}

#[test]
fn attention_question_marked_terminal_reply_alone_is_suggested_without_a_question_mark() {
    let now = crate::collector::now_ms();
    let r = with_events(|store, cwd| emit(store, now, "reply-only", cwd, Kind::Prompt, None));
    r.host.extra.lock().unwrap().push(SessionInfo {
        linked_session_id: Some("reply-only".into()), id: "replyterm".into(), program: "claude".into(),
        title: "Same Call".into(), cwd: r.host.cwd.clone(), started_ms: now - 100,
        alive: true, exit_code: None, idle_ms: Some(1), agents: vec![],
    });
    *r.host.screen_for.lock().unwrap() = Some("replyterm".into());
    *r.host.screen.lock().unwrap() = Some(vec!["Respuesta sugerida: Resume el análisis en tres puntos.".into()]);
    r.aether.bind_conversation("tui");
    attention::Lookout::default().check(&r.aether, now);
    let notices = r.says();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("Resume el análisis en tres puntos"), "{notices:?}");
    assert!(r.events().iter().any(|e| matches!(e, AetherEvent::Suggestions { suggestions } if suggestions.iter().any(|s| s.contains("Resume el análisis")))));
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn attention_question_is_dropped_after_new_prompt_answer_tool_permission_or_interruption() {
    let now = crate::collector::now_ms();
    let r = with_events(|store, cwd| {
        for (id, tail) in [
            ("new-prompt", "prompt"), ("answered", "answer"), ("tool-result", "tool"),
            ("permission", "permission"), ("interrupted", "interrupted"),
        ] {
            emit(store, now - 500, id, cwd, Kind::Prompt, None);
            emit(store, now - 400, id, cwd, Kind::Message, Some("¿Apostamos por Same Call?"));
            match tail {
                "prompt" => emit(store, now - 300, id, cwd, Kind::Prompt, None),
                "answer" => emit(store, now - 300, id, cwd, Kind::Message, Some("La respuesta es comparar opciones.")),
                "tool" => {
                    let mut start = AgentEvent::new(Agent::Claude, id, now - 300, Kind::ToolStart);
                    start.project = Some(cwd.into()); start.tool = Some("Read".into()); start.call_id = Some("call-1".into()); store.push(start);
                    let mut end = AgentEvent::new(Agent::Claude, id, now - 250, Kind::ToolEnd);
                    end.project = Some(cwd.into()); end.call_id = Some("call-1".into()); store.push(end);
                }
                "permission" => emit(store, now - 300, id, cwd, Kind::PermissionRequest, None),
                "interrupted" => {
                    let mut end = AgentEvent::new(Agent::Claude, id, now - 300, Kind::TurnEnd);
                    end.project = Some(cwd.into()); end.detail = Some(crate::model::TURN_ABORTED.into()); store.push(end);
                }
                _ => unreachable!(),
            }
            if matches!(tail, "prompt" | "tool") {
                emit(store, now - 50, id, cwd, Kind::SessionEnd, None);
            }
        }
    });
    let screen_question = with_events(|store, cwd| {
        emit(store, now - 100, "permission-screen", cwd, Kind::Message, Some("¿Apostamos por Same Call?"));
        emit(store, now, "permission-screen", cwd, Kind::TurnEnd, None);
    });
    screen_question.host.extra.lock().unwrap().push(SessionInfo {
        linked_session_id: Some("permission-screen".into()), id: "permission-screen-term".into(), program: "claude".into(),
        title: "Same Call".into(), cwd: screen_question.host.cwd.clone(), started_ms: now - 200,
        alive: true, exit_code: None, idle_ms: Some(1), agents: vec![],
    });
    *screen_question.host.screen_for.lock().unwrap() = Some("permission-screen-term".into());
    *screen_question.host.screen.lock().unwrap() = Some(vec![
        "Do you want to proceed?".into(), "Yes, allow".into(), "No, and tell Claude what to do differently".into(),
    ]);
    screen_question.aether.bind_conversation("tui");
    attention::Lookout::default().check(&screen_question.aether, now);
    assert!(screen_question.says().is_empty(), "the whole current permission screen suppresses an earlier question");
    r.aether.bind_conversation("tui");
    attention::Lookout::default().check(&r.aether, now);
    assert!(r.says().is_empty(), "resolved, interrupted, and permission-blocked questions are not pending: {:?}", r.says());
}

fn emit(store: &EventStore, at: u64, id: &str, folder: &str, kind: Kind, text: Option<&str>) {
    let mut e = AgentEvent::new(Agent::Claude, id, at, kind);
    e.project = Some(folder.into());
    e.asks = kind == Kind::Message && text.is_some_and(crate::model::asks_user);
    e.text = text.map(str::to_owned);
    store.push(e);
}

#[test]
fn attention_reports_the_unfinished_session_once_and_not_a_turn_pause_or_a_declared_finish() {
    let now = crate::collector::now_ms();
    let r = with_events(|store, cwd| {
        for (id, closing, end) in [
            ("50a58829-dd6d-4452-a2bd-000000000001", None, Kind::SessionEnd),
            ("clean-declaration", Some("Todo hecho.\nAETHER:TASK_DONE"), Kind::SessionEnd),
            ("only-a-turn", None, Kind::TurnEnd),
            ("newer-passing-test", Some("Un informe."), Kind::SessionEnd),
        ] {
            emit(store, now - 100, id, cwd, Kind::Prompt, None);
            if closing.is_some() { emit(store, now - 50, id, cwd, Kind::Message, closing); }
            emit(store, now, id, cwd, end, None);
        }
    });
    for id in ["50a58829-dd6d-4452-a2bd-000000000001", "only-a-turn", "newer-passing-test"] {
        r.memory.verify_receipt_insert(&receipt(id, &r.host.cwd, "failed", "not chat content"), now, ReceiptPolicy::default()).unwrap();
    }
    r.memory.verify_receipt_insert(&receipt("newer-passing-test", &r.host.cwd, "passed", ""), now + 1, ReceiptPolicy::default()).unwrap();
    r.aether.bind_conversation("tui");
    r.aether.settle.lock().unwrap().idle_ms = 300;
    r.aether.attach();
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while r.says().is_empty() && std::time::Instant::now() < until { std::thread::sleep(Duration::from_millis(15)); }
    std::thread::sleep(Duration::from_millis(150)); // more than one observation
    let notices = r.says();
    assert_eq!(notices.len(), 1, "{notices:?}");
    let notice = &notices[0];
    assert!(notice.contains("la última prueba registrada terminó con fallos") && notice.contains("Reanuda la sesión 00000001"), "{notice}");
    assert!(r.events().iter().any(|e| matches!(e, AetherEvent::Suggestions { suggestions }
        if protocol::suggested(suggestions) == ["Reanuda la sesión 00000001"])));
    assert!(!notice.contains("not chat content") && !notice.contains("terminó su tarea"), "{notice}");
    assert!(r.host.log.lock().unwrap().is_empty() && r.aether.question_expires().is_none() && r.prompts().is_empty());
    assert_eq!(r.memory.conversation_turns("tui", 5).iter().map(|t| &t.text).collect::<Vec<_>>(), [notice]);
}

#[test]
fn attention_checks_only_the_linked_branch_and_counts_local_changes_after_consent() {
    let repo = temp_repo();
    let linked = repo.root.join("agent-tree");
    git(&repo.repo, &["worktree", "add", "-q", "-b", "delivery", &linked.to_string_lossy()]);
    std::fs::write(linked.join("feature.txt"), "commit me").unwrap();
    git(&linked, &["add", "feature.txt"]);
    git(&linked, &["commit", "-qm", "delivery"]);
    std::fs::write(linked.join("pending.txt"), "not committed").unwrap();
    let path = workspace::real_path(&linked).unwrap().to_string_lossy().into_owned();
    let now = crate::collector::now_ms();
    let r = with_events(|store, _| {
        emit(store, now - 300, "interrupted-agent", &path, Kind::Prompt, None);
        emit(store, now - 200, "interrupted-agent", &path, Kind::Message, Some("Progreso sin declaración."));
        emit(store, now - 100, "interrupted-agent", &path, Kind::SessionEnd, None);
    });
    r.memory.aether_add_root(&repo.repo.to_string_lossy(), now).unwrap();
    r.memory.aether_add_worktree_read(&path, &repo.repo.to_string_lossy()).unwrap();
    r.aether.settle.lock().unwrap().idle_ms = 300;
    r.aether.attach();
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while r.says().is_empty() && std::time::Instant::now() < until { std::thread::sleep(Duration::from_millis(20)); }
    let notices = r.says();
    assert_eq!(notices.len(), 1, "{notices:?}");
    let notice = &notices[0];
    assert!(notice.contains("1 cambio sin commit") && notice.contains("delivery") && notice.contains("sin integrar") && notice.contains("interrupted-agent"), "{notice}");
    assert!(!notice.contains("fallos") && !notice.contains("pending.txt"));
    assert!(r.host.log.lock().unwrap().is_empty() && r.prompts().is_empty());
}

#[test]
fn attention_uses_terminal_exit_and_deduplicates_even_when_the_lookout_restarts() {
    let now = crate::collector::now_ms();
    let r = with_events(|store, cwd| {
        for id in ["completed-agent", "exited-agent", "active-agent", "without-evidence"] {
            emit(store, now - 200, id, cwd, Kind::Prompt, None);
            if id == "completed-agent" {
                emit(store, now - 100, id, cwd, Kind::Message, Some("RAMA LISTA PARA INTEGRAR: sí"));
            }
            emit(store, now, id, cwd, if id == "exited-agent" { Kind::TurnEnd } else { Kind::SessionEnd }, None);
        }
    });
    for id in ["completed-agent", "exited-agent", "active-agent"] {
        r.memory.verify_receipt_insert(&receipt(id, &r.host.cwd, "failed", "private"), now, ReceiptPolicy::default()).unwrap();
    }
    for (id, alive) in [("exited-agent", false), ("active-agent", true)] {
        r.host.extra.lock().unwrap().push(SessionInfo {
            linked_session_id: Some(id.into()), id: id.into(), program: "claude".into(), title: id.into(),
            cwd: r.host.cwd.clone(), started_ms: now - 300, alive, exit_code: (!alive).then_some(0), idle_ms: Some(0), agents: vec![],
        });
    }
    for _ in 0..2 {
        attention::Lookout::default().check(&r.aether, now);
    }
    assert_eq!(r.says().len(), 1, "{:?}", r.says());
    assert!(r.says()[0].contains("exited-agent"));
    assert_eq!(r.memory.aether_turns(10).len(), 1);
    assert!(r.host.log.lock().unwrap().is_empty() && r.prompts().is_empty());
}

#[test]
fn a_saved_goal_reacts_to_the_bound_root_report_without_a_second_chat_message() {
    let now = crate::collector::now_ms();
    let id = "goal-session-12345678";
    let r = with_events(|store, cwd| emit(store, now - 100, id, cwd, Kind::Prompt, None));
    r.aether.bind_conversation("tui");
    let ack = r.aether.say("Avísame cuando termine #12345678").unwrap().reply;
    assert!(ack.contains("Aviso registrado") && ack.contains("#12345678"), "{ack}");
    let armed = crate::collector::now_ms();
    let mut lookout = attention::Lookout::default();
    emit(&r.store, armed + 1, id, &r.host.cwd, Kind::TurnEnd, None);
    emit(&r.store, armed + 2, "other-12345678", &r.host.cwd, Kind::Message, Some("AETHER:TASK_DONE"));
    let mut other_source = AgentEvent::new(Agent::Codex, id, armed + 2, Kind::Message);
    other_source.text = Some("AETHER:TASK_DONE".into());
    r.store.push(other_source);
    lookout.check(&r.aether, armed + 3);
    assert_eq!(r.says(), [ack.clone()], "a pause, another tag owner or the same ID from another source cannot complete it");

    emit(&r.store, armed + 4, id, &r.host.cwd, Kind::Message, Some("Informe privado\nAETHER:TASK_DONE"));
    let busy = r.aether.turn.lock().unwrap();
    lookout.check(&r.aether, armed + 5);
    assert_eq!(r.says(), [ack], "a busy chat defers the notice");
    drop(busy);
    attention::Lookout::default().check(&r.aether, armed + 6);
    lookout.check(&r.aether, armed + 7);
    let says = r.says();
    assert_eq!(says.len(), 2, "{says:?}");
    assert!(says[1].contains("#12345678") && says[1].contains("no verifiqué"), "{}", says[1]);
    assert!(!says[1].contains("privado"));
    let saved = r.memory.conversation_turns("tui", 10);
    assert_eq!(saved.len(), 3);
    assert_eq!(saved[2].text, says[1]);
    assert!(r.prompts().is_empty() && r.host.log.lock().unwrap().is_empty());
    assert!(r.events().iter().all(|event| !matches!(event, AetherEvent::Suggestions { .. })));
}

#[test]
fn named_watches_reject_ambiguity_even_with_a_selected_session() {
    let now = crate::collector::now_ms();
    let r = with_events(|store, cwd| emit(store, now - 80, "only-12345678", cwd, Kind::Prompt, None));
    r.aether.bind_conversation("tui");
    let watch = "Avísame cuando termine Claude";
    assert!(r.aether.say(watch).unwrap().reply.contains("Aviso registrado"));
    r.aether.say("Ya no me avises #12345678").unwrap();
    emit(&r.store, now - 40, "second-23456789", &r.host.cwd, Kind::Prompt, None);
    let reply = r.aether.say_scoped(watch, false, Some("only-12345678")).unwrap().reply;
    assert!(reply.contains("única sesión"), "{reply}");
    assert!(r.memory.goal_watches("tui").unwrap().is_empty());
    assert!(r.prompts().is_empty());
}

#[test]
fn explicit_goal_commands_supersede_unrelated_options_but_an_option_cannot_arm_a_watch() {
    let id = "goal-session-12345678";
    let now = crate::collector::now_ms();
    let r = with_events(|store, cwd| emit(store, now - 100, id, cwd, Kind::Prompt, None));
    r.aether.bind_conversation("tui");
    r.seq.replies.lock().unwrap().push_back(r#"{"say":"¿Qué color prefieres?","options":["Rojo","Verde"]}"#.into());
    let options_open = || r.aether.last_options.lock().unwrap().contains_key(&Some("tui".to_owned()));
    for (command, expected, count) in [
        ("Avísame cuando termine #12345678", "Aviso registrado", 1),
        ("¿Qué avisos tengo pendientes?", "#12345678", 1),
        ("Ya no me avises #12345678", "Quité", 0),
    ] {
        r.aether.say("Propón dos colores").unwrap();
        assert!(options_open());
        let before = r.prompts().len();
        let reply = r.aether.say(command).unwrap().reply;
        assert!(reply.contains(expected), "{command}: {reply}");
        assert_eq!(r.prompts().len(), before, "a local command is not an option choice");
        assert!(!options_open(), "the previous choices must no longer be active");
        assert_eq!(r.memory.goal_watches("tui").unwrap().len(), count);
    }

    let label = "Avísame cuando termine #12345678";
    r.aether.record_offered_options(&[label.to_owned(), "Nada".into()]);
    r.aether.say(label).unwrap();
    assert!(r.memory.goal_watches("tui").unwrap().is_empty(), "a model-generated button is not a command");
    let after = crate::collector::now_ms() + 1;
    emit(&r.store, after, id, &r.host.cwd, Kind::Message, Some("AETHER:TASK_DONE"));
    attention::Lookout::default().check(&r.aether, after + 1);
    assert!(r.says().iter().all(|s| !s.contains("no verifiqué")));
}

#[test]
fn a_goal_rejects_an_id_shared_by_two_sources_at_registration() {
    let id = "common-session";
    let now = crate::collector::now_ms();
    let r = with_events(|store, cwd| {
        emit(store, now - 100, id, cwd, Kind::Prompt, None);
        store.push(AgentEvent::new(Agent::Codex, id, now - 50, Kind::Prompt));
    });
    r.aether.bind_conversation("tui");
    let reply = r.aether.say_scoped("Avísame cuando termine", false, Some(id)).unwrap().reply;
    assert!(reply.contains("fuente") && !reply.contains("Aviso registrado"), "{reply}");
    assert!(r.memory.goal_watches("tui").unwrap().is_empty() && r.prompts().is_empty());
}

#[test]
fn a_goal_needs_one_visible_root_and_cancellation_uses_the_saved_chat_not_the_roster() {
    let now = crate::collector::now_ms();
    let r = with_events(|store, cwd| {
        for id in ["alpha-12345678", "beta-12345678", "hidden-agent"] {
            emit(store, now - 10, id, cwd, Kind::Prompt, None);
        }
    });
    r.aether.bind_conversation("tui");
    r.memory.hide_agent("hidden-agent", now).unwrap();
    for request in ["avísame cuando termine #12345678", "avísame cuando termine #en-agent", "avísame cuando termine"] {
        assert!(!r.aether.say(request).unwrap().reply.contains("Aviso registrado"));
    }
    assert!(r.memory.goal_watches("tui").unwrap().is_empty());
    let ack = r.aether.say_scoped("Avísame cuando termine", false, Some("alpha-12345678")).unwrap().reply;
    assert!(ack.contains("Aviso registrado"), "{ack}");
    assert_eq!(r.memory.goal_watches("tui").unwrap().len(), 1);
    assert!(r.aether.say("¿Qué avisos tengo pendientes?").unwrap().reply.contains("#12345678"));
    r.memory.hide_agent("beta-12345678", now).unwrap();
    assert!(r.aether.say("Ya no me avises #12345678").unwrap().reply.contains("Quité"));
    emit(&r.store, crate::collector::now_ms() + 1, "alpha-12345678", &r.host.cwd, Kind::Message, Some("AETHER:TASK_DONE"));
    attention::Lookout::default().check(&r.aether, crate::collector::now_ms() + 5);
    assert!(r.memory.goal_watches("tui").unwrap().is_empty());
    assert!(r.says().iter().all(|s| !s.contains("no verifiqué")));
    assert!(r.prompts().is_empty());
}

#[test]
fn only_a_proactive_chat_warns_once_about_a_new_matching_block_and_still_waits_for_the_report() {
    let id = "watched";
    let r = with_events(|store, cwd| emit(store, crate::collector::now_ms(), id, cwd, Kind::Prompt, None));
    r.aether.bind_conversation("tui");
    r.aether.say("Avísame cuando termine #watched").unwrap();
    let at = crate::collector::now_ms() + 1;
    let due = at + crate::monitor::BLOCK_MS + 1;
    let mut lookout = attention::Lookout::default();
    let request = AgentEvent::new(Agent::Claude, id, at, Kind::PermissionRequest);
    r.aether.monitor.observe_at(&request, at);
    r.aether.monitor.tick_at(due);
    lookout.check(&r.aether, due);
    assert_eq!(r.says().len(), 1, "the watch alone does not opt in to proactive warnings");
    r.memory.set_settings(&AutonomySettings { enabled: true, proactive: true, ..none() }, due).unwrap();
    lookout.check(&r.aether, due);
    attention::Lookout::default().check(&r.aether, due + 1);
    assert_eq!(r.says().len(), 2);
    assert!(r.says()[1].contains("permiso") && r.says()[1].contains("sigue activo"));
    emit(&r.store, due + 2, id, &r.host.cwd, Kind::Message, Some("AETHER:TASK_DONE"));
    lookout.check(&r.aether, due + 3);
    assert_eq!(r.says().len(), 3);
    assert!(r.says()[2].contains("informe"));
    assert!(r.memory.goal_watches("tui").unwrap().is_empty());
    assert!(r.host.log.lock().unwrap().is_empty() && r.prompts().is_empty());
}
