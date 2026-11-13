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
fn live_frames_become_lifecycle_events_with_the_parent_and_no_invented_outcome() {
    use crate::model::Kind as EventKind;
    let start = to_event(&frame("kid", Some("orch"), Kind::Session, Phase::Start, None, ""), true, 5).expect("start");
    assert_eq!((start.kind, start.session_id.as_str(), start.parent_session_id.as_deref(), start.ts), (EventKind::SessionStart, "kid", Some("orch"), 5));
    assert_eq!(start.source.as_deref(), Some(crate::pi_session::SOURCE));
    let end = to_event(&frame("kid", Some("orch"), Kind::Session, Phase::Shutdown, None, ""), true, 6).expect("shutdown");
    assert_eq!(end.kind, EventKind::SessionEnd);
    assert!(end.status.is_none(), "a closed child says nothing about success");
    let ts = to_event(&frame("kid", None, Kind::Tool, Phase::Start, Some(("bash", "c1")), "cargo test"), true, 7).unwrap();
    assert_eq!((ts.kind, ts.tool.as_deref(), ts.call_id.as_deref()), (EventKind::ToolStart, Some("bash"), Some("c1")));
    let te = to_event(&frame("kid", None, Kind::Tool, Phase::End, Some(("bash", "c1")), "ok"), true, 8).unwrap();
    assert_eq!((te.kind, te.call_id.as_deref()), (EventKind::ToolEnd, Some("c1")));
    for (k, p) in [(Kind::Message, Phase::Update), (Kind::Session, Phase::Update), (Kind::Tool, Phase::Update)] {
        let is_tool = k == Kind::Tool;
        let label = format!("{k:?} {p:?}");
        let tool = is_tool.then_some(("bash", "c1"));
        assert!(to_event(&frame("kid", None, k, p, tool, "x"), true, 9).is_none(), "{label} is not an event");
    }
}

#[test]
fn live_tool_text_only_with_capture_on_and_always_redacted() {
    let f = parse(&valid().replace("\"message\"", "\"tool\"").replace("\"update\"", "\"start\"").replace("hola", "curl api_key=sk-abcdefghijklmnopqrstuvwxyz123456")
        .replace("\"truncated\":false", "\"toolName\":\"bash\",\"toolCallId\":\"c1\",\"truncated\":false")).unwrap();
    let on = to_event(&f, true, 1).unwrap();
    let shown = format!("{:?} {:?}", on.text, on.detail);
    assert!(shown.contains("curl") && !shown.contains("sk-abcdefghijklmnopqrstuvwxyz123456"), "{shown}");
    let off = to_event(&f, false, 1).unwrap();
    assert!(off.text.is_none() && off.detail.is_none(), "capture off carries no text");
}
