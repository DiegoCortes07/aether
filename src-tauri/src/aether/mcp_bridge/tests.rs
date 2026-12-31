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
    assert_eq!(out.len(), 3);
    let mut read_ids: Vec<u64> = out[..2].iter().map(|m| m["id"].as_u64().unwrap()).collect();
    read_ids.sort_unstable();
    assert_eq!(read_ids, vec![1, 2]);
    assert_eq!(out[2]["id"], json!(3), "control RPC ping must execute after the read-only barrier");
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
    assert_eq!(out.len(), 3);
    let mut read_ids: Vec<u64> = out[..2].iter().map(|m| m["id"].as_u64().unwrap()).collect();
    read_ids.sort_unstable();
    assert_eq!(read_ids, vec![1, 2]);
    assert_eq!(out[2]["id"], json!(3), "control RPC ping must execute after the read-only barrier");
    assert!(host.peak.load(Ordering::SeqCst) >= 2, "burst of read-only lines from stdin should execute in parallel");

    stop.store(true, Ordering::SeqCst);
    wake(&label);
    thread.join().unwrap();
}

struct TestLineSink { buf: Vec<u8>, tx: mpsc::Sender<String> }
impl Write for TestLineSink {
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

struct SendOnDrop(Option<mpsc::Sender<()>>);
impl Drop for SendOnDrop {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(());
        }
    }
}

#[test]
fn staggered_read_only_calls_run_concurrently_without_head_of_line_blocking() {
    use std::sync::atomic::AtomicUsize;

    struct StaggeredHost {
        slow_started: mpsc::Sender<()>,
        release_slow: Mutex<Option<mpsc::Receiver<()>>>,
        in_flight: AtomicUsize,
        peak: AtomicUsize,
    }
    impl ToolHost for StaggeredHost {
        fn tools(&self) -> Vec<Value> { vec![] }
        fn call(&self, _name: &str, args: Value) -> (String, bool) {
            let active = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(active, Ordering::SeqCst);
            let out = if args["kind"] == "slow" {
                let _ = self.slow_started.send(());
                let rx = self.release_slow.lock().unwrap().take().unwrap();
                let _ = rx.recv_timeout(TIMEOUT);
                "slow-done".to_owned()
            } else {
                "fast-done".to_owned()
            };
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
            (out, false)
        }
    }

    let (slow_started_tx, slow_started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let mut release_guard = SendOnDrop(Some(release_tx));
    let (label, token) = (new_label(), new_token());
    let host = Arc::new(StaggeredHost {
        slow_started: slow_started_tx,
        release_slow: Mutex::new(Some(release_rx)),
        in_flight: AtomicUsize::new(0),
        peak: AtomicUsize::new(0),
    });
    let dynamic: Arc<dyn ToolHost + Send + Sync> = host.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let server = serve(&label, &token, dynamic, stop.clone()).expect("bind");

    let (in_tx, in_rx) = mpsc::sync_channel(8);
    let (out_tx, out_rx) = mpsc::channel();
    let (clabel, ctoken) = (label.clone(), token.clone());
    let relay_thread = std::thread::spawn(move || {
        relay_bursts(in_rx, TestLineSink { buf: Vec::new(), tx: out_tx }, || Client::connect(&clabel, &ctoken, TIMEOUT))
    });

    in_tx.send(vec![Ok(Some(request(0, "ping", json!({}))))]).unwrap();
    let warm: Value = serde_json::from_str(&out_rx.recv_timeout(TIMEOUT).unwrap()).unwrap();
    assert_eq!(warm["id"], 0);

    // Send slow read-only call #1 in its own write/burst, wait until it is running on the engine.
    in_tx.send(vec![Ok(Some(request(1, "tools/call", json!({"name": "read_file", "arguments": {"kind": "slow"}}))))]).unwrap();
    slow_started_rx.recv_timeout(TIMEOUT).expect("slow call should start immediately");

    // Stagger fast read-only call #2 by 5ms in a separate burst.
    std::thread::sleep(Duration::from_millis(5));
    in_tx.send(vec![Ok(Some(request(2, "tools/call", json!({"name": "read_file", "arguments": {"kind": "fast"}}))))]).unwrap();

    // Fast call #2 must execute concurrently and return BEFORE slow call #1 is even released.
    let fast_reply_res = out_rx.recv_timeout(Duration::from_secs(1));
    if fast_reply_res.is_err() {
        if let Some(tx) = release_guard.0.take() { let _ = tx.send(()); }
    }
    let fast_reply: Value = serde_json::from_str(&fast_reply_res.expect("fast staggered call must return before slow call completes")).unwrap();
    assert_eq!(fast_reply["id"], 2, "fast call must not be head-of-line blocked behind slow call");
    assert_eq!(fast_reply["result"]["content"][0]["text"], "fast-done");
    assert!(host.peak.load(Ordering::SeqCst) >= 2, "staggered read-only calls must overlap concurrently");

    // Now allow slow call #1 to finish and verify it streams back cleanly.
    if let Some(tx) = release_guard.0.take() { let _ = tx.send(()); }
    let slow_reply: Value = serde_json::from_str(&out_rx.recv_timeout(TIMEOUT).unwrap()).unwrap();
    assert_eq!(slow_reply["id"], 1);
    assert_eq!(slow_reply["result"]["content"][0]["text"], "slow-done");

    in_tx.send(vec![Ok(None)]).unwrap();
    drop(in_tx);
    assert_eq!(relay_thread.join().unwrap(), 0);
    stop.store(true, Ordering::SeqCst);
    wake(&label);
    server.join().unwrap();
}

#[test]
fn mutating_call_waits_for_in_flight_read_only_calls_and_runs_serially() {
    use std::sync::atomic::AtomicUsize;

    struct BarrierHost {
        slow_started: mpsc::Sender<()>,
        mut_started: mpsc::Sender<String>,
        release_slow: Mutex<Option<mpsc::Receiver<()>>>,
        reads_in_flight: AtomicUsize,
        muts_in_flight: AtomicUsize,
        peak_muts: AtomicUsize,
        overlap_violation: AtomicBool,
        events: Mutex<Vec<String>>,
    }
    impl ToolHost for BarrierHost {
        fn tools(&self) -> Vec<Value> { vec![] }
        fn call(&self, name: &str, args: Value) -> (String, bool) {
            if name == "read_file" {
                let kind = args["kind"].as_str().unwrap_or("read");
                if self.muts_in_flight.load(Ordering::SeqCst) > 0 {
                    self.overlap_violation.store(true, Ordering::SeqCst);
                }
                self.reads_in_flight.fetch_add(1, Ordering::SeqCst);
                self.events.lock().unwrap().push(format!("{kind}_start"));
                if kind == "slow" {
                    let _ = self.slow_started.send(());
                    let rx = self.release_slow.lock().unwrap().take().unwrap();
                    let _ = rx.recv_timeout(TIMEOUT);
                }
                self.events.lock().unwrap().push(format!("{kind}_end"));
                self.reads_in_flight.fetch_sub(1, Ordering::SeqCst);
                (format!("{kind}-ok"), false)
            } else {
                let n = args["n"].as_u64().unwrap_or(0);
                let active_muts = self.muts_in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                self.peak_muts.fetch_max(active_muts, Ordering::SeqCst);
                if self.reads_in_flight.load(Ordering::SeqCst) > 0 || active_muts > 1 {
                    self.overlap_violation.store(true, Ordering::SeqCst);
                }
                let tag = format!("mut{n}");
                self.events.lock().unwrap().push(format!("{tag}_start"));
                let _ = self.mut_started.send(tag.clone());
                std::thread::sleep(Duration::from_millis(30));
                self.events.lock().unwrap().push(format!("{tag}_end"));
                self.muts_in_flight.fetch_sub(1, Ordering::SeqCst);
                (format!("{tag}-ok"), false)
            }
        }
    }

    let (slow_started_tx, slow_started_rx) = mpsc::channel();
    let (mut_started_tx, mut_started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let mut release_guard = SendOnDrop(Some(release_tx));
    let (label, token) = (new_label(), new_token());
    let host = Arc::new(BarrierHost {
        slow_started: slow_started_tx,
        mut_started: mut_started_tx,
        release_slow: Mutex::new(Some(release_rx)),
        reads_in_flight: AtomicUsize::new(0),
        muts_in_flight: AtomicUsize::new(0),
        peak_muts: AtomicUsize::new(0),
        overlap_violation: AtomicBool::new(false),
        events: Mutex::new(Vec::new()),
    });
    let dynamic: Arc<dyn ToolHost + Send + Sync> = host.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let server = serve(&label, &token, dynamic, stop.clone()).expect("bind");

    let (in_tx, in_rx) = mpsc::sync_channel(8);
    let (out_tx, out_rx) = mpsc::channel();
    let (clabel, ctoken) = (label.clone(), token.clone());
    let relay_thread = std::thread::spawn(move || {
        relay_bursts(in_rx, TestLineSink { buf: Vec::new(), tx: out_tx }, || Client::connect(&clabel, &ctoken, TIMEOUT))
    });

    in_tx.send(vec![Ok(Some(request(0, "ping", json!({}))))]).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&out_rx.recv_timeout(TIMEOUT).unwrap()).unwrap()["id"], 0);

    in_tx.send(vec![Ok(Some(request(1, "tools/call", json!({"name": "read_file", "arguments": {"kind": "slow"}}))))]).unwrap();
    slow_started_rx.recv_timeout(TIMEOUT).expect("slow read should start");

    // Queue two mutating calls and a trailing read while slow read #1 is still in flight.
    in_tx.send(vec![
        Ok(Some(request(2, "tools/call", json!({"name": "dispatch_mission", "arguments": {"n": 1}})))),
        Ok(Some(request(3, "tools/call", json!({"name": "dispatch_mission", "arguments": {"n": 2}})))),
        Ok(Some(request(4, "tools/call", json!({"name": "read_file", "arguments": {"kind": "after"}})))),
    ]).unwrap();

    // Mutating call #1 must remain blocked while slow read #1 is active.
    assert!(mut_started_rx.recv_timeout(Duration::from_millis(80)).is_err(),
        "mutating call must wait for in-flight read-only calls to finish");

    if let Some(tx) = release_guard.0.take() { let _ = tx.send(()); }

    let mut replies = Vec::new();
    for _ in 0..4 {
        let line = out_rx.recv_timeout(TIMEOUT).unwrap();
        replies.push(serde_json::from_str::<Value>(&line).unwrap());
    }
    assert_eq!(replies.iter().map(|r| r["id"].clone()).collect::<Vec<_>>(), vec![json!(1), json!(2), json!(3), json!(4)]);
    assert!(!host.overlap_violation.load(Ordering::SeqCst), "mutating calls must never overlap reads or each other");
    assert_eq!(host.peak_muts.load(Ordering::SeqCst), 1);
    assert_eq!(
        *host.events.lock().unwrap(),
        vec!["slow_start", "slow_end", "mut1_start", "mut1_end", "mut2_start", "mut2_end", "after_start", "after_end"]
    );

    in_tx.send(vec![Ok(None)]).unwrap();
    drop(in_tx);
    assert_eq!(relay_thread.join().unwrap(), 0);
    stop.store(true, Ordering::SeqCst);
    wake(&label);
    server.join().unwrap();
}

#[test]
fn in_flight_read_only_calls_drain_cleanly_on_stdin_eof_and_stop_unblocks_promptly() {
    struct DelayedHost {
        started: mpsc::Sender<()>,
        release: Mutex<Option<mpsc::Receiver<()>>>,
    }
    impl ToolHost for DelayedHost {
        fn tools(&self) -> Vec<Value> { vec![] }
        fn call(&self, _name: &str, _args: Value) -> (String, bool) {
            let _ = self.started.send(());
            if let Some(rx) = self.release.lock().unwrap().take() {
                let _ = rx.recv_timeout(TIMEOUT);
            }
            ("eof-drained".to_owned(), false)
        }
    }

    // 1. Stdin EOF arriving while a read-only call is in flight still waits for and flushes its response.
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let mut release_guard = SendOnDrop(Some(release_tx));
    let (label, token) = (new_label(), new_token());
    let host: Arc<dyn ToolHost + Send + Sync> = Arc::new(DelayedHost {
        started: started_tx,
        release: Mutex::new(Some(release_rx)),
    });
    let stop = Arc::new(AtomicBool::new(false));
    let server = serve(&label, &token, host, stop.clone()).expect("bind");

    let (in_tx, in_rx) = mpsc::sync_channel(8);
    let (out_tx, out_rx) = mpsc::channel();
    let (clabel, ctoken) = (label.clone(), token.clone());
    let relay_thread = std::thread::spawn(move || {
        relay_bursts(in_rx, TestLineSink { buf: Vec::new(), tx: out_tx }, || Client::connect(&clabel, &ctoken, TIMEOUT))
    });

    in_tx.send(vec![
        Ok(Some(request(11, "tools/call", json!({"name": "read_file", "arguments": {}})))),
        Ok(None),
    ]).unwrap();
    drop(in_tx);
    started_rx.recv_timeout(TIMEOUT).expect("call should start");
    if let Some(tx) = release_guard.0.take() { let _ = tx.send(()); }
    let reply: Value = serde_json::from_str(&out_rx.recv_timeout(TIMEOUT).unwrap()).unwrap();
    assert_eq!(reply["id"], 11);
    assert_eq!(reply["result"]["content"][0]["text"], "eof-drained");
    assert_eq!(relay_thread.join().unwrap(), 0);
    stop.store(true, Ordering::SeqCst);
    wake(&label);
    server.join().unwrap();

    // 2. Setting `stop` while a read-only call is blocked in flight terminates the bridge thread promptly.
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let _release_guard2 = SendOnDrop(Some(release_tx));
    let (label2, token2) = (new_label(), new_token());
    let host2: Arc<dyn ToolHost + Send + Sync> = Arc::new(DelayedHost {
        started: started_tx,
        release: Mutex::new(Some(release_rx)),
    });
    let stop2 = Arc::new(AtomicBool::new(false));
    let server2 = serve(&label2, &token2, host2, stop2.clone()).expect("bind");
    let mut client2 = Client::connect(&label2, &token2, TIMEOUT).expect("auth");
    let (groups, in_flight) = client2.submit(&[request(12, "tools/call", json!({"name": "read_file", "arguments": {}}))], 0).unwrap();
    assert!(groups.is_empty() && in_flight == 1);
    started_rx.recv_timeout(TIMEOUT).expect("in-flight call started");
    let stopped_at = Instant::now();
    stop2.store(true, Ordering::SeqCst);
    wake(&label2);
    let (done_tx, done_rx) = mpsc::channel();
    std::thread::spawn(move || { let _ = server2.join(); let _ = done_tx.send(()); });
    done_rx.recv_timeout(Duration::from_secs(2)).expect("stop must end bridge thread promptly even with in-flight worker");
    assert!(stopped_at.elapsed() < Duration::from_secs(2));
}

#[test]
fn submit_keeps_large_answers_in_separate_frames() {
    struct Large;
    impl ToolHost for Large {
        fn tools(&self) -> Vec<Value> { vec![] }
        fn call(&self, _: &str, args: Value) -> (String, bool) {
            (args["n"].to_string().repeat(mcp_rpc::MAX_FRAME * 2 / 3), false)
        }
    }
    let (label, token, stop) = (new_label(), new_token(), Arc::new(AtomicBool::new(false)));
    let server = serve(&label, &token, Arc::new(Large), stop.clone()).expect("bind");
    let mut client = Client::connect(&label, &token, TIMEOUT).expect("auth");
    let read = |n: u64| request(n, "tools/call", json!({"name": "read_file", "arguments": {"n": n}}));
    let (mut groups, mut in_flight) = client.submit(&[read(1), read(2)], BARRIER_WAIT_MS).unwrap();
    while in_flight > 0 {
        let (more, remaining) = client.poll(BARRIER_WAIT_MS).unwrap();
        groups.extend(more);
        in_flight = remaining;
    }
    assert_eq!(groups.len(), 2);
    let mut ids: Vec<u64> = groups.iter().map(|g| parse(g)[0]["id"].as_u64().unwrap()).collect();
    ids.sort_unstable();
    assert_eq!(ids, vec![1, 2]);
    drop(client);
    stop.store(true, Ordering::SeqCst);
    wake(&label);
    server.join().unwrap();
}

#[test]
fn concurrent_clients_run_interleaved_rpcs_and_stop_joins_all_threads() {
    let mut engine = Engine::start();
    let mut c1 = engine.client().expect("c1 connects");
    let mut c2 = engine.client().expect("c2 connects while c1 is open");
    let mut c3 = engine.client().expect("c3 connects while c1 and c2 are open");

    // Interleaved RPCs across all three simultaneous authenticated relays.
    assert_eq!(parse(&c2.exchange(&request(20, "tools/list", json!({}))).unwrap())[0]["id"], 20);
    assert_eq!(parse(&c1.exchange(&request(10, "tools/call", json!({"name": "echo", "arguments": {"from": 1}}))).unwrap())[0]["result"]["content"][0]["text"], "ok {\"from\":1}");
    assert_eq!(parse(&c3.exchange(&request(30, "tools/call", json!({"name": "echo", "arguments": {"from": 3}}))).unwrap())[0]["result"]["content"][0]["text"], "ok {\"from\":3}");

    // Dropping one relay leaves the remaining relays unaffected.
    drop(c2);
    assert_eq!(parse(&c1.exchange(&request(11, "ping", json!({}))).unwrap())[0]["id"], 11);
    assert_eq!(parse(&c3.exchange(&request(31, "ping", json!({}))).unwrap())[0]["id"], 31);

    // Stopping while c1 and c3 are still open and idle must unwind and join all connection threads promptly.
    engine.stop.store(true, Ordering::SeqCst);
    wake(&engine.label);
    let thread = engine.thread.take().unwrap();
    let (done, finished) = mpsc::channel();
    std::thread::spawn(move || { let _ = thread.join(); let _ = done.send(()); });
    finished.recv_timeout(Duration::from_secs(2)).expect("stop must join all idle concurrent connection threads");
    drop((c1, c3));
}

#[test]
fn concurrency_cap_bounds_simultaneous_relays_and_releases_slots_on_disconnect() {
    let mut engine = Engine::start();
    let mut held: Vec<Client> = (0..MAX_CONCURRENT_RELAYS)
        .map(|_| engine.client().expect("within MAX_CONCURRENT_RELAYS"))
        .collect();
    for (idx, client) in held.iter_mut().enumerate() {
        assert_eq!(parse(&client.exchange(&request(idx as u64 + 1, "ping", json!({}))).unwrap())[0]["id"], idx as u64 + 1);
    }

    // While all MAX_CONCURRENT_RELAYS slots are occupied, an extra relay waits rather than spawning unboundedly.
    let (label, token) = (engine.label.clone(), engine.token.clone());
    let (authed_tx, authed_rx) = mpsc::channel();
    let extra = std::thread::spawn(move || {
        let mut client = Client::connect(&label, &token, Duration::from_secs(5)).expect("served once a slot opens");
        let _ = authed_tx.send(());
        parse(&client.exchange(&request(99, "ping", json!({}))).unwrap())
    });
    assert!(
        authed_rx.recv_timeout(Duration::from_millis(80)).is_err(),
        "relay beyond MAX_CONCURRENT_RELAYS must wait while all slots are active",
    );

    // Closing one active relay releases its slot and unblocks the waiting relay promptly.
    drop(held.pop());
    authed_rx.recv_timeout(Duration::from_secs(2)).expect("waiting relay must authenticate once a slot frees up");
    assert_eq!(extra.join().unwrap()[0]["id"], 99);

    drop(held);
    engine.stop.store(true, Ordering::SeqCst);
    wake(&engine.label);
    engine.thread.take().unwrap().join().unwrap();
}
