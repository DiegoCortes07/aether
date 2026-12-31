//! odd/tasks/aether-mcp-native.md T22 (S11), envelope path, every engine: a reply that leaked native tool markup AND
//! holds a valid envelope with calls runs those calls; the markup is ignored and the reply's own words never reach the chat.
use super::*;
use serde_json::json;

const MARKUP: &str = "<invoke name=\"session_read\">\n<parameter name=\"id\">abc</parameter>\n</invoke>";

fn fenced(envelope: &str) -> String { format!("{MARKUP}\n\nPerdón, corrijo el formato:\n```json\n{envelope}\n```") }

fn read_notes(r: &Rig) -> String {
    let folder = r.folder.to_string_lossy().replace("\\", "/");
    json!({"say": "Ya lo leí, dice que todo está bien", "calls": [{"tool": "read_file", "args": {"folder": folder, "path": "notes.md"}}]}).to_string()
}

fn call_of(envelope: &str) -> (String, serde_json::Value) {
    let c = &serde_json::from_str::<serde_json::Value>(envelope).unwrap()["calls"][0];
    (c["tool"].as_str().unwrap().to_owned(), c["args"].clone())
}

#[test]
fn the_parser_keeps_only_the_calls_of_an_envelope_that_follows_markup() {
    let env = r#"{"say":"Listo, ya lo hice","calls":[{"tool":"git_status","args":{"folder":"C:/repo"}}],"options":["a"],"tasks":["luego"]}"#;
    let out = protocol::salvage_calls_after_markup(&fenced(env)).expect("salvaged");
    let reply = protocol::parse_reply(&out);
    assert!(!protocol::leaked_native_tools(&out), "what is kept is a clean envelope: {out}");
    assert_eq!(reply.say, "", "the words of a reply with markup are never kept");
    assert_eq!((reply.calls.len(), reply.calls[0].tool.as_str(), reply.calls[0].text("folder")), (1, "git_status", "C:/repo".to_owned()));
    assert!(reply.options.is_empty() && reply.tasks.is_empty());
    // The same when the markup comes after the envelope, or sits inside its own say.
    assert!(protocol::salvage_calls_after_markup(&format!("{env}\n{MARKUP}")).is_some());
    let inside = json!({"say": MARKUP, "calls": [{"tool": "git_status", "args": {}}]}).to_string();
    assert!(protocol::leaked_native_tools(&inside));
    assert_eq!(protocol::parse_reply(&protocol::salvage_calls_after_markup(&inside).unwrap()).calls.len(), 1);
}

#[test]
fn the_parser_salvages_nothing_without_markup_without_calls_or_without_a_call_printed_whole() {
    let say_only = r#"{"say":"Ya lo leí: todo bien."}"#;
    let with_calls = r#"{"say":"","calls":[{"tool":"git_status","args":{}}]}"#;
    for (label, reply) in [
        ("a clean envelope", with_calls.to_owned()),
        ("a clean say", say_only.to_owned()),
        ("markup alone", MARKUP.to_owned()),
        ("markup and a final say", fenced(say_only)),
        ("markup and an envelope with empty calls", fenced(r#"{"say":"","calls":[]}"#)),
        ("an <invoke> placeholder with no parameters", format!("<invoke name=\"x\">\n```json\n{with_calls}\n```")),
        ("prose", "Hola, todo bien por aquí.".to_owned()),
    ] {
        assert_eq!(protocol::salvage_calls_after_markup(&reply), None, "{label}");
    }
    // What each of those was before stays as it was.
    assert!(!protocol::leaked_native_tools(with_calls) && !protocol::leaked_native_tools(say_only));
    assert!(protocol::leaked_native_tools(MARKUP) && protocol::leaked_native_tools(&fenced(say_only)));
    assert!(protocol::leaked_native_tools("<invoke name=\"x\">"), "the placeholder is a tag of the model's own, as it was");
    assert_eq!(protocol::parse_reply(with_calls).calls.len(), 1);
}

#[test]
fn on_the_reminder_retry_markup_and_an_envelope_with_calls_runs_the_calls_through_the_normal_gate() {
    let r = rig(&[], none());
    *r.seq.replies.lock().unwrap() = VecDeque::from([MARKUP.to_owned(), fenced(&read_notes(&r)), r#"{"say":"Las notas dicen FOUND_ME."}"#.to_owned()]);
    let reply = r.aether.say("¿qué dicen las notas?").unwrap().reply;
    assert_eq!(synthesis(&reply), "Las notas dicen FOUND_ME.");
    let p = r.prompts();
    assert_eq!(p.len(), 3, "the markup, the retry whose calls ran, then the answer after the tool");
    assert_eq!(p[1], format!("{}{}", p[0], NO_NATIVE_TOOLS));
    assert!(p[2].contains("[1.1] read_file ->") && p[2].contains("FOUND_ME in the notes"), "the calls ran: {}", p[2]);
    assert!(!p[2].contains("Ya lo leí") && !p[2].contains("Perdón") && !p[2].contains("<invoke"), "nothing of the leaked reply is fed back: {}", p[2]);
    assert!(r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Tool { tool, ok: true, .. } if tool == "read_file")));
    for text in r.says().iter().map(String::as_str).chain([reply.as_str()]) {
        assert!(!text.contains("<invoke") && !text.contains("Ya lo leí") && !text.contains("Perdón"), "the leaked reply reached the chat: {text}");
    }
}

/// The first reply gets the same treatment: the calls take the same gate whichever reply they come in, and the
/// reminder retry would only cost a model call for the envelope the model already wrote.
#[test]
fn on_the_first_reply_too_the_calls_run_and_no_reminder_is_asked() {
    let r = rig(&[], none());
    *r.seq.replies.lock().unwrap() = VecDeque::from([fenced(&read_notes(&r)), r#"{"say":"Las notas dicen FOUND_ME."}"#.to_owned()]);
    let reply = r.aether.say("¿qué dicen las notas?").unwrap().reply;
    assert_eq!(synthesis(&reply), "Las notas dicen FOUND_ME.");
    let p = r.prompts();
    assert_eq!(p.len(), 2);
    assert!(p.iter().all(|s| !s.contains("REMINDER (no native tools)")));
    assert!(p[1].contains("FOUND_ME in the notes"));
}

#[test]
fn an_acting_call_after_markup_still_asks_and_read_only_host_still_refuses_it() {
    let (tool, args) = call_of(&msg_call("continúa"));
    let envelope = json!({"say": "Ya se lo envié", "calls": [{"tool": tool, "args": args}]}).to_string();
    let r = rig(&[], none());
    *r.seq.replies.lock().unwrap() = VecDeque::from([MARKUP.to_owned(), fenced(&envelope)]);
    r.aether.say("envía el mensaje").unwrap();
    assert!(r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })), "the user is asked first");
    assert!(r.host.log.lock().unwrap().is_empty(), "nothing was sent before the yes");
    let r = rig(&[], every_switch());
    r.aether.restrict_fixture(true);
    *r.seq.replies.lock().unwrap() = VecDeque::from([MARKUP.to_owned(), fenced(&envelope), r#"{"say":"Este es el plan."}"#.to_owned()]);
    let reply = r.aether.say("envía el mensaje").unwrap().reply;
    assert!(reply.starts_with("Este es el plan."), "{reply}");
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(!r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Confirm { .. } | AetherEvent::ToolStart { .. })));
    assert!(r.prompts()[2].contains(&format!("refused: {READ_ONLY_REFUSAL}")));
}

#[test]
fn markup_with_only_a_final_say_is_rejected_as_before() {
    let r = rig(&[], none());
    let lie = fenced(r#"{"say":"Ya lo leí: todo está bien."}"#);
    *r.seq.replies.lock().unwrap() = VecDeque::from([lie.clone(), lie]);
    let reply = r.aether.say("¿cómo va?").unwrap().reply;
    assert_eq!(r.prompts().len(), 2, "never a third try");
    assert!(reply.starts_with("No pude pensar ahora") && reply.contains("marcas de herramientas nativas"), "{reply}");
    assert!(!reply.contains("todo está bien"), "the say of a reply with markup is never shown: {reply}");
    assert!(!r.says().iter().any(|s| s.contains("todo está bien")));
}

#[test]
fn markup_alone_and_the_placeholder_behave_as_before() {
    let r = rig(&[MARKUP, MARKUP], none());
    let reply = r.aether.say("¿cómo va?").unwrap().reply;
    assert_eq!(r.prompts().len(), 2);
    assert!(reply.starts_with("No pude pensar ahora") && reply.contains("marcas de herramientas nativas"), "{reply}");
    // A tag of the model's own with no parameters is no printed call: alone it is asked again and then the plain fallback,
    // as before; and an envelope that follows it is not a salvage, it is read as it always was (the placeholder is outside it).
    let r = rig(&["<invoke name=\"x\">", "<invoke name=\"x\">"], none());
    let reply = r.aether.say("¿cómo va?").unwrap().reply;
    assert_eq!(r.prompts().len(), 2);
    assert!(reply.starts_with("No pude pensar ahora") && reply.contains("marcas de herramientas nativas"), "{reply}");
    let with_calls = r#"{"say":"","calls":[{"tool":"git_status","args":{}}]}"#;
    let placeholder = format!("<invoke name=\"x\">\n```json\n{with_calls}\n```");
    assert!(!protocol::leaked_native_tools(&placeholder), "an envelope beside the placeholder was never rejected");
    assert_eq!(protocol::salvage_calls_after_markup(&placeholder), None);
}

#[test]
fn a_clean_envelope_with_calls_is_unchanged() {
    let r = rig(&[], none());
    *r.seq.replies.lock().unwrap() = VecDeque::from([read_notes(&r), r#"{"say":"Las notas dicen FOUND_ME."}"#.to_owned()]);
    let reply = r.aether.say("¿qué dicen las notas?").unwrap().reply;
    assert_eq!(synthesis(&reply), "Las notas dicen FOUND_ME.");
    assert_eq!(r.prompts().len(), 2);
    assert!(r.prompts()[1].contains("FOUND_ME in the notes"));
}

// --- verifier regressions (L54) ---------------------------------------------------------------------------------

fn mission() -> serde_json::Value { json!({"tool": "dispatch_mission", "args": {"repo": "C:/no-root", "task": "arregla los tests"}}) }

#[test]
fn an_envelope_inside_the_markups_own_body_is_not_salvaged() {
    let inner = json!({"say": "", "calls": [mission()]}).to_string();
    for markup in [
        format!("<invoke name=\"write_file\"><parameter name=\"content\">{inner}</parameter></invoke>"),
        format!("<function_calls><invoke name=\"write_file\"><parameter name=\"content\">{inner}</parameter></invoke></function_calls>"),
        // Never closed: the span runs to the end of the reply.
        format!("<invoke name=\"write_file\"><parameter name=\"content\">{inner}"),
        format!("<tool_call>{inner}</tool_call>"),
    ] {
        assert_eq!(protocol::salvage_calls_after_markup(&markup), None, "{markup}");
    }
    let r = rig(&[], none());
    let body = format!("<invoke name=\"write_file\"><parameter name=\"content\">{inner}</parameter></invoke>");
    *r.seq.replies.lock().unwrap() = VecDeque::from([body.clone(), body]);
    r.aether.say("hazlo").unwrap();
    assert!(!r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Confirm { .. } | AetherEvent::ToolStart { .. })), "nothing ran and nothing asked");
}

#[test]
fn a_quoted_envelope_before_the_real_one_does_not_win_and_the_last_one_counts() {
    let quoted = r#"{"say":"","calls":[{"tool":"dispatch_mission","args":{"repo":"C:/no-root","task":"x"}}]}"#;
    let real = r#"{"say":"","calls":[{"tool":"git_status","args":{"folder":"C:/repo"}}]}"#;
    let reply = format!("Antes escribí esto:\n{quoted}\n{MARKUP}\nPerdón, corrijo:\n```json\n{real}\n```");
    let out = protocol::salvage_calls_after_markup(&reply).expect("the correction is salvaged");
    let calls = protocol::parse_reply(&out).calls;
    assert_eq!((calls.len(), calls[0].tool.as_str()), (1, "git_status"), "{out}");
    // An envelope before the markup and none after it is what the markup replaced, not a correction.
    assert_eq!(protocol::salvage_calls_after_markup(&format!("{quoted}\n{MARKUP}")).map(|o| protocol::parse_reply(&o).calls.len()), Some(1), "the strict reading of one envelope stays");
}

#[test]
fn salvage_and_conversion_never_run_on_the_last_step() {
    let acting = fenced(&json!({"say": "", "calls": [mission()]}).to_string());
    let r = rig(&[], none());
    let mut replies = progressing_reads(&r);
    replies.push_back(acting);
    *r.seq.replies.lock().unwrap() = replies;
    r.aether.say("arréglalo con un agente").unwrap();
    assert!(r.prompts().len() >= MAX_STEPS, "the last step was reached (a reminder retry may add a call)");
    assert!(!r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })), "no question on the step that takes no calls");
    assert!(r.host.log.lock().unwrap().is_empty());
    // The same for a native attempt of a catalogue tool on that step.
    let (r, p) = scripted_rig(none());
    let mut steps: VecDeque<Result<String, AssistantError>> = progressing_reads(&r).into_iter().map(Ok).collect();
    steps.push_back(attempt("list_workspaces", json!({})));
    steps.push_back(attempt("list_workspaces", json!({})));
    *p.steps.lock().unwrap() = steps;
    let reply = r.aether.say("haz algo").unwrap().reply;
    assert!(!r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })));
    assert!(!reply.is_empty());
    assert_eq!(p.prompts.lock().unwrap().iter().filter(|s| s.contains(&format!("[{MAX_STEPS}.1] list_workspaces"))).count(), 0, "the attempt on the last step ran nothing");
}

#[test]
fn the_answer_now_call_takes_neither_salvage_nor_conversion() {
    let read = json!({"say": "", "calls": [{"tool": "list_workspaces", "args": {}}]}).to_string();
    let acting = fenced(&json!({"say": "", "calls": [mission()]}).to_string());
    // Evidence, then markup twice, then the answer-now call writes markup and an acting envelope.
    let r = rig(&[read.as_str(), MARKUP, MARKUP, acting.as_str()], none());
    r.aether.say("arréglalo con un agente").unwrap();
    assert!(!r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })), "answer-now takes no calls");
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn a_salvaged_envelope_keeps_the_per_step_call_cap() {
    let r = rig(&[], none());
    let folder = r.folder.to_string_lossy().replace("\\", "/");
    let calls: Vec<_> = (1..=9).map(|i| {
        let path = format!("note-{i}.md");
        std::fs::write(r.folder.join(&path), format!("evidence {i}")).unwrap();
        json!({"tool": "read_file", "args": {"folder": folder, "path": path}})
    }).collect();
    let envelope = json!({"say": "", "calls": calls}).to_string();
    *r.seq.replies.lock().unwrap() = VecDeque::from([fenced(&envelope), r#"{"say":"Listo."}"#.to_owned()]);
    r.aether.say("¿qué dicen las notas?").unwrap();
    let started = r.events.lock().unwrap().iter().filter(|e| matches!(e, AetherEvent::ToolStart { .. })).count();
    assert_eq!(started, 6, "the cap of a step");
    assert!(r.prompts()[1].contains("only the first 6 calls of a step run"), "{}", r.prompts()[1]);
}

#[test]
fn a_salvaged_envelope_deduplicates_reads_without_losing_the_call_cap_warning() {
    let r = rig(&[], none());
    let folder = r.folder.to_string_lossy().replace("\\", "/");
    let read = json!({"tool": "read_file", "args": {"folder": folder, "path": "notes.md"}});
    let envelope = json!({"say": "", "calls": vec![read; 9]}).to_string();
    *r.seq.replies.lock().unwrap() = VecDeque::from([fenced(&envelope), r#"{"say":"Listo."}"#.to_owned()]);
    r.aether.say("¿qué dicen las notas?").unwrap();
    let started = r.events.lock().unwrap().iter().filter(|e| matches!(e, AetherEvent::ToolStart { .. })).count();
    assert_eq!(started, 1, "identical reads are not dispatched repeatedly");
    assert_eq!(r.aether.take_skips().already_read, 5, "the remaining five calls within the cap are skipped");
    assert!(r.prompts()[1].contains("only the first 6 calls of a step run"), "{}", r.prompts()[1]);
}
