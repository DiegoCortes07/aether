use super::*;
use serde_json::{json, Value};
use crate::engram::{SaveFailure, SaveRequest};

struct Writer { writes: Mutex<Vec<Value>>, result: Result<u64, SaveFailure> }
impl MemoryClient for Writer {
    fn search(&self, _: &str, _: &str, _: usize) -> Result<Page, MemFailure> { panic!("unexpected read") }
    fn context(&self, _: &str) -> Result<MemContext, MemFailure> { panic!("unexpected read") }
    fn save(&self, request: &SaveRequest) -> Result<u64, SaveFailure> {
        self.writes.lock().unwrap().push(request.snapshot()); self.result
    }
}
fn writer(result: Result<u64, SaveFailure>) -> Arc<Writer> { Arc::new(Writer { writes: Mutex::new(vec![]), result }) }
fn audits(r: &Rig) -> Vec<crate::persistence::AuditEntry> { r.memory.audit_list(100).into_iter().filter(|row| row.action_kind == "aether_memory_save").collect() }
fn args() -> Value { json!({"project":"proj-a","type":"decision","title":"Use bounded writes","content":"Keep explicit approval","topic_key":"save/approval"}) }
fn ask(r: &Rig, args: Value) -> String {
    match r.aether.run_tool(&Call { tool: "memory_save".into(), args }, 10) {
        ToolOutcome::Ask(text) => text,
        ToolOutcome::Result(text) => panic!("expected confirmation, got {text}"),
    }
}

#[test]
fn memory_save_freezes_full_redacted_snapshot_and_client_until_typed_yes() {
    let r = rig(&[r#"{"say":"ok"}"#], none());
    let first = writer(Ok(71)); r.aether.set_memory_client(first.clone());
    let mut input = args(); input["content"] = json!(format!("{} token=sk-syntheticCredential987654321", "long summary ".repeat(200)));
    let expected = SaveRequest::new("proj-a", "decision", "Use bounded writes", input["content"].as_str().unwrap(), Some("save/approval")).unwrap().snapshot();
    let question = ask(&r, input.clone()); input["content"] = json!("changed");
    let what = r.events.lock().unwrap().iter().find_map(|e| match e { AetherEvent::Confirm { what, .. } => Some(what.clone()), _ => None }).unwrap();
    assert!(what.contains(&serde_json::to_string_pretty(&expected).unwrap()));
    assert!(!what.contains("sk-syntheticCredential987654321"));
    assert!(question.contains(&serde_json::to_string_pretty(&expected).unwrap()));
    assert!(first.writes.lock().unwrap().is_empty()); assert!(audits(&r).is_empty());
    let second = writer(Ok(99)); r.aether.set_memory_client(second.clone());
    assert!(r.aether.say_with("sí", true).unwrap().reply.contains("teclado"));
    assert!(first.writes.lock().unwrap().is_empty());
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.contains("71"));
    assert_eq!(*first.writes.lock().unwrap(), vec![expected]); assert!(second.writes.lock().unwrap().is_empty());
    r.aether.say("sí").unwrap(); assert_eq!(first.writes.lock().unwrap().len(), 1);
    let audit = audits(&r); assert_eq!(audit.len(), 1);
    assert_eq!(audit[0].action_kind, "aether_memory_save"); assert!(audit[0].approved_by_user);
    assert!(audit[0].payload.is_empty()); assert_eq!(audit[0].execution_status, "ok");
    assert!(!serde_json::to_string(&audit).unwrap().contains("long summary"));
}

#[test]
fn memory_save_chat_shows_full_snapshot_and_never_runs_from_model_or_automatic_mode() {
    let mut a = args(); a["content"] = json!("bounded summary ".repeat(400));
    let reply = json!({"say":"save confirmed", "calls":[{"tool":"memory_save","args":a}]}).to_string();
    let r = rig(&[&reply], AutonomySettings { enabled: true, auto_create: true, auto_message: true, auto_spawn: true, ..Default::default() }); let w = writer(Ok(5)); r.aether.set_memory_client(w.clone());
    let outcome = r.aether.say("guarda el hallazgo").unwrap();
    let snapshot = SaveRequest::new("proj-a", "decision", "Use bounded writes", a["content"].as_str().unwrap(), Some("save/approval")).unwrap().snapshot();
    assert!(outcome.reply.contains(&serde_json::to_string_pretty(&snapshot).unwrap()));
    // What the model said is told apart from the question (46a1190d): together they are the whole reply.
    assert_eq!(r.says().join("\n\n"), outcome.reply);
    assert!(w.writes.lock().unwrap().is_empty());
    r.aether.say("sí").unwrap(); assert_eq!(w.writes.lock().unwrap().len(), 1);
}

#[test]
fn memory_save_preserves_long_ordinary_chat_output() {
    let full = "x".repeat(3000);
    let reply = json!({"say":full}).to_string();
    let r = rig(&[&reply], none());
    assert_eq!(r.aether.say("hola").unwrap().reply, full);
    assert_eq!(r.says(), vec![full]);
}

#[test]
fn memory_save_cancel_no_expiry_stop_and_other_answer_never_write() {
    for action in ["no", "cancel", "stop", "expire", "other"] {
        let r = rig(&[r#"{"say":"ok"}"#], none()); let w = writer(Ok(1)); r.aether.set_memory_client(w.clone()); ask(&r, args());
        match action {
            "cancel" => { assert_eq!(r.aether.cancel_turn(), "pending"); },
            "stop" => r.aether.stop_all(),
            "expire" => { if let Some(Pending::Op { expires_at, .. }) = r.aether.pending.lock().unwrap().as_mut() { *expires_at = 0; } },
            "other" => { r.aether.say("otra cosa").unwrap(); },
            _ => { r.aether.say("no").unwrap(); },
        }
        r.aether.say("sí").unwrap(); assert!(w.writes.lock().unwrap().is_empty(), "{action}");
        assert!(audits(&r).is_empty(), "{action}");
    }
}

#[test]
fn memory_save_rejects_unknown_invalid_oversized_and_model_confirmation_without_effects() {
    let r = rig(&[r#"{"say":"ok"}"#], none()); let w = writer(Ok(1)); r.aether.set_memory_client(w.clone());
    let before = serde_json::to_value(r.memory.audit_list(100)).unwrap();
    let mut invalid = vec![Value::Null];
    for key in ["session_id", "scope", "capture_prompt", "confirmed", "all_projects", "transcript"] { let mut a = args(); a[key] = json!(true); invalid.push(a); }
    for key in ["project", "type", "title", "content"] { let mut a = args(); a.as_object_mut().unwrap().remove(key); invalid.push(a); }
    for kind in ["transcript", "bugfix", "config"] { let mut a = args(); a["type"] = json!(kind); invalid.push(a); }
    for (key, value) in [("content", json!("x".repeat(8001))), ("title", json!("x".repeat(201))), ("topic_key", Value::Null), ("content", json!("user: transcript"))] { let mut a = args(); a[key] = value; invalid.push(a); }
    for a in invalid {
        let result = text_of(&r, "memory_save", a); assert!(result.contains("refused"), "{result}");
        assert!(r.aether.pending.lock().unwrap().is_none()); assert!(w.writes.lock().unwrap().is_empty()); assert!(audits(&r).is_empty());
    }
    assert_eq!(serde_json::to_value(r.memory.audit_list(100)).unwrap(), before);
    assert!(RULES.contains("\"tool\":\"memory_save\""));
}

#[test]
fn memory_save_unavailable_uncertain_zero_id_and_pending_preservation() {
    let r = rig(&[r#"{"say":"ok"}"#], none());
    assert!(text_of(&r, "memory_save", args()).contains("conectado")); assert!(r.aether.pending.lock().unwrap().is_none());
    for result in [Err(SaveFailure::Uncertain), Err(SaveFailure::Unsupported), Ok(0)] {
        let w = writer(result); r.aether.set_memory_client(w.clone()); ask(&r, args());
        let reply = r.aether.say("sí").unwrap().reply; assert!(!reply.contains("Hecho"));
        r.aether.say("sí").unwrap(); assert_eq!(w.writes.lock().unwrap().len(), 1);
    }
    r.aether.ask_op(Op::AddRoot { path: "untouched".into() }, vec![]);
    assert!(text_of(&r, "memory_save", args()).contains("refused"));
    assert!(matches!(&*r.aether.pending.lock().unwrap(), Some(Pending::Op { op: Op::AddRoot { path }, .. }) if path == "untouched"));
}
