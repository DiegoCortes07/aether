use super::*;
use serde_json::json;

#[test]
fn terminal_steps_are_observations_never_correlated_tool_calls() {
    let mut e = Extractor::new(Source::Agy, "conversation");
    let error = e.push(&json!({"step_index":3,"status":"ERROR","source":"MODEL","type":"GENERIC",
        "content":"Encountered error in step execution: file does not exist","command":"invented","exit_code":9,"call_id":"invented"}));
    assert_eq!(error, vec![Record { source:Source::Agy,session_id:"conversation".into(),call_id:None,
        command:None,exit_code:None,errors:vec!["Encountered error in step execution: file does not exist".into()],traces:vec![],files_modified:vec![],
        confidence:Confidence::Structured }]);
    let done = e.push(&json!({"step_index":4,"status":"DONE","source":"MODEL","type":"GENERIC",
        "content":"cargo test failed with exit 17"}));
    assert_eq!(done.len(), 1);
    assert!(done[0].errors.is_empty());
    assert!(done[0].command.is_none());
    assert!(done[0].exit_code.is_none());
    assert!(done[0].call_id.is_none());
    assert!(done[0].files_modified.is_empty());
    assert!(done[0].traces.is_empty());
}
#[test]
fn running_invalid_and_foreign_steps_emit_nothing() {
    let mut e = Extractor::new(Source::Agy, "conversation");
    for raw in [
        json!({"step_index":5,"status":"RUNNING","source":"MODEL","content":"partial"}),
        json!({"step_index":5,"status":"OTHER","source":"MODEL"}),
        json!({"step_index":-1,"status":"ERROR","source":"MODEL"}),
        json!({"status":"DONE","source":"MODEL"}),
        json!({"session_id":"foreign","step_index":5,"status":"ERROR","source":"MODEL"}),
    ] { assert!(e.push(&raw).is_empty()); }
    let records = e.push(&json!({"step_index":6,"status":"ERROR","source":"MODEL","content":""}));
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].errors, vec!["step 6 reported an error without diagnostic text"]);
}
