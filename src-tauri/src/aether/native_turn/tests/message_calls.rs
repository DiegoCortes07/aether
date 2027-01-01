//! Several calls in one message: an engine that runs a call while it still writes the next ones must not lose them to the
//! question of the first. Independent actions requested together share a card.
use super::*;
use crate::aether::turn_progress::MessageCalls;

/// An engine that reports the message it writes, as the Claude runner does.
struct Streaming<F>(F);
impl<F: Fn(&MessageCalls, &mut Mcp, &AtomicBool) -> Result<NativeAnswer, AssistantError> + Send + Sync> NativeRunner for Streaming<F> {
    fn run_native(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, _: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        let mut mcp = Mcp::open(&req.mcp_config);
        (self.0)(&req.idle.message, &mut mcp, cancel)
    }
}

fn pause() { std::thread::sleep(Duration::from_millis(150)); }

#[test]
fn deferred_mixed_actions_are_shown_together_or_reported_without_partial_execution() {
    for session in ["radar-1", "unknown-session"] {
        let r = rig(true);
        let runner = Streaming(move |message: &MessageCalls, mcp: &mut Mcp, cancel: &AtomicBool| {
            message.complete(2);
            mcp.call("hide_agent", json!({"session":session}));
            mcp.call("delete_agent", json!({"session":"radar-1"}));
            Err(wait_for_cancel(cancel))
        });
        let text = r.aether.native_turn(&input("haz ambas acciones juntas", ""), &runner).unwrap();
        assert!(!r.memory.is_agent_hidden("radar-1"));
        if session == "radar-1" {
            assert_eq!(cards(&r), 1, "{text}");
            assert!(text.contains("2 acciones") && text.contains("radar-1"), "{text}");
            r.aether.say("no").unwrap();
        } else {
            assert_eq!(cards(&r), 0);
            assert!(text.contains("hide_agent") && text.contains("delete_agent"), "{text}");
        }
        assert!(!r.memory.is_agent_hidden("radar-1"));
        assert!(r.aether.question_expires().is_none());
    }
}

#[test]
fn a_question_waits_for_the_rest_of_the_message_and_its_other_calls_queue_behind_it() {
    let r = rig(true);
    add_root(&r);
    let calls = ["uno", "dos", "tres"].map(|name| new_project(&r, name));
    let events = r.events.clone();
    let runner = Streaming(move |message: &MessageCalls, mcp: &mut Mcp, cancel: &AtomicBool| {
        message.began();
        message.called();
        std::thread::scope(|scope| {
            // The CLI makes the first call while the model still writes the next ones.
            let asking = scope.spawn(|| mcp.call("create_project", calls[0].clone()));
            for _ in 0..2 {
                pause();
                assert!(!events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })), "the user could not answer it yet");
                message.called();
            }
            message.ended();
            let (text, is_error) = asking.join().unwrap();
            assert!(!is_error && text.contains("preguntó al usuario"), "{text}");
        });
        for (call, last) in [(&calls[1], false), (&calls[2], true)] {
            assert!(!cancel.load(Ordering::SeqCst), "the engine still has calls of that message to make");
            let (text, is_error) = mcp.call("create_project", call.clone());
            assert!(!is_error && text.contains("En cola") && text.contains("no se ejecutó"), "{text}");
            assert_eq!(cancel.load(Ordering::SeqCst), last);
        }
        Err(wait_for_cancel(cancel))
    });
    let text = r.aether.native_turn(&input("crea uno, dos y tres", ""), &runner).unwrap();
    assert_eq!(text, card_question(&r));
    assert_eq!((cards(&r), tool_starts(&r)), (1, 1), "one question at a time");
    assert!(!r.aether.pending_tasks().is_empty(), "the user sees that more waits");
    assert!(["uno", "dos", "tres"].iter().all(|name| !project(&r, name).exists()), "queued is not authorized");
    for (n, name) in ["uno", "dos", "tres"].into_iter().enumerate() {
        assert_eq!(cards(&r), n + 1, "each one has its own question");
        r.aether.say("sí").unwrap();
        assert!(project(&r, name).is_dir());
    }
    assert!(r.aether.question_expires().is_none() && r.aether.pending_tasks().is_empty());
}

#[test]
fn a_complete_message_with_one_call_stops_the_engine_at_once() {
    let r = rig(true);
    add_root(&r);
    let args = new_project(&r, "uno");
    let runner = Streaming(move |message: &MessageCalls, mcp: &mut Mcp, cancel: &AtomicBool| {
        message.began();
        message.called();
        message.ended();
        mcp.call("create_project", args.clone());
        assert!(cancel.load(Ordering::SeqCst), "the model never reads what the question returned");
        Err(wait_for_cancel(cancel))
    });
    assert_eq!(r.aether.native_turn(&input("crea uno", ""), &runner).unwrap(), card_question(&r));
    assert!(r.aether.pending_tasks().is_empty());
}

/// The list comes in the same message as the call that asks: what it says of that call is no work left.
#[test]
fn a_list_written_with_the_call_that_asks_keeps_only_the_rest() {
    let r = rig(true);
    add_root(&r);
    let args = new_project(&r, "tienda");
    let runner = Streaming(move |message: &MessageCalls, mcp: &mut Mcp, cancel: &AtomicBool| {
        message.began();
        message.called();
        message.called();
        message.ended();
        mcp.call("create_project", args.clone());
        let (text, is_error) = mcp.call("propose_tasks", json!({"tasks": ["Crear el proyecto", "Escribir el README", "Avisarte cuando esté listo"]}));
        assert!(!is_error && text.contains("(2)"), "{text}");
        Err(wait_for_cancel(cancel))
    });
    assert_eq!(r.aether.native_turn(&input("crea el proyecto tienda y escribe su README", ""), &runner).unwrap(), card_question(&r));
    assert_eq!(r.aether.pending_tasks(), ["Escribir el README"]);
}

/// Written before the call, the list already leaves it out, and the call used to take the first of its steps. An engine that
/// says nothing of its messages is no different.
#[test]
fn a_list_that_leaves_its_call_out_loses_no_step_to_it() {
    let list = ["Escribir el README", "Configurar el linter", "Hacer el primer commit"];
    for reports in [true, false] {
        let r = rig(true);
        add_root(&r);
        let args = new_project(&r, "tienda");
        let runner = Streaming(move |message: &MessageCalls, mcp: &mut Mcp, cancel: &AtomicBool| {
            if reports {
                message.began();
                message.called();
                message.called();
                message.ended();
            }
            let (text, is_error) = mcp.call("propose_tasks", json!({"tasks": list}));
            assert!(!is_error && text.contains("(3)"), "{text}");
            mcp.call("create_project", args.clone());
            Err(wait_for_cancel(cancel))
        });
        let request = "crea el proyecto tienda, escribe su README, configura el linter y haz el primer commit";
        assert_eq!(r.aether.native_turn(&input(request, ""), &runner).unwrap(), card_question(&r));
        assert_eq!(r.aether.pending_tasks(), list, "reports={reports}");
    }
}

#[test]
fn the_users_stop_wins_while_a_call_waits_for_its_message() {
    let r = rig(true);
    add_root(&r);
    let (aether, args) = (r.aether.clone(), new_project(&r, "uno"));
    let runner = Streaming(move |message: &MessageCalls, mcp: &mut Mcp, cancel: &AtomicBool| {
        message.began();
        message.called();
        std::thread::scope(|scope| {
            let asking = scope.spawn(|| mcp.call("create_project", args.clone()));
            pause();
            aether.stop.store(true, Ordering::SeqCst);
            assert!(asking.join().unwrap().1, "a stopped call is refused");
        });
        Err(wait_for_cancel(cancel))
    });
    let text = r.aether.native_turn(&input("crea uno", ""), &runner).unwrap();
    r.aether.stop.store(false, Ordering::SeqCst);
    assert_eq!(text, "Me detuve.");
    assert!(pending_op(&r).is_none() && cards(&r) == 0 && tool_starts(&r) == 0 && !project(&r, "uno").exists());
}

/// What the turn was going to ask once its message was whole goes with the stop. What the user typed since does not.
#[test]
fn a_stop_drops_the_calls_that_wait_for_their_message_and_not_the_card_typed_after_it() {
    let mut r = rig(false);
    Arc::get_mut(&mut r.aether).expect("fresh Aether fixture").host_access = crate::aether::HostAccess::Interactive;
    r.aether.attach();
    r.aether.assistant.set_terminals(Arc::new(super::console::OneAgent(r.folder())));
    let chat = r.aether.clone();
    let runner = Streaming(move |message: &MessageCalls, mcp: &mut Mcp, cancel: &AtomicBool| {
        let close = json!({"target": "t-gs1"});
        message.complete(2);
        mcp.call("stop_agent", close.clone());
        assert!(chat.question_expires().is_none(), "it waits for the other call");
        chat.cancel_turn();
        let typed = chat.run_beside(&Call { tool: "stop_agent".into(), args: close });
        assert!(matches!(typed, Ok(crate::aether::direct::Direct::Asked(_))), "{typed:?}");
        Err(wait_for_cancel(cancel))
    });
    let text = r.aether.native_turn(&input("cierra los dos agentes juntos", ""), &runner).unwrap();
    assert!(text.starts_with("Me detuve.") && r.aether.asks_beside(), "{text}");
}

/// «Ese déjalo», read with the result of the first call, may be about the second one of the same message.
#[test]
fn what_was_written_before_the_users_words_is_not_done_until_the_engine_reads_them() {
    for reports in [true, false] {
        let mut r = rig(false);
        Arc::get_mut(&mut r.aether).expect("fresh Aether fixture").host_access = crate::aether::HostAccess::Interactive;
        r.aether.attach();
        std::fs::write(r.folder.join("more.md"), "FOUND_MORE\n").unwrap();
        let (folder, chat, memory) = (r.folder(), r.aether.clone(), r.memory.clone());
        let runner = Streaming(move |message: &MessageCalls, mcp: &mut Mcp, _: &AtomicBool| {
            let (page, agent) = (|path: &str| json!({"folder": folder, "path": path}), json!({"session": "radar-1"}));
            if reports { message.complete(4); }
            chat.steer("a ese déjalo").unwrap();
            assert!(mcp.call("read_file", page("notes.md")).0.contains("a ese déjalo"));
            let (text, failed) = mcp.call("hide_agent", agent.clone());
            assert!(!failed && text.starts_with("not run: ") == reports, "{text}");
            assert_eq!(memory.is_agent_hidden("radar-1"), !reports, "an engine that does not say where its messages end is not held");
            if reports { assert!(mcp.call("purpose_record", json!({"op": "upsert_goal", "title": "Ocultarlo"})).0.starts_with("not run: ")); }
            assert!(mcp.call("read_file", page("more.md")).0.contains("FOUND_MORE"), "what only looks goes on");
            if reports { message.complete(1); }
            mcp.call("hide_agent", agent);
            assert!(memory.is_agent_hidden("radar-1"), "asked for again, after reading them");
            answer("Oculto.")
        });
        let _turn = r.aether.enter_request(Some("lee las notas y oculta ese agente"));
        r.aether.native_turn(&input("lee las notas y oculta ese agente", ""), &runner).unwrap();
    }
}

#[test]
fn a_message_that_goes_quiet_or_a_call_that_never_arrives_does_not_hold_the_question() {
    for ended in [false, true] {
        let r = rig(true);
        add_root(&r);
        let args = new_project(&r, "uno");
        let runner = Streaming(move |message: &MessageCalls, mcp: &mut Mcp, cancel: &AtomicBool| {
            message.began();
            message.called();
            message.called();
            if ended { message.ended(); }
            mcp.call("create_project", args.clone());
            Err(wait_for_cancel(cancel))
        });
        assert_eq!(r.aether.native_turn(&input("crea uno", ""), &runner).unwrap(), card_question(&r));
        assert_eq!(pending_op(&r), Some("aether_create_project"));
    }
}

#[test]
fn a_read_never_waits_for_the_message() {
    let r = rig(true);
    let folder = r.folder();
    let runner = Streaming(move |message: &MessageCalls, mcp: &mut Mcp, _: &AtomicBool| {
        message.began();
        message.called();
        let started = Instant::now();
        let (text, _) = mcp.call("read_file", json!({"folder": folder, "path": "notes.md"}));
        assert!(text.contains("FOUND_ME") && started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
        message.ended();
        answer("Leído.")
    });
    assert!(r.aether.native_turn(&input("lee las notas", ""), &runner).unwrap().contains("Leído."));
}

#[test]
fn an_api_reply_with_two_actions_queues_the_second_behind_the_question_of_the_first() {
    let (r, _) = saved_chat();
    add_root(&r);
    let calls = ["uno", "dos"].map(|name| ("create_project", new_project(&r, name)));
    let (api, requests) = crate::assistant::native_api::tests::calls_probe(&calls);
    r.aether.set_native_runner_for(Arc::new(move |_| Some(api.clone())));
    r.aether.assistant.set_engine("openai-api", false, 2).unwrap();
    let reply = r.aether.say("crea uno y dos").unwrap().reply;
    assert_eq!(reply, card_question(&r));
    assert_eq!(r.aether.pending_tasks().len(), 1, "the second call of the same reply is not dropped");
    assert_eq!(requests().len(), 1, "the model never reads what the question returned");
    r.aether.say("sí").unwrap();
    assert!(project(&r, "uno").is_dir() && !project(&r, "dos").exists());
    r.aether.say("sí").unwrap();
    assert!(project(&r, "dos").is_dir());
}
