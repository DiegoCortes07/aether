//! odd/tasks/aether-mcp-native.md T16 (S15), envelope path: the per-session page brake and the steps-left note.
use super::*;
use serde_json::json;

const ID: &str = "brake-main";
const OTHER: &str = "brake-other";

fn session(r: &Rig, id: &str, entries: usize) {
    let text: String = (0..entries).map(|k| format!("{}\n", json!({
        "type": "user", "timestamp": format!("2026-11-24T02:{k:02}:00.000Z"), "cwd": "C:/work/App",
        "message": {"role": "user", "content": format!("MARK-{k} palabra")},
    }))).collect();
    let dir = r.folder.join("native-claude").join("project");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{id}.jsonl")), text).unwrap();
}

/// The subagent file Claude keeps under its parent session.
fn subagent(r: &Rig, id: &str, actor: &str, entries: usize) {
    let text: String = (0..entries).map(|k| format!("{}\n", json!({
        "type": "user", "timestamp": format!("2026-11-24T03:{k:02}:00.000Z"), "cwd": "C:/work/App",
        "message": {"role": "user", "content": format!("SUB-{k} palabra")},
    }))).collect();
    let dir = r.folder.join("native-claude").join("project").join(id).join("subagents");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("agent-{actor}.jsonl")), text).unwrap();
}

fn step(args: serde_json::Value) -> String {
    json!({"say": "Leo.", "calls": [{"tool": "session_read", "args": args}]}).to_string()
}
/// A targeted read: the entry `k` an index row points to.
fn entry(id: &str, k: usize) -> String { step(json!({"source": "claude", "sessionId": id, "view": "text", "at": k})) }
fn loose(id: &str, k: usize) -> String { step(json!({"source": "claude", "sessionId": id, "view": "text", "fromTs": format!("2026-11-24T00:{k:02}:00Z")})) }
const END: &str = r#"{"say":"Respuesta."}"#;

/// Runs a turn whose model replies are `replies` and returns the results block of the last prompt.
fn results_of(r: &Rig, replies: Vec<String>) -> String {
    r.on_the_claude_code_engine();
    *r.seq.replies.lock().unwrap() = replies.into_iter().collect();
    r.aether.say("lee esa sesión").unwrap();
    let last = r.prompts().last().unwrap().clone();
    last[last.rfind("<tool_results>\n").unwrap()..last.rfind("</tool_results>").unwrap()].to_owned()
}

fn skip_sentence(id: &str) -> String {
    format!("session_read -> not run: the page limit of session {id} was reached this turn (3 loose pages or 8 entries read with \"at\"); use \"view\":\"index\" with \"kinds\", or \"query\", or answer with what you have.")
}

#[test]
fn the_fourth_plain_page_of_one_session_is_not_run_but_its_index_and_its_search_are() {
    let r = rig(&[END], none());
    session(&r, ID, 8);
    let results = results_of(&r, vec![
        loose(ID, 0), loose(ID, 1), loose(ID, 2), loose(ID, 3),
        step(json!({"source": "claude", "sessionId": ID, "view": "index"})),
        step(json!({"source": "claude", "sessionId": ID, "query": "MARK-5"})),
        END.to_owned(),
    ]);
    for k in 0..3 { assert!(results.contains(&format!("MARK-{k} ")), "page {k} ran: {results}"); }
    assert!(!results.contains("[4.1] session_read -> {"), "the fourth page did not run");
    assert!(results.contains(&format!("[4.1] {}", skip_sentence(ID))), "{results}");
    let after = &results[results.find("[5.1]").expect("the step after the skip still took calls")..];
    assert!(after.contains("[6.1] session_read -> ") && after.contains("MARK-5"), "the search ran: {after}");
    assert!(!after.contains("not run"), "the index and the search are never counted: {after}");
}

#[test]
fn another_session_is_counted_on_its_own_and_a_repeated_page_is_not_a_page() {
    let r = rig(&[END], none());
    session(&r, ID, 8);
    session(&r, OTHER, 8);
    let twice = |k: usize| json!({"say": "Leo.", "calls": [{"tool": "session_read", "args": {"source": "claude", "sessionId": ID, "view": "text", "fromTs": format!("2026-11-24T00:{k:02}:00Z")}}, {"tool": "session_read", "args": {"source": "claude", "sessionId": ID, "view": "text", "fromTs": format!("2026-11-24T00:{k:02}:00Z")}}]}).to_string();
    let results = results_of(&r, vec![twice(0), twice(1), loose(ID, 2), loose(OTHER, 0), loose(OTHER, 1), loose(OTHER, 2), loose(OTHER, 3), loose(ID, 3), END.to_owned()]);
    assert!(results.contains("[3.1] session_read -> {"), "three different pages ran although two were asked twice: {results}");
    assert!(results.contains("[6.1] session_read -> {"), "the other session had its own three pages: {results}");
    assert!(results.contains(&format!("[7.1] {}", skip_sentence(OTHER))), "{results}");
    assert!(results.contains(&format!("[8.1] {}", skip_sentence(ID))), "{results}");
}

#[test]
fn a_subagent_of_the_same_session_id_is_another_reader() {
    let r = rig(&[END], none());
    session(&r, ID, 8);
    subagent(&r, ID, "a1", 8);
    let sub = |k: usize| step(json!({"source": "claude", "sessionId": ID, "actorId": "a1", "view": "text", "fromTs": format!("2026-11-24T00:{k:02}:00Z")}));
    let results = results_of(&r, vec![loose(ID, 0), loose(ID, 1), loose(ID, 2), sub(0), sub(1), sub(2), sub(3), END.to_owned()]);
    assert!(results.contains("[6.1] session_read -> {") && results.contains("SUB-2 "), "the subagent's first three pages ran: {results}");
    assert!(results.contains(&format!("[7.1] {}", skip_sentence(ID))), "its fourth did not: {results}");
    assert!(!results.contains("[4.1] session_read -> not run"), "the parent's three pages did not use the subagent's: {results}");
    assert!(results.contains("[4.1] session_read -> {") && !results.contains(&format!("[5.1] {}", skip_sentence(ID))), "{results}");
}

#[test]
fn the_steps_left_note_shows_in_the_last_six_steps_and_not_before() {
    let r = rig(&[END], none());
    r.on_the_claude_code_engine();
    let mut replies = progressing_reads(&r);
    replies.push_back(END.to_owned());
    *r.seq.replies.lock().unwrap() = replies;
    r.aether.say("mira").unwrap();
    let prompts = r.prompts();
    let notes = |prompt: &str| prompt.matches(" left this turn:").count();
    assert_eq!(prompts.len(), MAX_STEPS, "steps 1..=MAX_STEPS ask the model");
    // Tool steps left after step s are MAX_STEPS - 1 - s (the last step takes no calls); the note of step s is read in prompt s + 1.
    assert!(prompts[..MAX_STEPS - 7].iter().all(|p| !p.contains(" left this turn")), "no countdown while more than six tool steps are left");
    assert!(prompts[MAX_STEPS - 7].contains("[AETHER: 6 steps left this turn: answer with what you have unless one more read is essential.]"), "{}", &prompts[MAX_STEPS - 7]);
    assert!(prompts[MAX_STEPS - 6].contains("[AETHER: 5 steps left this turn"), "{}", &prompts[MAX_STEPS - 6]);
    assert!(prompts[MAX_STEPS - 4].contains("[AETHER: 3 steps left this turn"), "{}", &prompts[MAX_STEPS - 4]);
    assert!(prompts[MAX_STEPS - 3].contains("[AETHER: 2 steps left this turn"), "{}", &prompts[MAX_STEPS - 3]);
    assert!(prompts[MAX_STEPS - 2].contains("[AETHER: 1 step left this turn"), "{}", &prompts[MAX_STEPS - 2]);
    assert!(prompts[MAX_STEPS - 1].contains("These are all the tool steps you get") && notes(&prompts[MAX_STEPS - 1]) == notes(&prompts[MAX_STEPS - 2]), "the answer-only last step is told nothing new: no '0 left', no '1 step left' next to 'no calls'");
    assert_eq!(notes(&prompts[MAX_STEPS - 1]) - notes(&prompts[MAX_STEPS - 8]), 6, "six tool steps left through one left: one line each, nothing more");
}

#[test]
fn an_acting_call_is_never_skipped_by_the_page_brake() {
    let r = rig(&[END], none());
    session(&r, ID, 8);
    let acting = msg_call("revisa los tests");
    let results = results_of(&r, vec![loose(ID, 0), loose(ID, 1), loose(ID, 2), loose(ID, 3), acting]);
    assert!(results.contains(&format!("[4.1] {}", skip_sentence(ID))), "the brake was on: {results}");
    assert!(r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })), "the acting call was dispatched and asked the user");
}

#[test]
fn a_skipped_page_is_told_once_with_calls_still_open_and_a_second_one_ends_the_tool_steps() {
    let r = rig(&[END], none());
    session(&r, ID, 8);
    results_of(&r, vec![loose(ID, 0), loose(ID, 1), loose(ID, 2), loose(ID, 3), loose(ID, 4), END.to_owned()]);
    let prompts = r.prompts();
    let all_steps = "These are all the tool steps you get";
    assert_eq!(prompts.len(), 6);
    assert!(prompts[4].contains(&skip_sentence(ID)) && !prompts[4].contains(all_steps), "the model may still take the index or a search after the first skip");
    assert!(prompts[5].contains(all_steps), "a second skip with nothing new ends the tool steps, like the other skips");
}

#[test]
fn an_audit_reads_eight_targeted_entries_of_one_session_after_its_index_and_the_ninth_is_skipped() {
    let r = rig(&[END], none());
    session(&r, ID, 12);
    let mut replies = vec![step(json!({"source": "claude", "sessionId": ID, "view": "index"}))];
    replies.extend((0..9).map(|k| entry(ID, k)));
    replies.push(END.to_owned());
    let results = results_of(&r, replies);
    for n in 2..=9 { assert!(results.contains(&format!("[{n}.1] session_read -> {{")), "targeted read {n} ran: {results}"); }
    assert!(results.contains(&format!("[10.1] {}", skip_sentence(ID))), "the ninth did not: {results}");
}

#[test]
fn a_skipped_page_between_two_new_calls_does_not_end_the_tool_steps_the_second_time() {
    let r = rig(&[END], none());
    session(&r, ID, 8);
    results_of(&r, vec![loose(ID, 0), loose(ID, 1), loose(ID, 2), loose(ID, 3), step(json!({"source": "claude", "sessionId": ID, "view": "index"})), loose(ID, 4), END.to_owned()]);
    let prompts = r.prompts();
    assert_eq!(prompts.len(), 7);
    assert!(prompts[6].contains(&skip_sentence(ID)), "the second skip is in front of the model");
    assert!(!prompts[6].contains("These are all the tool steps you get"), "a call that ran in between gave the model its warning back");
}
