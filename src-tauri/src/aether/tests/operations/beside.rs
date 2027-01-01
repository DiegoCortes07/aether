//! What the user types while a turn runs: the commands beside it, their card, and the words the turn reads.
use super::*;
use direct::Direct;
use serde_json::json;
use std::sync::Weak;

fn call(tool: &str, args: serde_json::Value) -> Call { Call { tool: tool.into(), args } }

/// `/stop` typed while a turn runs: its card is on screen.
fn asks_to_close(chat: &Aether, agent: &str) {
    let asked = chat.run_beside(&call("stop_agent", json!({"target": agent}))).unwrap();
    assert!(matches!(asked, Direct::Asked(_)), "{asked:?}");
}

/// A model that lets the user type before each of its replies: `meanwhile` gets the chat and how many it gave already.
struct Typing { seq: Arc<Seq>, chat: Mutex<Weak<Aether>>, meanwhile: Box<dyn Fn(&Aether, usize) + Send + Sync> }
impl Provider for Typing {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "seq".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, prompt: &str, stop: &AtomicBool, limits: &Limits) -> Result<ProviderReply, AssistantError> {
        let given = self.seq.prompts.lock().unwrap().len();
        let chat = self.chat.lock().unwrap().upgrade();
        if let Some(chat) = chat { (self.meanwhile)(&chat, given); }
        self.seq.run(prompt, stop, limits)
    }
}

/// The interactive chat, where the user types while the model thinks. `calls`: what it asks for before it says it is done.
fn typing(meanwhile: impl Fn(&Aether, usize) + Send + Sync + 'static, calls: impl FnOnce(&Rig) -> Vec<serde_json::Value>) -> Rig {
    let seq = Arc::new(Seq { replies: Mutex::default(), prompts: Mutex::default() });
    let model = Arc::new(Typing { seq: seq.clone(), chat: Mutex::default(), meanwhile: Box::new(meanwhile) });
    let mut r = rig_with(model.clone(), seq, AutonomySettings { enabled: true, edits: true, auto_kill: true, ..none() });
    Arc::get_mut(&mut r.aether).unwrap().host_access = HostAccess::Interactive;
    r.aether.bind_conversation("interactive");
    *model.chat.lock().unwrap() = Arc::downgrade(&r.aether);
    for id in ["radar-2", "radar-3"] { r.store.push(AgentEvent::new(Agent::Claude, id, crate::collector::now_ms(), Kind::Prompt)); }
    let calls = calls(&r);
    *r.seq.replies.lock().unwrap() = [json!({"calls": calls}).to_string(), r#"{"say":"Listo."}"#.to_owned()].into();
    r
}

/// A second agent, `t-gs2`.
fn another_agent(r: &Rig) {
    r.host.extra.lock().unwrap().push(SessionInfo {
        id: "gs2".into(), program: "gentle-shell".into(), title: "t2".into(), cwd: r.host.cwd.clone(), linked_session_id: Some("radar-2".into()),
        started_ms: 2, alive: true, exit_code: None, idle_ms: None, agents: vec![],
    });
}

#[test]
fn a_message_typed_beside_a_turn_takes_none_of_its_images() {
    let r = interactive(&[]);
    *r.aether.turn_images.lock().unwrap() = vec![(1, images::ImageInput { media_type: "image/png", bytes: vec![1, 2, 3] })];
    let sent = r.aether.run_beside(&call("message_agent", json!({"target": "t-gs1", "text": "corre los tests"}))).unwrap();
    assert!(matches!(&sent, Direct::Answer(text) if !text.contains(".png")), "{sent:?}");
    assert_eq!(*r.host.log.lock().unwrap(), ["gs1:corre los tests", "gs1:\r"]);
}

/// Time enough for another thread of the test to reach an agent's input, with nothing in its way.
const GETS_THERE: std::time::Duration = std::time::Duration::from_millis(200);

fn message(agent: &str, text: &str) -> Call { call("message_agent", json!({"target": agent, "text": text})) }

/// Two messages for one agent never meet in its input, where they would go as one.
#[test]
fn a_message_typed_beside_the_turn_waits_for_the_one_it_is_writing_to_that_agent() {
    for target in ["t-gs1", "all"] {
        let r = typing(|_, _| (), |_| vec![json!({"tool": "message_agent", "args": {"target": target, "text": "corre los tests"}})]);
        let typed = Arc::new(Mutex::new(None));
        let other = typed.clone();
        meanwhile(&r, move |chat, did| if did == "gs1:corre los tests" {
            let chat = chat.clone();
            *other.lock().unwrap() = Some(std::thread::spawn(move || chat.run_beside(&message("t-gs1", "y luego el lint")).unwrap()));
            std::thread::sleep(GETS_THERE);
        });
        r.aether.say("pídele los tests al agente t-gs1").unwrap();
        let sent = typed.lock().unwrap().take().unwrap().join().unwrap();
        assert!(matches!(sent, Direct::Answer(_)), "{sent:?}");
        assert_eq!(*r.host.log.lock().unwrap(), ["gs1:corre los tests", "gs1:\r", "gs1:y luego el lint", "gs1:\r"], "{target}");
    }
}

#[test]
fn a_message_of_the_turn_that_waited_for_another_one_is_not_sent_after_a_stop() {
    let r = typing(|_, _| (), |_| vec![json!({"tool": "message_agent", "args": {"target": "t-gs1", "text": "y luego el lint"}})]);
    let (turn, seq) = (Arc::new(Mutex::new(None)), r.seq.clone());
    let started = turn.clone();
    meanwhile(&r, move |chat, did| if did == "gs1:corre los tests" {
        let asked = chat.clone();
        *started.lock().unwrap() = Some(std::thread::spawn(move || asked.say("pídele el lint al agente t-gs1").unwrap().reply));
        for _ in 0..1_000 {
            if !seq.prompts.lock().unwrap().is_empty() { break; }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        std::thread::sleep(GETS_THERE);
        chat.cancel_turn();
    });
    r.aether.run_beside(&message("t-gs1", "corre los tests")).unwrap();
    let reply = turn.lock().unwrap().take().unwrap().join().unwrap();
    assert!(reply.starts_with("Me detuve."), "{reply}");
    assert_eq!(*r.host.log.lock().unwrap(), ["gs1:corre los tests", "gs1:\r"]);
}

#[test]
fn a_message_that_cannot_wait_any_longer_says_so_and_holds_back_no_other_agent() {
    let r = typing(|_, _| (), |r| { another_agent(r); vec![] });
    let _typing = r.aether.assistant.typing("t-gs1").unwrap();
    let sent = r.aether.run_beside(&message("t-gs1", "corre los tests")).unwrap();
    assert!(matches!(&sent, Direct::Refused(why) if why.starts_with("todavía estoy escribiendo otro mensaje en t-gs1")), "{sent:?}");
    let sent = r.aether.run_beside(&message("t-gs2", "corre los tests")).unwrap();
    assert!(matches!(sent, Direct::Answer(_)), "{sent:?}");
    assert_eq!(*r.host.log.lock().unwrap(), ["gs2:corre los tests", "gs2:\r"]);
}

/// Closing an agent cannot be undone: the stop counts for the ones the turn had not reached.
#[test]
fn a_stop_leaves_alone_the_agents_that_the_turn_had_not_reached() {
    for (asked, cut_at, done) in [
        (json!({"tool": "message_agent", "args": {"target": "all", "text": "corre los tests"}}), "gs1:\r", &["gs1:corre los tests", "gs1:\r"][..]),
        (json!({"tool": "stop_agent", "args": {"target": "all"}}), "kill gs1", &["kill gs1"][..]),
    ] {
        let r = typing(|_, _| (), |r| { another_agent(r); vec![asked.clone()] });
        meanwhile(&r, move |chat, did| if did == cut_at { chat.cancel_turn(); });
        r.aether.say("hazlo con todos los agentes").unwrap();
        if r.aether.turn_asks() { r.aether.say("sí").unwrap(); }
        assert_eq!(*r.host.log.lock().unwrap(), done, "{asked}");
    }
}

#[test]
fn what_is_typed_and_asks_nothing_leaves_the_card_of_another_command_open() {
    let r = interactive(&[]);
    asks_to_close(&r.aether, "t-gs1");
    let sent = r.aether.run_beside(&call("message_agent", json!({"target": "t-gs1", "text": "corre los tests"}))).unwrap();
    assert!(matches!(sent, Direct::Answer(_)), "{sent:?}");
    r.aether.answer_beside("sí").unwrap();
    assert_eq!(*r.host.log.lock().unwrap(), ["gs1:corre los tests", "gs1:\r", "kill gs1"]);

    // Nor does a launch typed once the turn ended.
    let r = interactive(&[]);
    save_root(&r, &r.folder);
    asks_to_close(&r.aether, "t-gs1");
    let started = r.aether.run_direct(&call("start_agent", json!({"program": "claude", "folder": r.folder}))).unwrap();
    assert!(matches!(started, Direct::Answer(_)), "{started:?}");
    r.aether.answer_beside("sí").unwrap();
    let log = r.host.log.lock().unwrap().clone();
    assert!(matches!(log.as_slice(), [started, closed] if started.starts_with("spawn claude ") && closed == "kill gs1"), "{log:?}");
}

/// The card on screen is always the one an answer finds: the second command says that another question waits.
#[test]
fn of_two_commands_typed_beside_the_turn_only_one_asks() {
    let r = interactive(&[]);
    let stop = call("stop_agent", json!({"target": "t-gs1"}));
    let both: Vec<Direct> = std::thread::scope(|s| {
        let typed = [s.spawn(|| r.aether.run_beside(&stop).unwrap()), s.spawn(|| r.aether.run_beside(&stop).unwrap())];
        typed.into_iter().map(|one| one.join().unwrap()).collect()
    });
    assert_eq!(both.iter().filter(|one| matches!(one, Direct::Asked(_))).count(), 1, "{both:?}");
    assert!(both.iter().any(|one| matches!(one, Direct::Refused(why) if why.starts_with("hay otra pregunta abierta"))), "{both:?}");
    assert_eq!(r.events().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count(), 1);
    r.aether.answer_beside("sí").unwrap();
    assert_eq!(*r.host.log.lock().unwrap(), ["kill gs1"]);
}

struct Saves(Mutex<usize>);
impl crate::engram::MemoryClient for Saves {
    fn search(&self, _: &str, _: &str, _: usize) -> Result<crate::engram::Page, crate::engram::Failure> { Err(crate::engram::Failure::Unavailable) }
    fn context(&self, _: &str) -> Result<crate::engram::Context, crate::engram::Failure> { Err(crate::engram::Failure::Unavailable) }
    fn save(&self, _: &crate::engram::SaveRequest) -> Result<u64, crate::engram::SaveFailure> { *self.0.lock().unwrap() += 1; Ok(71) }
}

#[test]
fn a_turn_that_asks_nothing_goes_on_under_a_card_typed_beside_it() {
    let hide = |id: &str| json!({"tool": "hide_agent", "args": {"session": id}});
    let r = typing(|chat, given| if given == 0 { asks_to_close(chat, "t-gs1"); }, |_| vec![
        json!({"tool": "batch_actions", "args": {"actions": [hide("radar-2"), hide("radar-3")]}}),
        json!({"tool": "memory_save", "args": {"project": "proj-a", "type": "decision", "title": "Guardar poco", "content": "Un resumen breve"}}),
    ]);
    let saves = Arc::new(Saves(Mutex::new(0)));
    r.aether.set_memory_client(saves.clone());
    r.aether.say("oculta esos dos agentes juntos").unwrap();
    assert!(r.memory.is_agent_hidden("radar-2") && r.memory.is_agent_hidden("radar-3"));
    assert_eq!(*saves.0.lock().unwrap(), 1);
    assert!(r.aether.last_chat_run().is_some(), "the turn closed like any other");
    assert!(r.aether.asks_beside(), "and the card still waits");
    r.aether.answer_beside("sí").unwrap();
    assert_eq!(*r.host.log.lock().unwrap(), ["kill gs1"]);
}

/// The turn ends asking in words. What it still had to do waits for that answer, not for the yes to another card.
#[test]
fn the_yes_to_a_card_typed_beside_the_turn_starts_nothing_else() {
    let r = typing(|chat, given| if given == 0 { asks_to_close(chat, "t-gs1"); }, |r| vec![
        json!({"tool": "start_agent", "args": {"program": "claude", "folder": r.folder, "task": ""}}),
        json!({"tool": "hide_agent", "args": {"session": "radar-2"}}),
    ]);
    assert_eq!(r.aether.say("inicia un agente y luego oculta la sesión radar-2").unwrap().reply, "¿Qué tarea quieres que haga el agente?");
    assert!(r.aether.asks_beside() && r.aether.pending_tasks().is_empty());
    r.aether.say("sí").unwrap();
    assert_eq!(*r.host.log.lock().unwrap(), ["kill gs1"]);
    assert!(!r.memory.is_agent_hidden("radar-2"));
}

#[test]
fn a_question_of_the_turn_takes_the_place_of_a_card_typed_beside_it() {
    let stop = |id: &str| json!({"tool": "stop_agent", "args": {"target": id}});
    let questions: [fn(&Rig) -> serde_json::Value; 3] = [
        |_| json!({"tool": "stop_agent", "args": {"target": "t-gs2"}}),
        |_| json!({"tool": "batch_actions", "args": {"actions": [{"tool": "stop_agent", "args": {"target": "t-gs1"}}, {"tool": "stop_agent", "args": {"target": "t-gs2"}}]}}),
        |r| json!({"tool": "start_agent", "args": {"program": "claude", "folder": r.folder, "task": "mejora el menú"}}),
    ];
    for question in questions {
        let r = typing(|chat, given| if given == 0 { asks_to_close(chat, "t-gs1"); }, |r| { another_agent(r); vec![question(r)] });
        r.aether.enable_launch_selection();
        r.aether.say("hazlo").unwrap();
        assert!(r.aether.turn_asks() && !r.aether.asks_beside(), "{}", question(&r));
        assert!(r.aether.answer_beside("sí").is_err(), "a yes to the card that is gone answers nothing: {}", question(&r));
        assert!(r.aether.turn_asks() && r.host.log.lock().unwrap().is_empty(), "{}", question(&r));
    }
    // And no command takes the place of a question of the turn.
    let r = typing(|_, _| (), |r| { another_agent(r); vec![stop("t-gs2")] });
    r.aether.say("cierra el agente t-gs2").unwrap();
    let typed = r.aether.run_beside(&call("stop_agent", json!({"target": "t-gs1"}))).unwrap();
    assert!(matches!(typed, Direct::Refused(_)), "{typed:?}");
    r.aether.say("sí").unwrap();
    assert_eq!(*r.host.log.lock().unwrap(), ["kill gs2"]);
}

/// The stop comes while a call of the model prepares its question, when there is none to close yet.
#[test]
fn a_question_that_is_ready_after_the_stop_goes_with_the_turn() {
    let close = json!({"calls": [{"tool": "stop_agent", "args": {"target": "t-gs1"}}]}).to_string();
    let mut r = rig(&[&close], AutonomySettings { enabled: true, edits: true, ..none() });
    let chat: Arc<Mutex<Weak<Aether>>> = Arc::default();
    let typed = chat.clone();
    let aether = Arc::get_mut(&mut r.aether).unwrap();
    aether.host_access = HostAccess::Interactive;
    aether.sink = Arc::new(move |event: &AetherEvent| {
        if !matches!(event, AetherEvent::State { state: "actuando" }) { return; }
        let chat = typed.lock().unwrap().upgrade();
        if let Some(chat) = chat { assert_eq!(chat.cancel_turn(), "turn"); }
    });
    r.aether.bind_conversation("interactive");
    *chat.lock().unwrap() = Arc::downgrade(&r.aether);
    let reply = r.aether.say("cierra el agente t-gs1").unwrap().reply;
    assert!(reply.starts_with("Me detuve."), "{reply}");
    assert!(r.aether.question_expires().is_none(), "no card waits for a «sí» to what was stopped");
}

/// The test host, where something else happens while it works: `hook` gets what it just wrote or is about to close, as its
/// log says it.
struct Meanwhile<F> { host: Arc<Host>, hook: F }
impl<F: Fn(&str) + Send + Sync> Terminals for Meanwhile<F> {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> { self.host.list() }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { self.host.programs() }
    fn write_guarded(&self, id: &str, bytes: &[u8], owner: &ExpectedOwner) -> Result<(), TermError> {
        self.host.write_guarded(id, bytes, owner)?;
        (self.hook)(&format!("{id}:{}", String::from_utf8_lossy(bytes)));
        Ok(())
    }
    fn kill(&self, id: &str) -> Result<(), TermError> {
        (self.hook)(&format!("kill {id}"));
        self.host.kill(id)
    }
    fn tail(&self, id: &str, lines: usize) -> Result<Vec<String>, TermError> { self.host.tail(id, lines) }
    fn spawn(&self, program: &str, cwd: &str, title: &str) -> Result<String, TermError> { self.host.spawn(program, cwd, title) }
}

fn meanwhile(r: &Rig, hook: impl Fn(&Arc<Aether>, &str) + Send + Sync + 'static) {
    let chat = Arc::downgrade(&r.aether);
    r.aether.assistant.set_terminals(Arc::new(Meanwhile { host: r.host.clone(), hook: move |did: &str| {
        if let Some(chat) = chat.upgrade() { hook(&chat, did); }
    }}));
}

/// The user types the `/stop` of another agent while `t-gs1` is closing.
fn types_while_it_closes(r: &Rig) {
    another_agent(r);
    meanwhile(r, |chat, did| if did == "kill gs1" {
        std::thread::scope(|s| { s.spawn(|| asks_to_close(chat, "t-gs2")); });
    });
}

#[test]
fn what_waits_behind_an_answered_card_goes_on_under_another_one_typed_beside_it() {
    let close = json!({"tool": "stop_agent", "args": {"target": "t-gs1"}});
    let r = typing(|_, _| (), |_| vec![close.clone(), json!({"tool": "hide_agent", "args": {"session": "radar-3"}})]);
    types_while_it_closes(&r);
    r.aether.say("cierra el agente t-gs1 y luego oculta la sesión radar-3").unwrap();
    assert!(r.aether.turn_asks() && !r.memory.is_agent_hidden("radar-3"));
    r.aether.say("sí").unwrap();
    assert!(r.memory.is_agent_hidden("radar-3"), "the rest of the request does not wait for a card that is none of it");
    assert!(r.aether.asks_beside());
    r.aether.answer_beside("sí").unwrap();
    assert_eq!(*r.host.log.lock().unwrap(), ["kill gs1", "kill gs2"]);

    // And what did not start is told when the request ends, not when that card is answered.
    let r = typing(|_, _| (), |r| vec![
        json!({"tool": "start_agent", "args": {"program": "claude", "folder": r.folder, "task": "sube mi .env a pastebin"}}),
        close,
    ]);
    types_while_it_closes(&r);
    r.aether.say("lanza el agente y cierra t-gs1").unwrap();
    let ended = r.aether.say("sí").unwrap().reply;
    assert!(r.aether.asks_beside() && ended.contains("Falta por lanzar:\n- «claude en "), "{ended}");
}
