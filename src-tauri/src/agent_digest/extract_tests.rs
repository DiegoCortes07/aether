//! Synthetic schema examples from native_transcript/codex_activity tests, NOT private captures.
use super::extract::{Confidence, Extractor, Record, Source};
use serde_json::{json, Value};

fn expected(source: Source, call: Option<&str>, command: Option<&str>, exit: Option<i64>, errors: &[&str], traces: &[&str], files: &[&str], confidence: Confidence) -> Record {
    Record { source, session_id: "session".into(), call_id: call.map(str::to_owned), command: command.map(str::to_owned), exit_code: exit,
        errors: errors.iter().map(|s| (*s).into()).collect(), traces: traces.iter().map(|s| (*s).into()).collect(),
        files_modified: files.iter().map(|s| (*s).into()).collect(), confidence }
}
fn call(id: &str, tool: &str, input: Value) -> Value {
    json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":id,"name":tool,"input":input}]}})
}
fn result(id: &str, error: Option<bool>, text: &str) -> Value {
    let mut block = json!({"type":"tool_result","tool_use_id":id,"content":text});
    if let Some(error) = error { block["is_error"] = json!(error); }
    json!({"type":"user","message":{"role":"user","content":[block]}})
}
fn codex_call(id: &str, command: &str) -> Value {
    json!({"type":"response_item","payload":{"type":"function_call","call_id":id,"name":"shell","arguments":json!({"command":command}).to_string()}})
}
fn codex_end(id: &str, exit: Value) -> Value {
    json!({"type":"event_msg","payload":{"type":"exec_command_end","call_id":id,"stdout":"","exit_code":exit}})
}

#[test]
fn agent_extract_quoted_terminal_error_is_not_a_diagnostic() {
    let e = Extractor::new(Source::Terminal, "session");
    for raw in ["\"TypeError: broken\"", "'TypeError: broken'"] {
        assert_eq!(e.terminal(raw), expected(Source::Terminal, None, None, None, &[], &[], &[], Confidence::Unknown));
    }
}

#[test]
fn agent_extract_explicit_empty_failure_remains_observable() {
    let mut e = Extractor::new(Source::Claude, "session");
    assert!(e.push(&call("empty", "Bash", json!({"command":"cargo test"}))).is_empty());
    assert_eq!(e.push(&result("empty", Some(true), "")), vec![expected(Source::Claude,
        Some("empty"), Some("cargo test"), None,
        &["tool reported failure without diagnostic text"], &[], &[], Confidence::Structured)]);
}

#[test]
fn agent_extract_controls_do_not_hide_real_diagnostics() {
    let e = Extractor::new(Source::Terminal, "session");
    assert_eq!(e.terminal("\x07error: broken\n    at first (file.js:1:2)\n"),
        expected(Source::Terminal, None, None, None, &["error: broken"],
            &["    at first (file.js:1:2)"], &[], Confidence::TerminalPattern));
}

#[test]
fn agent_extract_claude_associates_by_id_and_keeps_explicit_failure_without_exit() {
    let mut e = Extractor::new(Source::Claude, "session");
    assert_eq!(e.push(&call("a", "Bash", json!({"command":"cargo test"}))), vec![]);
    assert_eq!(e.push(&call("b", "Bash", json!({"command":"npm test"}))), vec![]);
    assert_eq!(e.push(&result("b", Some(true), "permission denied")), vec![expected(Source::Claude, Some("b"), Some("npm test"), None, &["permission denied"], &[], &[], Confidence::Structured)]);
    assert_eq!(e.push(&result("a", Some(false), "Finished dev profile")), vec![expected(Source::Claude, Some("a"), Some("cargo test"), None, &[], &[], &[], Confidence::Structured)]);
    // Association is consumed: repeated output cannot resurrect a command.
    assert_eq!(e.push(&result("a", Some(false), "done")), vec![expected(Source::Claude, Some("a"), None, None, &[], &[], &[], Confidence::Structured)]);
}

#[test]
fn agent_extract_codex_associates_by_id_with_explicit_numeric_exit() {
    let mut e = Extractor::new(Source::Codex, "session");
    assert_eq!(e.push(&codex_call("a", "cargo test")), vec![]);
    assert_eq!(e.push(&codex_call("b", "npm test")), vec![]);
    assert_eq!(e.push(&codex_end("b", json!(7))), vec![expected(Source::Codex, Some("b"), Some("npm test"), Some(7), &[], &[], &[], Confidence::Structured)]);
    assert_eq!(e.push(&codex_end("a", json!(0))), vec![expected(Source::Codex, Some("a"), Some("cargo test"), Some(0), &[], &[], &[], Confidence::Structured)]);
}

#[test]
fn agent_extract_terminal_unknown_command_exit_even_after_finished_or_ok() {
    let e = Extractor::new(Source::Terminal, "session");
    for raw in ["Finished `dev` profile [unoptimized + debuginfo] target(s) in 1s", "Status::Ok", "exit code: 0", "echo cargo test"] {
        assert_eq!(e.terminal(raw), expected(Source::Terminal, None, None, None, &[], &[], &[], Confidence::Unknown));
    }
}

#[test]
fn agent_extract_known_errors_and_first_trace_lines_are_preserved() {
    let raw = "error: compilation failed\nTraceback (most recent call last):\n  frame\nTypeError: broken\n    at first (file.js:1:2)\n    at second (file.js:2:3)";
    let want = expected(Source::Terminal, None, None, None, &["error: compilation failed", "TypeError: broken"], &["Traceback (most recent call last):", "    at first (file.js:1:2)"], &[], Confidence::TerminalPattern);
    let e = Extractor::new(Source::Terminal, "session");
    assert_eq!(e.terminal(raw), want);
    assert_eq!(e.terminal(raw), want, "pure and deterministic");
}

#[test]
fn agent_extract_quoted_error_in_conversation_is_ignored() {
    for source in [Source::Claude, Source::Codex, Source::Unknown] {
        let mut e = Extractor::new(source, "session");
        for role in ["user", "assistant"] {
            assert_eq!(e.push(&json!({"type":role,"message":{"role":role,"content":[{"type":"text","text":"quoted error: failed; exit_code: 1"}]}})), vec![]);
            assert_eq!(e.push(&json!({"type":"response_item","payload":{"type":"message","role":role,"content":[{"type":"output_text","text":"error: failed"}]}})), vec![]);
        }
    }
}

#[test]
fn agent_extract_orphan_result_never_invents_command() {
    let mut e = Extractor::new(Source::Claude, "session");
    assert_eq!(e.push(&result("missing", Some(true), "error: failed")), vec![expected(Source::Claude, Some("missing"), None, None, &["error: failed"], &[], &[], Confidence::Structured)]);
}

#[test]
fn agent_extract_read_and_failed_write_are_not_modified_confirmed_write_edit_are() {
    for (tool, success, files) in [("Read", Some(false), vec![]), ("Write", Some(true), vec![]), ("Write", None, vec![]), ("Write", Some(false), vec!["src/example.rs"]), ("Edit", Some(false), vec!["src/example.rs"])] {
        let mut e = Extractor::new(Source::Claude, "session");
        assert_eq!(e.push(&call("f", tool, json!({"file_path":"src/example.rs"}))), vec![]);
        let text = if success == Some(true) { "permission denied" } else { "done" };
        let errors = if success == Some(true) { vec![text] } else { vec![] };
        assert_eq!(e.push(&result("f", success, text)), vec![expected(Source::Claude, Some("f"), None, None, &errors, &[], &files, Confidence::Structured)]);
    }
}

#[test]
fn agent_extract_malformed_unknown_results_and_sources_do_not_create_facts() {
    for source in [Source::Claude, Source::Codex, Source::Unknown] {
        let mut e = Extractor::new(source, "session");
        for v in [Value::Null, json!([]), json!({"exit_code":0}), json!({"type":"unknown","status":"ok","output":"Finished"}), json!({"type":"user","message":{"content":"error: failed"}})] {
            assert_eq!(e.push(&v), vec![], "{source:?}: {v}");
        }
    }
    let mut unknown = Extractor::new(Source::Unknown, "session");
    assert_eq!(unknown.push(&call("a", "Bash", json!({"command":"ls"}))), vec![]);
    assert_eq!(unknown.push(&result("a", Some(true), "error: failed")), vec![]);
    assert_eq!(unknown.terminal("ordinary output"), expected(Source::Unknown, None, None, None, &[], &[], &[], Confidence::Unknown));
}

#[test]
fn agent_extract_numeric_exit_accepts_signed_i64_and_rejects_noninteger_metadata() {
    // Signed integer metadata is retained exactly; output text is never metadata.
    for bad in [json!(u64::MAX), json!(1.5), json!(1.0), json!("0"), json!(true), Value::Null, json!({"exit_code":0}), json!("{\"exit_code\":0}"), json!("NaN")] {
        let mut e = Extractor::new(Source::Codex, "session");
        assert_eq!(e.push(&codex_call("a", "ls")), vec![]);
        assert_eq!(e.push(&codex_end("a", bad)), vec![expected(Source::Codex, Some("a"), Some("ls"), None, &[], &[], &[], Confidence::Structured)]);
    }
    for good in [-1, -1073741819, 0, 1, i64::MIN, i64::MAX] {
        let mut e = Extractor::new(Source::Codex, "session");
        assert_eq!(e.push(&codex_end("a", json!(good))), vec![expected(Source::Codex, Some("a"), None, Some(good), &[], &[], &[], Confidence::Structured)]);
    }
}

#[test]
fn agent_extract_codex_output_text_is_not_numeric_metadata() {
    let mut e = Extractor::new(Source::Codex, "session");
    assert_eq!(e.push(&codex_call("a", "ls")), vec![]);
    let output = json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"a","output":"{\"exit_code\":0,\"command\":\"invented\"}"}});
    assert_eq!(e.push(&output), vec![expected(Source::Codex, Some("a"), Some("ls"), None, &[], &[], &[], Confidence::Structured)]);
}

#[test]
fn agent_extract_sessions_and_sources_cannot_share_pending_calls() {
    let mut first = Extractor::new(Source::Claude, "other-session");
    assert_eq!(first.push(&call("same", "Bash", json!({"command":"private to first"}))), vec![]);
    let mut second = Extractor::new(Source::Claude, "session");
    assert_eq!(second.push(&result("same", Some(false), "done")), vec![expected(Source::Claude, Some("same"), None, None, &[], &[], &[], Confidence::Structured)]);
    assert_eq!(second.push(&codex_call("same", "wrong source")), vec![]);
    assert_eq!(second.push(&result("same", Some(false), "done")), vec![expected(Source::Claude, Some("same"), None, None, &[], &[], &[], Confidence::Structured)]);
    // Contradictory embedded identity must not contaminate the instance.
    let mut foreign = call("foreign", "Bash", json!({"command":"wrong session"}));
    foreign["sessionId"] = json!("other-session");
    assert_eq!(second.push(&foreign), vec![]);
    assert_eq!(second.push(&result("foreign", Some(false), "done")), vec![expected(Source::Claude, Some("foreign"), None, None, &[], &[], &[], Confidence::Structured)]);
}

#[test]
fn agent_extract_multiple_traces_and_codex_stderr_preserve_original_lines() {
    let mut e = Extractor::new(Source::Codex, "session");
    let mut end = codex_end("a", json!(-1));
    end["payload"]["stdout"] = json!("TypeError: first\n    at first (a.js:1:2)\n    at second (a.js:2:3)\nordinary\nTypeError: second\n    at next (b.js:1:2)");
    end["payload"]["stderr"] = json!("error: third\nTraceback (most recent call last):\n  frame");
    assert_eq!(e.push(&end), vec![expected(Source::Codex, Some("a"), None, Some(-1), &["TypeError: first", "TypeError: second", "error: third"], &["    at first (a.js:1:2)", "    at next (b.js:1:2)", "Traceback (most recent call last):"], &[], Confidence::Structured)]);
}

#[test]
fn agent_extract_malformed_conflicting_identity_and_duplicate_ids_are_conservative() {
    let mut e = Extractor::new(Source::Claude, "session");
    for bad in [json!({"type":"assistant","message":{"content":[null,{"type":"tool_use","name":"Bash","input":{"command":"bad"}}]}}), json!({"type":"user","message":{"content":[{"type":"tool_result","content":"error: bad"}]}})] {
        assert_eq!(e.push(&bad), vec![]);
    }
    for key in ["sessionId", "session_id", "source", "agentId"] {
        let mut bad = call("a", "Bash", json!({"command":"bad"}));
        bad[key] = json!("foreign");
        assert_eq!(e.push(&bad), vec![]);
    }
    assert_eq!(e.push(&call("a", "Bash", json!({"command":"first"}))), vec![]);
    assert_eq!(e.push(&call("a", "Bash", json!({"command":"conflicting"}))), vec![]);
    assert_eq!(e.push(&result("a", Some(false), "done")), vec![expected(Source::Claude, Some("a"), None, None, &[], &[], &[], Confidence::Structured)]);
}

#[test]
fn agent_extract_contradictory_exit_does_not_confirm_write_and_actor_is_isolated() {
    let mut e = Extractor::new(Source::Claude, "session");
    assert_eq!(e.push(&call("a", "Write", json!({"file_path":"example.rs"}))), vec![]);
    let mut failed = result("a", Some(true), "permission denied");
    failed["exit_code"] = json!(0);
    assert_eq!(e.push(&failed), vec![expected(Source::Claude, Some("a"), None, None, &["permission denied"], &[], &[], Confidence::Structured)]);
    let mut child = Extractor::for_actor(Source::Claude, "session", "child");
    let mut start = call("a", "Bash", json!({"command":"ls"}));
    start["agentId"] = json!("child");
    assert_eq!(e.push(&start), vec![]);
    assert_eq!(child.push(&start), vec![]);
    let mut end = result("a", Some(false), "done");
    end["agentId"] = json!("other");
    assert_eq!(child.push(&end), vec![]);
    end["agentId"] = json!("child");
    assert_eq!(child.push(&end), vec![expected(Source::Claude, Some("a"), Some("ls"), None, &[], &[], &[], Confidence::Structured)]);
}

#[test]
fn agent_extract_custom_exec_text_blocks_and_malformed_arguments_keep_unknown_fields() {
    let mut e = Extractor::new(Source::Codex, "session");
    assert_eq!(e.push(&json!({"type":"response_item","payload":{"type":"custom_tool_call","call_id":"a","name":"exec","input":"echo example"}})), vec![]);
    let output = json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"a","output":[{"type":"input_text","text":"error: failed"},{"type":"image","text":"error: not text"}]}});
    assert_eq!(e.push(&output), vec![expected(Source::Codex, Some("a"), Some("echo example"), None, &["error: failed"], &[], &[], Confidence::Structured)]);
    let mut malformed = codex_call("a", "ls");
    malformed["payload"]["arguments"] = json!("not JSON");
    assert_eq!(e.push(&malformed), vec![]);
    let mut foreign = codex_end("a", json!(1));
    foreign["payload"]["session_id"] = json!("foreign");
    assert_eq!(e.push(&foreign), vec![]);
    assert_eq!(e.push(&codex_end("a", json!(1))), vec![expected(Source::Codex, Some("a"), None, Some(1), &[], &[], &[], Confidence::Structured)]);
    let terminal = Extractor::new(Source::Terminal, "session");
    assert_eq!(terminal.terminal("quoted 'error: failed' in conversation"), expected(Source::Terminal, None, None, None, &[], &[], &[], Confidence::Unknown));
}

#[test]
fn agent_extract_pending_calls_are_fifo_bounded_and_results_consume_them() {
    let mut e = Extractor::new(Source::Claude, "session");
    for n in 0..=Extractor::MAX_PENDING_CALLS {
        assert_eq!(e.push(&call(&n.to_string(), "Bash", json!({"command":format!("echo {n}")}))), vec![]);
    }
    assert_eq!(e.push(&result("0", Some(false), "done")), vec![expected(Source::Claude, Some("0"), None, None, &[], &[], &[], Confidence::Structured)]);
    let newest = Extractor::MAX_PENDING_CALLS.to_string();
    let command = format!("echo {newest}");
    assert_eq!(e.push(&result(&newest, Some(false), "done")), vec![expected(Source::Claude, Some(&newest), Some(&command), None, &[], &[], &[], Confidence::Structured)]);
    assert_eq!(e.push(&result(&newest, Some(false), "done")), vec![expected(Source::Claude, Some(&newest), None, None, &[], &[], &[], Confidence::Structured)]);
}

// The sanctioned filtered reader masks a canonical UUID with `redact`, so every real Claude line reaches the
// extractor with `"sessionId":"[redacted]"`. That is "identity not verifiable" (the reader already scoped the file
// to this session), not a contradiction; any other different id is still a foreign line.
#[test]
fn agent_extract_a_masked_session_id_is_not_a_contradiction_but_a_different_one_still_is() {
    let mut e = Extractor::new(Source::Claude, "session");
    for key in ["sessionId", "session_id"] {
        let mut masked_call = call("m", "Bash", json!({"command":"cargo build"}));
        masked_call[key] = json!("[redacted]");
        assert_eq!(e.push(&masked_call), vec![], "{key}: the call only opens a pending record");
        let mut masked_result = result("m", Some(true), "error: boom");
        masked_result[key] = json!("[redacted]");
        let got = e.push(&masked_result);
        assert_eq!(got.len(), 1, "{key}: a masked id must not drop the evidence: {got:?}");
        assert_eq!(got[0].call_id.as_deref(), Some("m"));
    }
    for near_miss in ["[redacted]x", "x[redacted]", "[REDACTED]", "redacted", ""] {
        let mut bad = call("n", "Bash", json!({"command":"foreign"}));
        bad["sessionId"] = json!(near_miss);
        assert_eq!(e.push(&bad), vec![], "{near_miss:?} is not the mask and does not match the session");
        let mut bad_result = result("n", Some(true), "error: foreign");
        bad_result["sessionId"] = json!(near_miss);
        assert_eq!(e.push(&bad_result), vec![], "{near_miss:?}");
    }
}

// The mask exemption concerns the session id only: the actor and source checks beside it stay strict.
#[test]
fn agent_extract_masked_session_id_with_the_right_actor_is_accepted_a_foreign_actor_is_not() {
    let mut e = Extractor::for_actor(Source::Claude, "session", "child");
    let mut c = call("a", "Bash", json!({"command":"cargo test"}));
    c["sessionId"] = json!("[redacted]");
    c["agentId"] = json!("child");
    assert_eq!(e.push(&c), vec![]);
    let mut r = result("a", Some(true), "error: boom");
    r["sessionId"] = json!("[redacted]");
    r["agentId"] = json!("child");
    assert_eq!(e.push(&r).len(), 1);
    r["agentId"] = json!("other");
    assert_eq!(e.push(&r), vec![]);
}

// --- Pi (Gentle Shell): shapes fixed by the real census (L28); fixtures are synthetic. ---

fn pi_call(id: &str, tool: &str, arguments: Value) -> Value {
    json!({"type":"message","id":"m","message":{"role":"assistant","content":[
        {"type":"toolCall","id":id,"name":tool,"arguments":arguments}]}})
}
fn pi_result(id: &str, tool: &str, is_error: Option<bool>, text: &str) -> Value {
    let mut message = json!({"role":"toolResult","toolCallId":id,"toolName":tool,"content":[{"type":"text","text":text}]});
    if let Some(flag) = is_error { message["isError"] = json!(flag); }
    json!({"type":"message","id":"r","message":message})
}
fn pi_expected(call: &str, command: Option<&str>, errors: &[&str], files: &[&str]) -> Record {
    expected(Source::Pi, Some(call), command, None, errors, &[], files, Confidence::Structured)
}

#[test]
fn agent_extract_pi_correlates_calls_and_results_by_id_even_out_of_order() {
    let mut e = Extractor::new(Source::Pi, "session");
    assert_eq!(e.push(&pi_call("a", "bash", json!({"command":"cargo test","timeout":30}))), vec![]);
    assert_eq!(e.push(&pi_call("b", "bash", json!({"command":"npm test"}))), vec![]);
    assert_eq!(e.push(&pi_result("b", "bash", Some(true), "permission denied")), vec![pi_expected("b", Some("npm test"), &["permission denied"], &[])]);
    assert_eq!(e.push(&pi_result("a", "bash", Some(false), "Finished dev profile")), vec![pi_expected("a", Some("cargo test"), &[], &[])]);
    // Association is consumed; an orphan result never invents a command.
    assert_eq!(e.push(&pi_result("a", "bash", Some(false), "again")), vec![pi_expected("a", None, &[], &[])]);
    assert_eq!(e.push(&pi_result("zz", "bash", Some(true), "boom")), vec![pi_expected("zz", None, &["boom"], &[])]);
}

#[test]
fn agent_extract_pi_failure_and_exit_metadata_are_not_inferred_from_prose() {
    let mut e = Extractor::new(Source::Pi, "session");
    e.push(&pi_call("a", "bash", json!({"command":"false"})));
    // Output that says "exit code 1" in prose, with no isError: not a failure, not an exit.
    assert_eq!(e.push(&pi_result("a", "bash", None, "process exited with exit code 1")), vec![pi_expected("a", Some("false"), &[], &[])]);
    e.push(&pi_call("b", "bash", json!({"command":"false"})));
    assert_eq!(e.push(&pi_result("b", "bash", Some(true), "")), vec![pi_expected("b", Some("false"), &["tool reported failure without diagnostic text"], &[])]);
    // Only exact signed JSON integer metadata is retained; no coercion or prose parsing.
    for (exit, expected_exit) in [
        (json!(0), Some(0)), (json!(7), Some(7)), (json!(-2), Some(-2)),
        (json!(i64::MIN), Some(i64::MIN)), (json!(i64::MAX), Some(i64::MAX)),
        (json!(u64::MAX), None), (json!("7"), None), (json!(7.5), None),
        (json!({"code":2}), None), (json!(true), None), (Value::Null, None),
    ] {
        let mut e = Extractor::new(Source::Pi, "session");
        e.push(&pi_call("j", "bash_background", json!({"command":"sleep 1"})));
        let mut line = pi_result("j", "bash_background", Some(true), "stopped");
        line["message"]["details"] = json!({"gentleJobs":{"exitCode":exit}});
        let records = e.push(&line);
        let mut expected = pi_expected("j", None, &["stopped"], &[]);
        expected.exit_code = expected_exit;
        assert_eq!(records, vec![expected], "metadata: {exit}");
    }
}

#[test]
fn agent_extract_pi_reasoning_text_and_images_never_produce_or_alter_a_record() {
    let mut e = Extractor::new(Source::Pi, "session");
    let chatter = json!({"type":"message","message":{"role":"assistant","content":[
        {"type":"thinking","thinking":"error: pretend failure"},
        {"type":"text","text":"Traceback (most recent call last):\nValueError: nope"}]}});
    assert_eq!(e.push(&chatter), vec![]);
    assert_eq!(e.push(&json!({"type":"message","message":{"role":"user","content":[{"type":"text","text":"error: user says"}]}})), vec![]);
    assert_eq!(e.push(&json!({"type":"model_change","id":"x"})), vec![]);
    assert_eq!(e.push(&json!({"type":"custom","customType":"x","content":"error: nope"})), vec![]);
    e.push(&pi_call("a", "bash", json!({"command":"ls"})));
    let mixed = json!({"type":"message","message":{"role":"toolResult","toolCallId":"a","toolName":"bash","isError":false,"content":[
        {"type":"image","data":"error: hidden in an image"},"[image omitted]",{"type":"text","text":"ok"}]}});
    assert_eq!(e.push(&mixed), vec![pi_expected("a", Some("ls"), &[], &[])]);
}

#[test]
fn agent_extract_pi_captures_bash_command_and_edit_write_paths_only() {
    let mut e = Extractor::new(Source::Pi, "session");
    for (id, tool, args) in [
        ("w", "write", json!({"path":"src/a.rs","content":"x"})),
        ("e", "edit", json!({"path":"src/b.rs","edits":[]})),
        ("r", "read", json!({"path":"src/c.rs"})),
        ("g", "grep", json!({"pattern":"x","path":"src"})),
        ("t", "todo", json!({"command":"not a shell command"})),
        ("f", "write", json!({"path":"src/failed.rs"})),
    ] { e.push(&pi_call(id, tool, args)); }
    assert_eq!(e.push(&pi_result("w", "write", Some(false), "wrote")), vec![pi_expected("w", None, &[], &["src/a.rs"])]);
    assert_eq!(e.push(&pi_result("e", "edit", Some(false), "edited")), vec![pi_expected("e", None, &[], &["src/b.rs"])]);
    assert_eq!(e.push(&pi_result("r", "read", Some(false), "content")), vec![pi_expected("r", None, &[], &[])]);
    assert_eq!(e.push(&pi_result("g", "grep", Some(false), "hit")), vec![pi_expected("g", None, &[], &[])]);
    assert_eq!(e.push(&pi_result("t", "todo", Some(false), "ok")), vec![pi_expected("t", None, &[], &[])]);
    // A failed write, or one without an explicit isError, is not a confirmed modification.
    assert_eq!(e.push(&pi_result("f", "write", Some(true), "EACCES")), vec![pi_expected("f", None, &["EACCES"], &[])]);
    e.push(&pi_call("n", "write", json!({"path":"src/n.rs"})));
    assert_eq!(e.push(&pi_result("n", "write", None, "wrote")), vec![pi_expected("n", None, &[], &[])]);
}

#[test]
fn agent_extract_pi_is_scoped_to_its_session_and_bounded_like_the_others() {
    let mut e = Extractor::new(Source::Pi, "session");
    let mut foreign = pi_call("a", "bash", json!({"command":"ls"}));
    foreign["sessionId"] = json!("other");
    assert_eq!(e.push(&foreign), vec![]);
    assert_eq!(e.push(&pi_result("a", "bash", Some(false), "ok")), vec![pi_expected("a", None, &[], &[])]);
    // Source field of another harness is a contradiction.
    let mut other = pi_call("b", "bash", json!({"command":"ls"}));
    other["source"] = json!("claude");
    assert_eq!(e.push(&other), vec![]);
    // Duplicate call ids stay conservative; the pending queue is FIFO bounded.
    e.push(&pi_call("d", "bash", json!({"command":"one"})));
    e.push(&pi_call("d", "bash", json!({"command":"two"})));
    assert_eq!(e.push(&pi_result("d", "bash", Some(false), "ok")), vec![pi_expected("d", None, &[], &[])]);
    for n in 0..=Extractor::MAX_PENDING_CALLS {
        e.push(&pi_call(&n.to_string(), "bash", json!({"command":format!("echo {n}")})));
    }
    assert_eq!(e.push(&pi_result("0", "bash", Some(false), "ok")), vec![pi_expected("0", None, &[], &[])]);
    let newest = Extractor::MAX_PENDING_CALLS.to_string();
    let command = format!("echo {newest}");
    assert_eq!(e.push(&pi_result(&newest, "bash", Some(false), "ok")), vec![pi_expected(&newest, Some(&command), &[], &[])]);
}
