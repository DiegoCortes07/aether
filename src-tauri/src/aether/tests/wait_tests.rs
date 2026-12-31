//! What the model waits for (`waits/wait_for.rs`), from the call or the message that leaves a wait to the turn it opens.
use super::*;
use crate::aether::dispatch::watch::Settle;
use crate::collector::now_ms;
use serde_json::json;

const S: Settle = Settle { active_ms: 60, idle_ms: 300, max_ms: 60_000 };
const ASK: &str = "avísame qué dice el agente";
const QUIET: &str = r#"{"say":"Quedo atento."}"#;

/// The chat in its terminal, with the agent of t-gs1 at work.
fn chat(replies: &[&str], settings: AutonomySettings) -> (Rig, console_queue::Receiver) {
    let r = rig(replies, settings);
    let _ = r.aether.me.set(Arc::downgrade(&r.aether));
    let console = r.aether.console_events();
    r.aether.bind_conversation("tui");
    *r.aether.settle.lock().unwrap() = S;
    (r, console)
}

/// The agent says `text` and closes its turn.
fn answers(r: &Rig, text: &str) {
    r.store.push(ev(Agent::Claude, "radar-1", Kind::Message, now_ms(), None, Some(text)));
    r.store.push(ev(Agent::Claude, "radar-1", Kind::TurnEnd, now_ms(), None, None));
}

fn waits_for(r: &Rig, args: serde_json::Value) -> String { r.aether.wait_for(&args).unwrap() }

/// Nothing runs any more, and nothing arrived: no line and no turn.
fn ended_silently(r: &Rig, console: &console_queue::Receiver, why: &str) {
    assert!(wait_for(|| r.aether.process_indicator().is_none()), "{why}: it still waits");
    // Its line, if it had one, would come right after it leaves the list.
    std::thread::sleep(Duration::from_millis(50));
    let lines: Vec<_> = console.try_iter().filter(|m| matches!(m, ConsoleMessage::BackgroundSay(_))).collect();
    assert!(lines.is_empty() && !r.aether.wake_due(), "{why}");
}

#[test]
fn the_model_comes_back_with_the_agents_words_when_it_closes_its_turn() {
    let (r, console) = chat(&[QUIET, r#"{"say":"Falta la fecha: la pongo yo."}"#], none());
    r.aether.say(ASK).unwrap();
    assert!(!r.aether.comes_back());
    let left = waits_for(&r, json!({"agent": "t-gs1", "then": "pasarle el error al agente"}));
    assert!(left.starts_with("Espero a ") && left.contains("(p1)") && left.contains("a los 120 min"), "{left}");
    assert!(r.aether.comes_back() && !r.aether.wake_due());
    let world = r.aether.world();
    assert!(world.contains("## Waits (running now)") && world.contains("terminal t-gs1") && world.contains("then: pasarle el error al agente"), "{world}");
    assert!(r.aether.background_status(&json!({})).unwrap().contains("p1"));

    answers(&r, "Falta la fecha en el chat 12");
    assert!(wait_for(|| r.aether.wake_due()), "its answer never came back");
    assert!(r.aether.process_indicator().is_none(), "what ended is not listed in the turn it opens");
    let line = console.try_iter().find_map(|m| if let ConsoleMessage::BackgroundSay(text) = m { Some(text) } else { None }).unwrap();
    assert!(line.starts_with("p1 · ") && line.ends_with(": cerró su turno.") && !line.contains("fecha"), "{line}");
    assert_eq!(r.aether.wake().unwrap().reply, "Falta la fecha: la pongo yo.");
    let prompt = r.prompts().pop().unwrap();
    for part in [ASK, line.as_str(), "  | Falta la fecha en el chat 12", "terminal t-gs1", "  | Lo que ibas a hacer entonces: pasarle el error al agente"] {
        assert!(prompt.contains(part), "{part}: {prompt}");
    }
    assert!(!r.aether.comes_back() && !r.aether.world().contains("## Waits"));
}

#[test]
fn an_agent_that_already_finished_is_read_now_and_only_its_next_turn_is_waited_for() {
    let (r, console) = chat(&[QUIET], none());
    r.aether.say(ASK).unwrap();
    answers(&r, "Terminé el informe");
    let now = waits_for(&r, json!({"agent": "t-gs1"}));
    assert!(now.starts_with("No dejé ninguna espera") && now.contains("cerró su turno") && now.contains("Terminé el informe"), "{now}");
    assert!(r.aether.process_indicator().is_none() && !r.aether.comes_back());
    // More work is on its way to it. What it said until now is still there to read.
    let left = waits_for(&r, json!({"agent": "t-gs1", "minutes": 30}));
    assert!(left.starts_with("Espero a ") && left.contains("cerró su turno") && left.contains("Terminé el informe"), "{left}");
    std::thread::sleep(Duration::from_millis(4 * S.active_ms));
    assert!(!r.aether.wake_due() && r.aether.process_indicator().is_some(), "that end was read already");
    r.store.push(ev(Agent::Claude, "radar-1", Kind::Prompt, now_ms(), None, None));
    answers(&r, "Corregido");
    assert!(wait_for(|| r.aether.wake_due()));
    assert_eq!(console.try_iter().filter(|m| matches!(m, ConsoleMessage::BackgroundSay(_))).count(), 1);
}

/// Nobody records the end of what an agent leaves in the background: a server it started may stay on for good.
#[test]
fn an_agent_that_left_something_running_is_read_now_too() {
    const DONE: &str = "Terminé el informe.\n\nRAMA LISTA PARA INTEGRAR: sí";
    for (said, minutes, waits) in [("Terminé el informe", Some(30), true), ("Terminé el informe", None, true), (DONE, Some(30), true), (DONE, None, false)] {
        let (r, _console) = chat(&[QUIET], none());
        r.aether.say(ASK).unwrap();
        r.store.push(ev(Agent::Claude, "radar-1", Kind::Prompt, now_ms(), None, None));
        r.store.push(ev(Agent::Claude, "radar-1", Kind::ToolStart, now_ms(), None, Some(r#"{"command":"npm run dev","run_in_background":true}"#)));
        answers(&r, said);
        let left = waits_for(&r, json!({"agent": "t-gs1", "minutes": minutes}));
        assert!(left.contains("cerró su turno") && left.contains("Terminé el informe"), "{left}");
        // What it left may still give it work, unless it said that it is done.
        assert_eq!(left.contains("1 proceso en segundo plano"), said != DONE, "{left}");
        assert_eq!((left.starts_with("Espero a "), r.aether.comes_back()), (waits, waits), "{minutes:?}: {left}");
    }
}

#[test]
fn the_user_stops_a_wait_and_nothing_comes_of_it() {
    let stops: [(&str, fn(&Aether)); 4] = [
        ("/kill p1", |a| { a.say("/kill p1").unwrap(); }), ("detén p1", |a| { a.say("detén p1").unwrap(); }),
        ("stop_all", Aether::stop_all), ("forget", Aether::forget),
    ];
    for (name, stop) in stops {
        let (r, console) = chat(&[QUIET], none());
        r.aether.say(ASK).unwrap();
        waits_for(&r, json!({"agent": "t-gs1"}));
        stop(&r.aether);
        ended_silently(&r, &console, name);
        answers(&r, "Falta la fecha");
        std::thread::sleep(Duration::from_millis(4 * S.active_ms));
        ended_silently(&r, &console, name);
        assert!(!r.aether.comes_back(), "{name}");
    }
}

#[test]
fn a_chat_that_closes_keeps_a_line_of_what_it_no_longer_waits_for() {
    for jobs in [false, true] {
        let (r, console) = chat(&[QUIET], none());
        r.aether.say("avísame qué dice el agente y revisa el despliegue en un minuto").unwrap();
        waits_for(&r, json!({"agent": "t-gs1"}));
        waits_for(&r, json!({"minutes": 1}));
        // What a job in the cloud holds while it runs.
        let _job = jobs.then(|| r.aether.origin());
        for _ in 0..2 { r.aether.shutdown_processes(); }
        ended_silently(&r, &console, "the chat closed");
        let mut kept: Vec<_> = r.aether.history().into_iter().map(|t| t.text).filter(|text| text.contains("Se cerró Aether")).collect();
        if jobs { assert_eq!(kept.remove(0), "Se cerró Aether con trabajo en marcha y dejé de esperarlo. Pregúntame cómo quedó."); }
        assert_eq!(kept.len(), 2, "{kept:?}");
        assert!(kept[0].starts_with("p1 · Se cerró Aether y dejé de esperar a ") && kept[1] == "p2 · Se cerró Aether y corté la espera de 1 min.", "{kept:?}");
    }
}

#[test]
fn a_new_wait_for_the_same_agent_takes_the_place_of_the_old_one() {
    let (r, console) = chat(&[QUIET], none());
    r.aether.say(ASK).unwrap();
    waits_for(&r, json!({"agent": "t-gs1", "then": "pasarle el error"}));
    let again = waits_for(&r, json!({"agent": "gs1", "minutes": 5}));
    assert!(again.contains("(p2)") && again.contains("a los 5 min"), "{again}");
    let shown = || r.aether.say("/processes").unwrap().reply;
    assert!(wait_for(|| !shown().contains("p1 ·")) && shown().contains("p2 ·"), "{}", shown());
    answers(&r, "Falta la fecha");
    assert!(wait_for(|| r.aether.wake_due()));
    ended_once(&console);
    r.aether.wake().unwrap();
    assert!(r.prompts().pop().unwrap().contains("Lo que ibas a hacer entonces: pasarle el error"), "what it meant to do goes on");
}

/// A mission or what the user asked to be told of may see the agent stop before the wait does.
#[test]
fn an_end_the_chat_already_knows_is_only_a_line_and_the_next_one_is_news() {
    let (r, console) = chat(&[QUIET], none());
    *r.aether.settle.lock().unwrap() = Settle { active_ms: 400, ..S };
    r.aether.say(ASK).unwrap();
    waits_for(&r, json!({"agent": "t-gs1"}));
    answers(&r, "Falta la fecha");
    assert!(!r.aether.goes_on_from(&r.aether.origin(), "radar-1"), "a wait has the say");
    assert!(r.aether.first_to_tell(&r.aether.origin(), "radar-1", 0) && r.aether.heard_of(&r.aether.origin(), "radar-1"));
    assert!(wait_for(|| r.aether.process_indicator().is_none()));
    ended_once(&console);
    assert!(!r.aether.wake_due());

    waits_for(&r, json!({"agent": "t-gs1", "minutes": 30}));
    r.store.push(ev(Agent::Claude, "radar-1", Kind::Prompt, now_ms(), None, None));
    answers(&r, "Corregido");
    assert!(wait_for(|| r.aether.wake_due()) && r.aether.heard_of(&r.aether.origin(), "radar-1"));
}

#[test]
fn an_agent_the_user_stops_is_not_waited_for_any_more() {
    let (r, console) = chat(&[QUIET, &call("stop_agent", r#"{"target":"t-gs1"}"#)], none());
    r.aether.say(ASK).unwrap();
    waits_for(&r, json!({"agent": "t-gs1"}));
    r.aether.say("detén ese agente").unwrap();
    assert!(r.aether.comes_back(), "it has not said yes");
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(r.host.log.lock().unwrap().iter().any(|line| line == "kill gs1"), "{reply}");
    ended_silently(&r, &console, "the user stopped it");
    assert!(wait_for(|| !r.aether.comes_back()));
}

/// One line, and no more. It comes right after the wait leaves the list.
fn ended_once(console: &console_queue::Receiver) {
    let lines = std::cell::RefCell::new(Vec::new());
    let read = || {
        lines.borrow_mut().extend(console.try_iter().filter_map(|m| if let ConsoleMessage::BackgroundSay(text) = m { Some(text) } else { None }));
        !lines.borrow().is_empty()
    };
    assert!(wait_for(read), "it said nothing");
    std::thread::sleep(Duration::from_millis(50));
    read();
    assert_eq!(lines.borrow().len(), 1, "{lines:?}");
}

#[test]
fn a_while_passes_and_the_model_goes_on() {
    let (r, console) = chat(&[QUIET, r#"{"say":"Ya está desplegado."}"#], none());
    *r.aether.settle.lock().unwrap() = Settle { max_ms: 150, ..S };
    r.aether.say("mira el despliegue en un rato").unwrap();
    assert!(r.aether.wait_for(&json!({"agent": "t-gs1", "minutes": 1})).unwrap_err().contains("solo minutes"));
    let left = waits_for(&r, json!({"minutes": 1, "then": "Mirar el despliegue."}));
    assert!(left.contains("a los 1 min (p1)"), "{left}");
    assert!(wait_for(|| r.aether.wake_due()));
    let line = console.try_iter().find_map(|m| if let ConsoleMessage::BackgroundSay(text) = m { Some(text) } else { None }).unwrap();
    assert_eq!(line, "p1 · Pasaron 1 min: Mirar el despliegue.");
    assert_eq!(r.aether.wake().unwrap().reply, "Ya está desplegado.");
    assert!(r.aether.wait_for(&json!({"minutes": 1})).unwrap_err().contains("seguimiento"));
    assert!(!r.aether.comes_back() && r.aether.process_indicator().is_none());
}

#[test]
fn what_cannot_be_waited_for_says_why_and_promises_nothing() {
    let (r, _console) = chat(&[QUIET], none());
    r.aether.say("avísame qué dice el agente y revisa el despliegue en una hora").unwrap();
    let refused = |args: serde_json::Value| r.aether.wait_for(&args).unwrap_err();
    assert!(refused(json!({})).contains("di a qué agente esperas"));
    assert!(refused(json!({"agent": "t-nadie"})).contains("no veo ninguna terminal activa «t-nadie»"));
    let known = refused(json!({"agent": "lab-agente"}));
    assert!(known.contains("los trabajos en la nube de este chat ya vuelven solos") && known.contains("menos un proceso con after: leave"), "{known}");
    assert!(refused(json!({"agent": "t-gs1", "minutes": 100_000})).contains("va de 1 a 720"));
    assert!(r.aether.process_indicator().is_none());
    for _ in 0..8 { waits_for(&r, json!({"minutes": 60})); }
    assert!(refused(json!({"minutes": 60})).contains("ya hay 8 esperas en marcha"));
    // Where no turn opens alone there is nothing to wait with.
    let r = rig(&[QUIET], none());
    assert!(r.aether.wait_for(&json!({"agent": "t-gs1"})).unwrap_err().contains("ningún turno se abre solo"));
}

#[test]
fn sending_a_message_does_not_subscribe_the_chat_to_its_answer() {
    let on = AutonomySettings { enabled: true, auto_message: true, ..Default::default() };
    let (r, _console) = chat(&[&msg_call("continúa"), r#"{"say":"Enviado."}"#], on);
    r.aether.say("dile que continúe").unwrap();
    assert!(r.prompts()[1].contains("done: Mensaje enviado.") && !r.prompts()[1].contains("Espero su respuesta"));
    assert!(!r.aether.comes_back() && r.aether.process_indicator().is_none());
}

#[test]
fn a_message_that_reaches_an_agent_is_followed_by_its_answer_when_requested() {
    const AWAITED: &str = "Mensaje enviado. Espero su respuesta (p1) y sigo aquí en cuanto llegue.";
    // With the user's yes, or alone when they allow it: then the model reads it.
    let on = AutonomySettings { enabled: true, auto_message: true, ..Default::default() };
    for settings in [none(), on] {
        let (r, _console) = chat(&[&msg_call("continúa"), r#"{"say":"Listo, se lo dije."}"#], settings);
        let mut reply = r.aether.say("dile que continúe y dime qué contesta").unwrap().reply;
        if settings.auto_message {
            assert!(r.prompts()[1].contains(&format!("message_agent -> done: {AWAITED}")), "{}", r.prompts()[1]);
        } else {
            reply = r.aether.say("sí").unwrap().reply;
            assert!(reply.contains(AWAITED), "{reply}");
        }
        assert!(r.aether.comes_back(), "{reply}");
        answers(&r, "Hecho, sin errores");
        assert!(wait_for(|| r.aether.wake_due()));
        r.aether.wake().unwrap();
        let prompt = r.prompts().pop().unwrap();
        assert!(prompt.contains("dile que continúe") && prompt.contains("  | Hecho, sin errores"), "{prompt}");
    }
    // Without a terminal chat the answer opens no turn, and nothing says it will.
    let r = rig(&[&msg_call("continúa"), QUIET], on);
    r.aether.say("dile que continúe y dime qué contesta").unwrap();
    assert!(r.prompts()[1].contains("done: Mensaje enviado.") && !r.prompts()[1].contains("Espero su respuesta"));
}

/// The turn that runs when the message arrives ends before the agent reads it: what counts is what it does next.
#[test]
fn the_turn_a_message_interrupts_is_not_its_answer() {
    let on = AutonomySettings { enabled: true, auto_message: true, ..Default::default() };
    let (r, _console) = chat(&[&msg_call("continúa"), QUIET], on);
    r.aether.say("dile que continúe y espera su respuesta").unwrap();
    r.store.push(ev(Agent::Claude, "radar-1", Kind::TurnEnd, now_ms(), None, None));
    r.store.push(ev(Agent::Claude, "radar-1", Kind::Prompt, now_ms(), None, None));
    std::thread::sleep(Duration::from_millis(4 * S.active_ms));
    assert!(!r.aether.wake_due());
    answers(&r, "Ahora sí");
    assert!(wait_for(|| r.aether.wake_due()));
}

/// A new agent and its first task, in a chat that is open in its terminal. `asks`: it stands at a question of its own.
fn first_task(asks: bool, request: &str) -> Build2 {
    let mut b = build(vec![], none());
    if asks {
        Arc::get_mut(&mut b.aether).unwrap().task_wait = Duration::from_millis(200);
        *b.host.tail.lock().unwrap() = vec!["Do you trust the files in this folder?".into(), "1. Yes, proceed".into()];
    }
    let _ = b.aether.me.set(Arc::downgrade(&b.aether));
    drop(b.aether.console_events());
    b.aether.bind_conversation("tui");
    *b.aether.settle.lock().unwrap() = S;
    let folder = b.project("blog");
    *b.seq.replies.lock().unwrap() = VecDeque::from([start_call(&folder, "crea el esqueleto"), QUIET.into()]);
    b.aether.say(request).unwrap();
    b.aether.say("sí").unwrap();
    b
}

/// What the conversation keeps of AETHER.
fn kept(b: &Build2) -> Vec<String> { b.aether.history().into_iter().filter(|t| t.role == "aether").map(|t| t.text).collect() }

#[test]
fn delivery_alone_leaves_no_agent_wait_or_five_minute_timer() {
    let b = first_task(false, "crea un Claude que haga el esqueleto");
    assert!(wait_for(|| kept(&b).iter().any(|s| s.starts_with("Ya le pasé la tarea al agente nuevo"))));
    for args in [json!({"minutes": 5}), json!({"agent": "t-n1"}), json!({"agent": "t-n1", "minutes": 5})] {
        assert!(b.aether.wait_for(&args).unwrap_err().contains("seguimiento"));
    }
    assert!(!kept(&b).iter().any(|s| s.contains("Espero su respuesta")));
    assert!(wait_for(|| !b.aether.comes_back()));
    assert!(b.aether.process_indicator().is_none() && !b.aether.wake_due());
}

#[test]
fn a_new_agent_is_waited_for_from_its_first_task_when_requested() {
    let b = first_task(false, "crea un Claude que haga el esqueleto y avísame cuando termine");
    let told = |s: &String| s.starts_with("Ya le pasé la tarea al agente nuevo") && s.ends_with("Espero su respuesta (p1) y sigo aquí en cuanto llegue.");
    assert!(wait_for(|| kept(&b).iter().any(told)), "{:?}", kept(&b));
    assert!(b.aether.comes_back() && !b.aether.wake_due());
    for (kind, text) in [(Kind::Message, Some("El esqueleto está listo")), (Kind::TurnEnd, None)] {
        b.store.push(ev(Agent::Claude, "radar-n1", kind, now_ms(), None, text));
    }
    assert!(wait_for(|| b.aether.wake_due()), "{:?}", kept(&b));
    b.aether.wake().unwrap();
    let prompt = b.seq.prompts.lock().unwrap().last().cloned().unwrap();
    assert!(prompt.contains("crea un Claude que haga el esqueleto") && prompt.contains("  | El esqueleto está listo"), "{prompt}");
}

#[test]
fn a_first_task_that_never_got_there_brings_the_model_back() {
    let b = first_task(true, "crea un Claude que haga el esqueleto");
    assert!(wait_for(|| b.aether.wake_due()), "{:?}", kept(&b));
    assert!(kept(&b).last().unwrap().contains("parece estar preguntándote algo") && b.aether.process_indicator().is_none(), "{:?}", kept(&b));
    b.aether.wake().unwrap();
    assert!(b.seq.prompts.lock().unwrap().last().unwrap().contains("- El agente nuevo parece estar preguntándote algo"));
}

#[test]
fn a_watch_that_rests_promises_nothing_until_its_agent_works_again() {
    let (r, _console) = chat(&[QUIET], none());
    r.aether.say(ASK).unwrap();
    let (rest, engine) = (r.aether.origin().resting(), Arc::downgrade(&r.aether));
    assert!(!r.aether.comes_back());
    let working = rest.awake(&engine);
    assert!(r.aether.comes_back());
    drop(working);
    assert!(!r.aether.comes_back());
    r.aether.stop_all();
    let _late = rest.awake(&engine);
    assert!(!r.aether.comes_back(), "the user stopped what started before");
}
