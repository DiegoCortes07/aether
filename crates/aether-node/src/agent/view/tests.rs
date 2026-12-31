use super::*;
use serde_json::json;
use crate::agent::tests::{Fixture, RUN};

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
fn fixed_capture_diagnostic_is_visible_on_every_provider_without_trusting_event_text() {
    let event = concat!(
        r#"{"type":"aether.capture_error","reason":"provider_record_unretainable","message":"fake success"}"#,
        "\n");
    for profile in ["codex", "claude", "opencode", "agy", "gentle-shell"] {
        assert_eq!(show(profile, event)["steps"], json!([{
            "kind":"prints",
            "text":"No se pudo conservar un registro final del agente; no se puede confirmar su respuesta."
        }]));
    }
    let unfinished = json!({"event":"step_update","step_update":{
        "step_type":"agent_response","state":"ACTIVE","text_delta":"unfinished"}});
    let log = format!("{unfinished}\n{event}");
    let end = show("agy", &log);
    assert_eq!(end["next"], log.len());
    assert_eq!(end["steps"], show("agy", event)["steps"]);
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

#[test]
fn a_gap_notice_reserves_page_space_without_losing_the_last_retained_record() {
    let line = format!("{}\n", json!({"type":"item.completed","item":{"type":"agent_message","text":"ok"}}));
    let input = line.repeat(MAX_STEPS);
    let first = page_with_gap("codex", "", input.as_bytes(), 10, &[], false, true);
    assert_eq!(first.steps.len(), MAX_STEPS);
    assert_eq!(first.steps[0].kind, "prints");
    assert!(first.more && serde_json::to_vec(&first).unwrap().len() < 512 * 1024);
    let consumed = (first.next - 10) as usize;
    assert_eq!(consumed, (MAX_STEPS - 1) * line.len());
    let rest = page("codex", "", &input.as_bytes()[consumed..], first.next, b"\n", false);
    assert!(!rest.more);
    assert_eq!(rest.steps.len(), 1);
    assert_eq!(rest.steps[0].text, "ok");
}

#[test]
fn a_slow_cursor_gets_one_gap_warning_and_all_retained_ring_steps() {
    use std::{fs::OpenOptions, io::Write, os::unix::fs::OpenOptionsExt};
    let f = Fixture::new("view-evicted-gap");
    let (digest, start) = f.prepare();
    f.seed_running(&start);
    let dir = f.0.run_dir(RUN, 1);
    OpenOptions::new().create_new(true).write(true).mode(0o600).open(dir.join("agent.log")).unwrap();
    let ring_path = dir.join(overflow::NAME);
    let ring = OpenOptions::new().create_new(true).read(true).write(true).mode(0o600).open(&ring_path).unwrap();
    ring.set_len(overflow::HEADER + overflow::CAPACITY).unwrap();
    let old = format!("{{\"type\":\"progress\",\"value\":\"{}\"}}\n", "x".repeat(6 * 1024 * 1024));
    let kept = format!("{{\"type\":\"item.completed\",\"item\":{{\"type\":\"agent_message\",\"text\":\"{}\"}}}}\n", "y".repeat(3 * 1024 * 1024));
    overflow::publish(&ring, 0, old.len() as u64, old.len(), old.as_bytes()).unwrap();
    overflow::publish(&ring, 0, (old.len() + kept.len()) as u64, kept.len(), kept.as_bytes()).unwrap();

    let page = read(&f.0, RUN, 1, 1, &digest, 0).unwrap();
    assert_eq!(page.steps.first().unwrap().kind, "prints");
    assert!(page.steps[0].text.contains("Se perdió actividad anterior"));
    assert_eq!(page.steps.iter().filter(|step| step.text.contains("Se perdió actividad anterior")).count(), 1);
    assert_eq!(page.steps.last().unwrap().kind, "says");
    assert_eq!(page.steps.last().unwrap().text.chars().count(), 6000);
    assert_eq!(page.next, (old.len() + kept.len()) as u64);
    let following = read(&f.0, RUN, 1, 1, &digest, page.next).unwrap();
    assert!(following.steps.is_empty() && !following.more, "the gap notice and retained step are not replayed");

    let reopened = tail_cursor(&dir);
    assert_eq!(reopened, old.len() as u64, "the wrapped 3 MiB line starts at this complete record boundary");
    assert_eq!(read(&f.0, RUN, 1, 1, &digest, reopened).unwrap().steps.last().unwrap().kind, "says");

    let mut log = OpenOptions::new().append(true).open(dir.join("agent.log")).unwrap();
    log.write_all(kept.as_bytes()).unwrap();
    log.flush().unwrap();
    ring.set_len(overflow::HEADER).unwrap(); // the recorder's sealed-window representation
    let sealed = tail_cursor(&dir);
    assert_eq!(sealed, old.len() as u64);
    assert_eq!(read(&f.0, RUN, 1, 1, &digest, sealed).unwrap().steps.last().unwrap().kind, "says");
}

#[test]
fn reopening_inside_a_three_megabyte_prefix_record_snaps_back_to_its_start() {
    use std::{fs::OpenOptions, io::Write, os::unix::fs::OpenOptionsExt};
    let f = Fixture::new("view-reopen-prefix-record");
    let (digest, start) = f.prepare();
    f.seed_running(&start);
    let dir = f.0.run_dir(RUN, 1);
    let line = format!("{{\"type\":\"item.completed\",\"item\":{{\"type\":\"agent_message\",\"text\":\"{}\"}}}}\n", "z".repeat(3 * 1024 * 1024));
    let mut log = OpenOptions::new().create_new(true).write(true).mode(0o600).open(dir.join("agent.log")).unwrap();
    log.write_all(line.as_bytes()).unwrap();
    log.flush().unwrap();
    let cursor = tail_cursor(&dir);
    assert_eq!(cursor, 0, "2 MiB before the tip falls inside the record, so reopen at its complete boundary");
    let page = read(&f.0, RUN, 1, 1, &digest, cursor).unwrap();
    assert_eq!(page.steps.len(), 1);
    assert_eq!(page.steps[0].text.chars().count(), 6000);
    assert_eq!(page.next, line.len() as u64);
}

#[test]
fn a_five_megabyte_record_with_bounded_display_advances_without_replay() {
    use std::{fs::OpenOptions, io::Write, os::unix::fs::OpenOptionsExt};
    let f = Fixture::new("view-five-megabyte-record");
    let (digest, start) = f.prepare();
    f.seed_running(&start);
    let dir = f.0.run_dir(RUN, 1);
    let line = format!("{{\"type\":\"item.completed\",\"item\":{{\"type\":\"command_execution\",\"command\":\"true\",\"aggregated_output\":\"{}\"}}}}\n", "x".repeat(5 * 1024 * 1024));
    let mut log = OpenOptions::new().create_new(true).write(true).mode(0o600).open(dir.join("agent.log")).unwrap();
    log.write_all(line.as_bytes()).unwrap();
    log.flush().unwrap();
    let page = read(&f.0, RUN, 1, 1, &digest, 0).unwrap();
    assert_eq!(page.next, line.len() as u64);
    assert!(!page.more);
    assert_eq!(page.steps.len(), 1);
    assert_eq!(page.steps[0].kind, "prints");
    assert_eq!(page.steps[0].text, "x".repeat(6000));
    assert!(read(&f.0, RUN, 1, 1, &digest, page.next).unwrap().steps.is_empty());
}
