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

#[test]
fn five_mib_final_answers_are_recovered_and_cut_after_the_real_close() {
    let text = "x".repeat(5 * 1024 * 1024);
    for profile in ["codex", "claude", "agy", "gentle-shell", "opencode"] {
        let events = match profile {
            "codex" => vec![
                json!({"type":"item.completed","item":{"type":"agent_message","text":text}}),
                json!({"type":"turn.completed"}),
            ],
            "claude" => vec![json!({"type":"result","subtype":"success","is_error":false,"result":text})],
            "agy" => vec![json!({"event":"result","result":{"response":text,"status":"SUCCESS"}})],
            "gentle-shell" => vec![
                json!({"type":"message_end","message":{"role":"assistant","stopReason":"stop",
                    "content":[{"type":"text","text":text}]}}),
                json!({"type":"agent_settled","aborted":false}),
            ],
            "opencode" => vec![
                json!({"type":"text","part":{"type":"text","text":text}}),
                json!({"type":"step_finish","part":{"reason":"stop"}}),
            ],
            _ => unreachable!(),
        };
        let (reply, failed) = answer(profile, &events).expect("missing final message");
        assert!(!failed && reply == text, "{profile}");
        assert_eq!(plain(&reply), ("x".repeat(MAX_CHARS), true));
        if profile == "codex" {
            assert_eq!(answer(profile, &events[..1]).map(|(s, _)| s.len()), Some(text.len()));
        }
    }
}

#[test]
fn an_unretainable_final_record_overrides_older_answers_and_close_events() {
    let bytes = log(&[
        json!({"type":"item.completed","item":{"type":"agent_message","text":"old answer"}}),
        json!({"type":"turn.completed"}),
        json!({"type":"aether.capture_error","reason":"provider_record_unretainable"}),
    ]);
    assert_eq!(last_words("codex", &bytes), Some(("No se pudo conservar un registro final del agente; no se puede confirmar su respuesta.".into(), true)));
}

#[test]
fn failed_answer_retains_redacted_stderr_alongside_provider_error_and_marks_auth_kind() {
    use crate::agent::tests::{Fixture, RUN};
    use std::{fs, os::unix::fs::PermissionsExt};

    let f = Fixture::new("answer-auth-stderr");
    let (digest, start) = f.prepare();
    let mut status = f.seed_running(&start);
    let dir = f.0.run_dir(RUN, 1);
    let write_priv = |name: &str, body: &str| {
        let path = dir.join(name);
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    };
    write_priv(
        "agent.log",
        "{\"type\":\"turn.failed\",\"error\":{\"message\":\"authentication failed or timed out\"}}\n",
    );
    let secret = "ya29.a0AbCdEf0123456789AbCdEf0123456789";
    write_priv(
        crate::agent::ERRORS,
        &format!("oauth refresh failed: invalid_grant Bearer {secret}\n"),
    );
    status.state = "ended".into();
    status.reason = Some("agent_failed".into());
    status.exit_code = Some(1);
    crate::agent::state::write_status(&dir, &status).unwrap();

    let reply = read(&f.0, RUN, 1, 1, &digest).unwrap();
    assert_eq!(reply["text"], "authentication failed or timed out");
    assert_eq!(reply["failed"], true);
    assert_eq!(reply["error_kind"], "auth");
    let stderr = reply["stderr"].as_str().unwrap();
    assert!(stderr.contains("invalid_grant"), "{stderr}");
    assert!(!stderr.contains(secret), "{stderr}");
    assert!(stderr.contains("[redacted]"), "{stderr}");
    assert_eq!(reply["stderr_cut"], false);
    assert!(reply.get("signal").is_none());
}
