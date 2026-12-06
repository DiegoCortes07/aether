//! JSON-RPC/MCP message handling (odd/tasks/aether-mcp-native.md T0): one incoming message in, the messages to write
//! out, with no engine and no stdio inside. The tools come from a `ToolHost`, so the standalone spike server and the
//! engine bridge share the protocol.
use serde_json::{json, Value};

pub(crate) const PROTOCOL_VERSION: &str = "2025-06-18";
/// The MCP server's name: claude names its tools `mcp__aether__<tool>`.
pub const SERVER_NAME: &str = "aether";
/// A line longer than this is not a request this server reads (the client side uses the same bound).
pub(crate) const MAX_FRAME: usize = 1 << 20;

/// What answers `tools/list` and `tools/call`.
pub(crate) trait ToolHost {
    fn tools(&self) -> Vec<Value>;
    /// The text of the result and whether it is an error.
    fn call(&self, name: &str, args: Value) -> (String, bool);
    /// True once after the tool list changed, then false.
    fn take_list_changed(&self) -> bool { false }
}

/// The JSON-RPC messages to write for `message`, in order. A notification (no `id`) gets none.
pub(crate) fn handle(host: &dyn ToolHost, message: &Value) -> Vec<Value> {
    let Some(id) = message.get("id").cloned() else { return Vec::new() }; // a notification needs no answer
    let mut out = Vec::new();
    if host.take_list_changed() {
        out.push(json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}));
    }
    let method = message["method"].as_str().unwrap_or_default();
    let reply = match method {
        "initialize" => Ok(json!({
            "protocolVersion": message["params"]["protocolVersion"].as_str().unwrap_or(PROTOCOL_VERSION),
            "capabilities": {"tools": {"listChanged": true}},
            "serverInfo": {"name": SERVER_NAME, "version": env!("CARGO_PKG_VERSION")},
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": host.tools()})),
        "tools/call" => {
            let name = message["params"]["name"].as_str().unwrap_or_default();
            let args = match message["params"].get("arguments") { Some(Value::Object(map)) => Value::Object(map.clone()), _ => json!({}) };
            let (text, is_error) = host.call(name, args);
            Ok(json!({"content": [{"type": "text", "text": text}], "isError": is_error}))
        }
        other => Err(json!({"code": -32601, "message": format!("método desconocido: {other}")})),
    };
    out.push(match reply {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": error}),
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    struct Fake { changed: AtomicBool, calls: Mutex<Vec<(String, Value)>> }
    impl Fake {
        fn new() -> Self { Self { changed: AtomicBool::new(false), calls: Mutex::new(Vec::new()) } }
    }
    impl ToolHost for Fake {
        fn tools(&self) -> Vec<Value> { vec![json!({"name": "echo"})] }
        fn call(&self, name: &str, args: Value) -> (String, bool) {
            self.calls.lock().unwrap().push((name.to_owned(), args.clone()));
            if name == "boom" { ("fallo".into(), true) } else { (format!("ok {args}"), false) }
        }
        fn take_list_changed(&self) -> bool { self.changed.swap(false, Ordering::SeqCst) }
    }

    fn request(method: &str, params: Value) -> Value { json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params}) }

    #[test]
    fn initialize_echoes_the_protocol_version_and_advertises_tools() {
        let out = handle(&Fake::new(), &request("initialize", json!({"protocolVersion": "2024-11-05"})));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["id"], 7);
        assert_eq!(out[0]["jsonrpc"], "2.0");
        assert_eq!(out[0]["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(out[0]["result"]["capabilities"], json!({"tools": {"listChanged": true}}));
        assert_eq!(out[0]["result"]["serverInfo"], json!({"name": "aether", "version": env!("CARGO_PKG_VERSION")}));
        let out = handle(&Fake::new(), &request("initialize", json!({})));
        assert_eq!(out[0]["result"]["protocolVersion"], PROTOCOL_VERSION);
    }

    #[test]
    fn ping_answers_an_empty_object() {
        assert_eq!(handle(&Fake::new(), &request("ping", json!({}))), vec![json!({"jsonrpc": "2.0", "id": 7, "result": {}})]);
    }

    #[test]
    fn tools_list_returns_the_hosts_tools() {
        let out = handle(&Fake::new(), &request("tools/list", json!({})));
        assert_eq!(out, vec![json!({"jsonrpc": "2.0", "id": 7, "result": {"tools": [{"name": "echo"}]}})]);
    }

    #[test]
    fn tools_call_returns_text_and_is_error_and_passes_the_arguments() {
        let host = Fake::new();
        let ok = handle(&host, &request("tools/call", json!({"name": "echo", "arguments": {"a": 1}})));
        assert_eq!(ok[0]["result"], json!({"content": [{"type": "text", "text": "ok {\"a\":1}"}], "isError": false}));
        let bad = handle(&host, &request("tools/call", json!({"name": "boom", "arguments": {}})));
        assert_eq!(bad[0]["result"], json!({"content": [{"type": "text", "text": "fallo"}], "isError": true}));
        handle(&host, &request("tools/call", json!({"name": "echo", "arguments": "nope"})));
        handle(&host, &request("tools/call", json!({"name": "echo"})));
        let calls = host.calls.lock().unwrap();
        assert_eq!(calls[0], ("echo".to_owned(), json!({"a": 1})));
        assert_eq!(calls[2], ("echo".to_owned(), json!({})));
        assert_eq!(calls[3], ("echo".to_owned(), json!({})));
    }

    #[test]
    fn a_notification_gets_no_output() {
        let host = Fake::new();
        host.changed.store(true, Ordering::SeqCst);
        assert!(handle(&host, &json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).is_empty());
        assert!(host.changed.load(Ordering::SeqCst), "a notification does not consume the change");
    }

    #[test]
    fn an_unknown_method_is_error_32601() {
        let out = handle(&Fake::new(), &request("resources/list", json!({})));
        assert_eq!(out, vec![json!({"jsonrpc": "2.0", "id": 7, "error": {"code": -32601, "message": "método desconocido: resources/list"}})]);
    }

    #[test]
    fn list_changed_precedes_the_response_exactly_once() {
        let host = Fake::new();
        host.changed.store(true, Ordering::SeqCst);
        let out = handle(&host, &request("tools/list", json!({})));
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}));
        assert_eq!(out[1]["id"], 7);
        assert_eq!(handle(&host, &request("tools/list", json!({}))).len(), 1);
    }
}
