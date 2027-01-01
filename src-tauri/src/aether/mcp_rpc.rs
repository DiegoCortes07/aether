//! JSON-RPC/MCP message handling (odd/tasks/aether-mcp-native.md T0): one incoming message in, the messages to write
//! out, with no engine and no stdio inside. The tools come from a `ToolHost`, so the standalone spike server and the
//! engine bridge share the protocol.
use serde_json::{json, Value};

/// One opaque, bounded PNG produced during a tool call. Its bytes are never formatted or logged.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ToolImage { bytes: Vec<u8> }

impl std::fmt::Debug for ToolImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ToolImage(image/png, {} bytes)", self.bytes.len())
    }
}

impl ToolImage {
    pub(crate) const MAX_BYTES: usize = 384 * 1024;
    pub(crate) const MAX_BASE64_BYTES: usize = Self::MAX_BYTES.div_ceil(3) * 4;

    pub(crate) fn png(bytes: Vec<u8>) -> Option<Self> {
        if bytes.len() > Self::MAX_BYTES || crate::aether::images::sniff(&bytes) != Some("image/png") {
            return None;
        }
        Some(Self { bytes })
    }

    #[cfg(test)]
    pub(crate) fn bytes(&self) -> &[u8] { &self.bytes }

    pub(crate) fn base64(&self) -> String { crate::terminal::base64::encode(&self.bytes) }
}

/// A text result and optional ephemeral images from one tool call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ToolResult {
    pub text: String,
    pub is_error: bool,
    pub images: Vec<ToolImage>,
}

impl ToolResult {
    fn text_only(text: String, is_error: bool) -> Self { Self { text, is_error, images: Vec::new() } }
}

/// Whether the selected direct API model is verified to accept screenshot tool results.
pub(crate) fn supports_screenshot(engine: &str, model: &str) -> bool {
    screenshot_route(engine, model, crate::assistant::models::is_valid)
}

/// Local recommendations must not consult credentials or schedule provider discovery.
/// This is for display only; grants and tool results still use supports_screenshot.
pub(crate) fn seeded_screenshot(engine: &str, model: &str) -> bool {
    screenshot_route(engine, model, crate::assistant::models::is_seeded)
}

fn screenshot_route(engine: &str, model: &str, known: fn(&str, &str) -> bool) -> bool {
    match engine {
        "deepseek" => model == "deepseek-flash",
        "anthropic-api" => model.starts_with("claude-") && known(engine, model),
        _ => false,
    }
}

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
    /// A rich result for callers that can carry ephemeral images. Existing hosts remain text-only.
    fn call_rich(&self, name: &str, args: Value) -> ToolResult {
        let (text, is_error) = self.call(name, args);
        ToolResult::text_only(text, is_error)
    }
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
            let mut rich = host.call_rich(name, args);
            if rich.is_error { rich.images.clear(); }
            let image_budget_ok = rich.images.is_empty() || rich.text.len().checked_mul(6).and_then(|n| {
                rich.images.iter().try_fold(n, |sum, image| {
                    let base64 = image.bytes.len().div_ceil(3).checked_mul(4)?;
                    sum.checked_add(base64)?.checked_add(128)
                })
            }).is_some_and(|n| n <= MAX_FRAME.saturating_sub(128));
            let result = if image_budget_ok {
                let mut content = vec![json!({"type": "text", "text": rich.text})];
                content.extend(rich.images.iter().map(|image| json!({
                    "type":"image", "data":image.base64(), "mimeType":"image/png"
                })));
                let result = json!({"content":content, "isError":rich.is_error});
                if !rich.images.is_empty() && result.to_string().len() + id.to_string().len() + 64 > MAX_FRAME {
                    json!({"content":[{"type":"text", "text":"La imagen del resultado excede el límite seguro y no se envió."}], "isError":true})
                } else { result }
            } else {
                json!({"content":[{"type":"text", "text":"La imagen del resultado excede el límite seguro y no se envió."}], "isError":true})
            };
            Ok(result)
        }
        other => Err(json!({"code": -32601, "message": format!("método desconocido: {other}")})),
    };
    // A call can change the list itself (`more_tools`): the client hears it with its answer, not with the next one.
    if method == "tools/call" && host.take_list_changed() {
        out.push(json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}));
    }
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

    #[test]
    fn bounded_png_tool_images_accept_only_png_under_the_raw_limit() {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend(std::iter::repeat_n(0x41, ToolImage::MAX_BYTES - png.len()));
        let image = ToolImage::png(png.clone()).expect("bounded PNG");
        assert_eq!(image.bytes(), png.as_slice());
        assert!(ToolImage::png(vec![0xFF, 0xD8, 0xFF]).is_none());
        assert!(ToolImage::png(vec![0x41; ToolImage::MAX_BYTES + 1]).is_none());
        assert!(!format!("{image:?}").contains("PNG\\r\\n"));
    }

    #[test]
    fn screenshot_support_is_exactly_gated_by_engine_and_supported_model() {
        assert!(supports_screenshot("deepseek", "deepseek-flash"));
        assert!(!supports_screenshot("deepseek", "deepseek-v4-pro"));
        assert!(supports_screenshot("anthropic-api", "claude-sonnet-5-5"));
        assert!(!supports_screenshot("anthropic-api", "unknown-model"));
        assert!(!supports_screenshot("openai-api", "gpt-6.1-sol"));
        assert!(!supports_screenshot("anthropic-api", "sonnet"));
        assert!(!supports_screenshot("anthropic-api", "claude-not-in-catalog"));
        for engine in ["anthropic-api", "openai-api", "deepseek"] {
            for model in crate::assistant::models::names(engine) {
                assert_eq!(seeded_screenshot(engine, model), supports_screenshot(engine, model), "{engine} {model}");
            }
        }
    }

    struct ImageHost;
    impl ToolHost for ImageHost {
        fn tools(&self) -> Vec<Value> { vec![] }
        fn call(&self, _: &str, _: Value) -> (String, bool) { ("legacy".into(), false) }
        fn call_rich(&self, _: &str, _: Value) -> ToolResult {
            ToolResult { text: "observed".into(), is_error: false, images: vec![ToolImage::png(b"\x89PNG\r\n\x1a\nfixture".to_vec()).unwrap()] }
        }
    }

    #[test]
    fn rich_png_call_returns_an_mcp_image_block_without_changing_legacy_results() {
        let out = handle(&ImageHost, &request("tools/call", json!({"name":"screenshot"})));
        assert_eq!(out[0]["result"]["content"][0], json!({"type":"text", "text":"observed"}));
        assert_eq!(out[0]["result"]["content"][1]["type"], "image");
        assert_eq!(out[0]["result"]["content"][1]["mimeType"], "image/png");
        assert_eq!(out[0]["result"]["isError"], false);
    }
}
