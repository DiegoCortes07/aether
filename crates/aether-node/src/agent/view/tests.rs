use super::*;
use serde_json::json;

fn show(profile: &str, log: &str) -> Value {
    json!(page(profile, "/work", log.as_bytes(), 0, &[], false))
}

#[test]
fn only_display_events_become_plain_steps() {
    let codex = concat!(
        "not JSON\n",
        r#"{"type":"item.completed","item":{"type":"error","message":"warning"}}"#, "\n",
        r#"{"type":"item.started","item":{"type":"command_execution","command":"bash -lc 'ls'"}}"#, "\n",
        r#"{"type":"item.completed","item":{"type":"command_execution","aggregated_output":"\u001b[31mfile"}}"#, "\n",
        r#"{"type":"turn.failed","error":{"message":"offline"}}"#, "\n");
    assert_eq!(show("codex", codex)["steps"], json!([
        {"kind":"runs","text":"ls"},{"kind":"prints","text":"file"},{"kind":"fails","text":"offline"}]));
    let claude = json!({"type":"assistant","message":{"content":[
        {"type":"thinking","thinking":"plan"},{"type":"tool_use","name":"Edit","input":{"file_path":"/work/a"}}]}});
    assert_eq!(show("claude", &format!("{claude}\n"))["steps"], json!([
        {"kind":"thinks","text":"plan"},{"kind":"edits","text":"a"}]));
    let gentle = json!({"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"done"}]}});
    assert_eq!(show("gentle-shell", &format!("{gentle}\n"))["steps"], json!([{"kind":"says","text":"done"}]));
    let opencode = concat!(
        r#"{"type":"text","part":{"type":"text","text":"returned result"}}"#, "\n",
        r#"{"type":"step_finish","part":{"reason":"stop"}}"#, "\n",
        r#"{"type":"tool_use","part":{"tool":"shell","state":"running","input":{"command":"secret"}}}"#, "\n",
        r#"{"type":"error","error":{"message":"provider unavailable"}}"#, "\n");
    assert_eq!(show("opencode", opencode)["steps"], json!([
        {"kind":"says","text":"returned result"},{"kind":"fails","text":"provider unavailable"}]));
}

#[test]
fn opencode_tool_steps_show_activity_not_the_argument_object_or_queued_work() {
    let events = [
        json!({"type":"tool_use","part":{"type":"tool","tool":"bash","state":{
            "status":"pending","input":{"command":"not yet"}}}}),
        json!({"type":"tool_use","part":{"type":"tool","tool":"bash","state":{
            "status":"running","input":{"command":"git status","env":{"KEY":"private"}}}}}),
        json!({"type":"tool_use","part":{"type":"tool","tool":"edit","state":{
            "status":"completed","input":{"filePath":"/work/app.rs","newString":"private"},
            "output":"\u{1b}[32mupdated"}}}),
        json!({"type":"tool_use","part":{"type":"tool","tool":"read","state":{
            "status":"error","input":{"filePath":"/work/missing"},"error":"not found"}}}),
    ];
    let log: String = events.iter().map(|e| format!("{e}\n")).collect();
    assert_eq!(show("opencode", &log)["steps"], json!([
        {"kind":"runs","text":"git status"},
        {"kind":"edits","text":"app.rs"}, {"kind":"prints","text":"updated"},
        {"kind":"runs","text":"read missing"}, {"kind":"fails","text":"not found"},
    ]));
}

#[test]
fn opencode_finishes_the_same_call_across_polls_without_announcing_a_second_command() {
    let line = |status: &str, id: &str| format!("{}\n", json!({
        "type":"tool_use","part":{"type":"tool","tool":"bash","callID":id,
            "state":{"status":status,"input":{"command":"ls"},"output":"a"}}
    }));
    let start = line("running", "call-1");
    let next = line("completed", "call-1") + &line("completed", "call-2");
    let result = page("opencode", "/work", next.as_bytes(), start.len() as u64, start.as_bytes(), false);
    assert_eq!(json!(result.steps), json!([
        {"kind":"prints","text":"a"}, {"kind":"runs","text":"ls"}, {"kind":"prints","text":"a"}
    ]));
}

#[test]
fn unfinished_words_and_partial_records_wait_at_their_start() {
    let delta = |text, state| format!("{}\n", json!({"event":"step_update","step_update":{
        "step_type":"agent_response","state":state,"text_delta":text}}));
    let first = delta("ho", "ACTIVE");
    let last = delta("la", "DONE");
    let partial = format!("{first}{}", last.trim_end());
    assert_eq!(show("agy", &format!("{{}}\n{partial}")), json!({"steps":[],"next":3,"more":false}));
    let full = format!("{partial}\n");
    assert_eq!(show("agy", &full), json!({"steps":[{"kind":"says","text":"hola"}],"next":full.len(),"more":false}));
    let long = vec![b'x'; WINDOW];
    assert_eq!(page("agy", "", &long, 0, &[], true).next, WINDOW as u64);
    let tail = page("agy", "", full.as_bytes(), WINDOW as u64, b"x", false);
    assert_eq!(tail.next, (WINDOW + full.len()) as u64);
    assert_eq!(tail.steps[0].text, "la");
}

#[test]
fn a_separate_poll_does_not_repeat_the_response_or_tool() {
    let start = format!("{}\n", json!({"event":"step_update","step_update":{
        "step_type":"tool","state":"ACTIVE","step_index":2,"tool_name":"read"}}));
    let end = start.replace("ACTIVE", "DONE");
    let said = format!("{}\n", json!({"event":"step_update","step_update":{
        "step_type":"agent_response","state":"DONE","text_delta":"ok"}}));
    let result = format!("{}\n", json!({"event":"result","result":{"response":"ok","status":"SUCCESS"}}));
    for (before, after) in [(start, end), (said, result)] {
        let mut reader = events::Reader::new("agy", "/work");
        reader.resume(before.as_bytes());
        let mut steps = Vec::new();
        reader.read(&serde_json::from_str(&after).unwrap(), &mut steps);
        assert!(steps.is_empty());
    }
}

#[test]
fn pages_end_before_the_first_record_that_does_not_fit() {
    for text in ["ok".into(), "🦀".repeat(7000)] {
        let line = format!("{}\n", json!({"type":"item.completed","item":{"type":"agent_message","text":text}}));
        let result = show("codex", &line.repeat(129));
        let count = result["steps"].as_array().unwrap().len();
        assert_eq!(result["more"], true);
        assert_eq!(result["next"], count * line.len());
        assert!(serde_json::to_vec(&result).unwrap().len() < 512 * 1024);
        if text == "ok" { assert_eq!(count, 128); } else {
            assert!((1..128).contains(&count));
            assert_eq!(result["steps"][0]["text"].as_str().unwrap().chars().count(), 6000);
        }
    }
}
