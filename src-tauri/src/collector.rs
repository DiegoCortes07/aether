//! Local HTTP collector. Binds to 127.0.0.1 only; agents POST hook payloads here.
//!
//! Routes:
//!   GET  /health        -> 200 "ok"
//!   POST /hooks/claude  -> raw Claude Code hook JSON; replies 200 with an empty body
//!                          (an empty 2xx is treated by Claude Code as "no decision").
//!   POST /usage/claude  -> the JSON Claude Code passes to a status line command; its
//!                          `rate_limits` become the Claude plan usage. Replies 200, empty body.
//!   POST /hooks/pi-live -> Gentle Shell live frames (only when a live sink is wired).
//!
//! Every POST passes `guarded_body`: loopback peer, no `Origin` (403), `Host: 127.0.0.1:<port>`
//! exactly (403), `Content-Type: application/json` (415) and a body of at most 1 MiB (413).
//! `GET /health` stays open to any loopback caller.

use crate::adapters::claude::ClaudeAdapter;
use crate::claude_origin::{ClaudeOrigin, Release};
use crate::model::AgentEvent;
use crate::tailer::Tailer;
use crate::usage::{parse_claude_statusline, ClaudeStatusSink, ClaudeUsageStatus, UsageSink};
use std::io::Read;
use std::path::Path;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};
use tiny_http::{Method, Response, Server, StatusCode};

pub const DEFAULT_ADDR: &str = "127.0.0.1:47821";
const MAX_BODY: u64 = 1024 * 1024;
/// How often the collector wakes up with no request to release held Claude events.
const TICK: std::time::Duration = std::time::Duration::from_secs(1);

pub type Sink = Arc<dyn Fn(AgentEvent) + Send + Sync>;
pub type LiveSink = Arc<dyn Fn(crate::pi_live::Frame) + Send + Sync>;

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Listener ownership only; tailer and usage workers have separate lifetimes.
///
/// `stop` and Drop only signal. An in-flight body read or synchronous sink can delay
/// exit indefinitely. Cooperative callers may explicitly `join` off their UI thread.
/// No shutdown flush is performed and no external agent is stopped.
#[must_use = "retain the collector to control its lifetime"]
pub struct Collector {
    bound: SocketAddr,
    stopped: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Collector {
    pub fn local_addr(&self) -> SocketAddr { self.bound }

    /// Idempotent, nonblocking signal. Idle receive wakes within `TICK`; active
    /// handlers finish normally before the listener next checks this flag.
    pub fn stop(&self) { self.stopped.store(true, Ordering::Release); }

    /// Signals stop and consumes ownership, waiting for the listener to finish.
    /// May block indefinitely on an incomplete HTTP body or a non-cooperative sink.
    /// Returns the listener's panic, if any. Never call on a GUI thread.
    pub fn join(mut self) -> std::thread::Result<()> {
        self.stop();
        self.worker.take().expect("collector owns its listener").join()
    }

    // Compatibility callers explicitly discard ownership without signalling stop.
    fn detach(mut self) -> SocketAddr {
        self.worker.take();
        self.bound
    }
}

impl Drop for Collector {
    fn drop(&mut self) {
        if self.worker.is_some() { self.stop(); }
        // Dropping JoinHandle detaches; no blocking join or per-stop reaper thread.
    }
}

/// Held for the whole of every test that starts a collector or binds a loopback port to hand to one. A released ephemeral port
/// can be given to the next listener within microseconds, so a test that asserts its port is free again (or that a port it
/// chose is still free) would otherwise see another test's listener on it. Tests in this crate that start a collector
/// serialise through this one lock; it is poison-tolerant, so one failing test never fails the rest.
#[cfg(test)]
pub(crate) fn port_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts a detached compatibility listener and returns the bound address.
/// Retains the legacy process-lifetime behavior; use `start_owned_with_origin`
/// when stop/join ownership is required.
pub fn start(addr: &str, sink: Sink, tailer: Arc<Tailer>, usage: UsageSink) -> Result<SocketAddr, String> {
    start_with_status(addr, sink, tailer, usage, Arc::new(|_| {}))
}

/// Like detached `start`, with a separate connection observation even when no quota is present.
pub fn start_with_status(
    addr: &str,
    sink: Sink,
    tailer: Arc<Tailer>,
    usage: UsageSink,
    status: ClaudeStatusSink,
) -> Result<SocketAddr, String> {
    start_inner(addr, sink, tailer, usage, status, None, ClaudeOrigin::disabled())
}

/// Detached compatibility listener with a live-frame sink.
pub fn start_with_live(addr: &str, sink: Sink, tailer: Arc<Tailer>, usage: UsageSink, status: ClaudeStatusSink, live: LiveSink) -> Result<SocketAddr, String> {
    start_inner(addr, sink, tailer, usage, status, Some(live), ClaudeOrigin::disabled())
}

/// Detached compatibility listener with the Gentle Shell ownership rule for SDK-spawned Claude sessions.
pub fn start_with_origin(addr: &str, sink: Sink, tailer: Arc<Tailer>, usage: UsageSink, status: ClaudeStatusSink, live: Option<LiveSink>, origin: ClaudeOrigin) -> Result<SocketAddr, String> {
    start_inner(addr, sink, tailer, usage, status, live, origin)
}

fn start_inner(addr: &str, sink: Sink, tailer: Arc<Tailer>, usage: UsageSink, status: ClaudeStatusSink, live: Option<LiveSink>, origin: ClaudeOrigin) -> Result<SocketAddr, String> {
    start_owned_with_origin(addr, sink, tailer, usage, status, live, origin).map(Collector::detach)
}

/// Binds before starting the listener; a bind error retains no listener worker.
/// Routes, guards, synchronous sink delivery and origin release order match the
/// detached wrappers. The caller owns the returned stop/join handle.
pub fn start_owned_with_origin(addr: &str, sink: Sink, tailer: Arc<Tailer>, usage: UsageSink, status: ClaudeStatusSink, live: Option<LiveSink>, mut origin: ClaudeOrigin) -> Result<Collector, String> {
    let server = Server::http(addr).map_err(|e| format!("cannot bind {addr}: {e}"))?;
    let bound = server
        .server_addr()
        .to_ip()
        .ok_or_else(|| "collector bound to a non-IP address".to_string())?;
    let claude = Arc::new(ClaudeAdapter::new());

    let stopped = Arc::new(AtomicBool::new(false));
    let stop = stopped.clone();
    let worker = std::thread::spawn(move || {
        while !stop.load(Ordering::Acquire) {
            // The clock, not only requests, ages the held Claude events: a session still unclassified
            // after the wait goes native even when no other request ever arrives.
            let mut req = match server.recv_timeout(TICK) {
                Ok(Some(req)) if !stop.load(Ordering::Acquire) => req,
                Ok(Some(_)) => break,
                Ok(None) => {
                    if stop.load(Ordering::Acquire) { break; }
                    apply(origin.tick(now_ms()), &sink, &tailer);
                    continue;
                }
                Err(_) => break,
            };
            apply(origin.tick(now_ms()), &sink, &tailer);
            let response = if req.method() == &Method::Post && req.url().split('?').next() == Some("/hooks/pi-live") && live.is_some() {
                handle_live(&mut req, bound, live.as_ref().unwrap())
            } else {
                handle(&mut req, bound, &claude, &mut origin, &sink, &tailer, &usage, &status)
            };
            let _ = req.respond(response);
        }
    });
    Ok(Collector { bound, stopped, worker: Some(worker) })
}

type Reply = Response<std::io::Cursor<Vec<u8>>>;

fn apply(releases: Vec<Release>, sink: &Sink, tailer: &Tailer) {
    for release in releases {
        // Follow the session transcript so assistant text shows up live.
        if let Some(p) = release.unwatch { tailer.unwatch(&p); }
        if let Some(p) = release.watch { tailer.watch(&p); }
        for event in release.events { sink(event); }
    }
}

fn reject(code: u16) -> Reply { Response::from_string("").with_status_code(StatusCode(code)) }

/// The guard every POST route shares: a loopback peer, no browser `Origin` (a `no-cors` page cannot
/// forge one away), exactly `Host: 127.0.0.1:<port>`, a JSON content type and a body of at most
/// `MAX_BODY` bytes, which is refused with 413 rather than truncated. Returns the body as text.
fn guarded_body(req: &mut tiny_http::Request, bound: SocketAddr) -> Result<String, Reply> {
    if !req.remote_addr().is_some_and(|a| a.ip().is_loopback()) {
        return Err(reject(403));
    }
    let headers = req.headers();
    let hosts: Vec<_> = headers.iter().filter(|h| h.field.equiv("Host")).collect();
    let types: Vec<_> = headers.iter().filter(|h| h.field.equiv("Content-Type")).collect();
    let expected = format!("127.0.0.1:{}", bound.port());
    if headers.iter().any(|h| h.field.equiv("Origin")) || hosts.len() != 1 || hosts[0].value.as_str() != expected {
        return Err(reject(403));
    }
    if types.len() != 1 || !types[0].value.as_str().split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/json") {
        return Err(reject(415));
    }
    let mut body = Vec::new();
    if req.as_reader().take(MAX_BODY + 1).read_to_end(&mut body).is_err() { return Err(reject(400)); }
    if body.len() > MAX_BODY as usize { return Err(reject(413)); }
    String::from_utf8(body).map_err(|_| reject(400))
}

fn handle_live(req: &mut tiny_http::Request, bound: SocketAddr, sink: &LiveSink) -> Reply {
    let text = match guarded_body(req, bound) { Ok(text) => text, Err(reply) => return reply };
    let text = text.as_str();
    let Ok(frame) = crate::pi_live::parse(text) else { return reject(400) };
    sink(frame);
    Response::from_string("")
}

fn handle(
    req: &mut tiny_http::Request,
    bound: SocketAddr,
    claude: &ClaudeAdapter,
    origin: &mut ClaudeOrigin,
    sink: &Sink,
    tailer: &Tailer,
    usage: &UsageSink,
    status: &ClaudeStatusSink,
) -> Reply {
    let path = req.url().split('?').next().unwrap_or("").to_string();
    match (req.method(), path.as_str()) {
        (Method::Get, "/health") => Response::from_string("ok"),
        (Method::Post, "/hooks/claude") => {
            let body = match guarded_body(req, bound) { Ok(body) => body, Err(reply) => return reply };
            match serde_json::from_str::<serde_json::Value>(&body) {
                Ok(payload) => {
                    let now = now_ms();
                    let event = claude.normalize_with(&payload, now, tailer.capture_text());
                    // Only a transcript inside the allowed root is ever read or followed.
                    let transcript = payload.get("transcript_path").and_then(|v| v.as_str())
                        .map(Path::new).filter(|p| tailer.is_allowed(p)).map(Path::to_path_buf);
                    let session = payload.get("session_id").and_then(|v| v.as_str()).unwrap_or("");
                    let cwd = payload.get("cwd").and_then(|v| v.as_str());
                    // Named by a hook, so never a hook-less session for the tailer's scan, even while `origin` holds it.
                    if let Some(p) = &transcript { tailer.claim(p); }
                    apply(origin.route(session, cwd, transcript, event, now), sink, tailer);
                    Response::from_string("")
                }
                Err(_) => Response::from_string("").with_status_code(StatusCode(400)),
            }
        }
        (Method::Post, "/usage/claude") => {
            let body = match guarded_body(req, bound) { Ok(body) => body, Err(reply) => return reply };
            match serde_json::from_str::<serde_json::Value>(&body) {
                Ok(v) if v.is_object() => {
                    let now = now_ms();
                    let snapshot = parse_claude_statusline(&v, now);
                    status(ClaudeUsageStatus::received(snapshot.is_some(), now));
                    if let Some(u) = snapshot {
                        usage(u);
                    }
                    Response::from_string("")
                }
                Ok(_) => Response::from_string(""),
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

    /// A request as a well-behaved local hook sends it: exact Host, JSON content type, no Origin.
    fn request(addr: SocketAddr, method: &str, path: &str, body: &str) -> (u16, String) {
        raw(addr, method, path, &format!("Host: {addr}\r\nContent-Type: application/json\r\n"), body)
    }

    fn raw(addr: SocketAddr, method: &str, path: &str, headers: &str, body: &str) -> (u16, String) {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        s.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
        write!(s, "{method} {path} HTTP/1.1\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        let code = out.split_whitespace().nth(1).unwrap().parse().unwrap();
        let body = out.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
        (code, body)
    }

    struct WorkerEnded(std::sync::mpsc::Sender<()>);

    impl Drop for WorkerEnded {
        fn drop(&mut self) { let _ = self.0.send(()); }
    }

    // Only the listener retains this usage sink. Its destruction signals worker exit.
    fn owned_at(addr: &str, sink: Sink) -> (Result<Collector, String>, std::sync::mpsc::Receiver<()>) {
        let (tx, ended) = std::sync::mpsc::channel();
        let marker = WorkerEnded(tx);
        let usage: UsageSink = Arc::new(move |_| { let _ = &marker; });
        let tailer = Tailer::new(sink.clone(), Arc::new(std::sync::atomic::AtomicBool::new(false)), std::path::PathBuf::from("unused"));
        (start_owned_with_origin(addr, sink, tailer, usage, Arc::new(|_| {}), None, ClaudeOrigin::disabled()), ended)
    }

    fn owned() -> (Collector, std::sync::mpsc::Receiver<()>) {
        let (owner, ended) = owned_at("127.0.0.1:0", Arc::new(|_| {}));
        (owner.unwrap(), ended)
    }

    fn await_end(ended: std::sync::mpsc::Receiver<()>) {
        ended.recv_timeout(Duration::from_secs(5)).expect("listener must release its sinks");
    }

    #[test]
    fn owned_health_stop_join_releases_port() {
        let _port = super::port_lock();
        let (owner, ended) = owned();
        let addr = owner.local_addr();
        assert_eq!(request(addr, "GET", "/health", ""), (200, "ok".into()));
        owner.stop();
        await_end(ended);
        owner.join().unwrap();
        // The port is an ephemeral one: once the collector lets go of it the kernel may hand it at once to any other test
        // that binds port 0, so one refused bind proves nothing. A collector that kept its listener would never let the
        // bind through, which is what this waits out.
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        let rebound = loop {
            match std::net::TcpListener::bind(addr) {
                Ok(listener) => break listener,
                Err(error) if error.kind() == std::io::ErrorKind::AddrInUse && std::time::Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
                Err(error) => panic!("the collector's port was never free again: {error}"),
            }
        };
        assert_eq!(rebound.local_addr().unwrap(), addr);
    }

    #[test]
    fn owned_idle_stop_is_repeatable() {
        let _port = super::port_lock();
        let (owner, ended) = owned();
        owner.stop();
        owner.stop();
        await_end(ended);
        owner.join().unwrap();
    }

    #[test]
    fn owned_join_requests_stop_itself() {
        let _port = super::port_lock();
        let (owner, ended) = owned();
        let (tx, rx) = std::sync::mpsc::channel();
        let helper = std::thread::spawn(move || { let _ = tx.send(owner.join()); });
        await_end(ended);
        rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        helper.join().unwrap();
    }

    #[test]
    fn owned_drop_signals_idle_listener() {
        let _port = super::port_lock();
        let (owner, ended) = owned();
        drop(owner);
        await_end(ended);
    }

    #[test]
    fn owned_stop_and_drop_do_not_wait_for_inflight_callback() {
        let _port = super::port_lock();
        let (entered_tx, entered) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let released = Mutex::new(released);
        let sink: Sink = Arc::new(move |_| {
            entered_tx.send(()).unwrap();
            // Release on timeout/disconnect too, so a failing assertion cannot trap the worker.
            let _ = released.lock().unwrap().recv_timeout(Duration::from_secs(5));
        });
        let (owner, ended) = owned_at("127.0.0.1:0", sink);
        let owner = owner.unwrap();
        let addr = owner.local_addr();
        let client = std::thread::spawn(move || request(addr, "POST", "/hooks/claude",
            r#"{"session_id":"owned","hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"ls"}}"#));
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        owner.stop();
        owner.stop();
        drop(owner); // Must return while the callback is waiting for this thread.
        release.send(()).unwrap();
        assert_eq!(client.join().unwrap(), (200, "".into()));
        await_end(ended);
    }

    #[test]
    fn owned_bind_failure_releases_sinks_without_starting_listener() {
        let _port = super::port_lock();
        let occupied = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = occupied.local_addr().unwrap();
        let (result, ended) = owned_at(&addr.to_string(), Arc::new(|_| panic!("no worker on failed bind")));
        assert!(result.err().unwrap().starts_with(&format!("cannot bind {addr}: ")));
        ended.try_recv().unwrap(); // Error returns synchronously, retaining no worker sink.
    }

    /// Every way a POST can fail the shared guard, with the status it must get.
    fn guard_rejections(addr: SocketAddr, valid: &str) -> Vec<(String, String, u16)> {
        let host = format!("Host: {addr}\r\n");
        let json = "Content-Type: application/json\r\n";
        vec![
            (format!("{host}{json}Origin: http://localhost\r\n"), valid.to_string(), 403),
            (format!("{host}{json}Origin: null\r\n"), valid.to_string(), 403),
            (format!("Host: evil.example\r\n{json}"), valid.to_string(), 403),
            (format!("Host: localhost:{}\r\n{json}", addr.port()), valid.to_string(), 403),
            (format!("{host}Content-Type: text/plain\r\n"), valid.to_string(), 415),
            (host.clone(), valid.to_string(), 415),
            (format!("{host}{json}"), "x".repeat(MAX_BODY as usize + 1), 413),
        ]
    }

    #[test]
    fn claude_hook_post_is_guarded_like_the_live_route() {
        let _port = super::port_lock();
        let (addr, seen) = collect();
        let valid = r#"{"session_id":"s","cwd":"/p","hook_event_name":"PreToolUse","tool_name":"Bash","tool_use_id":"1","tool_input":{"command":"ls"}}"#;
        for (headers, body, code) in guard_rejections(addr, valid) {
            assert_eq!(raw(addr, "POST", "/hooks/claude", &headers, &body).0, code, "{headers}");
        }
        assert!(seen.lock().unwrap().is_empty(), "a rejected hook emits nothing");
        assert_eq!(request(addr, "POST", "/hooks/claude", valid).0, 200);
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn claude_usage_post_is_guarded_like_the_live_route() {
        let _port = super::port_lock();
        let used = Arc::new(Mutex::new(Vec::new()));
        let statuses = Arc::new(Mutex::new(Vec::new()));
        let (u2, s2) = (used.clone(), statuses.clone());
        let sink: Sink = Arc::new(|_| {});
        let tailer = Tailer::new(sink.clone(), Arc::new(std::sync::atomic::AtomicBool::new(false)), std::path::PathBuf::from("unused"));
        let addr = start_with_status("127.0.0.1:0", sink, tailer,
            Arc::new(move |u| u2.lock().unwrap().push(u)),
            Arc::new(move |s| s2.lock().unwrap().push(s))).unwrap();
        let valid = r#"{"rate_limits":{"five_hour":{"used_percentage":42}}}"#;
        for (headers, body, code) in guard_rejections(addr, valid) {
            assert_eq!(raw(addr, "POST", "/usage/claude", &headers, &body).0, code, "{headers}");
        }
        assert!(used.lock().unwrap().is_empty() && statuses.lock().unwrap().is_empty(), "a rejected status line changes nothing");
        assert_eq!(request(addr, "POST", "/usage/claude", valid).0, 200);
        assert_eq!(used.lock().unwrap().len(), 1);
    }

    #[test]
    fn health_stays_open_on_loopback_without_origin() {
        let _port = super::port_lock();
        let (addr, _) = collect();
        assert_eq!(raw(addr, "GET", "/health", "Host: anything\r\n", ""), (200, "ok".into()));
    }

    type Harness = (SocketAddr, Arc<Mutex<Vec<AgentEvent>>>, Arc<Tailer>, std::path::PathBuf);

    fn collect_with_tailer() -> Harness {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s2 = seen.clone();
        let sink: Sink = Arc::new(move |e| s2.lock().unwrap().push(e));
        let root = std::env::temp_dir().join(format!("agent-radar-coll-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let tailer = Tailer::new(
            sink.clone(),
            Arc::new(std::sync::atomic::AtomicBool::new(true)),
            root.clone(),
        );
        let addr = start("127.0.0.1:0", sink, tailer.clone(), Arc::new(|_| {})).unwrap();
        (addr, seen, tailer, root)
    }

    fn collect() -> (SocketAddr, Arc<Mutex<Vec<AgentEvent>>>) {
        let (addr, seen, _, _) = collect_with_tailer();
        (addr, seen)
    }

    #[test]
    fn live_route_validates_before_emitting() {
        let _port = super::port_lock();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let copy = seen.clone();
        let sink: Sink = Arc::new(|_| {});
        let root = std::env::temp_dir().join(format!("aether-live-{}", uuid::Uuid::new_v4()));
        let tailer = Tailer::new(sink.clone(), Arc::new(std::sync::atomic::AtomicBool::new(false)), root);
        let addr = start_with_live("127.0.0.1:0", sink, tailer, Arc::new(|_| {}), Arc::new(|_| {}), Arc::new(move |f| copy.lock().unwrap().push(f))).unwrap();
        let body = r#"{"schema":"aether.pi-live/v1","observerId":"obs","sessionId":"session","cwd":"project","streamId":"stream","sequence":1,"kind":"message","phase":"update","text":"hello","truncated":false}"#;
        let send = |host: &str, typ: &str, extra: &str, payload: &str| {
            let mut s = TcpStream::connect(addr).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            write!(s, "POST /hooks/pi-live HTTP/1.1\r\nHost: {host}\r\nContent-Type: {typ}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len()).unwrap();
            let mut response = String::new(); s.read_to_string(&mut response).unwrap();
            response.split_whitespace().nth(1).unwrap().parse::<u16>().unwrap()
        };
        let host = addr.to_string();
        assert_eq!(send(&host, "application/json", "", body), 200);
        assert_eq!(seen.lock().unwrap()[0].text, "hello");
        assert_eq!(send(&host, "application/json", "Origin: http://localhost\r\n", body), 403);
        assert_eq!(send("evil.example", "application/json", "", body), 403);
        assert_eq!(send(&host, "text/plain", "", body), 415);
        assert_eq!(send(&host, "application/json", "", "{"), 400);
        assert_eq!(send(&host, "application/json", "", &body.replace("aether.pi-live/v1", "unknown")), 400);
        assert_eq!(send(&host, "application/json", "", &"x".repeat(MAX_BODY as usize + 1)), 413);
        assert_eq!(seen.lock().unwrap().len(), 1);
        let ask = body.replace("\"message\"", "\"permission\"").replace("\"update\"", "\"start\"")
            .replace("\"truncated\":false", "\"toolName\":\"bash\",\"toolCallId\":\"c1\",\"truncated\":false");
        assert_eq!(send(&host, "application/json", "", &ask), 200);
        assert_eq!(seen.lock().unwrap()[1].kind, crate::pi_live::Kind::Permission);
        assert_eq!(send(&host, "application/json", "", &ask.replace("\"toolCallId\":\"c1\",", "")), 400);
        assert_eq!(seen.lock().unwrap().len(), 2, "a malformed permission frame emits nothing");
    }

    #[test]
    fn health_endpoint_replies_ok() {
        let _port = super::port_lock();
        let (addr, _) = collect();
        assert_eq!(request(addr, "GET", "/health", ""), (200, "ok".into()));
    }

    #[test]
    fn claude_hook_post_emits_event_and_returns_empty_2xx() {
        let _port = super::port_lock();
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
        let _port = super::port_lock();
        let (addr, seen) = collect();
        assert_eq!(request(addr, "POST", "/hooks/claude", "{nope").0, 400);
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn ignored_hook_events_return_200_without_emitting() {
        let _port = super::port_lock();
        let (addr, seen) = collect();
        let body = r#"{"session_id":"s","hook_event_name":"ConfigChange"}"#;
        assert_eq!(request(addr, "POST", "/hooks/claude", body).0, 200);
        assert!(seen.lock().unwrap().is_empty());
    }

    fn transcript_hook_body(file: &std::path::Path) -> String {
        format!(
            r#"{{"session_id":"s","hook_event_name":"SessionStart","transcript_path":{}}}"#,
            serde_json::to_string(&file.to_string_lossy()).unwrap()
        )
    }

    #[test]
    fn hook_with_allowed_transcript_path_starts_following_it() {
        let _port = super::port_lock();
        let (addr, seen, tailer, root) = collect_with_tailer();
        let file = root.join("s.jsonl");
        let body = transcript_hook_body(&file);
        assert_eq!(request(addr, "POST", "/hooks/claude", &body).0, 200);
        assert!(tailer.is_watching(&file));
        let line = r#"{"type":"assistant","sessionId":"s","message":{"content":[{"type":"text","text":"hola"}]}}"#;
        std::fs::write(&file, format!("{line}
")).unwrap();
        tailer.poll_once();
        let kinds: Vec<_> = seen.lock().unwrap().iter().map(|e| e.kind).collect();
        assert!(kinds.contains(&crate::model::Kind::Message));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn hook_with_transcript_path_outside_the_allowed_root_is_not_followed() {
        let _port = super::port_lock();
        let (addr, _, tailer, root) = collect_with_tailer();
        let outside = std::env::temp_dir().join("agent-radar-outside.jsonl");
        let body = transcript_hook_body(&outside);
        assert_eq!(request(addr, "POST", "/hooks/claude", &body).0, 200);
        assert!(!tailer.is_watching(&outside));
        let _ = std::fs::remove_dir_all(root);
    }

    // --- SDK sessions spawned by Gentle Shell ---------------------------------------------------

    fn collect_gentle(gentle_cwd: &'static str, hold_ms: u64) -> Harness {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s2 = seen.clone();
        let sink: Sink = Arc::new(move |e| s2.lock().unwrap().push(e));
        let root = std::env::temp_dir().join(format!("agent-radar-coll-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let tailer = Tailer::new(sink.clone(), Arc::new(std::sync::atomic::AtomicBool::new(true)), root.clone());
        let origin = ClaudeOrigin::new(Arc::new(move |cwd| cwd == gentle_cwd), hold_ms);
        let addr = start_with_origin("127.0.0.1:0", sink, tailer.clone(), Arc::new(|_| {}), Arc::new(|_| {}), None, origin).unwrap();
        (addr, seen, tailer, root)
    }

    fn hook(addr: SocketAddr, session: &str, cwd: &str, name: &str, file: &std::path::Path) {
        let body = format!(
            r#"{{"session_id":"{session}","cwd":"{cwd}","hook_event_name":"{name}","tool_name":"Bash","tool_use_id":"t","tool_input":{{"command":"ls"}},"transcript_path":{}}}"#,
            serde_json::to_string(&file.to_string_lossy()).unwrap()
        );
        assert_eq!(request(addr, "POST", "/hooks/claude", &body).0, 200);
    }

    fn write_transcript(file: &std::path::Path, entrypoint: Option<&str>) {
        let mut text = String::from("{\"type\":\"queue-operation\",\"operation\":\"enqueue\"}\n");
        if let Some(e) = entrypoint {
            text.push_str(&format!("{{\"type\":\"user\",\"entrypoint\":\"{e}\",\"message\":{{\"content\":\"x\"}}}}\n"));
        }
        std::fs::write(file, text).unwrap();
    }

    fn kinds(seen: &Arc<Mutex<Vec<AgentEvent>>>) -> Vec<crate::model::Kind> {
        seen.lock().unwrap().iter().map(|e| e.kind).collect()
    }

    #[test]
    fn gentle_shell_sdk_session_is_dropped_including_events_held_before_the_entrypoint_existed() {
        let _port = super::port_lock();
        use crate::model::Kind;
        let (addr, seen, tailer, root) = collect_gentle("/gs", 60_000);
        let file = root.join("sdk.jsonl");
        write_transcript(&file, None);
        hook(addr, "sdk", "/gs", "SessionStart", &file);
        assert!(seen.lock().unwrap().is_empty(), "unclassified events are held, not emitted");
        assert!(!tailer.is_watching(&file));
        write_transcript(&file, Some("sdk-ts"));
        hook(addr, "sdk", "/gs", "PreToolUse", &file);
        hook(addr, "sdk", "/gs", "Stop", &file);
        assert!(seen.lock().unwrap().is_empty(), "{:?}", kinds(&seen));
        assert!(!tailer.is_watching(&file));
        let _ = std::fs::remove_dir_all(root);
        let _ = Kind::Prompt;
    }

    /// odd/tasks/aether-haiku-latency-live-detection.md S4 (verifier blocker): a hooked session held in a folder with a
    /// live Gentle Shell is never also taken by the tailer's scan for hook-less sessions, so nothing is emitted twice.
    #[test]
    fn a_held_hooked_session_is_never_taken_by_the_scan_and_its_events_are_not_duplicated() {
        let _port = super::port_lock();
        use crate::model::Kind;
        let (addr, seen, tailer, root) = collect_gentle("/gs", 60_000);
        tailer.discovery_clock(now_ms().saturating_sub(5_000), 0);
        let dir = root.join("C--gs");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("held.jsonl");
        hook(addr, "held", "/gs", "SessionStart", &file);
        // A whole transcript head, as the scan would take it: entrypoint, session and folder.
        std::fs::write(&file, "{\"type\":\"user\",\"entrypoint\":\"cli\",\"sessionId\":\"held\",\"cwd\":\"/gs\",\"message\":{\"content\":\"haz x\"}}\n").unwrap();
        tailer.discover_once();
        tailer.poll_once();
        assert!(!tailer.is_watching(&file), "held by the origin, claimed by its hook");
        assert!(seen.lock().unwrap().is_empty(), "{:?}", kinds(&seen));
        hook(addr, "held", "/gs", "PreToolUse", &file);
        tailer.discover_once();
        tailer.poll_once();
        assert_eq!(kinds(&seen), vec![Kind::SessionStart, Kind::ToolStart]);
        assert!(tailer.is_watching(&file));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn cli_session_releases_held_events_in_order_and_is_followed() {
        let _port = super::port_lock();
        use crate::model::Kind;
        let (addr, seen, tailer, root) = collect_gentle("/gs", 60_000);
        let file = root.join("cli.jsonl");
        write_transcript(&file, None);
        hook(addr, "cli", "/gs", "SessionStart", &file);
        assert!(seen.lock().unwrap().is_empty());
        write_transcript(&file, Some("cli"));
        hook(addr, "cli", "/gs", "PreToolUse", &file);
        assert_eq!(kinds(&seen), vec![Kind::SessionStart, Kind::ToolStart]);
        assert!(tailer.is_watching(&file));
        hook(addr, "cli", "/gs", "Stop", &file);
        assert_eq!(kinds(&seen), vec![Kind::SessionStart, Kind::ToolStart, Kind::TurnEnd]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn sdk_session_without_a_gentle_shell_session_in_its_cwd_behaves_as_before() {
        let _port = super::port_lock();
        use crate::model::Kind;
        let (addr, seen, tailer, root) = collect_gentle("/gs", 60_000);
        let file = root.join("other.jsonl");
        write_transcript(&file, Some("sdk-ts"));
        hook(addr, "other", "/elsewhere", "SessionStart", &file);
        hook(addr, "other", "/elsewhere", "PreToolUse", &file);
        assert_eq!(kinds(&seen), vec![Kind::SessionStart, Kind::ToolStart]);
        assert!(tailer.is_watching(&file));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn unresolved_session_is_released_in_order_after_the_bounded_wait() {
        let _port = super::port_lock();
        use crate::model::Kind;
        let (addr, seen, tailer, root) = collect_gentle("/gs", 200);
        let file = root.join("late.jsonl");
        write_transcript(&file, None);
        hook(addr, "late", "/gs", "SessionStart", &file);
        hook(addr, "late", "/gs", "PreToolUse", &file);
        assert!(seen.lock().unwrap().is_empty());
        std::thread::sleep(Duration::from_millis(400));
        // Any request ages the buffer; the release does not need a hook from that session.
        assert_eq!(request(addr, "GET", "/health", "").0, 200);
        assert_eq!(kinds(&seen), vec![Kind::SessionStart, Kind::ToolStart]);
        assert!(tailer.is_watching(&file));
        // Released but undecided: a hook whose transcript still says nothing is emitted at once.
        hook(addr, "late", "/gs", "Stop", &file);
        assert_eq!(kinds(&seen).len(), 3);
        assert!(tailer.is_watching(&file));
        // The entrypoint shows up after the release: the session is reclassified and folded.
        write_transcript(&file, Some("sdk-ts"));
        hook(addr, "late", "/gs", "PreToolUse", &file);
        assert_eq!(kinds(&seen), vec![Kind::SessionStart, Kind::ToolStart, Kind::TurnEnd, Kind::SessionEnd]);
        assert!(!tailer.is_watching(&file));
        hook(addr, "late", "/gs", "Stop", &file);
        assert_eq!(kinds(&seen).len(), 4, "dropped from then on, the closing event is not repeated");
        let end = seen.lock().unwrap().last().cloned().unwrap();
        assert_eq!(end.detail.as_deref(), Some(crate::claude_origin::FOLDED_DETAIL));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_interactive_entrypoint_after_the_release_stays_native_and_is_never_folded() {
        let _port = super::port_lock();
        use crate::model::Kind;
        let (addr, seen, tailer, root) = collect_gentle("/gs", 200);
        let file = root.join("late-cli.jsonl");
        write_transcript(&file, None);
        hook(addr, "lc", "/gs", "SessionStart", &file);
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(request(addr, "GET", "/health", "").0, 200);
        write_transcript(&file, Some("cli"));
        hook(addr, "lc", "/gs", "PreToolUse", &file);
        hook(addr, "lc", "/gs", "Stop", &file);
        assert_eq!(kinds(&seen), vec![Kind::SessionStart, Kind::ToolStart, Kind::TurnEnd]);
        assert!(tailer.is_watching(&file));
        let _ = std::fs::remove_dir_all(root);
    }

    fn collect_gentle_toggle(live: Arc<std::sync::atomic::AtomicBool>, hold_ms: u64) -> Harness {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s2 = seen.clone();
        let sink: Sink = Arc::new(move |e| s2.lock().unwrap().push(e));
        let root = std::env::temp_dir().join(format!("agent-radar-coll-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let tailer = Tailer::new(sink.clone(), Arc::new(std::sync::atomic::AtomicBool::new(true)), root.clone());
        let origin = ClaudeOrigin::new(Arc::new(move |cwd| cwd == "/gs" && live.load(std::sync::atomic::Ordering::SeqCst)), hold_ms);
        let addr = start_with_origin("127.0.0.1:0", sink, tailer.clone(), Arc::new(|_| {}), Arc::new(|_| {}), None, origin).unwrap();
        (addr, seen, tailer, root)
    }

    #[test]
    fn an_sdk_session_first_seen_before_gentle_shell_is_live_is_untailed_once_it_is() {
        let _port = super::port_lock();
        use crate::model::Kind;
        let live = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (addr, seen, tailer, root) = collect_gentle_toggle(live.clone(), 60_000);
        let file = root.join("early.jsonl");
        write_transcript(&file, Some("sdk-ts"));
        hook(addr, "early", "/gs", "SessionStart", &file);
        assert_eq!(kinds(&seen), vec![Kind::SessionStart], "Gentle Shell is not live yet: native");
        assert!(tailer.is_watching(&file));
        live.store(true, std::sync::atomic::Ordering::SeqCst);
        hook(addr, "early", "/gs", "PreToolUse", &file);
        hook(addr, "early", "/gs", "Stop", &file);
        assert_eq!(kinds(&seen), vec![Kind::SessionStart, Kind::SessionEnd], "no further events, one closing event");
        assert!(!tailer.is_watching(&file), "the transcript is no longer tailed");
        let events = seen.lock().unwrap().clone();
        let rows = crate::assistant::session_rows(&events);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].ended, "the leaked row is closed");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_sdk_session_with_no_live_gentle_shell_is_never_closed() {
        let _port = super::port_lock();
        use crate::model::Kind;
        let live = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (addr, seen, tailer, root) = collect_gentle_toggle(live, 60_000);
        let file = root.join("own.jsonl");
        write_transcript(&file, Some("sdk-ts"));
        for name in ["SessionStart", "PreToolUse", "Stop"] {
            hook(addr, "own", "/gs", name, &file);
        }
        assert_eq!(kinds(&seen), vec![Kind::SessionStart, Kind::ToolStart, Kind::TurnEnd]);
        assert!(tailer.is_watching(&file));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_interactive_session_first_seen_before_gentle_shell_is_live_is_never_untailed() {
        let _port = super::port_lock();
        use crate::model::Kind;
        let live = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (addr, seen, tailer, root) = collect_gentle_toggle(live.clone(), 60_000);
        let file = root.join("early-cli.jsonl");
        write_transcript(&file, Some("cli"));
        hook(addr, "c", "/gs", "SessionStart", &file);
        live.store(true, std::sync::atomic::Ordering::SeqCst);
        hook(addr, "c", "/gs", "PreToolUse", &file);
        assert_eq!(kinds(&seen), vec![Kind::SessionStart, Kind::ToolStart]);
        assert!(tailer.is_watching(&file));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_held_event_is_released_by_the_clock_without_any_further_request() {
        let _port = super::port_lock();
        use crate::model::Kind;
        let (addr, seen, tailer, root) = collect_gentle("/gs", 200);
        let file = root.join("alone.jsonl");
        write_transcript(&file, None);
        hook(addr, "alone", "/gs", "SessionStart", &file);
        assert!(seen.lock().unwrap().is_empty());
        let deadline = std::time::Instant::now() + Duration::from_millis(3_000);
        while seen.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(kinds(&seen), vec![Kind::SessionStart]);
        assert!(tailer.is_watching(&file));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn held_buffers_are_bounded_per_session_and_in_session_count() {
        let _port = super::port_lock();
        use crate::claude_origin::{MAX_HELD_EVENTS, MAX_HELD_SESSIONS};
        let (addr, seen, _, root) = collect_gentle("/gs", 60_000);
        let file = root.join("flood.jsonl");
        write_transcript(&file, None);
        for _ in 0..MAX_HELD_EVENTS {
            hook(addr, "flood", "/gs", "PreToolUse", &file);
        }
        assert!(seen.lock().unwrap().is_empty());
        hook(addr, "flood", "/gs", "PreToolUse", &file);
        assert_eq!(seen.lock().unwrap().len(), MAX_HELD_EVENTS + 1, "overflow fails open, in order, nothing lost");
        seen.lock().unwrap().clear();
        for i in 0..=MAX_HELD_SESSIONS {
            hook(addr, &format!("s{i}"), "/gs", "SessionStart", &file);
        }
        // The oldest held session was released to make room; the rest are still held.
        let got = seen.lock().unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].session_id, "s0");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn claude_status_line_post_updates_plan_usage() {
        let _port = super::port_lock();
        let used = Arc::new(Mutex::new(Vec::new()));
        let u2 = used.clone();
        let sink: Sink = Arc::new(|_| {});
        let root = std::env::temp_dir().join(format!("agent-radar-usage-{}", uuid::Uuid::new_v4()));
        let tailer = Tailer::new(sink.clone(), Arc::new(std::sync::atomic::AtomicBool::new(true)), root);
        let addr = start("127.0.0.1:0", sink, tailer, Arc::new(move |u| u2.lock().unwrap().push(u))).unwrap();
        let body = r#"{"session_id":"s","rate_limits":{"five_hour":{"used_percentage":42,"resets_at":1793600000},"seven_day":{"used_percentage":7,"resets_at":1793900000}}}"#;
        assert_eq!(request(addr, "POST", "/usage/claude", body), (200, "".into()));
        // A status line input without rate_limits (API accounts, first moments of a session) is fine.
        assert_eq!(request(addr, "POST", "/usage/claude", r#"{"session_id":"s"}"#).0, 200);
        assert_eq!(request(addr, "POST", "/usage/claude", "{nope").0, 400);
        let got = used.lock().unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].windows[0].used_percent, 42.0);
    }

    #[test]
    fn claude_connection_is_observed_without_fabricating_or_erasing_quota() {
        let _port = super::port_lock();
        let used = Arc::new(crate::usage::UsageStore::new());
        let statuses = Arc::new(Mutex::new(Vec::new()));
        let u2 = used.clone();
        let s2 = statuses.clone();
        let sink: Sink = Arc::new(|_| {});
        // No transcript is watched or written in this test.
        let tailer = Tailer::new(sink.clone(), Arc::new(std::sync::atomic::AtomicBool::new(false)), std::path::PathBuf::from("unused"));
        let addr = start_with_status("127.0.0.1:0", sink, tailer,
            Arc::new(move |u| u2.set(u)),
            Arc::new(move |s| s2.lock().unwrap().push(s))).unwrap();
        let post = |body| request(addr, "POST", "/usage/claude", body);
        assert_eq!(post(r#"{"session_id":"synthetic"}"#), (200, "".into()));
        assert!(used.all().is_empty());
        assert_eq!(statuses.lock().unwrap()[0].state, crate::usage::ClaudeUsageState::ConnectedWithoutLimits);
        assert_eq!(post(r#"{"rate_limits":{"five_hour":{"used_percentage":42}}}"#), (200, "".into()));
        let snapshot = used.all();
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].windows[0].used_percent, 42.0);
        assert_eq!(statuses.lock().unwrap()[1].state, crate::usage::ClaudeUsageState::Available);
        assert_eq!(post(r#"{"session_id":"synthetic"}"#), (200, "".into()));
        assert_eq!(used.all(), snapshot);
        let before = statuses.lock().unwrap().clone();
        assert!(before.iter().all(|s| s.last_received_ms.is_some()));
        // Neither malformed JSON nor non-object JSON proves a status-line connection.
        for (body, code) in [("{nope", 400), ("null", 200), ("[]", 200), ("42", 200), ("true", 200), (r#""ignored""#, 200)] {
            assert_eq!(post(body), (code, "".into()));
            assert_eq!(*statuses.lock().unwrap(), before);
            assert_eq!(used.all(), snapshot);
        }
    }

    #[test]
    fn unknown_route_is_404() {
        let _port = super::port_lock();
        let (addr, _) = collect();
        assert_eq!(request(addr, "GET", "/nope", "").0, 404);
    }
}
