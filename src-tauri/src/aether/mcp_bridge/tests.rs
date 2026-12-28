use super::*;
use serde_json::json;
use std::io::Cursor;
use std::sync::atomic::AtomicBool;
use std::sync::{mpsc, Mutex};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(5);

struct Fake { changed: AtomicBool, calls: Mutex<Vec<(String, Value)>> }
impl ToolHost for Fake {
    fn tools(&self) -> Vec<Value> { vec![json!({"name": "echo"})] }
    fn call(&self, name: &str, args: Value) -> (String, bool) {
        self.calls.lock().unwrap().push((name.to_owned(), args.clone()));
        if name == "boom" { ("fallo".into(), true) } else { (format!("ok {args}"), false) }
    }
    fn take_list_changed(&self) -> bool { self.changed.swap(false, Ordering::SeqCst) }
}

/// A running engine side on a fresh label; stopped and joined when dropped.
struct Engine { label: String, token: String, stop: Arc<AtomicBool>, fake: Arc<Fake>, thread: Option<std::thread::JoinHandle<()>> }
impl Engine {
    fn start() -> Self {
        let (label, token) = (new_label(), new_token());
        let fake = Arc::new(Fake { changed: AtomicBool::new(false), calls: Mutex::new(Vec::new()) });
        let host: Arc<dyn ToolHost + Send + Sync> = fake.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let thread = serve(&label, &token, host, stop.clone()).expect("bind");
        Self { label, token, stop, fake, thread: Some(thread) }
    }
    fn client(&self) -> io::Result<Client> { Client::connect(&self.label, &self.token, TIMEOUT) }
    fn calls(&self) -> usize { self.fake.calls.lock().unwrap().len() }
}
impl Drop for Engine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() { let _ = thread.join(); }
    }
}

fn request(id: u64, method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}
fn parse(lines: &[String]) -> Vec<Value> { lines.iter().map(|l| serde_json::from_str(l).unwrap()).collect() }

#[test]
fn tools_list_and_tools_call_reach_the_host_over_a_real_endpoint() {
    let engine = Engine::start();
    let mut client = engine.client().expect("auth");
    let listed = parse(&client.exchange(&request(1, "tools/list", json!({}))).unwrap());
    assert_eq!(listed, vec![json!({"jsonrpc": "2.0", "id": 1, "result": {"tools": [{"name": "echo"}]}})]);
    let ok = parse(&client.exchange(&request(2, "tools/call", json!({"name": "echo", "arguments": {"a": 1}}))).unwrap());
    assert_eq!(ok[0]["result"], json!({"content": [{"type": "text", "text": "ok {\"a\":1}"}], "isError": false}));
    let bad = parse(&client.exchange(&request(3, "tools/call", json!({"name": "boom", "arguments": {}}))).unwrap());
    assert_eq!(bad[0]["result"], json!({"content": [{"type": "text", "text": "fallo"}], "isError": true}));
    assert_eq!(engine.fake.calls.lock().unwrap()[0], ("echo".to_owned(), json!({"a": 1})));
}

#[test]
fn a_wrong_token_is_dropped_without_calling_the_host_and_the_next_client_still_works() {
    let engine = Engine::start();
    assert!(Client::connect(&engine.label, "not-the-token", TIMEOUT).is_err());
    assert_eq!(engine.calls(), 0);
    let mut client = engine.client().expect("right token after a wrong one");
    assert_eq!(parse(&client.exchange(&request(1, "ping", json!({}))).unwrap())[0]["result"], json!({}));
}

#[test]
fn a_line_before_auth_is_dropped_without_calling_the_host() {
    let engine = Engine::start();
    let stream = IpcStream::connect(&engine.label, TIMEOUT).unwrap();
    let mut session = Session::connect(stream, |s: &IpcStream| s.verify_peer_user()).unwrap();
    session.write(&ClientMsg::Line { text: request(1, "tools/call", json!({"name": "echo"})) }).unwrap();
    assert!(session.read::<ServerMsg>().is_err(), "nothing is echoed back");
    assert_eq!(engine.calls(), 0);
}

#[test]
fn a_notification_gets_empty_lines() {
    let engine = Engine::start();
    let mut client = engine.client().unwrap();
    let out = client.exchange(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string()).unwrap();
    assert!(out.is_empty());
}

#[test]
fn a_list_change_arrives_before_the_response_in_the_same_lines() {
    let engine = Engine::start();
    let mut client = engine.client().unwrap();
    engine.fake.changed.store(true, Ordering::SeqCst);
    let out = parse(&client.exchange(&request(9, "tools/list", json!({}))).unwrap());
    assert_eq!(out.len(), 2);
    assert_eq!(out[0], json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}));
    assert_eq!(out[1]["id"], 9);
}

#[test]
fn a_line_that_is_not_json_is_ignored_and_the_session_continues() {
    let engine = Engine::start();
    let mut client = engine.client().unwrap();
    assert!(client.exchange("this is not json").unwrap().is_empty());
    assert_eq!(parse(&client.exchange(&request(1, "ping", json!({}))).unwrap())[0]["id"], 1);
}

#[test]
fn stop_ends_the_serve_thread_and_releases_the_label() {
    let mut engine = Engine::start();
    engine.stop.store(true, Ordering::SeqCst);
    let thread = engine.thread.take().unwrap();
    let (done, finished) = mpsc::channel();
    std::thread::spawn(move || { let _ = thread.join(); let _ = done.send(()); });
    finished.recv_timeout(Duration::from_secs(3)).expect("the thread ends within about one accept timeout");
    let rebound = ipc::bind(&engine.label, None);
    assert!(rebound.is_ok(), "the label can be bound again");
}

#[test]
fn stop_ends_the_thread_even_with_an_idle_authenticated_client() {
    let mut engine = Engine::start();
    let _client = engine.client().unwrap();
    std::thread::sleep(Duration::from_millis(700)); // longer than the accept timeout: an idle client is not dropped
    engine.stop.store(true, Ordering::SeqCst);
    let thread = engine.thread.take().unwrap();
    let (done, finished) = mpsc::channel();
    std::thread::spawn(move || { let _ = thread.join(); let _ = done.send(()); });
    finished.recv_timeout(Duration::from_secs(3)).expect("stop interrupts the idle read");
}

#[test]
fn an_idle_client_keeps_its_session_past_the_accept_timeout() {
    let engine = Engine::start();
    let mut client = engine.client().unwrap();
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(parse(&client.exchange(&request(1, "ping", json!({}))).unwrap())[0]["id"], 1);
}

/// Documented behavior: one connection at a time. A second client waits for the first to leave, then is served; the
/// first is never disturbed meanwhile.
#[test]
fn a_second_client_waits_until_the_first_leaves_then_is_served() {
    let engine = Engine::start();
    let mut first = engine.client().unwrap();
    let (label, token) = (engine.label.clone(), engine.token.clone());
    let second = std::thread::spawn(move || {
        let mut client = Client::connect(&label, &token, Duration::from_secs(10)).expect("served after the first leaves");
        client.exchange(&request(2, "ping", json!({}))).unwrap()
    });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(parse(&first.exchange(&request(1, "ping", json!({}))).unwrap())[0]["id"], 1);
    drop(first);
    assert_eq!(parse(&second.join().unwrap())[0]["id"], 2);
}

fn run_relay(input: &str, connect: impl FnOnce() -> io::Result<Client>) -> (i32, Vec<Value>, String) {
    let mut output = Vec::new();
    let code = relay(Cursor::new(input.as_bytes().to_vec()), &mut output, connect);
    let text = String::from_utf8(output).unwrap();
    (code, text.lines().map(|l| serde_json::from_str(l).unwrap()).collect(), text)
}

#[test]
fn the_relay_forwards_lines_in_order_and_ends_cleanly_on_eof() {
    let engine = Engine::start();
    let input = format!("{}\n\n{}\r\n{}\n", request(1, "ping", json!({})), request(2, "tools/list", json!({})),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    let (code, out, _) = run_relay(&input, || engine.client());
    assert_eq!(code, 0);
    assert_eq!(out.iter().map(|m| m["id"].clone()).collect::<Vec<_>>(), vec![json!(1), json!(2)]);
}

#[test]
fn the_relay_on_empty_input_exits_zero_without_connecting() {
    let (code, out, _) = run_relay("", || panic!("must not connect"));
    assert_eq!((code, out.len()), (0, 0));
}

#[test]
fn an_oversized_line_ends_the_relay() {
    let big = "a".repeat(mcp_rpc::MAX_FRAME + 10);
    let (code, out, _) = run_relay(&format!("{big}\n{}\n", request(1, "ping", json!({}))), || panic!("must not connect"));
    assert_eq!(code, 1);
    assert!(out.is_empty());
}

#[test]
fn an_unreachable_engine_answers_the_waiting_request_with_32000_and_no_secret() {
    let token = "secret-token-0123";
    let label = new_label();
    let (code, out, text) = run_relay(&format!("{}\n", request(3, "ping", json!({}))), || Client::connect(&label, token, Duration::from_millis(200)));
    assert_eq!(code, 1);
    assert_eq!(out, vec![json!({"jsonrpc": "2.0", "id": 3, "error": {"code": -32000, "message": "AETHER no está disponible"}})]);
    assert!(!text.contains(token) && !text.contains(&label));
}

#[test]
fn an_unreachable_engine_leaves_a_notification_unanswered() {
    let (code, out, _) = run_relay(&format!("{}\n", json!({"jsonrpc": "2.0", "method": "notifications/initialized"})),
        || Err(io::Error::other("down")));
    assert_eq!((code, out.len()), (1, 0));
}

#[test]
fn a_wrong_token_reads_as_unreachable_in_the_relay() {
    let engine = Engine::start();
    let (code, out, text) = run_relay(&format!("{}\n", request(4, "ping", json!({}))), || Client::connect(&engine.label, "wrong-token", TIMEOUT));
    assert_eq!((code, out[0]["id"].clone()), (1, json!(4)));
    assert!(!text.contains("wrong-token"));
    assert_eq!(engine.calls(), 0);
}

#[test]
fn mcp_config_names_the_bridge_and_only_contains_an_ephemeral_secret_path() {
    let config = mcp_config(Path::new("/opt/apps/aether-tui"), "aether-mcp-0123456789ab", Path::new("/private/turn-token"));
    assert_eq!(config, json!({"mcpServers": {"aether": {
        "command": "/opt/apps/aether-tui",
        "args": ["--mcp-bridge", "--pipe", "aether-mcp-0123456789ab", "--token-file", "/private/turn-token"],
    }}}));
    assert!(!config.to_string().contains("tok-123"));
    assert_eq!(config["mcpServers"][mcp_rpc::SERVER_NAME]["args"][4], "/private/turn-token");
}

#[test]
fn private_token_handoff_remains_available_for_reconnects_until_owner_drop() {
    let token = new_token();
    let secret = SecretFile::create(&token).unwrap();
    let path = secret.path().to_owned();
    let config = mcp_config(Path::new("/opt/apps/aether-tui"), "aether-mcp-0123456789ab", &path);
    assert!(!config.to_string().contains(&token));
    assert_eq!(read_token_file(&path).unwrap(), token);
    assert_eq!(read_token_file(&path).unwrap(), token, "a restarted helper can authenticate within the same turn");
    assert!(path.exists());
    drop(secret);
    assert!(!path.exists(), "the owner removes the handoff when the turn ends");
}

#[cfg(unix)]
#[test]
fn private_token_handoff_rejects_links_and_loose_permissions() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let secret = SecretFile::create(&new_token()).unwrap();
    let alias = private_temp_root().unwrap().join(format!("aether-mcp-token-{}", uuid::Uuid::new_v4().simple()));
    symlink(secret.path(), &alias).unwrap();
    let result = read_token_file(&alias);
    std::fs::remove_file(&alias).unwrap();
    assert!(result.is_err());
    std::fs::set_permissions(secret.path(), std::fs::Permissions::from_mode(0o640)).unwrap();
    assert!(read_token_file(secret.path()).is_err());
}

#[test]
#[cfg(unix)]
fn private_token_handoff_has_owner_only_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let secret = SecretFile::create(&new_token()).unwrap();
    assert_eq!(std::fs::metadata(secret.path()).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn token_reader_refuses_paths_outside_the_private_temp_root() {
    let path = Path::new("/private/aether-mcp-token-0123456789abcdef0123456789abcdef");
    assert!(read_token_file(path).is_err());
}

#[test]
fn bridge_arguments_accept_only_a_pipe_and_private_file_path() {
    let good = ["--pipe".into(), "aether-mcp-0123456789ab".into(), "--token-file".into(), "/private/token".into()];
    assert_eq!(parse_args(&good), Some(("aether-mcp-0123456789ab".into(), PathBuf::from("/private/token"))));
    let old = ["--pipe".into(), "aether-mcp-0123456789ab".into(), "--token".into(), "secret-token".into()];
    assert_eq!(parse_args(&old), None, "legacy secret-bearing argv is rejected");
}

#[test]
fn tokens_and_labels_have_the_promised_shape() {
    let (a, b) = (new_token(), new_token());
    assert_eq!(a.len(), 64);
    assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(a, b);
    let label = new_label();
    assert!(label.starts_with("aether-mcp-") && label.len() == "aether-mcp-".len() + 12, "{label}");
    assert!(label.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'));
    assert_ne!(label, new_label());
}

#[test]
fn constant_time_eq_compares_content_and_length() {
    assert!(constant_time_eq(b"abc", b"abc"));
    assert!(constant_time_eq(b"", b""));
    assert!(!constant_time_eq(b"abc", b"abd"));
    assert!(!constant_time_eq(b"abc", b"abcd"));
    assert!(!constant_time_eq(b"abcd", b"abc"));
    assert!(!constant_time_eq(b"", b"a"));
}

fn args(list: &[&str]) -> Vec<OsString> { list.iter().map(OsString::from).collect() }

#[test]
fn the_arguments_are_strict_and_a_rejection_exits_two() {
    let good = ["--pipe", "l", "--token-file", "aether-mcp-token-0123456789abcdef0123456789abcdef"];
    assert_eq!(parse_args(&args(&good)), Some(("l".to_owned(), PathBuf::from(good[3]))));
    let reversed = ["--token-file", "aether-mcp-token-0123456789abcdef0123456789abcdef", "--pipe", "l"];
    assert_eq!(parse_args(&args(&reversed)), Some(("l".to_owned(), PathBuf::from(reversed[1]))));
    for bad in [&["--pipe", "l"][..], &["--token", "t"], &[], &["--pipe", "l", "--pipe", "m", "--token-file", "p"],
        &["--pipe", "l", "--token-file", "p", "--token-file", "q"], &["--pipe", "l", "--token-file", "p", "--extra"],
        &["--pipe", "l", "--token-file"], &["--pipe", "l", "--token-file", "p", "x"]] {
        assert_eq!(parse_args(&args(bad)), None, "{bad:?}");
        assert_eq!(main(&args(bad)), 2, "{bad:?}");
    }
}

/// A same-user peer that connects and then sends a frame header and one byte at a time, for `how_long`.
fn trickle(label: &str, how_long: Duration) -> std::thread::JoinHandle<()> {
    let mut stream = IpcStream::connect(label, TIMEOUT).expect("connect");
    std::thread::spawn(move || {
        let mut bytes = 1_048_576u32.to_le_bytes().to_vec();
        bytes.extend([b' '; 600]);
        let started = Instant::now();
        for byte in bytes {
            if started.elapsed() > how_long || stream.write_all(&[byte]).is_err() { break; }
            std::thread::sleep(Duration::from_millis(100));
        }
    })
}

#[test]
fn a_peer_trickling_bytes_cannot_outlive_the_auth_window() {
    let engine = Engine::start();
    let attacker = trickle(&engine.label, Duration::from_secs(9));
    // The window is 5 s: a second later the slot must be free for the real client.
    std::thread::sleep(AUTH_WINDOW + Duration::from_secs(1));
    assert!(Client::connect(&engine.label, &engine.token, Duration::from_secs(3)).is_ok(), "the trickler still holds the only slot");
    let _ = attacker.join();
}

#[test]
fn stop_ends_the_thread_while_a_peer_trickles() {
    let mut engine = Engine::start();
    let attacker = trickle(&engine.label, Duration::from_secs(9));
    std::thread::sleep(Duration::from_secs(1));
    engine.stop.store(true, Ordering::SeqCst);
    let thread = engine.thread.take().unwrap();
    let (done, finished) = mpsc::channel();
    std::thread::spawn(move || { let _ = thread.join(); let _ = done.send(()); });
    finished.recv_timeout(Duration::from_secs(3)).expect("stop must not wait for the trickler");
    let _ = attacker.join();
}

#[test]
fn serve_refuses_an_empty_token() {
    let host: Arc<dyn ToolHost + Send + Sync> = Arc::new(Fake { changed: AtomicBool::new(false), calls: Mutex::new(Vec::new()) });
    let refused = serve(&new_label(), "", host, Arc::new(AtomicBool::new(false)));
    assert_eq!(refused.err().map(|e| e.kind()), Some(io::ErrorKind::InvalidInput));
}

#[test]
fn stop_and_wake_releases_an_idle_bridge_without_waiting_out_poll() {
    let mut engine = Engine::start();
    // Let the bridge enter its accept loop.
    std::thread::sleep(Duration::from_millis(5));
    let started = Instant::now();
    engine.stop.store(true, Ordering::SeqCst);
    wake(&engine.label);
    let thread = engine.thread.take().unwrap();
    thread.join().unwrap();
    assert!(started.elapsed() < Duration::from_millis(100), "bridge teardown took {:?}", started.elapsed());
    assert_eq!(engine.calls(), 0, "wake must never invoke the host");
}

#[test]
fn exchange_batch_runs_read_only_calls_in_parallel_and_serializes_acting_calls() {
    use std::sync::atomic::AtomicUsize;

    struct ConcurrentHost {
        in_flight: AtomicUsize,
        peak: AtomicUsize,
        delay: Duration,
    }
    impl ToolHost for ConcurrentHost {
        fn tools(&self) -> Vec<Value> { vec![] }
        fn call(&self, name: &str, args: Value) -> (String, bool) {
            let active = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(active, Ordering::SeqCst);
            std::thread::sleep(self.delay);
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
            (format!("{name}:{args}"), false)
        }
    }

    let (label, token) = (new_label(), new_token());
    let host = Arc::new(ConcurrentHost {
        in_flight: AtomicUsize::new(0),
        peak: AtomicUsize::new(0),
        delay: Duration::from_millis(80),
    });
    let dynamic: Arc<dyn ToolHost + Send + Sync> = host.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let thread = serve(&label, &token, dynamic, stop.clone()).expect("bind");

    let mut client = Client::connect(&label, &token, TIMEOUT).expect("auth");
    let ro_groups = client.exchange_batch(&[
        request(1, "tools/call", json!({"name": "read_file", "arguments": {"n": 1}})),
        request(2, "tools/call", json!({"name": "read_file", "arguments": {"n": 2}})),
    ]).unwrap();
    assert_eq!(ro_groups.len(), 2);
    let r1 = parse(&ro_groups[0]);
    let r2 = parse(&ro_groups[1]);
    assert_eq!((&r1[0]["id"], &r2[0]["id"]), (&json!(1), &json!(2)));
    assert_eq!(r1[0]["result"]["content"][0]["text"], "read_file:{\"n\":1}");
    assert_eq!(r2[0]["result"]["content"][0]["text"], "read_file:{\"n\":2}");
    assert!(host.peak.load(Ordering::SeqCst) >= 2, "read-only batch should run concurrently");

    host.peak.store(0, Ordering::SeqCst);
    let act_groups = client.exchange_batch(&[
        request(3, "tools/call", json!({"name": "dispatch_mission", "arguments": {"n": 1}})),
        request(4, "tools/call", json!({"name": "dispatch_mission", "arguments": {"n": 2}})),
    ]).unwrap();
    assert_eq!(act_groups.len(), 2);
    assert_eq!(parse(&act_groups[0])[0]["id"], 3);
    assert_eq!(parse(&act_groups[1])[0]["id"], 4);
    assert_eq!(host.peak.load(Ordering::SeqCst), 1, "acting calls must remain strictly serialized");

    drop(client);
    stop.store(true, Ordering::SeqCst);
    wake(&label);
    thread.join().unwrap();
}

#[test]
fn relay_channel_coalesces_queued_read_only_calls_and_preserves_order() {
    let engine = Engine::start();
    let (tx, rx) = mpsc::sync_channel(8);
    tx.send(vec![Ok(Some(request(1, "tools/call", json!({"name": "read_file", "arguments": {"n": 1}}))))]).unwrap();
    tx.send(vec![Ok(Some(request(2, "tools/call", json!({"name": "read_file", "arguments": {"n": 2}}))))]).unwrap();
    tx.send(vec![Ok(Some(request(3, "ping", json!({})))), Ok(None)]).unwrap();
    drop(tx);

    let mut output = Vec::new();
    let code = relay_bursts(rx, &mut output, || engine.client());
    assert_eq!(code, 0);
    let text = String::from_utf8(output).unwrap();
    let out: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(out.iter().map(|m| m["id"].clone()).collect::<Vec<_>>(), vec![json!(1), json!(2), json!(3)]);
}

#[test]
fn large_answers_of_one_batch_never_share_a_frame() {
    struct Large;
    impl ToolHost for Large {
        fn tools(&self) -> Vec<Value> { vec![] }
        fn call(&self, _: &str, args: Value) -> (String, bool) { (args["n"].to_string().repeat(mcp_rpc::MAX_FRAME * 2 / 3), false) }
    }
    let (label, token, stop) = (new_label(), new_token(), Arc::new(AtomicBool::new(false)));
    let thread = serve(&label, &token, Arc::new(Large), stop.clone()).expect("bind");
    let mut client = Client::connect(&label, &token, TIMEOUT).expect("auth");
    let read = |n: u64, args: Value| request(n, "tools/call", json!({"name": "read_file", "arguments": args}));
    // Two reads of a large image each fit alone and not together: the turn used to lose its tools there.
    let groups = client.exchange_batch(&[read(1, json!({"n": 1})), read(2, json!({"n": 2}))]).unwrap();
    for (group, n) in groups.iter().zip(1u64..) {
        let answer = parse(group);
        assert_eq!(answer[0]["id"], n);
        assert!(answer[0]["result"]["content"][0]["text"].as_str().unwrap().starts_with(&n.to_string()));
    }
    // The same for what is sent: arguments that only fit one by one still get there, in order.
    let long = "a".repeat(mcp_rpc::MAX_FRAME * 2 / 3);
    let small = |n: u64| request(n, "ping", json!({"pad": long}));
    let groups = client.exchange_batch(&[small(3), small(4)]).unwrap();
    assert_eq!(groups.iter().map(|g| parse(g)[0]["id"].clone()).collect::<Vec<_>>(), [json!(3), json!(4)]);

    drop(client);
    stop.store(true, Ordering::SeqCst);
    wake(&label);
    thread.join().unwrap();
}

#[test]
fn is_parallel_read_only_line_matches_exact_json_rpc_semantics() {
    assert!(is_parallel_read_only_line(&request(1, "tools/call", json!({"name": "read_file", "arguments": {"path": "a.rs"}}))));
    assert!(is_parallel_read_only_line(r#"{"jsonrpc":"2.0","id":"req-1","method":"tools\/call","params":{"name":"read\u005ffile","arguments":{"big":"payload"}}}"#));
    assert!(is_parallel_read_only_line(r#"{"jsonrpc":"2.0","id":{"k":1},"method":"tools/call","params":{"name":"list_projects"}}"#));
    assert!(!is_parallel_read_only_line(r#"{"jsonrpc":"2.0","id":null,"method":"tools/call","params":{"name":"read_file"}}"#));
    assert!(!is_parallel_read_only_line(r#"{"jsonrpc":"2.0","method":"tools/call","params":{"name":"read_file"}}"#));
    assert!(!is_parallel_read_only_line(&request(2, "tools/call", json!({"name": "dispatch_mission", "arguments": {}}))));
    assert!(!is_parallel_read_only_line(&request(3, "ping", json!({}))));
    assert!(!is_parallel_read_only_line(r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":null}"#));
    assert!(!is_parallel_read_only_line(r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":["read_file"]}"#));
    assert!(!is_parallel_read_only_line(r#"[5,"tools/call",{"name":"read_file"}]"#));
    assert!(!is_parallel_read_only_line(r#"{"jsonrpc":"2.0","id":6,"method":123,"params":{"name":"read_file"}}"#));
    assert!(!is_parallel_read_only_line("not json"));
    assert!(!is_parallel_read_only_line("[1, 2, 3]"));
}

#[test]
fn solitary_read_only_calls_complete_while_the_input_channel_is_still_open() {
    struct LineSink { buf: Vec<u8>, tx: mpsc::Sender<String> }
    impl Write for LineSink {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.buf.extend_from_slice(data);
            while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
                let line = String::from_utf8(self.buf.drain(..=pos).collect()).unwrap();
                let _ = self.tx.send(line);
            }
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> { Ok(()) }
    }

    let engine = Engine::start();
    let (in_tx, in_rx) = mpsc::sync_channel(8);
    let (out_tx, out_rx) = mpsc::channel();
    let label = engine.label.clone();
    let token = engine.token.clone();
    let relay_thread = std::thread::spawn(move || {
        let sink = LineSink { buf: Vec::new(), tx: out_tx };
        relay_bursts(in_rx, sink, || Client::connect(&label, &token, TIMEOUT))
    });

    in_tx.send(vec![Ok(Some(request(0, "ping", json!({}))))]).unwrap();
    let warm: Value = serde_json::from_str(&out_rx.recv_timeout(TIMEOUT).unwrap()).unwrap();
    assert_eq!(warm["id"], 0);

    // Keep `in_tx` open so the channel stays empty after each solitary call.
    // Timing is measured in perf::solitary_stdio, not against a loaded CI machine's clock.
    for id in 1..=3 {
        in_tx.send(vec![Ok(Some(request(id, "tools/call", json!({"name": "read_file", "arguments": {"n": id}}))))]).unwrap();
        let reply: Value = serde_json::from_str(&out_rx.recv_timeout(TIMEOUT).unwrap()).unwrap();
        assert_eq!(reply["id"], id);
    }
    in_tx.send(vec![Ok(None)]).unwrap();
    drop(in_tx);
    assert_eq!(relay_thread.join().unwrap(), 0);
}

#[test]
fn burst_of_read_only_lines_from_stdin_reader_executes_in_parallel_in_one_batch() {
    use std::sync::atomic::AtomicUsize;

    struct ConcurrentHost {
        in_flight: AtomicUsize,
        peak: AtomicUsize,
        delay: Duration,
    }
    impl ToolHost for ConcurrentHost {
        fn tools(&self) -> Vec<Value> { vec![] }
        fn call(&self, name: &str, args: Value) -> (String, bool) {
            let active = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(active, Ordering::SeqCst);
            std::thread::sleep(self.delay);
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
            (format!("{name}:{args}"), false)
        }
    }

    let (label, token) = (new_label(), new_token());
    let host = Arc::new(ConcurrentHost {
        in_flight: AtomicUsize::new(0),
        peak: AtomicUsize::new(0),
        delay: Duration::from_millis(80),
    });
    let dynamic: Arc<dyn ToolHost + Send + Sync> = host.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let thread = serve(&label, &token, dynamic, stop.clone()).expect("bind");

    let input = format!(
        "{}\n\n{}\r\n{}\n",
        request(1, "tools/call", json!({"name": "read_file", "arguments": {"n": 1}})),
        request(2, "tools/call", json!({"name": "read_file", "arguments": {"n": 2}})),
        request(3, "ping", json!({})),
    );
    let (tx, rx) = mpsc::sync_channel(8);
    let mut reader = io::BufReader::with_capacity(STDIN_BUF_CAPACITY, Cursor::new(input.into_bytes()));
    loop {
        let burst = read_stdin_burst(&mut reader);
        let done = burst.last().is_some_and(|item| matches!(item, Ok(None) | Err(_)));
        tx.send(burst).unwrap();
        if done { break; }
    }
    drop(tx);

    let mut output = Vec::new();
    let code = relay_bursts(rx, &mut output, || Client::connect(&label, &token, TIMEOUT));
    assert_eq!(code, 0);
    let text = String::from_utf8(output).unwrap();
    let out: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(out.iter().map(|m| m["id"].clone()).collect::<Vec<_>>(), vec![json!(1), json!(2), json!(3)]);
    assert!(host.peak.load(Ordering::SeqCst) >= 2, "burst of read-only lines from stdin should execute in parallel");

    stop.store(true, Ordering::SeqCst);
    wake(&label);
    thread.join().unwrap();
}
