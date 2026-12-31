//! An answer that says it will come back (`promises.rs`): something must be running that brings it back. Otherwise the turn
//! takes one more step to leave a real wait or take the promise back, and one that insists is corrected by its answer.
use super::ask_user::chat;
use super::*;
use crate::aether::promises::nudge;
use crate::aether::console_queue::Receiver;
use crate::aether::ConsoleMessage;

const ASK: &str = "¿por qué falló el agente?";
const TIMED: &str = "¿por qué falló el agente? Vuelve a revisar en 30 minutos.";
const PROMISE: &str = "El agente sigue trabajando. En cuanto me llegue su error real, te lo paso.";
const LEFT: &str = "Dejé una espera de 30 min.";
const NOTE: &str = "No queda nada en marcha que me haga volver por mi cuenta. Para continuar, escribe un mensaje.";

fn said(console: &Receiver) -> Vec<String> {
    console.try_iter().filter_map(|m| match m {
        ConsoleMessage::Event(e) => match e.event { AetherEvent::Say { text, is_final: true } => Some(text), _ => None },
        _ => None,
    }).collect()
}

fn leaves_a_wait(mcp: &mut Mcp) {
    let (text, failed) = mcp.call("wait_for", json!({"minutes": 30, "then": "pasarle el error"}));
    assert!(!failed && text.contains("a los 30 min (p1)"), "{text}");
}

#[test]
fn asking_for_a_snapshot_does_not_let_a_promise_schedule_a_recheck() {
    let (r, chat) = chat(|turn, mcp| {
        let names = mcp.names();
        assert!(!names.iter().any(|name| name == "wait_for") && names.iter().any(|name| name == "background_status"));
        if turn == 1 {
            assert!(!mcp.call("agent_status", json!({})).1);
            return answer(PROMISE);
        }
        for args in [
            json!({"minutes": 5, "then": "avísame cuando termine"}),
            json!({"agent": "t-gs1", "minutes": 5}),
        ] {
            let (text, failed) = mcp.call("wait_for", args);
            assert!(failed && text.contains("seguimiento"), "{text}");
        }
        answer("No dejé ninguna espera.")
    });
    let _console = r.aether.console_events();
    r.aether.say(ASK).unwrap();
    assert_eq!(chat.turns().len(), 2);
    assert!(!r.aether.comes_back() && r.aether.process_indicator().is_none());
}

#[test]
fn a_promise_nothing_would_keep_takes_one_more_step_that_only_looks_or_waits() {
    let (r, chat) = chat(|turn, mcp| {
        if turn == 1 {
            assert!(!mcp.call("agent_status", json!({})).1);
            return answer(PROMISE);
        }
        let names = mcp.names();
        assert!(["wait_for", "background_status", "session_read"].iter().all(|name| names.iter().any(|n| n == name)), "{names:?}");
        assert!(!names.iter().any(|n| n == "message_agent"), "what it did is done: {names:?}");
        leaves_a_wait(mcp);
        answer(LEFT)
    });
    let console = r.aether.console_events();
    r.aether.say(TIMED).unwrap();
    let turns = chat.turns();
    assert_eq!(turns.len(), 2);
    for part in [PROMISE, &nudge(false), "tool: agent_status -> "] { assert!(turns[1].1.contains(part), "{part}: {}", turns[1].1); }
    // The first one ends with its sources, like any answer that looked something up.
    let said = said(&console);
    assert!(said.len() == 2 && said[0].starts_with(PROMISE) && said[1] == LEFT, "the user has its answer at once, and then what became of the promise: {said:?}");
    assert!(r.aether.comes_back());
}

#[test]
fn a_plan_the_user_still_has_to_choose_promises_nothing_yet() {
    let (r, chat) = chat(|_, mcp| {
        assert!(!mcp.call("offer_options", json!({"options": ["Lanza el agente", "Lo reviso yo"]})).1);
        answer(PROMISE)
    });
    let console = r.aether.console_events();
    r.aether.say(ASK).unwrap();
    assert_eq!(said(&console), [PROMISE]);
    assert_eq!(chat.turns().len(), 1);
}

#[test]
fn a_promise_something_will_keep_is_left_alone() {
    let (r, chat) = chat(|_, mcp| { leaves_a_wait(mcp); answer(PROMISE) });
    let console = r.aether.console_events();
    r.aether.say(TIMED).unwrap();
    assert_eq!(said(&console), [PROMISE]);
    assert_eq!(chat.turns().len(), 1);
    // The next turn waits for the same thing.
    assert!(r.aether.world().contains("## Waits (running now)"));
}

#[test]
fn a_model_that_insists_is_corrected_by_its_own_answer() {
    let (r, chat) = chat(|_, _| answer(PROMISE));
    let console = r.aether.console_events();
    r.aether.say(ASK).unwrap();
    assert_eq!(said(&console), [PROMISE.to_owned(), format!("{PROMISE}\n\n{NOTE}")]);
    assert_eq!(chat.turns().len(), 2, "it is asked once");
}

/// The engine may fail right then. The answer stands, and the user still reads whether something will come of it.
#[test]
fn a_step_that_fails_leaves_no_promise_uncorrected() {
    for waits in [false, true] {
        let (r, _) = chat(move |turn, mcp| {
            if turn == 1 { return answer(PROMISE); }
            if waits { leaves_a_wait(mcp); }
            Err(AssistantError::new("provider", "sin conexión"))
        });
        let console = r.aether.console_events();
        let reply = r.aether.say(if waits { TIMED } else { ASK }).unwrap().reply;
        let expected = if waits { vec![PROMISE] } else { vec![PROMISE, NOTE] };
        assert_eq!((said(&console), reply), (expected.iter().map(|text| text.to_string()).collect(), expected.join("\n\n")), "waits: {waits}");
    }
}

#[test]
fn where_no_turn_opens_alone_the_answer_says_so_at_once() {
    let (r, chat) = chat(|_, mcp| {
        let names = mcp.names();
        assert!(!names.iter().any(|n| n == "wait_for") && names.iter().any(|n| n == "background_status"), "{names:?}");
        let (text, failed) = mcp.call("wait_for", json!({"minutes": 30}));
        assert!(failed && text.contains("ningún turno se abre solo"), "{text}");
        answer(PROMISE)
    });
    assert_eq!(r.aether.say(ASK).unwrap().reply, format!("{PROMISE}\n\n{NOTE}"));
    assert_eq!(chat.turns().len(), 1);
}

#[test]
fn an_answer_that_promises_nothing_is_the_end_of_the_turn() {
    let (r, chat) = chat(|_, _| answer("Falló porque el chat 12 no tiene fecha. ¿Lo corrijo?"));
    let console = r.aether.console_events();
    r.aether.say(ASK).unwrap();
    assert_eq!(said(&console), ["Falló porque el chat 12 no tiene fecha. ¿Lo corrijo?"]);
    assert_eq!(chat.turns().len(), 1);
}

/// What follows a promise takes nothing from it: a courtesy, or a question about something else.
#[test]
fn a_promise_takes_the_step_whatever_the_answer_closes_with() {
    for first in [
        "El agente sigue trabajando. Te aviso cuando termine. Avísame si necesitas algo.",
        "I'll let you know when it finishes. Let me know if you have any questions.",
        "Te aviso cuando termine. ¿Quieres que revise la otra rama?",
        "The agent is still running. I'll let you know when it finishes. Want me to check on it?",
    ] {
        let (r, chat) = chat(move |turn, mcp| {
            if turn == 1 { return answer(first); }
            leaves_a_wait(mcp);
            answer(LEFT)
        });
        let console = r.aether.console_events();
        r.aether.say(TIMED).unwrap();
        assert_eq!((said(&console), chat.turns().len()), (vec![first.to_owned(), LEFT.to_owned()], 2));
        assert!(r.aether.comes_back(), "{first}");
    }
}

#[test]
fn advice_takes_no_step_and_gets_no_note() {
    for first in [
        "Ejecuta `npm install` otra vez. Si vuelve a fallar, te paso los pasos para limpiar la caché.",
        "Run `npm install` again. If it fails again, I'll tell you what to check next.",
        "Ejecuta `npm install`. Cuando acabe, seguimos con la base de datos.",
    ] {
        let (r, chat) = chat(move |_, _| answer(first));
        let console = r.aether.console_events();
        r.aether.say(ASK).unwrap();
        assert_eq!((said(&console), chat.turns().len()), (vec![first.to_owned()], 1));
    }
}

/// An engine that shows its answer while it writes it.
struct Writes { answers: Mutex<std::collections::VecDeque<&'static str>>, turns: AtomicUsize }
impl NativeRunner for Writes {
    fn run_native(&self, req: &NativeRequest<'_>, _: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        let _tools = Mcp::open(&req.mcp_config).names();
        self.turns.fetch_add(1, Ordering::SeqCst);
        let text = self.answers.lock().unwrap().pop_front().unwrap();
        on_text(text);
        answer(text)
    }
}

/// It may have been a plan that waits for their yes. The model knows, and an answer that needed nothing more stays as it is.
#[test]
fn a_step_with_nothing_to_add_leaves_no_trace() {
    const PLAN: &str = "Lo lanzo en la VM y te aviso cuando termine. ¿Quieres que use el perfil de pruebas?";
    for (first, shown) in [(PLAN, vec![PLAN]), (PROMISE, vec![PROMISE, NOTE])] {
        for nothing in ["OK", "ok.", "**OK**\n"] {
            let engine = Arc::new(Writes { answers: Mutex::new(std::collections::VecDeque::from([first, nothing])), turns: AtomicUsize::new(0) });
            let r = chat_retry_rig(engine.clone());
            let console = r.aether.console_events();
            let reply = r.aether.say(ASK).unwrap().reply;
            assert_eq!((engine.turns.load(Ordering::SeqCst), reply), (2, shown.join("\n\n")));
            let (mut written, mut says) = (String::new(), Vec::new());
            for message in console.try_iter() {
                let ConsoleMessage::Event(told) = message else { continue };
                match told.event {
                    AetherEvent::SayDelta { text } => written.push_str(&text),
                    AetherEvent::Say { text, .. } => says.push(text),
                    _ => {}
                }
            }
            assert_eq!((written.as_str(), says), (first, shown.iter().map(|text| text.to_string()).collect()), "{nothing}");
            let kept: Vec<_> = r.aether.history().into_iter().filter(|turn| turn.role == "aether").map(|turn| turn.text).collect();
            assert_eq!(kept, shown, "{nothing}");
        }
    }
}

/// If it falls, a turn does open, and neither the step nor the answer says otherwise.
#[test]
fn with_a_server_up_the_step_and_the_answer_say_what_would_bring_it_back() {
    const ABOUT_IT: &str = "La rama carrito ya responde en localhost:5173. Te aviso si se detiene.";
    const ONLY_IT: &str = "Solo vuelvo por mi cuenta si se detiene el servidor que dejé en marcha. Para lo demás, escribe un mensaje.";
    for (first, turns) in [(ABOUT_IT, 1), (PROMISE, 2)] {
        let (r, chat) = chat(move |_, _| answer(first));
        let console = r.aether.console_events();
        let _server = r.aether.origin().up(&Arc::downgrade(&r.aether));
        r.aether.say(ASK).unwrap();
        let asked = chat.turns();
        assert_eq!(asked.len(), turns, "{first}");
        if turns == 1 { assert_eq!(said(&console), [ABOUT_IT]); continue; }
        assert!(asked[1].1.contains("the server you left running") && !asked[1].1.contains("nothing is running"), "{}", asked[1].1);
        assert_eq!(said(&console), [PROMISE.to_owned(), format!("{PROMISE}\n\n{ONLY_IT}")]);
    }
}

#[test]
fn read_only_host_can_wait_too() {
    let (r, _) = chat(|_, mcp| {
        let names = mcp.names();
        assert!(!names.iter().any(|n| n == "message_agent"), "{names:?}");
        leaves_a_wait(mcp);
        answer(PROMISE)
    });
    let console = r.aether.console_events();
    r.aether.restrict_fixture(true);
    r.aether.say(TIMED).unwrap();
    assert_eq!(said(&console).last().map(String::as_str), Some(PROMISE));
}
