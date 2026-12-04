use super::*;

fn valid() -> String {
    r#"{"schema":"aether.pi-live/v1","observerId":"obs-1","sessionId":"session-1","cwd":"/work","streamId":"stream-1","sequence":1,"kind":"message","phase":"update","text":"hola","truncated":false}"#.into()
}

#[test]
fn accepts_valid_and_preserves_text() {
    let frame = parse(&valid()).unwrap();
    assert_eq!(frame.text, "hola");
    assert_eq!(frame.session_id, "session-1");
}

#[test]
fn rejects_invalid_schema_ids_enums_and_extra_fields() {
    for input in [
        valid().replace("aether.pi-live/v1", "invalid"),
        valid().replace("session-1", "../bad"),
        valid().replace("\"message\"", "\"command\""),
        valid().replace("\"update\"", "\"execute\""),
        valid().replace("\"truncated\":false", "\"truncated\":false,\"action\":\"run\""),
        valid().replace("\"sequence\":1", "\"sequence\":0"),
    ] { assert!(parse(&input).is_err(), "accepted {input}"); }
}

#[test]
fn masks_credentials_and_validates_tool_fields() {
    let secret = "sk-abcdefghijklmnopqrstuvwxyz123456";
    let redacted = parse(&valid().replace("hola", secret)).unwrap();
    assert!(!redacted.text.contains(secret));
    let tool = valid().replace("\"message\"", "\"tool\"")
        .replace("\"truncated\":false", "\"toolName\":\"read\",\"toolCallId\":\"call/1\",\"truncated\":false");
    assert!(parse(&tool).is_ok());
    assert!(parse(&tool.replace(",\"toolCallId\":\"call/1\"", "")).is_err());
}

#[test]
fn parses_node_generated_unicode_boundary_frame() {
    let script = r#"
      const fs = require('node:fs');
      const source = fs.readFileSync('scripts/aether-observer.ts', 'utf8');
      import('data:text/javascript;base64,' + Buffer.from(source).toString('base64')).then(mod => {
        const hooks = {};
        mod.createObserver({on(name, fn) { hooks[name] = fn; }}, {send(frame, done) {
          if (frame.kind === 'message') process.stdout.write(JSON.stringify(frame));
          done(true); return () => {};
        }});
        const ctx = {cwd:'/work', sessionManager:{getSessionId:()=>'session-1'}, hasUI:false};
        hooks.session_start({}, ctx);
        hooks.message_start({message:{content:'x'.repeat(65524)+'😀'+'y'.repeat(100)}}, ctx);
        setTimeout(() => hooks.session_shutdown({}, ctx), 80);
      });
    "#;
    let output = std::process::Command::new("node")
        .args(["-e", script])
        .current_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap())
        .output().expect("node available for wire interoperability test");
    assert!(output.status.success(), "node failed: {}", String::from_utf8_lossy(&output.stderr));
    let json = std::str::from_utf8(&output.stdout).unwrap();
    let frame = parse(json).expect("node-generated frame must parse");
    assert!(frame.truncated);
    assert!(frame.text.encode_utf16().count() <= 65536);
}

#[test]
fn rejects_oversized_body_and_snapshot() {
    assert!(parse(&" ".repeat(1024 * 1024 + 1)).is_err());
    assert!(parse(&valid().replace("hola", &"x".repeat(65537))).is_err());
}

fn frame(session: &str, parent: Option<&str>, kind: Kind, phase: Phase, tool: Option<(&str, &str)>, text: &str) -> Frame {
    Frame {
        schema: "aether.pi-live/v1".into(), observer_id: "obs".into(), session_id: session.into(), parent_session_id: parent.map(str::to_owned),
        cwd: "/work/radar".into(), stream_id: "stream".into(), sequence: 1, kind, phase, text: text.into(),
        tool_name: tool.map(|t| t.0.to_owned()), tool_call_id: tool.map(|t| t.1.to_owned()), truncated: false,
    }
}

#[test]
fn live_frames_become_lifecycle_events_only_with_the_parent_and_no_invented_outcome() {
    use crate::model::{Agent, Kind as EventKind};
    let start = to_event(&frame("kid", Some("orch"), Kind::Session, Phase::Start, None, ""), Agent::Codex, 5).expect("start");
    assert_eq!((start.kind, start.session_id.as_str(), start.parent_session_id.as_deref(), start.ts, start.agent), (EventKind::SessionStart, "kid", Some("orch"), 5, Agent::Codex));
    assert_eq!(start.source.as_deref(), Some(crate::pi_session::SOURCE));
    let end = to_event(&frame("kid", Some("orch"), Kind::Session, Phase::Shutdown, None, ""), Agent::Codex, 6).expect("shutdown");
    assert_eq!(end.kind, EventKind::SessionEnd);
    assert!(end.status.is_none(), "a closed child says nothing about success");
    for (k, p) in [(Kind::Message, Phase::Update), (Kind::Session, Phase::Update), (Kind::Tool, Phase::Update), (Kind::Tool, Phase::Start), (Kind::Tool, Phase::End)] {
        let label = format!("{k:?} {p:?}");
        let tool = (k == Kind::Tool).then_some(("bash", "c1"));
        assert!(to_event(&frame("kid", None, k, p, tool, "cargo test"), Agent::Codex, 9).is_none(), "{label} is not a store event");
    }
}

#[test]
fn live_lifecycle_events_carry_no_text_at_all() {
    use crate::model::Agent;
    let e = to_event(&frame("kid", None, Kind::Session, Phase::Start, None, "secret text"), Agent::Codex, 1).unwrap();
    assert!(e.text.is_none() && e.detail.is_none() && e.tool.is_none() && e.call_id.is_none());
}

fn permission(phase: &str, extra: &str) -> String {
    valid().replace("\"message\"", "\"permission\"").replace("\"update\"", &format!("\"{phase}\""))
        .replace("\"truncated\":false", &format!("{extra}\"truncated\":false"))
}

const WAIT_FIELDS: &str = "\"toolName\":\"bash\",\"toolCallId\":\"call/7\",";

#[test]
fn permission_frames_parse_with_a_tool_and_a_call_and_are_masked() {
    for phase in ["start", "end"] {
        let frame = parse(&permission(phase, WAIT_FIELDS)).unwrap();
        assert_eq!((frame.kind, frame.tool_name.as_deref(), frame.tool_call_id.as_deref()), (Kind::Permission, Some("bash"), Some("call/7")));
    }
    let secret = "sk-abcdefghijklmnopqrstuvwxyz123456";
    let masked = parse(&permission("start", WAIT_FIELDS).replace("hola", secret)).unwrap();
    assert!(!masked.text.contains(secret));
}

#[test]
fn malformed_permission_frames_are_rejected_like_malformed_tool_frames() {
    for input in [
        permission("start", ""),
        permission("start", "\"toolName\":\"bash\","),
        permission("end", "\"toolCallId\":\"call/7\","),
        permission("start", "\"toolName\":\"../x\",\"toolCallId\":\"c\","),
        permission("start", "\"toolName\":\"bash\",\"toolCallId\":\"a b\","),
        permission("shutdown", WAIT_FIELDS),
        permission("start", WAIT_FIELDS).replace("hola", &"x".repeat(65537)),
        permission("start", &format!("{WAIT_FIELDS}\"action\":\"approve\",")),
    ] { assert!(parse(&input).is_err(), "accepted {input}"); }
}

#[test]
fn frames_that_predate_permission_parse_exactly_as_before() {
    let tool = valid().replace("\"message\"", "\"tool\"").replace("\"update\"", "\"start\"")
        .replace("\"truncated\":false", &format!("{WAIT_FIELDS}\"truncated\":false"));
    let frame = parse(&tool).unwrap();
    assert_eq!((frame.kind, frame.phase), (Kind::Tool, Phase::Start));
    assert!(parse(&valid().replace("\"message\"", "\"permissions\"")).is_err());
}

#[test]
fn a_permission_start_becomes_a_permission_request_and_an_end_a_resolution() {
    use crate::model::{Agent, Kind as EventKind};
    let mut start = frame("kid", None, Kind::Permission, Phase::Start, Some(("bash", "call/7")), "rm -rf build");
    start.sequence = 3;
    let ask = to_event(&start, Agent::Codex, 7).expect("request");
    assert_eq!((ask.kind, ask.session_id.as_str(), ask.ts), (EventKind::PermissionRequest, "kid", 7));
    assert_eq!((ask.tool.as_deref(), ask.call_id.as_deref(), ask.detail.as_deref()), (Some("bash"), Some("call/7"), Some("rm -rf build")));
    assert_eq!(ask.source.as_deref(), Some(crate::pi_session::SOURCE));
    assert!(ask.id.ends_with(":3") && ask.text.is_none());
    assert_eq!(ask.confidence, Some(crate::model::Confidence::Native));
    let done = to_event(&frame("kid", None, Kind::Permission, Phase::End, Some(("bash", "call/7")), "approved"), Agent::Codex, 8).expect("resolution");
    assert_eq!((done.kind, done.call_id.as_deref()), (EventKind::PermissionResolved, Some("call/7")));
    assert!(done.detail.is_none() && done.text.is_none(), "a resolution says nothing about the outcome");
    assert_eq!(done.confidence, Some(crate::model::Confidence::Native));
    assert!(to_event(&frame("kid", None, Kind::Permission, Phase::Update, Some(("bash", "c")), ""), Agent::Codex, 9).is_none());
}

#[test]
fn a_permission_request_detail_is_one_bounded_line() {
    use crate::model::Agent;
    let long = format!("first {}\nsecond line", "y".repeat(400));
    let e = to_event(&frame("kid", None, Kind::Permission, Phase::Start, Some(("bash", "c")), &long), Agent::Codex, 1).unwrap();
    let detail = e.detail.unwrap();
    assert!(detail.chars().count() <= 160 && !detail.contains('\n'));
    let empty = to_event(&frame("kid", None, Kind::Permission, Phase::Start, Some(("bash", "c")), ""), Agent::Codex, 1).unwrap();
    assert!(empty.detail.is_none());
}
