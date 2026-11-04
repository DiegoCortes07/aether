use agent_radar_lib::adapters::claude::ClaudeAdapter;
use serde_json::{json, Value};

#[test]
fn public_opaque_filter_and_unicode_bound() {
    let payload = json!({
        "session_id": "synthetic-session", "hook_event_name": "PostToolUse",
        "tool_response": {
            "data": [
                {"type": "thinking", "thinking": "HIDDEN"},
                {"type": "redacted_thinking", "data": "HIDDEN"},
                {"type": "image_url", "url": "HIDDEN"},
                {"type": "image", "data": "HIDDEN"},
                {"type": "text", "text": "visible", "signature": "HIDDEN"}
            ],
            "signature": "HIDDEN", "thinking": "HIDDEN",
            "image": "HIDDEN", "image_url": "HIDDEN",
            "model": "chair", "provider": "carpenter", "headers": ["Title"]
        }
    });
    let before = payload.to_string();
    let text = ClaudeAdapter::new().normalize_with(&payload, 1, true)
        .unwrap().text.unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), json!({
        "data": [{"type": "text", "text": "visible"}],
        "model": "chair", "provider": "carpenter", "headers": ["Title"]
    }));
    assert_eq!(payload.to_string(), before);
    for (event, field) in [
        ("PreToolUse", "tool_input"),
        ("PostToolUse", "tool_response"),
        ("PostToolUseFailure", "error"),
    ] {
        let payload = json!({"session_id": "synthetic-session",
            "hook_event_name": event, field: "漢".repeat(4001)});
        let text = ClaudeAdapter::new().normalize_with(&payload, 1, true)
            .unwrap().text.unwrap();
        assert!(text == "漢".repeat(4000));
    }
}
