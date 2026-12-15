use super::*;
use crate::{model::AgentEvent, store::EventStore, usage::UsageStore};
use std::sync::{Arc, Mutex, atomic::{AtomicUsize, Ordering}};

fn post(addr: std::net::SocketAddr, path: &str, body: &str) -> (u16, String) {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(std::time::Duration::from_secs(3))).unwrap();
    stream.set_write_timeout(Some(std::time::Duration::from_secs(3))).unwrap();
    write!(stream, "POST {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    let (headers, body) = reply.split_once("\r\n\r\n").unwrap();
    (headers.split_whitespace().nth(1).unwrap().parse().unwrap(), body.into())
}

fn inputs(addr: String, starts: Arc<AtomicUsize>, events: Arc<Mutex<Vec<AgentEvent>>>) -> Inputs {
    // Unique, empty synthetic roots confined to the authorized ignored build tree.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target/capture-tests").join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&root).unwrap();
    Inputs {
        addr, offline: true, opencode: false,
        roots: Roots { claude: root.clone(), agy: vec![root.clone()], codex: vec![root.clone()], pi: vec![root] },
        sink: crate::observer::event_sink(Arc::new(EventStore::new(10)), Arc::new(move |e| events.lock().unwrap().push(e))),
        usage: crate::observer::usage_sink(Arc::new(UsageStore::new()), Arc::new(|_| panic!("no quota poll in offline mode"))),
        capture_text: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        origin: crate::claude_origin::ClaudeOrigin::new(Arc::new(|_| false), crate::claude_origin::DEFAULT_HOLD_MS),
        memory: None, ticker: None,
        on_start: Arc::new(move || { starts.fetch_add(1, Ordering::SeqCst); }),
    }
}

fn callbacks() -> Callbacks {
    Callbacks {
        status: Arc::new(|_| panic!("no status input")), live: None,
        opencode_usage: Arc::new(|_| panic!("OpenCode usage remains disabled")),
        oauth: Arc::new(|_| panic!("no OAuth poll in offline mode")),
    }
}

#[test]
fn bind_failure_does_not_enter_producer_startup_or_emit() {
    let _port = crate::collector::port_lock();
    let occupied = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = occupied.local_addr().unwrap().to_string();
    let starts = Arc::new(AtomicUsize::new(0));
    let events = Arc::new(Mutex::new(Vec::new()));
    let error = match start(inputs(addr.clone(), starts.clone(), events.clone()), callbacks()) {
        Err(error) => error,
        Ok(_) => panic!("occupied collector must fail"),
    };
    assert!(error.starts_with(&format!("cannot bind {addr}: ")), "{error}");
    assert_eq!(starts.load(Ordering::SeqCst), 0);
    assert!(events.lock().unwrap().is_empty());
}

#[test]
fn offline_bundle_retains_native_capture_callbacks_and_owned_shutdown() {
    let _port = crate::collector::port_lock();
    let starts = Arc::new(AtomicUsize::new(0));
    let events = Arc::new(Mutex::new(Vec::new()));
    let store = Arc::new(EventStore::new(10));
    let usage = Arc::new(UsageStore::new());
    let statuses = Arc::new(Mutex::new(Vec::new()));
    let frames = Arc::new(Mutex::new(Vec::new()));
    let usage_seen = Arc::new(Mutex::new(Vec::new()));
    let mut input = inputs("127.0.0.1:0".into(), starts.clone(), events.clone());
    let emitted = events.clone();
    input.sink = crate::observer::event_sink(store.clone(), Arc::new(move |e| emitted.lock().unwrap().push(e)));
    let used = usage_seen.clone();
    input.usage = crate::observer::usage_sink(usage.clone(), Arc::new(move |u| used.lock().unwrap().push(u)));
    let mut adapter = callbacks();
    let status_seen = statuses.clone();
    adapter.status = Arc::new(move |s| status_seen.lock().unwrap().push(s));
    let live_seen = frames.clone();
    adapter.live = Some(Arc::new(move |f| live_seen.lock().unwrap().push(f)));
    let mut bundle = start(input, adapter).unwrap();
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    assert!(bundle.collector.local_addr().ip().is_loopback());
    assert!(bundle.native.oauth.is_none() && bundle.native.codex_usage.is_none() && bundle.native.feed.is_none());
    assert_eq!(bundle.native.handles.len(), 2, "offline starts AGY and Codex, not OpenCode");
    // Reuse the native activity public polling interface; never call a real CLI.
    let list = serde_json::json!({"data":[{"id":"capture","time":{"created":1}}]});
    let mut rows = serde_json::json!([]);
    bundle.native.opencode.poll_with(&mut |p| Ok(if p == "/api/session" { list.clone() } else { serde_json::json!({"data":rows}) }));
    rows = serde_json::json!([{"id":"u","type":"user","text":"masked fixture"}]);
    bundle.native.opencode.poll_with(&mut |p| Ok(if p == "/api/session" { list.clone() } else { serde_json::json!({"data":rows}) }));
    let seen = events.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].session_id, "opencode:capture");
    assert_eq!(seen[0].text, None, "the supplied capture flag reaches native watchers");
    assert_eq!(store.snapshot(), seen, "reuse the caller's store and unmodified callback");
    let addr = bundle.collector.local_addr();
    assert_eq!(post(addr, "/usage/claude", r#"{"rate_limits":{"five_hour":{"used_percentage":42}}}"#), (200, String::new()));
    assert_eq!(usage.all(), *usage_seen.lock().unwrap());
    assert_eq!(usage.all()[0].windows[0].used_percent, 42.0);
    assert_eq!(statuses.lock().unwrap().len(), 1);
    assert_eq!(statuses.lock().unwrap()[0].state, crate::usage::ClaudeUsageState::Available);
    let before = usage.all();
    assert_eq!(post(addr, "/usage/claude", "{bad"), (400, String::new()));
    assert_eq!(usage.all(), before);
    assert_eq!(usage_seen.lock().unwrap().len(), 1);
    assert_eq!(statuses.lock().unwrap().len(), 1);
    let frame = r#"{"schema":"aether.pi-live/v1","observerId":"obs","sessionId":"session","cwd":"project","streamId":"stream","sequence":1,"kind":"message","phase":"update","text":"hello","truncated":false}"#;
    assert_eq!(post(addr, "/hooks/pi-live", frame), (200, String::new()));
    assert_eq!(frames.lock().unwrap().len(), 1);
    assert_eq!(serde_json::to_value(&frames.lock().unwrap()[0]).unwrap(), serde_json::from_str::<serde_json::Value>(frame).unwrap());
    // Join in an owned helper so a regression fails within a bounded wait.
    bundle.collector.stop();
    for reader in &bundle.readers { reader.stop(); }
    bundle.native.stop();
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        bundle.collector.join().unwrap();
        for reader in bundle.readers { reader.join().unwrap(); }
        bundle.native.join();
        done.send(()).unwrap();
    });
    wait.recv_timeout(std::time::Duration::from_secs(5)).expect("capture workers must stop and join");
}

fn usage_sink() -> UsageSink {
    crate::observer::usage_sink(Arc::new(UsageStore::new()), Arc::new(|_| panic!("no quota poll in offline mode")))
}

#[test]
fn offline_usage_starts_nothing_and_stop_join_return_immediately() {
    let workers = start_usage(true, usage_sink(), Arc::new(|_| panic!("no OAuth poll in offline mode")));
    assert!(workers.agy.is_none() && workers.codex.is_none() && workers.oauth.is_none());
    // Nothing started, so stopping must not touch AGY's process-global STOPPED flag either.
    workers.stop();
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || { workers.join(); done.send(()).unwrap(); });
    wait.recv_timeout(std::time::Duration::from_secs(2)).expect("empty usage workers join at once");
}

/// Structural pin: `start` reaches the three producers only through `start_usage`, once, after the
/// tailer/Pi readers, gated by `offline` (the owner-mode gating the behavioral tests above pin offline).
#[test]
fn start_launches_usage_producers_only_through_start_usage() {
    let source = include_str!("../capture.rs");
    for spawn in ["agy_usage::spawn(", "codex_usage::spawn_owned(", "claude_oauth_usage::spawn_owned("] {
        assert_eq!(source.matches(spawn).count(), 1, "{spawn} has one spawn seam");
    }
    let (start_body, usage_body) = source.split_once("pub(crate) fn start_usage").unwrap();
    for spawn in ["agy_usage::spawn(", "codex_usage::spawn_owned(", "claude_oauth_usage::spawn_owned("] {
        assert!(!start_body.contains(spawn) && usage_body.contains(spawn), "{spawn} lives in start_usage only");
    }
    assert!(start_body.find("pi.spawn_owned()").unwrap() < start_body.find("start_usage(offline").unwrap());
    assert!(usage_body.contains("if offline"), "start_usage is gated by offline");
    assert_eq!(start_body.matches("start_usage(").count(), 1);
}

/// `agy usage` sometimes starts a child with a console of its own, and the default terminal shows it
/// on the user's desktop; a hidden desktop or window station does not keep it off. So no host polls
/// AGY's quota, and coverage does not claim it.
#[test]
fn no_host_polls_the_agy_quota_and_coverage_does_not_claim_it() {
    assert!(!crate::agy_usage::ENABLED, "the AGY quota poll stays off");
    let source = include_str!("../capture.rs");
    let (_, usage_body) = source.split_once("pub(crate) fn start_usage").unwrap();
    let gate = usage_body.find("if agy_usage::ENABLED").expect("the AGY spawn is gated like OpenCode's");
    assert!(gate < usage_body.find("agy_usage::spawn(").unwrap(), "the gate comes before the spawn");
    let agy = crate::notify::coverage().into_iter().find(|c| c.agent == "agy").unwrap();
    assert!(!agy.quota, "AGY quota is not measured while the poll is off");
}

/// Designed by the independent verifier (adapted to the `take` form): every handle `start_usage`
/// returns lands in the field `NativeWorkers::stop`/`join` already use, AGY stays last in `handles`,
/// and a partial start is owned by a `UsageWorkers` whose `Drop` stops it.
#[test]
fn start_moves_each_usage_handle_into_its_native_worker_field() {
    let source = include_str!("../capture.rs");
    let (start_body, usage_body) = source.split_once("pub(crate) fn start_usage").unwrap();
    for line in [
        "let mut usage = start_usage(offline, usage, callbacks.oauth);",
        "native.handles.extend(usage.agy.take());",
        "native.codex_usage = usage.codex.take();",
        "native.oauth = usage.oauth.take();",
    ] {
        assert_eq!(start_body.matches(line).count(), 1, "{line} appears once in start_with_feed");
    }
    let extend_agy = start_body.find("native.handles.extend(usage.agy.take());").unwrap();
    for earlier in ["native.agy.spawn()", "native.codex.spawn()", "opencode_usage::spawn("] {
        assert!(start_body.find(earlier).unwrap() < extend_agy, "{earlier} is pushed before AGY usage");
    }
    assert!(usage_body.contains("impl Drop for UsageWorkers"), "dropping without join still stops");
    assert!(usage_body.contains("workers.codex = Some(codex_usage::spawn_owned("), "built incrementally");
}
