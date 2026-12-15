use super::*;
use crate::observer::api::{dispatch, dispatch_with, Inputs, Request, Response};
use crate::observer::capture::Roots;
use std::path::PathBuf;

/// Temp root removed on drop, so tests do not leak directories under `target`.
pub(crate) struct Temp(pub(crate) PathBuf);
impl AsRef<std::path::Path> for Temp {
    fn as_ref(&self) -> &std::path::Path { &self.0 }
}
impl std::ops::Deref for Temp {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf { &self.0 }
}
impl Drop for Temp {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}
use std::time::Duration;

// Synthetic, empty roots and an ephemeral collector address: no user data, no port 47821.
pub(crate) fn temp() -> Temp {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("observer-headless-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&path).unwrap();
    Temp(path)
}

pub(crate) fn config(base: &std::path::Path, capture_text: bool) -> Config {
    let dir = |name: &str| { let p = base.join(name); std::fs::create_dir_all(&p).unwrap(); p };
    Config {
        addr: "127.0.0.1:0".into(),
        roots: Roots { claude: dir("claude"), agy: vec![dir("agy")], codex: vec![dir("codex")], pi: vec![dir("pi")] },
        capture_text,
        // Never the real credentialed/network pollers or OpenCode CLI in tests.
        usage_pollers: false,
        opencode: false,
    }
}

fn post(addr: std::net::SocketAddr, path: &str, body: &str) -> u16 {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    write!(stream, "POST {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply.split_whitespace().nth(1).unwrap().parse().unwrap()
}

const SESSION_END: &str = r#"{"session_id":"s","cwd":"/p","hook_event_name":"SessionEnd"}"#;

/// Joins in a helper thread so a regression fails within a bounded wait.
fn stop_bounded(headless: Headless) {
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || { headless.stop(); done.send(()).unwrap(); });
    wait.recv_timeout(Duration::from_secs(10)).expect("headless observer must stop and join");
}

fn events_after(headless: &Headless) -> Vec<crate::model::AgentEvent> {
    let inputs = Inputs { events: headless.events(), usage: headless.usage(), status: headless.status().status };
    match dispatch(&Request::EventsAfter { cursor: None, limit: 10 }, &inputs) {
        Response::Events { page, .. } => page.events.into_iter().map(|e| e.event).collect(),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn agy_existing_recent_observation_reaches_headless_store_without_resurrection() {
    let _port = crate::collector::port_lock();
    use crate::model::{Agent, AgentEvent, Kind};
    // This fixture lives in the task's isolated runtime temp area, not target or user roots.
    let base = std::env::temp_dir().join(format!("agy-headless-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&base).unwrap();
    let root = DataRoot::new(base.clone()).unwrap();
    let cfg = config(&base, false);
    let now = collector::now_ms();
    let recent = (now - 60_000) / 1000 * 1000;
    let stale = now - 3 * 60 * 60 * 1000;
    let iso = |ms| crate::assistant::fmt_utc(ms).replace(' ', "T");
    let record = |created: Option<String>| {
        let mut value = serde_json::json!({"step_index": 0, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE", "content": "synthetic private response"});
        if let Some(created) = created { value["created_at"] = created.into(); }
        format!("{value}\n")
    };
    for (id, timestamp) in [("recent", Some(iso(recent))), ("old", Some(iso(stale))),
        ("undated", None), ("ended", Some(iso(recent)))] {
        let path = cfg.roots.agy[0].join(id).join(".system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, record(timestamp)).unwrap();
    }
    let memory = Memory::open(&root.memory_path()).unwrap();
    memory.observe(&AgentEvent::new(Agent::Agy, "agy:ended", now - 10_000, Kind::SessionEnd));
    assert_eq!(memory.session("agy:ended").unwrap().status, "closed");
    drop(memory);

    let headless = Headless::start(&root, cfg).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !headless.events().snapshot().iter().any(|e| e.session_id == "agy:recent")
        && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    // Serialize with any in-flight watcher pass before taking the complete snapshot.
    headless.capture.native.agy.follow_once();
    let events = headless.events().snapshot();
    let ended = headless.memory.as_ref().unwrap().session("agy:ended").unwrap();
    stop_bounded(headless);

    assert_eq!(events.len(), 3, "only the timestamped recent observation is replayed: {events:?}");
    assert!(events.iter().all(|e| e.session_id == "agy:recent" && e.ts == recent && e.text.is_none()));
    assert_eq!(events.iter().map(|e| e.kind).collect::<Vec<_>>(), [Kind::ModelCall, Kind::Message, Kind::TurnEnd]);
    let rows = crate::assistant::session_rows(&events);
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].id.as_str(), rows[0].last_ts, rows[0].state, rows[0].ended),
        ("agy:recent", recent, "idle", false));
    assert_eq!(ended.status, "closed");
    assert_eq!(ended.closed_at, Some(now - 10_000));
}

#[test]
fn agy_old_subagent_metadata_does_not_invent_a_live_session() {
    let _port = crate::collector::port_lock();
    let base = std::env::temp_dir().join(format!("agy-old-child-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&base).unwrap();
    let root = DataRoot::new(base.clone()).unwrap();
    let cfg = config(&base, false);
    let old = crate::assistant::fmt_utc(collector::now_ms() - 3 * 60 * 60 * 1000).replace(' ', "T");
    let parent = serde_json::json!({"step_index":0,"source":"MODEL","type":"GENERIC","status":"DONE", "created_at":old,
        "content":"Created the following subagent:\n{\n  \"conversationId\":  \"child\"\n}\n"});
    let child = serde_json::json!({"step_index":0,"source":"SYSTEM","type":"SYSTEM_MESSAGE","status":"DONE", "created_at":old,
        "content":"<SYSTEM_MESSAGE>\n[Message] timestamp=2026-11-03T02:49:37Z sender=parent priority=MESSAGE_PRIORITY_HIGH content=synthetic\n</SYSTEM_MESSAGE>"});
    for (id, record) in [("parent", parent), ("child", child)] {
        let path = cfg.roots.agy[0].join(id).join(".system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("{record}\n")).unwrap();
    }
    let headless = Headless::start(&root, cfg).unwrap();
    headless.capture.native.agy.follow_once();
    let events = headless.events().snapshot();
    stop_bounded(headless);
    assert!(events.is_empty(), "old child metadata must not synthesize a current session: {events:?}");
}

#[test]
fn captured_events_are_served_and_persisted_then_everything_stops() {
    let _port = crate::collector::port_lock();
    let base = temp();
    let root = DataRoot::new(base.to_path_buf()).unwrap();
    let headless = Headless::start(&root, config(&base, true)).unwrap();
    assert!(headless.persists());
    let addr = headless.collector_addr();
    assert!(addr.ip().is_loopback() && addr.port() != 47821);
    assert_eq!(post(addr, "/hooks/claude", SESSION_END), 200);
    let seen = events_after(&headless);
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].session_id, "s");
    let record = headless.memory.as_ref().unwrap().session("s").expect("observed session is persisted");
    assert_eq!(record.status, "closed");
    stop_bounded(headless);
    // An ephemeral port: the kernel may hand it at once to another test that binds port 0, whose listener then answers
    // this connect. A collector that kept listening would answer for good, which is what this waits out.
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(500)).is_ok() {
        assert!(std::time::Instant::now() < deadline, "collector released");
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(crate::persistence::Memory::open(&root.memory_path()).unwrap().session("s").unwrap().status, "closed");
}

#[test]
fn capture_enabled_reports_the_live_flag_for_each_request() {
    let _port = crate::collector::port_lock();
    let base = temp();
    let root = DataRoot::new(base.to_path_buf()).unwrap();
    for flag in [true, false] {
        let headless = Headless::start(&root, config(&base, flag)).unwrap();
        assert_eq!(headless.status().status.capture_enabled, flag);
        headless.capture_text.store(!flag, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(headless.status().status.capture_enabled, !flag);
        stop_bounded(headless);
    }
}

#[test]
fn composition_has_no_verification_notifier_backend_or_credentialed_pollers() {
    let _port = crate::collector::port_lock();
    let base = temp();
    let root = DataRoot::new(base.to_path_buf()).unwrap();
    let headless = Headless::start(&root, config(&base, true)).unwrap();
    // Exhaustive: a new field (scheduler, notifier, backend, ...) must be added here on purpose.
    let Headless { events: _, usage: _, capture_text: _, claude_status: _, memory, away: _, monitor: _, capture, usage_workers, agy_status: _, agy_reader } = &headless;
    let native = &capture.native;
    assert!(native.feed.is_some() && memory.is_some(), "digest feed persists local observations");
    assert!(native.oauth.is_none() && native.codex_usage.is_none() && native.ticker.is_none());
    assert_eq!(native.handles.len(), 2, "offline starts AGY and Codex watchers only");
    assert!(usage_workers.is_empty(), "usage_pollers off starts no quota poller");
    assert!(agy_reader.is_none(), "nor the reader of the Antigravity status line reading");
    stop_bounded(headless);
}

/// S21: the observer the TUI mirrors is the one that reads the quotas, so the real launch turns them on.
#[test]
fn the_standard_config_runs_the_usage_pollers() {
    assert!(Config::standard().usage_pollers);
    assert!(Config::standard().opencode, "standard headless observer must observe OpenCode");
}

/// The usage pollers stay gated only by `usage_pollers` (capture stays `offline: true`), while OpenCode
/// live watching and digest feeding are gated by `config.opencode` (on in `Config::standard()`, off in tests).
#[test]
fn start_gates_the_usage_pollers_by_the_config_flag_only() {
    let source = include_str!("../headless.rs");
    assert_eq!(source.matches("capture::start_usage(").count(), 1);
    assert!(source.contains("capture::start_usage(!config.usage_pollers,"));
    assert!(source.contains("offline: true"), "capture keeps usage pollers gated by config.usage_pollers");
    assert!(source.contains("opencode: config.opencode"), "OpenCode watcher is gated by config.opencode");
    assert!(source.contains("feed_sources_with_opencode(&config.roots, config.opencode)"), "OpenCode digest feed is gated by config.opencode");
}

/// An OAuth poll outcome folds into the status the `Usage` reply carries, through `with_oauth`.
#[test]
fn an_oauth_outcome_folds_into_the_claude_status_slot() {
    use crate::usage::{ClaudeUsageState, OauthState, OauthStatus};
    let slot: Arc<Mutex<Option<ClaudeUsageStatus>>> = Arc::default();
    let sink = oauth_sink(slot.clone());
    sink(OauthStatus { state: OauthState::TokenExpired, retry_in_mins: None });
    let waiting = slot.lock().unwrap().clone().unwrap();
    assert_eq!(waiting.state, ClaudeUsageState::WaitingForStatusline);
    assert_eq!(waiting.oauth.map(|o| o.state), Some(OauthState::TokenExpired));
    sink(OauthStatus { state: OauthState::Ok, retry_in_mins: None });
    let ok = slot.lock().unwrap().clone().unwrap();
    assert_eq!(ok.state, ClaudeUsageState::Available);
    assert!(ok.last_received_ms.is_some());
}

#[test]
fn unusable_memory_still_captures_without_persistence() {
    let _port = crate::collector::port_lock();
    let base = temp();
    std::fs::create_dir_all(base.join(crate::persistence::DB_FILE)).unwrap(); // a directory cannot be opened as a database
    let root = DataRoot::new(base.to_path_buf()).unwrap();
    let headless = Headless::start(&root, config(&base, true)).unwrap();
    assert!(!headless.persists() && headless.memory.is_none());
    assert_eq!(post(headless.collector_addr(), "/hooks/claude", SESSION_END), 200);
    assert_eq!(events_after(&headless).len(), 1);
    stop_bounded(headless);
}

#[test]
fn occupied_collector_address_fails_without_starting_producers() {
    let _port = crate::collector::port_lock();
    let base = temp();
    let root = DataRoot::new(base.to_path_buf()).unwrap();
    let occupied = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut cfg = config(&base, true);
    cfg.addr = occupied.local_addr().unwrap().to_string();
    assert!(Headless::start(&root, cfg).is_err());
}

#[test]
fn feed_sources_never_reach_a_provider_cli() {
    use crate::agent_feed::schedule::{SessionLister, Source};
    let base = temp();
    let sources = feed_sources(&config(&base, true).roots);
    // The injected OpenCode store fails its fetch with a fixed error, so the source is reported
    // unavailable and no `opencode` process is constructed.
    let listed = sources.list(Source::OpenCode, None, 5).unwrap();
    assert_eq!(listed["state"], "unavailable");
    assert_eq!(listed["sessions"].as_array().map(Vec::len), Some(0));
}

#[test]
fn feed_sources_read_only_the_configured_roots() {
    use crate::agent_feed::schedule::{SessionLister, Source};
    let base = temp();
    let cfg = config(&base, true);
    let session = "11111111-2222-3333-4444-555555555555";
    let project = cfg.roots.claude.join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join(format!("{session}.jsonl")), "{}\n").unwrap();
    let listed = feed_sources(&cfg.roots).list(Source::Claude, None, 10).unwrap().to_string();
    assert!(listed.contains(session), "{listed}");
    // A Codex root that is empty yields nothing, so no default user root contributes.
    let codex = feed_sources(&cfg.roots).list(Source::Codex, None, 10).unwrap().to_string();
    assert!(!codex.contains(session), "{codex}");
}

#[test]
fn the_collectors_claude_status_reaches_the_slot_and_the_usage_response() {
    let _port = crate::collector::port_lock();
    use crate::usage::ClaudeUsageState;
    let base = temp();
    let root = DataRoot::new(base.to_path_buf()).unwrap();
    let headless = Headless::start(&root, config(&base, true)).unwrap();
    assert_eq!(headless.status().claude, None, "nothing reported yet");
    let body = r#"{"rate_limits":{"five_hour":{"used_percentage":10.0,"resets_at":4102444800}}}"#;
    assert_eq!(post(headless.collector_addr(), "/usage/claude", body), 200);
    let status = headless.status().claude.expect("the status line report is kept");
    assert_eq!((status.state.clone(), status.oauth), (ClaudeUsageState::Available, None));
    let host = headless.status();
    let inputs = Inputs { events: headless.events(), usage: headless.usage(), status: host.status };
    match dispatch_with(&Request::Usage {}, &inputs, host.claude, host.agy, host.write_failures, None, None) {
        Response::Usage { usage, claude_status, .. } => assert_eq!((usage.len(), claude_status), (1, Some(status))),
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(post(headless.collector_addr(), "/usage/claude", r#"{"x":1}"#), 200);
    assert_eq!(headless.status().claude.unwrap().state, ClaudeUsageState::ConnectedWithoutLimits, "the latest report replaces the slot");
    stop_bounded(headless);
}

#[test]
fn the_memory_write_failure_count_reaches_the_status_response_and_is_absent_without_memory() {
    let _port = crate::collector::port_lock();
    let base = temp();
    let root = DataRoot::new(base.to_path_buf()).unwrap();
    let headless = Headless::start(&root, config(&base, true)).unwrap();
    let host = headless.status();
    assert_eq!(host.write_failures, Some(0), "a healthy database has counted no failure");
    let inputs = Inputs { events: headless.events(), usage: headless.usage(), status: host.status };
    assert!(matches!(dispatch_with(&Request::Status {}, &inputs, None, None, host.write_failures, host.feed.as_ref(), None),
        Response::Status { write_failures: Some(0), capture_enabled: true, .. }));
    stop_bounded(headless);

    let broken = temp();
    std::fs::create_dir_all(broken.join(crate::persistence::DB_FILE)).unwrap();
    let root = DataRoot::new(broken.to_path_buf()).unwrap();
    let headless = Headless::start(&root, config(&broken, true)).unwrap();
    assert_eq!(headless.status().write_failures, None, "no database, no count (absent, not zero)");
    stop_bounded(headless);
}

/// bandeja-riel-orbita S15: the observer keeps what happened while nobody looked and answers `Away` with it; a session
/// that stopped with an error after the look is one red row. A host without the log answers an error, never an empty
/// report that would read as «nothing happened».
#[test]
fn a_session_that_stops_with_an_error_reaches_the_away_answer() {
    let _port = crate::collector::port_lock();
    let base = temp();
    let root = DataRoot::new(base.to_path_buf()).unwrap();
    let headless = Headless::start(&root, config(&base, true)).unwrap();
    let since = crate::collector::now_ms().saturating_sub(1);
    let failure = r#"{"session_id":"s","cwd":"/p","hook_event_name":"StopFailure","error":"rate_limit"}"#;
    assert_eq!(post(headless.collector_addr(), "/hooks/claude", failure), 200);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let report = loop {
        let host = headless.status();
        let inputs = Inputs { events: headless.events(), usage: headless.usage(), status: host.status };
        let Response::Away { report } = dispatch_with(&Request::Away { since }, &inputs, None, None, None, None, host.away.as_ref()) else { panic!("an observer with the log answers Away") };
        if !report.rows.is_empty() || std::time::Instant::now() > deadline { break report; }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert_eq!(report.rows.iter().map(|r| (r.id.as_str(), r.kind, r.agent.as_str())).collect::<Vec<_>>(), vec![("error:s", crate::away::RowKind::Red, "claude")]);
    let inputs = Inputs { events: headless.events(), usage: headless.usage(), status: headless.status().status };
    assert!(matches!(dispatch_with(&Request::Away { since }, &inputs, None, None, None, None, None), Response::Error { code: crate::observer::api::ErrorCode::Internal }));
    stop_bounded(headless);
}

/// odd/tasks/observer-idle-load.md S3: the observer's feed reads through a feed-scoped store, which answers an unchanged
/// file (same length and modification time) from what it already filtered.
#[test]
fn feed_sources_keep_what_they_filtered_while_a_file_is_unchanged() {
    use crate::agent_feed::schedule::{ReaderFactory, Source};
    let base = temp();
    let cfg = config(&base, true);
    let session = "11111111-2222-3333-4444-555555555555";
    let project = cfg.roots.claude.join("project");
    std::fs::create_dir_all(&project).unwrap();
    let path = project.join(format!("{session}.jsonl"));
    let stamp = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    let write = |text: &str| {
        std::fs::write(&path, format!("{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"{text}\"}}}}\n")).unwrap();
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(stamp).unwrap();
    };
    write("hola");
    let sources = feed_sources(&cfg.roots);
    let first = sources.reader(Source::Claude).read(session, None, None, 16_384).unwrap();
    assert!(first["content"].as_str().unwrap().contains("hola"), "{first}");
    write("chau");
    assert_eq!(sources.reader(Source::Claude).read(session, None, None, 16_384).unwrap(), first);
}

/// odd/tasks/observer-idle-load.md S2-S3: the observer's feed lists Pi through a feed-scoped store, which reuses one
/// walk of the session tree for a few seconds instead of walking it and reading every header on each listing page.
#[test]
fn feed_sources_list_pi_from_a_recent_walk() {
    use crate::agent_feed::schedule::{SessionLister, Source};
    let base = temp();
    let cfg = config(&base, true);
    let session = |id: &str| std::fs::write(cfg.roots.pi[0].join(format!("{id}.jsonl")), format!("{{\"type\":\"session\",\"id\":\"{id}\"}}\n")).unwrap();
    session("first-session");
    let sources = feed_sources(&cfg.roots);
    let ids = || sources.list(Source::Pi, None, 50).unwrap()["sessions"].as_array().unwrap().iter()
        .map(|row| row["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!(ids(), ["first-session"]);
    session("second-session");
    assert_eq!(ids(), ["first-session"], "the walk made for the first page still answers");
}
