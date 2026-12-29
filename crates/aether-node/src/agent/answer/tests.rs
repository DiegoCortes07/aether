use super::*;

fn log(events: &[Value]) -> Vec<u8> { events.iter().flat_map(|event| format!("{event}\n").into_bytes()).collect() }

fn answer(profile: &str, events: &[Value]) -> Option<(String, bool)> { last_words(profile, &log(events)) }

#[test]
fn the_last_message_of_each_agent_is_its_answer() {
    let say = |text: &str| Some((text.to_owned(), false));
    assert_eq!(answer("codex", &[
        json!({"type":"item.completed","item":{"type":"agent_message","text":"First I look"}}),
        json!({"type":"item.completed","item":{"type":"command_execution","aggregated_output":"no"}}),
        json!({"type":"item.completed","item":{"type":"agent_message","text":"Done"}}),
        json!({"type":"item.completed","item":{"type":"file_change","text":"no"}}),
        json!({"type":"turn.completed","usage":{}}),
    ]), say("Done"));
    assert_eq!(answer("claude", &[
        json!({"type":"assistant","message":{"content":[{"type":"text","text":"Working"}]}}),
        json!({"type":"result","subtype":"success","is_error":false,"result":"Done"}),
    ]), say("Done"));
    assert_eq!(answer("agy", &[
        json!({"event":"assistant","message":"Working"}),
        json!({"event":"result","result":{"status":"SUCCESS","response":"Done"}}),
    ]), say("Done"));
    assert_eq!(answer("gentle-shell", &[
        json!({"type":"message_end","message":{"role":"assistant","stopReason":"toolUse","content":[{"type":"text","text":"Working"}]}}),
        json!({"type":"message_end","message":{"role":"assistant","stopReason":"stop","content":[
            {"type":"thinking","thinking":"no"}, {"type":"text","text":"Done"}, {"type":"text","text":"now"}]}}),
        json!({"type":"message_end","message":{"role":"toolResult","content":[{"type":"text","text":"no"}]}}),
        json!({"type":"agent_settled","aborted":false}),
    ]), say("Done\nnow"));
    assert_eq!(answer("opencode", &[
        json!({"type":"text","part":{"type":"text","text":"Done "}}),
        json!({"type":"tool_use","part":{"type":"tool","tool":"bash","state":{"status":"completed"}}}),
        json!({"type":"step_finish","part":{"type":"step-finish","reason":"tool-calls"}}),
        json!({"type":"text","part":{"type":"text","text":"now"}}),
        json!({"type":"step_finish","part":{"type":"step-finish","reason":"stop"}}),
    ]), say("Done now"));
    for profile in ["codex", "claude", "agy", "gentle-shell"] { assert_eq!(answer(profile, &[]), None, "{profile}"); }
}

#[test]
fn an_error_of_the_provider_is_not_shown_as_an_answer() {
    let fail = |text: &str| Some((text.to_owned(), true));
    let earlier = json!({"type":"item.completed","item":{"type":"agent_message","text":"All good"}});
    assert_eq!(answer("codex", &[earlier, json!({"type":"turn.failed","error":{"message":"Usage limit reached"}})]), fail("Usage limit reached"));
    assert_eq!(answer("claude", &[json!({"type":"result","subtype":"success","is_error":true,"result":"API Error: 401"})]), fail("API Error: 401"));
    assert_eq!(answer("claude", &[json!({"type":"result","subtype":"error_max_turns","is_error":true})]), fail("error_max_turns"));
    assert_eq!(answer("agy", &[json!({"event":"result","result":{"status":"ERROR","error":"RESOURCE_EXHAUSTED"}})]), fail("RESOURCE_EXHAUSTED"));
    assert_eq!(answer("gentle-shell", &[
        json!({"type":"message_end","message":{"role":"assistant","stopReason":"error","errorMessage":"429","content":[]}}),
        json!({"type":"agent_settled","aborted":false}),
    ]), fail("429"));
    assert_eq!(answer("opencode", &[
        json!({"type":"text","part":{"type":"text","text":"partial"}}),
        json!({"type":"error","error":{"type":"provider.quota","message":"Usage limit reached"}}),
    ]), fail("Usage limit reached"));
    assert_eq!(answer("opencode", &[json!({"type":"text","part":{"type":"text","text":"partial"}})]), None,
        "text without the terminal stop is not a complete answer");
}

#[test]
fn the_text_is_cut_and_loses_its_control_characters() {
    assert_eq!(plain("  one\u{1b}[31m\r\ntwo\u{0}  "), ("one\ntwo".into(), false));
    let (text, cut) = plain(&"ñ".repeat(MAX_CHARS + 1));
    assert_eq!((text.chars().count(), cut), (MAX_CHARS, true));
    assert!(!plain(&"ñ".repeat(MAX_CHARS)).1);
}
