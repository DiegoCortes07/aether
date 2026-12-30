//! An answer that says it will come back (`promises.rs`): something must be running that brings it back. Otherwise the turn
//! takes one more step to leave a real wait or take the promise back, and one that insists is corrected by its answer.
use super::ask_user::chat;
use super::*;
use crate::aether::promises::{NOTE, NUDGE};
use crate::aether::console_queue::Receiver;
use crate::aether::ConsoleMessage;

const ASK: &str = "¿por qué falló el agente?";
const PROMISE: &str = "El agente sigue trabajando. En cuanto me llegue su error real, te lo paso.";
const LEFT: &str = "Dejé una espera de 30 min.";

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
    r.aether.say(ASK).unwrap();
    let turns = chat.turns();
    assert_eq!(turns.len(), 2);
    for part in [PROMISE, NUDGE, "tool: agent_status -> "] { assert!(turns[1].1.contains(part), "{part}: {}", turns[1].1); }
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
    r.aether.say(ASK).unwrap();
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
        let reply = r.aether.say(ASK).unwrap().reply;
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

#[test]
fn plan_mode_can_wait_too() {
    let (r, _) = chat(|_, mcp| {
        let names = mcp.names();
        assert!(!names.iter().any(|n| n == "message_agent"), "{names:?}");
        leaves_a_wait(mcp);
        answer(PROMISE)
    });
    let console = r.aether.console_events();
    r.aether.plan.store(true, Ordering::SeqCst);
    r.aether.say(ASK).unwrap();
    assert_eq!(said(&console).last().map(String::as_str), Some(PROMISE));
}
