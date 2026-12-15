use super::*;
use serde_json::json;

fn tool(id: &str, name: &str, status: &str) -> Value {
    json!({"id":id,"type":"tool","name":name,"state":{"status":status,
        "input":{"command":"cargo test","filePath":"src/a.rs"},"output":"exit code 17"}})
}
#[test]
fn completed_tools_use_only_their_own_structured_input() {
    let mut e = Extractor::new(Source::OpenCode, "session");
    let records = e.push(&json!({"id":"message","content":[
        tool("bash-part","bash","completed"),tool("write-part","write","completed"),
        tool("read-part","read","completed"),{"type":"reasoning","text":"error: invented"}]}));
    assert_eq!(records.len(), 3);
    assert_eq!(records[0], Record {source:Source::OpenCode,session_id:"session".into(),
        call_id:Some("bash-part".into()),command:Some("cargo test".into()),exit_code:None,
        errors:vec![],traces:vec![],files_modified:vec![],confidence:Confidence::Structured});
    assert_eq!(records[1].files_modified, vec!["src/a.rs"]);
    assert!(records[1].command.is_none());
    assert!(records[2].files_modified.is_empty());
    assert!(records[2].command.is_none());
}
#[test]
fn errors_are_explicit_and_incomplete_tools_emit_nothing() {
    let mut e = Extractor::new(Source::OpenCode, "session");
    let mut failed = tool("failed-part","write","error");
    failed["callID"] = json!("actual-call");
    failed["tool"] = json!("write");
    failed["state"]["error"] = json!("permission denied");
    let records = e.push(&json!({"content":[failed,tool("a","bash","running"),
        tool("b","bash","pending"),tool("c","bash","unknown")]}));
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].call_id.as_deref(), Some("actual-call"));
    assert_eq!(records[0].errors, vec!["permission denied"]);
    assert!(records[0].files_modified.is_empty());
    assert_eq!(records[0].exit_code, None);
    assert!(e.push(&json!({"content":[{"type":"text","text":"exit code 1"}]})).is_empty());
    assert!(e.push(&json!({"session_id":"foreign","content":[tool("x","bash","completed")]})).is_empty());
}
#[test]
fn opencode_v25_shell_and_path_inputs_are_extracted() {
    let mut e = Extractor::new(Source::OpenCode, "session");
    let records = e.push(&json!({"id":"m","content":[
        {"id":"call_1","type":"tool","name":"shell","state":{"status":"completed","input":{"command":"node scripts/verify.mjs quick"},"content":[{"type":"text","text":"ok"}]}},
        {"id":"call_2","type":"tool","name":"edit","state":{"status":"completed","input":{"path":"src/main.rs"},"content":[{"type":"text","text":"ok"}]}}
    ]}));
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].command.as_deref(), Some("node scripts/verify.mjs quick"));
    assert_eq!(records[1].files_modified, vec!["src/main.rs"]);
}
