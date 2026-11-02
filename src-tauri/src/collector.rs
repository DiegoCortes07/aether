//! Local HTTP collector. Binds to 127.0.0.1 only; agents POST hook payloads here.
//!
//! Routes:
//!   GET  /health        -> 200 "ok"
//!   POST /hooks/claude  -> raw Claude Code hook JSON; replies 200 with an empty body
//!                          (an empty 2xx is treated by Claude Code as "no decision").

use crate::adapters::claude::ClaudeAdapter;
use crate::model::AgentEvent;
use std::io::Read;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tiny_http::{Method, Response, Server, StatusCode};

pub const DEFAULT_ADDR: &str = "127.0.0.1:47821";
const MAX_BODY: u64 = 1024 * 1024;

pub type Sink = Arc<dyn Fn(AgentEvent) + Send + Sync>;

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Starts the collector on a background thread and returns the bound address.
pub fn start(addr: &str, sink: Sink) -> Result<SocketAddr, String> {
    let server = Server::http(addr).map_err(|e| format!("cannot bind {addr}: {e}"))?;
    let bound = server
        .server_addr()
        .to_ip()
        .ok_or_else(|| "collector bound to a non-IP address".to_string())?;
    let claude = Arc::new(ClaudeAdapter::new());

    std::thread::spawn(move || {
        for mut req in server.incoming_requests() {
            let status = handle(&mut req, &claude, &sink);
            let _ = req.respond(status);
        }
    });
    Ok(bound)
}

fn handle(
    req: &mut tiny_http::Request,
    claude: &ClaudeAdapter,
    sink: &Sink,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let path = req.url().split('?').next().unwrap_or("").to_string();
    match (req.method(), path.as_str()) {
        (Method::Get, "/health") => Response::from_string("ok"),
        (Method::Post, "/hooks/claude") => {
            let mut body = String::new();
            if req
                .as_reader()
                .take(MAX_BODY)
                .read_to_string(&mut body)
                .is_err()
            {
                return Response::from_string("").with_status_code(StatusCode(400));
            }
            match serde_json::from_str(&body) {
                Ok(payload) => {
                    if let Some(event) = claude.normalize(&payload, now_ms()) {
                        sink(event);
                    }
                    Response::from_string("")
                }
                Err(_) => Response::from_string("").with_status_code(StatusCode(400)),
            }
        }
        _ => Response::from_string("not found").with_status_code(StatusCode(404)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::sync::Mutex;
    use std::time::Duration;

    fn request(addr: SocketAddr, method: &str, path: &str, body: &str) -> (u16, String) {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        write!(
            s,
            "{method} {path} HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        let code = out.split_whitespace().nth(1).unwrap().parse().unwrap();
        let body = out.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
        (code, body)
    }

    fn collect() -> (SocketAddr, Arc<Mutex<Vec<AgentEvent>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s2 = seen.clone();
        let addr = start("127.0.0.1:0", Arc::new(move |e| s2.lock().unwrap().push(e))).unwrap();
        (addr, seen)
    }

    #[test]
    fn health_endpoint_replies_ok() {
        let (addr, _) = collect();
        assert_eq!(request(addr, "GET", "/health", ""), (200, "ok".into()));
    }

    #[test]
    fn claude_hook_post_emits_event_and_returns_empty_2xx() {
        let (addr, seen) = collect();
        let body = r#"{"session_id":"s","cwd":"/p","hook_event_name":"PreToolUse","tool_name":"Bash","tool_use_id":"1","tool_input":{"command":"ls"}}"#;
        let (code, resp) = request(addr, "POST", "/hooks/claude", body);
        assert_eq!((code, resp.as_str()), (200, ""));
        let events = seen.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].tool.as_deref(), Some("Bash"));
    }

    #[test]
    fn invalid_json_is_rejected_without_emitting() {
        let (addr, seen) = collect();
        assert_eq!(request(addr, "POST", "/hooks/claude", "{nope").0, 400);
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn ignored_hook_events_return_200_without_emitting() {
        let (addr, seen) = collect();
        let body = r#"{"session_id":"s","hook_event_name":"ConfigChange"}"#;
        assert_eq!(request(addr, "POST", "/hooks/claude", body).0, 200);
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn unknown_route_is_404() {
        let (addr, _) = collect();
        assert_eq!(request(addr, "GET", "/nope", "").0, 404);
    }
}
