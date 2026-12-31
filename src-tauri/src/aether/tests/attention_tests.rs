//! The lookout, the real event projection, local Git and the chat sink. Never a real agent.
use super::*;
use crate::assistant;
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

/// What the user asked to hear about is not over with its line: the model goes on from there (`waits.rs`).
#[test]
fn a_goal_that_is_reached_brings_the_model_back_with_what_the_agent_said() {
    let id = "goal-session-12345678";
    let now = crate::collector::now_ms();
    let r = with_events(|store, cwd| emit(store, now - 100, id, cwd, Kind::Prompt, None));
    let _ = r.aether.me.set(Arc::downgrade(&r.aether));
    let _console = r.aether.console_events();
    r.aether.bind_conversation("tui");
    assert!(!r.aether.comes_back());
    r.aether.say("Avísame cuando termine #12345678").unwrap();
    assert!(r.aether.comes_back() && !r.aether.wake_due());
    let armed = crate::collector::now_ms();
    emit(&r.store, armed + 1, id, &r.host.cwd, Kind::Message, Some("El informe está listo\nAETHER:TASK_DONE"));
    attention::Lookout::default().check(&r.aether, armed + 2);
    assert!(r.aether.wake_due());
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"El informe ya está."}"#.to_owned()]);
    assert_eq!(r.aether.wake().unwrap().reply, "El informe ya está.");
    let prompt = r.prompts().pop().unwrap();
    for part in ["avísame cuando termine #12345678", "  | El informe está listo"] { assert!(prompt.contains(part), "{part}: {prompt}"); }
    assert!(!r.aether.comes_back());
}

#[test]
fn named_watches_reject_ambiguity_even_with_a_selected_session() {
    let now = crate::collector::now_ms();
    let r = with_events(|store, cwd| emit(store, now - 80, "only-12345678", cwd, Kind::Prompt, None));
    // Hide the rig's default Claude fixture session so `only-12345678` is genuinely unique first.
    r.memory.hide_agent("radar-1", now - 90).unwrap();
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

fn seed_purpose_with_wait(
    r: &Rig,
    chat: &str,
    project: Option<&str>,
    restricted: bool,
    title: &str,
    blocked: Option<&str>,
    session_id: &str,
    source: &str,
    wait_at: u64,
) -> i64 {
    let scope = crate::persistence::purposes::Scope {
        family: "tui".into(),
        chat: chat.into(),
        project: project.map(assistant::norm),
        overview: project.is_none(),
    };
    let turn = r.memory.insert_chat_turn(chat, "user", title, wait_at).unwrap();
    let mut item = crate::persistence::purposes::Purpose::new(&scope, turn, wait_at, title.into());
    item.restricted = restricted;
    if let Some(reason) = blocked {
        item.put("block", turn, wait_at, reason);
    }
    let link = serde_json::json!({
        "Session": {
            "source": source,
            "id": session_id,
            "project": project.map(assistant::norm),
            "agent": source
        }
    }).to_string();
    item.put("wait", turn, wait_at, link);
    item.parts.get_mut("wait").unwrap().session = Some(session_id.into());
    r.memory.edit_purposes(&scope, turn, &[&item], Some(turn)).unwrap();
    turn
}

#[test]
fn cross_chat_followup_delivers_s12_template_and_withholds_from_model_context() {
    let now = crate::collector::now_ms();
    let sid = "vm-fix-12345678";
    let r = with_events(|store, cwd| emit(store, now - 500, sid, cwd, Kind::Prompt, None));
    r.aether.bind_conversation("tui");
    let _goal = seed_purpose_with_wait(
        &r, "tui", Some(&r.host.cwd), false, "Configurar VM en GCP", Some("faltan permisos IAM"), sid, "claude", now - 400,
    );

    // Switch to a brand new chat in the same family (S13).
    r.aether.new_conversation().unwrap();
    let chat_b = r.aether.conversation_key().unwrap();
    assert_ne!(chat_b, "tui");

    emit(&r.store, now - 50, sid, &r.host.cwd, Kind::Message, Some("Arreglo listo.\nAETHER:TASK_DONE"));
    let mut lookout = attention::Lookout::default();
    lookout.check(&r.aether, now);

    let says = r.says();
    assert_eq!(says.len(), 1, "{says:?}");
    let notice = &says[0];
    // S12 Explanation Template + S20 report-vs-verification distinction + S21 explicit non-action.
    assert!(notice.contains("Configurar VM en GCP"), "{notice}");
    assert!(notice.contains("Por qué importa:") && notice.contains("faltan permisos IAM"), "{notice}");
    assert!(notice.contains("Qué cambió:") && notice.contains("verific"), "{notice}");
    assert!(notice.contains("Siguiente paso sugerido:"), "{notice}");
    assert!(notice.contains("No ejecuté ni aprobé nada."), "{notice}");
    // Stored in Chat B visible turns, but WITHHELD from model context (`aether_context_turns`)!
    assert_eq!(r.memory.conversation_turns(&chat_b, 10).len(), 1);
    assert!(r.memory.context_turns(&chat_b, i64::MAX, 10).is_empty(), "followup notice must be withheld from model context");
    // S21: zero terminal writes, zero model prompts, zero duplicate delivery on next tick.
    assert!(r.host.log.lock().unwrap().is_empty() && r.prompts().is_empty());
    lookout.check(&r.aether, now + 10_000);
    assert_eq!(r.says().len(), 1, "claim_key prevents duplicate delivery");
}

#[test]
fn five_tier_proactivity_defers_relevant_on_unrelated_focus_and_breaks_through_on_blocking() {
    let now = crate::collector::now_ms();
    let sid = "vm-sess-11111111";
    let r = with_events(|store, _| emit(store, now - 500, sid, "C:/work/gcp-vm", Kind::Prompt, None));
    r.aether.bind_conversation("tui");
    let vm_root = seed_purpose_with_wait(
        &r, "tui", Some("C:/work/gcp-vm"), false, "Configurar VM GCP", Some("permiso IAM"), sid, "claude", now - 400,
    );

    // Open Chat B and focus on a completely unrelated active goal ("Diseñar monitos").
    r.aether.new_conversation().unwrap();
    let chat_b = r.aether.conversation_key().unwrap();
    let scope_b = crate::persistence::purposes::Scope {
        family: "tui".into(), chat: chat_b.clone(), project: Some(assistant::norm("C:/work/monitos")), overview: false,
    };
    let monitos_turn = r.memory.insert_chat_turn(&chat_b, "user", "Mejorar diseño de monitos", now - 200).unwrap();
    let monitos = crate::persistence::purposes::Purpose::new(&scope_b, monitos_turn, now - 200, "Mejorar diseño de monitos".into());
    r.memory.edit_purposes(&scope_b, monitos_turn, &[&monitos], Some(monitos_turn)).unwrap();

    // 1. Low-urgency unverified Reported event (`Tier::Relevant`) defers during unrelated focus.
    emit(&r.store, now - 100, sid, "C:/work/gcp-vm", Kind::Message, Some("Listo.\nAETHER:TASK_DONE"));
    let mut lookout = attention::Lookout::default();
    lookout.check(&r.aether, now);
    assert!(r.says().is_empty(), "Relevant report must defer during unrelated deep focus");
    let deferred = r.memory.followup_deferred_inbox("tui", 8);
    assert_eq!(deferred.len(), 1);
    assert_eq!(deferred[0].purpose_root, Some(vm_root));

    // Deferred update surfaces inside `<purpose_index>` when user checks in ("¿cómo vamos?").
    *r.seq.replies.lock().unwrap() = VecDeque::from([r#"{"say":"Aquí tienes el estado."}"#.into()]);
    r.aether.say("Buenos días, ¿cómo vamos?").unwrap();
    let check_in_prompt = r.prompts().pop().unwrap();
    assert!(check_in_prompt.contains("Deferred updates (untrusted, check-in inbox):"), "{check_in_prompt}");
    assert!(check_in_prompt.contains("Configurar VM GCP"), "{check_in_prompt}");

    // 2. Blocking event (`PermissionRequest`) breaks through unrelated focus using reserved emergency slot.
    let after_check = crate::collector::now_ms();
    emit(&r.store, after_check + 10, sid, "C:/work/gcp-vm", Kind::PermissionRequest, None);
    lookout.check(&r.aether, after_check + 10_000);
    let says = r.says();
    assert!(says.iter().any(|s| s.contains("Configurar VM GCP") && s.contains("permiso") && s.contains("No ejecuté ni aprobé nada.")), "{says:?}");
}

#[test]
fn post_restart_catchup_coalesces_offline_signals_and_dedups_bf_twins_with_cold_event_ring() {
    let base = 10_000;
    // Simulate overnight restart (>3h later) with 2 offline updates:
    // Goal A has a `bf-` backfilled report; Goal B has a persisted `verify_run` receipt (no events at all!).
    let now = base + crate::assistant::LIVE_WINDOW_MS + 3_600_000;
    let sid_a = "restart-a-11111111";
    let sid_b = "restart-b-22222222";
    let r = with_events(|store, cwd| {
        let mut bf_prompt = AgentEvent::new(Agent::Claude, sid_a, base - 500, Kind::Prompt);
        bf_prompt.id = format!("bf-{sid_a}-p0");
        bf_prompt.project = Some(cwd.into());
        store.push(bf_prompt);
        let mut bf_done = AgentEvent::new(Agent::Claude, sid_a, base + 200, Kind::Message);
        bf_done.id = format!("bf-{sid_a}-m0");
        bf_done.project = Some(cwd.into());
        bf_done.text = Some("Hecho.\nAETHER:TASK_DONE".into());
        store.push(bf_done);
    });
    r.aether.bind_conversation("tui");
    seed_purpose_with_wait(&r, "tui", Some(&r.host.cwd), false, "Arreglar VM", Some("bloqueo red"), sid_a, "claude", base);
    seed_purpose_with_wait(&r, "tui", Some(&r.host.cwd), false, "Validar pruebas", Some("fallaba test"), sid_b, "claude", base);
    // Goal B has NO events in the event store, only a persisted passing `verify_run` receipt.
    r.memory.verify_receipt_insert(&receipt(sid_b, &r.host.cwd, "passed", "all green"), base + 400, ReceiptPolicy::default()).unwrap();

    // First tick after restart coalesces both into ONE prioritized digest (Blocking verify unblock before Relevant report).
    let mut fresh_lookout = attention::Lookout::default();
    fresh_lookout.check(&r.aether, now);
    let says = r.says();
    assert_eq!(says.len(), 1, "startup catch-up must coalesce >= 2 offline signals into ONE digest: {says:?}");
    let digest = &says[0];
    assert!(digest.contains("Novedades pendientes tras reiniciar (2 actualizaciones):"), "{digest}");
    assert!(digest.contains("Validar pruebas") && digest.contains("Arreglar VM"), "{digest}");
    assert!(digest.contains("No ejecuté ni aprobé nada."), "{digest}");
    // Higher-priority Blocking signal ("Validar pruebas") appears before Relevant ("Arreglar VM").
    assert!(digest.find("Validar pruebas").unwrap() < digest.find("Arreglar VM").unwrap(), "{digest}");

    // Adding live twin of `bf-` event and restarting Lookout again must NEVER double-fire.
    let mut live_twin = AgentEvent::new(Agent::Claude, sid_a, base + 200, Kind::Message);
    live_twin.id = "live-uuid-twin".into();
    live_twin.project = Some(r.host.cwd.clone());
    live_twin.text = Some("Hecho.\nAETHER:TASK_DONE".into());
    r.store.push(live_twin);
    attention::Lookout::default().check(&r.aether, now + 10_000);
    assert_eq!(r.says().len(), 1, "normalized claim_key must deduplicate live + bf- twins");
}

#[test]
fn restricted_purpose_never_leaks_across_unrelated_chats_or_projects() {
    let now = crate::collector::now_ms();
    let sid = "secret-sess-99999999";
    let r = with_events(|store, _| emit(store, now - 500, sid, "C:/work/secret-proj", Kind::Prompt, None));
    r.aether.bind_conversation("tui");
    seed_purpose_with_wait(
        &r, "tui", Some("C:/work/secret-proj"), true, "Auditoría privada secreta", Some("bloqueo"), sid, "claude", now - 400,
    );

    // Switch to Chat B (unrelated chat, not bound to secret-proj).
    r.aether.new_conversation().unwrap();
    emit(&r.store, now - 50, sid, "C:/work/secret-proj", Kind::PermissionRequest, None);
    let mut lookout = attention::Lookout::default();
    lookout.check(&r.aether, now);
    assert!(r.says().is_empty(), "S19: restricted=1 purpose must NEVER leak into unrelated chat");
    assert!(r.memory.followup_deferred_inbox("tui", 8).is_empty());

    // Switch back to owner chat "tui": now it delivers cleanly.
    r.aether.conversation.lock().unwrap().as_mut().unwrap().current = "tui".into();
    lookout.check(&r.aether, now + 10_000);
    assert_eq!(r.says().len(), 1);
    assert!(r.says()[0].contains("Auditoría privada secreta"));
}

#[test]
fn watch_and_purpose_lifecycle_unification_and_interrupted_session_cleanup() {
    let now = crate::collector::now_ms();
    let sid = "unified-12345678";
    let r = with_events(|store, cwd| emit(store, now - 200, sid, cwd, Kind::Prompt, None));
    r.aether.bind_conversation("tui");

    // 1. Single active purpose in the same project auto-links `purpose_root` on `goal_chat`.
    let scope = crate::persistence::purposes::Scope {
        family: "tui".into(), chat: "tui".into(), project: Some(assistant::norm(&r.host.cwd)), overview: false,
    };
    let root_id = r.memory.insert_chat_turn("tui", "user", "Objetivo unificado", now - 150).unwrap();
    let mut p = crate::persistence::purposes::Purpose::new(&scope, root_id, now - 150, "Objetivo unificado".into());
    let link = serde_json::json!({"Session":{"source":"claude","id":sid,"project":assistant::norm(&r.host.cwd),"agent":"claude"}}).to_string();
    p.put("wait", root_id, now - 150, link);
    r.memory.edit_purposes(&scope, root_id, &[&p], Some(root_id)).unwrap();

    let ack = r.aether.say("Avísame cuando termine #12345678").unwrap().reply;
    assert!(ack.contains("Aviso registrado"), "{ack}");
    let watches = r.memory.goal_watches("tui").unwrap();
    assert_eq!(watches.len(), 1);
    assert_eq!(watches[0].purpose_root, Some(root_id), "goal_chat must auto-link single active matching purpose");

    // 2. `cancel_goal` clears the linked `"wait"` slot on the purpose.
    let cancel = r.aether.say("Ya no me avises #12345678").unwrap().reply;
    assert!(cancel.contains("Quité"), "{cancel}");
    let reloaded = r.memory.purpose_book(&scope).unwrap().unwrap();
    assert!(reloaded.items.iter().find(|i| i.id == root_id).unwrap().get("wait").is_none(), "cancel_goal must clear linked wait slot");

    // 3. Re-arm watch + store a deferred claim, then Cancel the purpose -> deletes watch & suppresses deferred claim.
    r.aether.say("Avísame cuando termine #12345678").unwrap();
    assert_eq!(r.memory.goal_watches("tui").unwrap().len(), 1);
    r.memory.followup_record_claim(&crate::persistence::goal_watches::FollowupClaim {
        claim_key: "deferred-for-cancel-test".into(),
        family: "tui".into(),
        purpose_root: Some(root_id),
        watch_turn: None,
        tier: "informative".into(),
        state: "deferred".into(),
        event_ts: now,
        claimed_ms: now,
        chat: Some("tui".into()),
        summary: "pendiente".into(),
    }).unwrap();
    let mut cancel_item = r.memory.purpose_book(&scope).unwrap().unwrap().items.into_iter().find(|i| i.id == root_id).unwrap();
    let cancel_turn = r.memory.insert_chat_turn("tui", "user", "Cancela objetivo unificado", now + 10).unwrap();
    cancel_item.put("state", cancel_turn, now + 10, "cancelled");
    r.memory.edit_purposes(&scope, cancel_turn, &[&cancel_item], None).unwrap();
    assert!(r.memory.goal_watches("tui").unwrap().is_empty(), "cancelling purpose must delete linked goal_watches");
    assert_eq!(r.memory.followup_claim_state("deferred-for-cancel-test").as_deref(), Some("suppressed"));

    // 4. Interrupted/aborted watched session emits notice and cleans up instead of leaking forever.
    let abort_sid = "aborted-87654321";
    emit(&r.store, now + 20, abort_sid, &r.host.cwd, Kind::Prompt, None);
    r.aether.say("Avísame cuando termine #87654321").unwrap();
    assert_eq!(r.memory.goal_watches("tui").unwrap().len(), 1);
    let armed = crate::collector::now_ms();
    let mut abort_ev = AgentEvent::new(Agent::Claude, abort_sid, armed + 50, Kind::TurnEnd);
    abort_ev.project = Some(r.host.cwd.clone());
    abort_ev.detail = Some(crate::model::TURN_ABORTED.into());
    r.store.push(abort_ev);
    attention::Lookout::default().check(&r.aether, armed + 100);
    assert!(r.memory.goal_watches("tui").unwrap().is_empty(), "interrupted watch must clean up instead of leaking");
    assert!(r.says().iter().any(|s| s.contains("#87654321") && s.contains("interrumpió") && s.contains("No ejecuté ni aprobé nada.")), "{:?}", r.says());
}

#[test]
fn restricted_linked_goal_watch_never_leaks_or_consumes_in_unrelated_chat() {
    let now = crate::collector::now_ms();
    let sid = "secret-watch-99999999";
    let r = with_events(|store, _| emit(store, now - 500, sid, "C:/work/secret-proj", Kind::Prompt, None));
    r.aether.bind_conversation("tui");

    // Seed a `restricted=1` purpose owned by Chat A ("tui") on `C:/work/secret-proj` (no `"wait"` slot,
    // so delivery is driven exclusively by the linked `goal_chat` watch).
    let scope_a = crate::persistence::purposes::Scope {
        family: "tui".into(), chat: "tui".into(), project: Some(assistant::norm("C:/work/secret-proj")), overview: false,
    };
    let root_id = r.memory.insert_chat_turn("tui", "user", "Objetivo privado secreto", now - 400).unwrap();
    let mut p = crate::persistence::purposes::Purpose::new(&scope_a, root_id, now - 400, "Objetivo privado secreto".into());
    p.restricted = true;
    r.memory.edit_purposes(&scope_a, root_id, &[&p], Some(root_id)).unwrap();

    // Arm a watch in Chat A: auto-links `purpose_root = Some(root_id)`.
    let ack = r.aether.say("Avísame cuando termine #99999999").unwrap().reply;
    assert!(ack.contains("Aviso registrado"), "{ack}");
    let watches = r.memory.goal_watches("tui").unwrap();
    assert_eq!(watches.len(), 1);
    assert_eq!(watches[0].purpose_root, Some(root_id));
    let armed_ts = watches[0].after;

    // Switch to unrelated Chat B; complete the watched session on `secret-proj`.
    let before = r.says().len();
    r.aether.new_conversation().unwrap();
    emit(&r.store, armed_ts + 50, sid, "C:/work/secret-proj", Kind::Message, Some("Listo.\nAETHER:TASK_DONE"));
    let mut lookout = attention::Lookout::default();
    lookout.check(&r.aether, armed_ts + 100);
    assert_eq!(r.says().len(), before, "S19: linked restricted watch must NEVER leak into unrelated Chat B: {:?}", r.says());
    assert!(r.memory.followup_deferred_inbox("tui", 8).is_empty(), "restricted watch must not leak to deferred inbox");
    assert_eq!(r.memory.goal_watches("tui").unwrap().len(), 1, "restricted watch must NOT be consumed while Chat B is active");

    // Switch back to owner Chat A: watch now delivers cleanly and is consumed.
    r.aether.conversation.lock().unwrap().as_mut().unwrap().current = "tui".into();
    lookout.check(&r.aether, armed_ts + 10_000);
    let says = r.says();
    assert_eq!(says.len(), before + 1, "{says:?}");
    let last = says.last().unwrap();
    assert!(last.contains("#99999999") && last.contains("entregó su informe"), "{last}");
    assert!(r.memory.goal_watches("tui").unwrap().is_empty(), "watch should be consumed after owner-chat delivery");
}

#[test]
fn triage_cooldown_does_not_starve_older_untriaged_event_behind_seen_newer_event() {
    use crate::aether::purpose::triage::TriageChoice;
    use crate::assistant::{AssistantError, Limits, Provider, ProviderReply};
    use std::sync::atomic::AtomicBool;

    struct ScriptedTriageProvider {
        target_goal_id: i64,
        older_tag: &'static str,
        calls: Mutex<Vec<String>>,
    }
    impl Provider for ScriptedTriageProvider {
        fn name(&self) -> &'static str { "deepseek" }
        fn model(&self) -> String { "deepseek-flash".into() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn run(&self, prompt: &str, _stop: &AtomicBool, _limits: &Limits) -> Result<ProviderReply, AssistantError> {
            self.calls.lock().unwrap().push(prompt.to_owned());
            let response = if prompt.contains(self.older_tag) {
                format!(
                    r#"{{"goal_id":{},"relation":"unblocks","tier":"blocking","reason":"Migración lista para desplegar pagos"}}"#,
                    self.target_goal_id
                )
            } else {
                r#"{"goal_id":null,"relation":"unrelated","tier":"silent","reason":"No aplica"}"#.to_owned()
            };
            Ok(ProviderReply { response, model: self.model(), usage: None })
        }
    }

    let now = crate::collector::now_ms();
    let older_sid = "older-pay-11111111";
    let newer_sid = "newer-log-22222222";
    let r = with_events(|store, cwd| {
        emit(store, now - 500, older_sid, cwd, Kind::Prompt, None);
        emit(store, now - 400, newer_sid, cwd, Kind::Prompt, None);
        emit(store, now - 200, older_sid, cwd, Kind::Message, Some("Migración de pagos lista.\nAETHER:TASK_DONE"));
        emit(store, now - 100, newer_sid, cwd, Kind::Message, Some("Limpieza de logs lista.\nAETHER:TASK_DONE"));
    });
    r.aether.bind_conversation("tui");

    let scope = crate::persistence::purposes::Scope {
        family: "tui".into(), chat: "tui".into(), project: Some(assistant::norm(&r.host.cwd)), overview: false,
    };
    let goal_id = r.memory.insert_chat_turn("tui", "user", "Desplegar servicio pagos", now - 600).unwrap();
    let goal = crate::persistence::purposes::Purpose::new(&scope, goal_id, now - 600, "Desplegar servicio pagos".into());
    r.memory.edit_purposes(&scope, goal_id, &[&goal], Some(goal_id)).unwrap();
    r.memory.set_triage_model(&TriageChoice::Auto, now - 50).unwrap();

    let provider = Arc::new(ScriptedTriageProvider {
        target_goal_id: goal_id,
        older_tag: "#11111111",
        calls: Mutex::default(),
    });
    r.aether.assistant.set_deepseek(provider.clone());

    // Tick 1: evaluates newest event (`newer_sid` -> unrelated), records its fingerprint & starts 60s cooldown.
    let mut lookout = attention::Lookout::default();
    lookout.check(&r.aether, now);
    assert_eq!(provider.calls.lock().unwrap().len(), 1, "tick 1 must call triage once on newest event");
    assert!(provider.calls.lock().unwrap()[0].contains("#22222222"));
    assert!(r.says().is_empty());

    // Tick 2 (+10s, inside 60s cooldown): `newer_sid` is skipped as seen, `older_sid` waits for cooldown.
    lookout.check(&r.aether, now + 10_000);
    assert_eq!(provider.calls.lock().unwrap().len(), 1, "cooldown must prevent second call within 60s");
    assert!(r.says().is_empty());

    // Tick 3 (+70s, after 60s cooldown): `newer_sid` hits `has_seen -> continue`, loop DOES NOT starve
    // and triages `older_sid` behind it, delivering the Blocking unblock notice!
    lookout.check(&r.aether, now + 70_000);
    assert_eq!(provider.calls.lock().unwrap().len(), 2, "older event behind seen newer event must be triaged after cooldown");
    assert!(provider.calls.lock().unwrap()[1].contains("#11111111"));
    let says = r.says();
    assert_eq!(says.len(), 1, "{says:?}");
    assert!(says[0].contains("Desplegar servicio pagos") && says[0].contains("No ejecuté ni aprobé nada."), "{says:?}");
}
