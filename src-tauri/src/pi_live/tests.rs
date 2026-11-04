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
