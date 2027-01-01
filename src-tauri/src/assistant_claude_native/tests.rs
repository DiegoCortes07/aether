use super::*;
use crate::aether::native_turn::NativeSession;
use crate::assistant::availability::tests::Tmp;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const TOKEN: &str = "SECRET-TURN-TOKEN-0123456789";

fn line(value: Value) -> Vec<u8> { value.to_string().into_bytes() }
fn init(servers: Value, tools: Value) -> Vec<u8> { line(json!({"type": "system", "subtype": "init", "mcp_servers": servers, "tools": tools})) }
fn good_init() -> Vec<u8> { init(json!([{"name": "aether", "status": "connected"}]), json!(["mcp__aether__echo", "mcp__aether__read_file"])) }
fn delta(text: &str) -> Vec<u8> {
    line(json!({"type": "stream_event", "event": {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}}}))
}
fn tool_turn(id: &str, name: &str) -> Vec<u8> {
    line(json!({"type": "assistant", "message": {"id": id, "role": "assistant", "content": [{"type": "tool_use", "id": "toolu_1", "name": name, "input": {}}]}}))
}
fn result(extra: Value) -> Vec<u8> {
    let mut v = json!({"type": "result", "subtype": "success", "is_error": false, "num_turns": 2, "result": "  la respuesta  ", "permission_denials": [], "modelUsage": {"claude-sonnet-x": {}}});
    for (k, x) in extra.as_object().unwrap() { v[k] = x.clone(); }
    line(v)
}
fn stream() -> Stream { Stream::new(2, "requested-model") }
fn started() -> Stream { let mut s = stream(); assert!(matches!(s.feed(&good_init()), Event::Ignore)); s }
fn fail(event: Event) -> AssistantError { match event { Event::Fail(e) => e, _ => panic!("expected a failure") } }

// --- the stream state machine (pure) ------------------------------------------------------------

#[test]
fn init_must_list_aether_as_connected_with_nothing_but_aether_tools() {
    assert!(matches!(stream().feed(&good_init()), Event::Ignore));
    // The aether server missing, failed or pending: the tools are not there, so nothing is trusted.
    for servers in [json!([]), json!([{"name": "aether", "status": "failed"}]), json!([{"name": "other", "status": "connected"}]), json!(null)] {
        let e = fail(stream().feed(&init(servers.clone(), json!(["mcp__aether__echo"]))));
        assert_eq!(e.code, "provider", "{servers}");
    }
    // Any tool that is not an AETHER one fails closed with the tool-use error.
    for tools in [json!(["mcp__aether__echo", "Bash"]), json!(["Read"]), json!(["mcp__other__x"]), json!([42])] {
        let e = fail(stream().feed(&init(json!([{"name": "aether", "status": "connected"}]), tools.clone())));
        assert_eq!((e.code, e.message.as_str()), ("tool_use", crate::assistant_claude::TOOL_USE), "{tools}");
    }
    // No `tools` array at all cannot be checked: fail closed too.
    assert!(matches!(stream().feed(&line(json!({"type": "system", "subtype": "init", "mcp_servers": [{"name": "aether", "status": "connected"}]}))), Event::Fail(_)));
}

#[test]
fn a_server_that_is_not_connected_is_reported_with_the_state_the_cli_gave() {
    let listed = |status: &str| json!([{"name": "other", "status": "connected"}, {"name": "aether", "status": status}]);
    for (servers, said, detail) in [
        (listed("failed"), "falló al arrancar o al conectar (estado «failed»)", "bridge_status=failed"),
        (listed("pending"), "seguía conectando", "bridge_status=pending"),
        (listed("needs-auth"), "quedó en estado «needs-auth»", "bridge_status=needs-auth"),
        (listed("x»\n<b>"), "quedó en estado «xb»", "bridge_status=xb"),
        (json!([{"name": "aether"}]), "no dio el estado", "bridge_status=unknown"),
        (json!([]), "no incluyó el servidor «aether»", "bridge_status=absent"),
    ] {
        let e = fail(stream().feed(&init(servers, json!([]))));
        assert!(e.message.starts_with("Claude Code no pudo conectar las herramientas de AETHER: ") && e.message.contains(said), "{}", e.message);
        assert_eq!(e.detail.as_deref(), Some(detail));
    }
}

#[test]
fn text_deltas_come_out_in_order_and_other_events_are_ignored() {
    let mut s = started();
    assert!(matches!(s.feed(&delta("Ho")), Event::Text(t) if t == "Ho"));
    assert!(matches!(s.feed(&delta("la")), Event::Text(t) if t == "la"));
    for block in [json!({"type":"input_json_delta","partial_json":"{}"}), json!({"type":"thinking_delta","thinking":"private"})] {
        let update = line(json!({"type":"stream_event","event":{"type":"content_block_delta","delta":block}}));
        assert!(matches!(s.feed(&update), Event::Progress), "a heartbeat is not visible text");
    }
    for ignored in [
        line(json!({"type": "stream_event", "event": {"type": "message_start"}})),
        line(json!({"type": "user", "message": {"content": [{"type": "tool_result", "content": "x"}]}})),
        line(json!({"type": "rate_limit_event"})),
        line(json!({"type": "something_new", "payload": 1})),
        line(json!({"no_type": true})),
        b"not json at all".to_vec(),
        b"   ".to_vec(),
        line(json!({"type": "assistant", "message": {"id": "m", "content": [{"type": "text", "text": "hola"}]}})),
    ] {
        assert!(matches!(s.feed(&ignored), Event::Ignore), "{}", String::from_utf8_lossy(&ignored));
    }
}

#[test]
fn the_stream_reports_where_a_message_starts_calls_aether_and_ends() {
    let event = |event: Value| line(json!({"type": "stream_event", "event": event}));
    let block = |block: Value| event(json!({"type": "content_block_start", "index": 0, "content_block": block}));
    let (mut s, now) = (started(), Instant::now());
    s.feed(&event(json!({"type": "message_start", "message": {"id": "m1"}})));
    assert!(s.message.more_to_come(now), "the model is writing");
    s.feed(&block(json!({"type": "text", "text": ""})));
    s.feed(&block(json!({"type": "tool_use", "id": "t1", "name": "mcp__aether__echo", "input": {}})));
    s.feed(&event(json!({"type": "message_stop"})));
    assert!(s.message.more_to_come(now), "one call is written and has not arrived");
    s.message.received();
    assert!(!s.message.more_to_come(now));
    // The next message starts from nothing.
    s.feed(&event(json!({"type": "message_start"})));
    s.feed(&event(json!({"type": "message_stop"})));
    assert!(!s.message.more_to_come(now));
}

#[test]
fn stop_reason_on_message_delta_or_assistant_closes_the_message_and_ping_does_not_keep_it_open() {
    let event = |event: Value| line(json!({"type": "stream_event", "event": event}));
    let block = |block: Value| event(json!({"type": "content_block_start", "index": 0, "content_block": block}));
    let mut s = started();
    // `message_delta` with a non-empty `stop_reason` closes the message without waiting for `message_stop`.
    s.feed(&event(json!({"type": "message_start", "message": {"id": "m1"}})));
    s.feed(&block(json!({"type": "tool_use", "id": "t1", "name": "mcp__aether__echo", "input": {}})));
    s.feed(&event(json!({"type": "ping"})));
    s.feed(&event(json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}})));
    let started_wait = Instant::now();
    s.message.wait_end(|| false);
    assert!(started_wait.elapsed() < Duration::from_millis(200), "message_delta stop_reason must close wait_end immediately");

    // A complete `assistant` frame with `stop_reason` also closes an open message.
    s.feed(&event(json!({"type": "message_start", "message": {"id": "m2"}})));
    s.feed(&block(json!({"type": "tool_use", "id": "t2", "name": "mcp__aether__echo", "input": {}})));
    s.feed(&line(json!({"type": "assistant", "message": {"id": "m2", "role": "assistant", "stop_reason": "tool_use", "content": [{"type": "tool_use", "id": "t2", "name": "mcp__aether__echo", "input": {}}]}})));
    let started_wait = Instant::now();
    s.message.wait_end(|| false);
    assert!(started_wait.elapsed() < Duration::from_millis(200), "assistant stop_reason must close wait_end immediately");
}

#[test]
fn the_runner_reports_the_message_on_the_clock_of_its_request() {
    let (runner, dir) = fake("init(); const ev=(event)=>emit({type:'stream_event',event}); ev({type:'message_start'}); ev({type:'content_block_start',index:0,content_block:{type:'tool_use',name:'mcp__aether__echo'}}); ev({type:'message_stop'}); done('listo');");
    let req = request(&config(), 2, Duration::from_secs(20));
    let (result, _) = run(&runner, &req, &AtomicBool::new(false));
    assert_eq!(result.unwrap().text, "listo");
    req.idle.message.heard();
    assert!(req.idle.message.more_to_come(Instant::now()));
    req.idle.message.received();
    assert!(!req.idle.message.more_to_come(Instant::now()));
    assert_gone(&dir);
}

#[test]
fn every_assistant_message_with_a_tool_use_is_one_turn_and_the_one_past_the_limit_stops() {
    let mut s = started();
    assert!(matches!(s.feed(&tool_turn("m1", "mcp__aether__echo")), Event::Progress));
    // The same API message split in several lines (one per content block) is one turn.
    assert!(matches!(s.feed(&tool_turn("m1", "mcp__aether__echo")), Event::Ignore));
    assert!(matches!(s.feed(&tool_turn("m2", "mcp__aether__echo")), Event::Progress));
    let e = fail(s.feed(&tool_turn("m3", "mcp__aether__echo")));
    assert_eq!(e.code, "max_turns");
    assert!(!e.message.is_empty());
    // A message without id counts each time.
    let mut s = started();
    let no_id = line(json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "mcp__aether__echo"}]}}));
    assert!(matches!(s.feed(&no_id), Event::Progress) && matches!(s.feed(&no_id), Event::Progress));
    assert_eq!(fail(s.feed(&no_id)).code, "max_turns");
}

#[test]
fn a_tool_use_that_is_not_an_aether_tool_is_a_violation() {
    for name in ["Bash", "Read", "mcp__other__echo", "mcp__aether", "aether__echo", ""] {
        let e = fail(started().feed(&tool_turn("m1", name)));
        assert_eq!((e.code, e.message.as_str()), ("tool_use", crate::assistant_claude::TOOL_USE), "{name:?}");
    }
    // Among several blocks, one foreign tool is enough.
    let mixed = line(json!({"type": "assistant", "message": {"id": "m", "content": [
        {"type": "tool_use", "name": "mcp__aether__echo"}, {"type": "tool_use", "name": "Bash"}]}}));
    assert_eq!(fail(started().feed(&mixed)).code, "tool_use");
}

#[test]
fn a_successful_result_is_the_answer_with_the_model_and_usage_of_the_cli() {
    let usage = json!({"input_tokens": 8, "output_tokens": 3, "cache_read_input_tokens": 12, "cache_creation_input_tokens": 5});
    let Event::Done(answer) = started().feed(&result(json!({"usage": usage.clone()}))) else { panic!("expected the answer") };
    assert_eq!((answer.text.as_str(), answer.model.as_str()), ("la respuesta", "claude-sonnet-x"));
    assert_eq!(answer.usage, crate::assistant_claude::parse_usage(&usage));
    assert!(answer.usage.is_some());
    // Several models in the usage (auxiliary ones) or none: the requested model is reported; no usage stays None.
    let Event::Done(answer) = started().feed(&result(json!({"modelUsage": {"a": {}, "b": {}}}))) else { panic!() };
    assert_eq!((answer.model.as_str(), answer.usage), ("requested-model", None));
    let Event::Done(answer) = started().feed(&result(json!({"modelUsage": null}))) else { panic!() };
    assert_eq!(answer.model, "requested-model");
}

#[test]
fn a_failed_result_is_said_with_the_fixed_provider_wording_never_the_raw_text() {
    let err = |extra: Value| fail(started().feed(&result(extra)));
    let limit = err(json!({"is_error": true, "subtype": "error", "result": "Claude AI usage limit reached|1700000000 for alice@example.com"}));
    assert_eq!(limit.code, "provider");
    assert!(limit.message.contains("límite") && !limit.message.contains("alice"), "{}", limit.message);
    assert!(err(json!({"is_error": true, "result": "Invalid API key · Please run /login"})).message.contains("sesión iniciada"));
    let other = err(json!({"is_error": true, "result": format!("trace C:\\Users\\alice\\secret.txt {TOKEN}")}));
    assert_eq!((other.code, other.message.as_str()), ("provider", "Claude Code informó un error"));
    assert_eq!(err(json!({"subtype": "error_max_turns"})).code, "provider");
    // The CLI's own turn limit is not ours: it is a provider error, not "max_turns".
    assert_eq!(err(json!({"is_error": false, "subtype": "error_during_execution"})).message, "Claude Code informó un error");
}

#[test]
fn a_result_with_permission_denials_fails_closed_and_so_does_one_without_a_checked_init() {
    for denials in [json!([{"tool_name": "Bash", "tool_input": {"command": "echo SECRET"}}]), json!("x"), json!({})] {
        let e = fail(started().feed(&result(json!({"permission_denials": denials}))));
        assert_eq!((e.code, e.message.as_str()), ("tool_use", crate::assistant_claude::TOOL_USE));
    }
    assert!(matches!(started().feed(&result(json!({"permission_denials": null}))), Event::Done(_)));
    // Without a verified `system/init` the tools were never checked.
    assert_eq!(fail(stream().feed(&result(json!({})))).code, "unsupported");
}

#[test]
fn a_line_over_the_bound_is_a_protocol_error_and_one_at_the_bound_is_read() {
    let big = vec![b'a'; MAX_LINE + 1];
    let e = fail(started().feed(&big));
    assert_eq!((e.code, e.detail.as_deref()), ("provider", None));
    let base = json!({"type": "rate_limit_event"}).to_string();
    let padded = format!("{base}{}", " ".repeat(MAX_LINE - base.len()));
    assert_eq!(padded.len(), MAX_LINE);
    assert!(matches!(started().feed(padded.as_bytes()), Event::Ignore));
}

// --- the command, the files and the guard --------------------------------------------------------

fn with(dir: &std::path::Path, script: &str) -> ClaudeNativeRunner {
    ClaudeNativeRunner::with("node", &[std::path::Path::new(script)], &dir.join("workspace"), "test-model")
}

fn config() -> Value { json!({"mcpServers": {"aether": {"command": "aether-tui", "args": ["--mcp-bridge", "--pipe", "aether-mcp-abc", "--token-file", "C:/private/aether-mcp-token-test"]}}}) }

fn request<'a>(config: &Value, max_turns: u32, wall_clock: Duration) -> NativeRequest<'a> {
    NativeRequest { on_step: &|_| {}, system: "REGLAS DEL SISTEMA", prompt: "pregunta del usuario", mcp_config: config.clone(), max_turns, idle: wall_clock.into(), model: None, effort: None, images: &[] }
}

fn args_of(cmd: &Command) -> Vec<String> { cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect() }

#[test]
fn the_command_has_every_guard_flag_native_tools_and_neither_safe_mode_nor_max_turns() {
    let dir = Tmp::new();
    let runner = with(&dir.0, "script.js");
    let cmd = runner.command("test-model", Some("high"), std::path::Path::new("C:/ws/mcp.json"), std::path::Path::new("C:/ws/rules.txt"));
    assert!(cmd.get_envs().any(|(k, v)| k == "CLAUDE_CODE_DISABLE_AUTO_MEMORY" && v == Some("1".as_ref())));
    let args = args_of(&cmd);
    let tail: Vec<&str> = args.iter().skip(1).map(String::as_str).collect(); // [0] is the fake's script
    assert_eq!(tail, [
        "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages",
        "--tools", "", "--restricted", "--strict-mcp-config", "--allowedTools", "mcp__aether",
        "--disable-slash-commands", "--no-session-persistence", "--no-chrome", "--permission-mode", "dontAsk", "--permission-prompts", "none",
        "--mcp-config", "C:/ws/mcp.json",
        "--model", "test-model", "--effort", "high", "--system-prompt-file", "C:/ws/rules.txt",
    ]);
    assert!(!args.iter().any(|a| a == "--safe-mode" || a == "--max-turns"));
    assert_eq!(cmd.get_current_dir(), Some(runner.workspace.as_path()));
    // Same scrubbed environment as the one-shot provider: every variable is removed from the child.
    for var in crate::assistant_claude::SCRUBBED_ENV {
        assert!(cmd.get_envs().any(|(k, v)| k == var && v.is_none()), "{var} must be removed");
    }
    // Without an effort the line is the one before efforts existed.
    let plain = args_of(&runner.command("test-model", None, std::path::Path::new("m.json"), std::path::Path::new("r.txt")));
    assert!(!plain.iter().any(|a| a == "--effort"));
}

#[test]
fn saved_chat_resumes_only_the_explicit_provider_uuid_with_fresh_restricted_config_and_images() {
    const UUID: &str = "123e4567-e89b-42d3-a456-426614174000";
    let body = format!(
        "fs.appendFileSync('calls.jsonl', JSON.stringify({{argv, input, config: JSON.parse(fs.readFileSync(flag('--mcp-config'), 'utf8'))}}) + '\\n'); init(); done('answer', {{session_id: '{UUID}'}});"
    );
    let (runner, dir) = fake(&body);
    let cancel = AtomicBool::new(false);
    let session = NativeSession::new(None);
    let image = crate::aether::images::ImageInput { media_type: "image/png", bytes: vec![137, 80, 78, 71] };
    let images = [image];
    let first_config = json!({"mcpServers":{"aether":{"command":"aether-tui","args":["--mcp-bridge","--pipe","aether-mcp-one","--token-file","/private/aether-mcp-token-0123456789abcdef0123456789abcdef"]}}});
    let first = NativeRequest { on_step: &|_| {}, system: "SYSTEM", prompt: "first turn", mcp_config: first_config.clone(), max_turns: 2, idle: Duration::from_secs(5).into(), model: None, effort: None, images: &images };

    let answer = runner.run_chat(&first, &cancel, &|_| {}, &session).unwrap();
    assert_eq!(answer.text, "answer");
    assert_eq!(session.observed().as_deref(), Some(UUID), "only the provider session metadata is saved");

    let resumed = NativeSession::new(session.observed());
    let second_config = json!({"mcpServers":{"aether":{"command":"aether-tui","args":["--mcp-bridge","--pipe","aether-mcp-two","--token-file","/private/aether-mcp-token-fedcba9876543210fedcba9876543210"]}}});
    let second = NativeRequest { on_step: &|_| {}, system: "SYSTEM", prompt: "second turn", mcp_config: second_config.clone(), max_turns: 2, idle: Duration::from_secs(5).into(), model: None, effort: None, images: &images };
    runner.run_chat(&second, &cancel, &|_| {}, &resumed).unwrap();

    let records: Vec<Value> = std::fs::read_to_string(dir.0.join("workspace").join("calls.jsonl")).unwrap()
        .lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(records.len(), 2);
    for (record, expected_config) in records.iter().zip([first_config, second_config]) {
        let args = record["argv"].as_array().unwrap();
        assert!(!args.iter().any(|arg| arg == "--no-session-persistence"), "saved chat turns must allow Claude to persist: {args:?}");
        for guard in ["--tools", "--restricted", "--strict-mcp-config", "--allowedTools", "mcp__aether", "--disable-slash-commands", "--no-chrome", "--permission-mode", "dontAsk", "--permission-prompts", "none"] {
            assert!(args.iter().any(|arg| arg == guard), "guard {guard} remains enabled: {args:?}");
        }
        assert_eq!(record["config"], expected_config, "each turn gets its fresh MCP config");
        assert_eq!(record["input"]["message"]["content"][0]["source"]["data"], "iVBORw==", "attached images remain on chat turns");
    }
    let first_args = records[0]["argv"].as_array().unwrap();
    let second_args = records[1]["argv"].as_array().unwrap();
    assert!(!first_args.iter().any(|arg| arg == "--resume"), "a new chat never attaches to an ambient session");
    let resume_at = second_args.iter().position(|arg| arg == "--resume").expect("explicit provider UUID resume flag");
    assert_eq!(second_args[resume_at + 1], UUID);
    let config_paths: Vec<_> = records.iter().map(|record| {
        let args = record["argv"].as_array().unwrap();
        args[args.iter().position(|arg| arg == "--mcp-config").unwrap() + 1].as_str().unwrap()
    }).collect();
    assert_ne!(config_paths[0], config_paths[1], "each chat turn uses a newly written MCP config file");
    assert_gone(&dir);
}

#[test]
fn chat_does_not_accept_an_assistant_message_id_as_a_provider_session() {
    const FAKE_ID: &str = "123e4567-e89b-42d3-a456-426614174000";
    let body = format!(
        "init(); emit({{type:'assistant', message:{{id:'{FAKE_ID}', role:'assistant', content:[{{type:'text', text:'ordinary assistant output'}}]}}}}); done('answer');"
    );
    let (runner, dir) = fake(&body);
    let cancel = AtomicBool::new(false);
    let session = NativeSession::new(None);
    let config = config();
    let req = request(&config, 2, Duration::from_secs(5));

    assert!(runner.run_chat(&req, &cancel, &|_| {}, &session).is_ok());
    assert_eq!(session.observed(), None, "assistant message IDs are not trusted session metadata");
    assert_gone(&dir);
}

#[test]
fn chat_accepts_a_strict_session_uuid_from_system_init_metadata() {
    const UUID: &str = "123e4567-e89b-42d3-a456-426614174000";
    let body = format!(
        "emit({{type:'system', subtype:'init', session_id:'{UUID}', mcp_servers:[{{name:'aether',status:'connected'}}], tools:['mcp__aether__echo']}}); done('answer');"
    );
    let (runner, dir) = fake(&body);
    let cancel = AtomicBool::new(false);
    let session = NativeSession::new(None);
    let config = config();
    let req = request(&config, 2, Duration::from_secs(5));

    assert!(runner.run_chat(&req, &cancel, &|_| {}, &session).is_ok());
    assert_eq!(session.observed().as_deref(), Some(UUID), "system/init is trusted transport metadata");
    assert_gone(&dir);
}

#[test]
fn chat_ignores_non_uuid_session_metadata() {
    let (runner, dir) = fake("init(); done('answer', {session_id:'assistant-session-not-a-uuid'});");
    let cancel = AtomicBool::new(false);
    let session = NativeSession::new(None);
    let config = config();
    let req = request(&config, 2, Duration::from_secs(5));

    assert!(runner.run_chat(&req, &cancel, &|_| {}, &session).is_ok());
    assert_eq!(session.observed(), None, "Claude session persistence accepts only strict UUID metadata");
    assert_gone(&dir);
}

#[test]
fn the_config_file_is_exclusive_private_to_the_run_and_removed_on_drop_even_on_a_panic() {
    let dir = Tmp::new();
    let path = dir.0.join("mcp.json");
    let guard = TempFile::create(&path, TOKEN.as_bytes()).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), TOKEN);
    // Never overwrites: a file that exists is not ours.
    assert!(TempFile::create(&path, b"other").is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), TOKEN);
    drop(guard);
    assert!(!path.exists());

    let panicking = dir.0.join("panic.json");
    let outcome = std::panic::catch_unwind(|| {
        let _guard = TempFile::create(&panicking, b"{}").unwrap();
        assert!(panicking.exists());
        panic!("a panic while the run owns the file");
    });
    assert!(outcome.is_err());
    assert!(!panicking.exists(), "the guard removes the file while unwinding");
}

// --- process behaviour through a fake `claude` ---------------------------------------------------

/// A node script standing in for `claude`: it beats into `beat` while alive (so a test can prove it is gone), reads the first
/// stdin line (the stream-json user message), then runs `body`. The helpers print stream-json lines like the real CLI.
fn fake(body: &str) -> (ClaudeNativeRunner, Tmp) {
    let dir = Tmp::new();
    let beat = dir.0.join("beat").to_string_lossy().replace('\\', "/");
    let src = format!(r#"
const fs = require('fs');
const argv = process.argv.slice(2);
fs.writeFileSync('{beat}', 'x');
setInterval(() => fs.appendFileSync('{beat}', 'x'), 25);
const emit = o => process.stdout.write(JSON.stringify(o) + '\n');
const init = (tools = ['mcp__aether__echo']) => emit({{type: 'system', subtype: 'init', mcp_servers: [{{name: 'aether', status: 'connected'}}], tools}});
const delta = text => emit({{type: 'stream_event', event: {{type: 'content_block_delta', index: 0, delta: {{type: 'text_delta', text}}}}}});
const tool = (id, name = 'mcp__aether__echo') => emit({{type: 'assistant', message: {{id, role: 'assistant', content: [{{type: 'tool_use', id: 't' + id, name, input: {{}}}}]}}}});
const done = (text, extra = {{}}) => emit(Object.assign({{type: 'result', subtype: 'success', is_error: false, num_turns: 1, result: text, permission_denials: [], modelUsage: {{'fake-model': {{}}}}, usage: {{input_tokens: 1, output_tokens: 2, cache_read_input_tokens: 3, cache_creation_input_tokens: 4}}}}, extra));
const flag = name => argv[argv.indexOf(name) + 1];
let buf = '', started = false;
process.stdin.on('data', d => {{
  buf += d;
  if (!started && buf.includes('\n')) {{ started = true; const input = JSON.parse(buf.split('\n')[0]); run(input); }}
}});
function run(input) {{ {body} }}
"#);
    let script = dir.0.join("fake-claude.js");
    std::fs::write(&script, src).unwrap();
    let runner = with(&dir.0, &script.to_string_lossy());
    (runner, dir)
}

fn beat_len(dir: &Tmp) -> u64 { std::fs::metadata(dir.0.join("beat")).map(|m| m.len()).unwrap_or(0) }

/// The launch-capture fake keeps the ordinary fake CLI protocol and records only its local argv for assertions.
fn fake_with_args(body: &str) -> (ClaudeNativeRunner, Tmp, std::path::PathBuf) {
    let (runner, dir) = fake(body);
    let script = dir.0.join("fake-claude.js");
    let args_path = dir.0.join("argv.json");
    let path = args_path.to_string_lossy().replace('\\', "/");
    let source = std::fs::read_to_string(&script).unwrap();
    let old = "const argv = process.argv.slice(2);";
    let new = format!("{old}\nfs.writeFileSync('{path}', JSON.stringify(argv));");
    assert!(source.contains(old), "the fake's argv capture point changed");
    std::fs::write(&script, source.replace(old, &new)).unwrap();
    (runner, dir, args_path)
}

fn permission_request(tool: &str, command: &str) -> String {
    permission_request_input(tool, json!({"command": command}))
}

fn permission_request_input(tool: &str, input: Value) -> String {
    let call = json!({"type":"assistant", "message":{"id":"message-1", "content":[
        {"type":"tool_use", "id":"toolu-1", "name":tool, "input":input}
    ]}});
    let request = json!({
        "type": "control_request", "request_id": "request-1",
        "request": {"subtype": "can_use_tool", "tool_name": tool, "tool_use_id": "toolu-1", "input": input}
    });
    let result = json!({"type":"user", "message":{"content":[
        {"type":"tool_result", "tool_use_id":"toolu-1", "content":"synthetic provider output"}
    ]}});
    format!("emit({call}); emit({request}); emit({result});")
}

#[test]
fn native_console_grant_keeps_aether_mcp_and_uses_host_permission_requests() {
    let body = format!("init(['Bash', 'mcp__aether__echo']); {}; done('answer');",
        permission_request("Bash", "echo test"));
    let (runner, _dir, args_path) = fake_with_args(&body);
    let access = crate::aether::native_console::Access::fixture(runner.workspace.clone(), true);
    let mut session = NativeSession::new(None);
    session.console = Some(access.clone());
    let req = request(&config(), 20, Duration::from_secs(5));

    let result = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session);

    assert!(result.is_ok(), "a granted console request should complete: {result:?}");
    assert!(access.used(), "the granted native permission request must be consumed");
    let args: Vec<String> = serde_json::from_slice(&std::fs::read(args_path).unwrap()).unwrap();
    let value = |flag: &str| args.iter().position(|arg| arg == flag).and_then(|at| args.get(at + 1)).map(String::as_str);
    assert_eq!(value("--permission-prompts"), Some("host"));
    assert_eq!(value("--permission-mode"), Some("manual"));
    assert_eq!(value("--tools"), Some("Bash,Read"));
    assert_eq!(value("--permission-prompt-tool"), Some("stdio"));
    assert_eq!(value("--settings"), Some(r#"{"permissions":{"ask":["Bash","Read"]}}"#));
    assert!(args.iter().any(|arg| arg == "--mcp-config"), "the ordinary Aether MCP config stays loaded");
    assert!(args.iter().any(|arg| arg == "mcp__aether"), "Aether tools remain available alongside the console");
    assert!(!args.iter().any(|arg| arg.eq_ignore_ascii_case("bypassPermissions")), "native console access must not bypass Claude permission checks");
}

#[test]
fn console_turn_never_resumes_or_persists_a_provider_session() {
    let (runner, _dir, args_path) = fake_with_args("init(['Bash', 'mcp__aether__echo']); emit({type:'result', subtype:'success', is_error:false, result:'fresh console turn', session_id:'123e4567-e89b-12d3-a456-426614174000'});");
    let mut session = NativeSession::new(Some("not-a-provider-session".into()));
    session.console = Some(crate::aether::native_console::Access::fixture(runner.workspace.clone(), true));
    let req = request(&config(), 20, Duration::from_secs(5));

    let result = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session);

    assert!(result.is_ok(), "a console turn ignores an unusable saved provider resume id");
    assert!(session.observed().is_none(), "console provider identity is not persisted back into Aether's chat session");
    let args: Vec<String> = serde_json::from_slice(&std::fs::read(args_path).unwrap()).unwrap();
    assert!(!args.iter().any(|arg| arg == "--resume"), "a console grant always starts a fresh provider turn");
    assert!(args.iter().any(|arg| arg == "--no-session-persistence"), "provider state is not persisted across console turns");
}

#[test]
fn console_paths_are_canonical_and_platform_case_rules_do_not_escape_the_grant() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).canonicalize().unwrap();
    assert!(scoped_existing_path(&root, "Cargo.toml").is_some());
    let outside = root.parent().unwrap();
    assert!(scoped_existing_path(&root, outside.to_str().unwrap()).is_none());
    #[cfg(windows)] {
        let differently_cased = root.to_string_lossy().to_uppercase();
        let actual = scoped_existing_path(&root, &differently_cased).expect("Windows path comparison is case-insensitive after canonicalization");
        assert!(same_canonical_path(&actual, &root));
        for denied in [r"\\?\UNC\server\share\x", r"\\.\C:\x", r"\\server\share\x", r"\\?\GLOBALROOT\Device\x"] {
            assert!(scoped_existing_path(&root, denied).is_none(), "{denied}");
        }
        assert!(scoped_existing_path(&root, &format!(r"{differently_cased}\..\Cargo.toml")).is_none());
    }
}

fn native_call(id: &str, tool: &str, input: Value) -> Value {
    json!({"type":"assistant", "message":{"id":"message-1", "content":[
        {"type":"tool_use", "id":id, "name":tool, "input":input}
    ]}})
}

fn permission_for(id: &str, tool: &str, input: Value) -> Value {
    json!({"type":"control_request", "request_id":"request-1", "request":{
        "subtype":"can_use_tool", "tool_name":tool, "tool_use_id":id, "input":input
    }})
}

#[test]
fn native_console_permission_must_match_a_prior_exact_tool_use_once() {
    let dir = Tmp::new();
    let mut session = NativeSession::new(None);
    session.console = Some(crate::aether::native_console::Access::fixture(dir.0.clone(), true));
    let init = init(json!([{"name":"aether","status":"connected"}]), json!(["Bash", "Read", "mcp__aether__echo"]));
    let request = line(permission_for("toolu-1", "Bash", json!({"command":"echo ok"})));

    let mut stale = Stream::new(10, "test-model");
    assert!(matches!(stale.feed_chat(&init, Some(&session)), Event::Ignore));
    assert!(matches!(stale.feed_chat(&request, Some(&session)), Event::Fail(_)), "request without its assistant declaration is stale");

    let mut mismatch = Stream::new(10, "test-model");
    assert!(matches!(mismatch.feed_chat(&init, Some(&session)), Event::Ignore));
    let declared = line(native_call("toolu-1", "Bash", json!({"command":"echo original"})));
    assert!(matches!(mismatch.feed_chat(&declared, Some(&session)), Event::Progress));
    assert!(matches!(mismatch.feed_chat(&request, Some(&session)), Event::Fail(_)), "host request input must exactly match the declaration");

    let mut duplicate = Stream::new(10, "test-model");
    assert!(matches!(duplicate.feed_chat(&init, Some(&session)), Event::Ignore));
    assert!(matches!(duplicate.feed_chat(&declared, Some(&session)), Event::Progress));
    assert!(matches!(duplicate.feed_chat(&line(permission_for("toolu-1", "Bash", json!({"command":"echo original"}))), Some(&session)), Event::Permission(_)));
    assert!(matches!(duplicate.feed_chat(&line(permission_for("toolu-1", "Bash", json!({"command":"echo original"}))), Some(&session)), Event::Fail(_)), "the same request cannot be replayed");
}

#[test]
fn claude_console_receipt_requires_the_correlated_tool_result_not_permission_alone() {
    let dir = Tmp::new();
    let mut session = NativeSession::new(None);
    session.console = Some(crate::aether::native_console::Access::fixture(dir.0.clone(), true));
    let mut stream = Stream::new(10, "test-model");
    assert!(matches!(stream.feed_chat(&init(json!([{"name":"aether","status":"connected"}]),
        json!(["Bash", "Read", "mcp__aether__echo"])), Some(&session)), Event::Ignore));
    assert!(matches!(stream.feed_chat(&line(native_call("toolu-shell", "Bash", json!({"command":"cargo check"}))), Some(&session)), Event::Progress));
    let request = line(permission_for("toolu-shell", "Bash", json!({"command":"cargo check"})));
    let Event::Permission(permission) = stream.feed_chat(&request, Some(&session)) else { panic!("permission request") };
    assert!(stream.approved_native.is_empty());
    stream.approved_native.insert(permission.tool_use_id, NativeCall { tool: permission.tool, input: permission.input });
    let result = line(json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"toolu-shell","is_error":false,"content":"private output"}]}}));
    assert!(matches!(stream.feed_chat(&result, Some(&session)), Event::NativeResults(results)
        if results == [("toolu-shell".to_owned(), Some(false))]));
}

#[test]
fn native_console_rejects_unapproved_results_and_success_with_unanswered_native_calls() {
    let dir = Tmp::new();
    let mut session = NativeSession::new(None);
    session.console = Some(crate::aether::native_console::Access::fixture(dir.0.clone(), true));
    let init = init(json!([{"name":"aether","status":"connected"}]), json!(["Bash", "Read", "mcp__aether__echo"]));

    let mut result = Stream::new(10, "test-model");
    assert!(matches!(result.feed_chat(&init, Some(&session)), Event::Ignore));
    let orphan = line(json!({"type":"user", "message":{"content":[{"type":"tool_result", "tool_use_id":"unknown", "content":"not authorized"}]}}));
    assert!(matches!(result.feed_chat(&orphan, Some(&session)), Event::Fail(_)), "a result without a tracked Aether or approved native call is not implicit authorization");

    let mut unanswered = Stream::new(10, "test-model");
    assert!(matches!(unanswered.feed_chat(&init, Some(&session)), Event::Ignore));
    assert!(matches!(unanswered.feed_chat(&line(native_call("toolu-2", "Read", json!({"file_path":"README.md"}))), Some(&session)), Event::Progress));
    assert!(matches!(unanswered.feed_chat(&line(json!({"type":"result", "subtype":"success", "is_error":false, "result":"answer"})), Some(&session)), Event::Fail(_)), "provider success cannot bypass a pending permission request");
}

#[test]
fn native_console_refusal_does_not_accept_a_success_result_from_claude() {
    let body = format!("init(['Bash', 'mcp__aether__echo']); {}; done('must not be accepted');",
        permission_request("Bash", "echo denied"));
    let (runner, _dir, _args_path) = fake_with_args(&body);
    let access = crate::aether::native_console::Access::fixture(runner.workspace.clone(), false);
    let mut session = NativeSession::new(None);
    session.console = Some(access.clone());
    let req = request(&config(), 20, Duration::from_secs(5));

    let result = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session);

    assert!(result.is_err(), "a denied host permission must fail closed, not accept the fake CLI's later result");
    assert!(access.used(), "the refused native permission request must be recorded as used");
}

/// The fake asks for `input`, sends the host's reason back as the CLI does, and ends with `denials` in its result.
fn refused_then_done(input: Value, allow: bool, denials: &str) -> (Result<NativeAnswer, AssistantError>, std::sync::Arc<crate::aether::native_console::Access>, Tmp) {
    let call = json!({"type":"assistant", "message":{"id":"message-1", "content":[{"type":"tool_use", "id":"toolu-1", "name":"Bash", "input":input}]}});
    let ask = json!({"type":"control_request", "request_id":"request-1", "request":{"subtype":"can_use_tool", "tool_name":"Bash", "tool_use_id":"toolu-1", "input":input}});
    let body = format!("init(['Bash', 'mcp__aether__echo']); emit({call}); emit({ask});
      const wait = setInterval(() => {{
        const line = buf.split('\\n').find(l => l.includes('control_response'));
        if (!line || !buf.endsWith('\\n')) return;
        clearInterval(wait);
        const told = JSON.parse(line).response.response;
        emit({{type: 'user', message: {{content: [{{type: 'tool_result', tool_use_id: 'toolu-1', is_error: true, content: told.message}}]}}}});
        done(told.behavior + ' ' + told.message, {{permission_denials: {denials}}});
      }}, 10);");
    let (runner, dir, _) = fake_with_args(&body);
    let access = crate::aether::native_console::Access::fixture(runner.workspace.clone(), allow);
    let mut session = NativeSession::new(None);
    session.console = Some(access.clone());
    let result = runner.run_chat(&request(&config(), 20, Duration::from_secs(20)), &AtomicBool::new(false), &|_| {}, &session);
    (result, access, dir)
}

const OWN_DENIAL: &str = "[{tool_name: 'Bash', tool_use_id: 'toolu-1', tool_input: {}}]";

#[test]
fn a_command_the_host_refuses_comes_back_with_its_reason_and_the_run_goes_on() {
    let elsewhere = std::env::temp_dir();
    for (input, allow, kind) in [
        (json!({"command":"echo no"}), false, "[state] "),
        (json!({"command":"npm run dev", "run_in_background":true}), true, "[arguments] "),
        (json!({"command":"echo x", "env":{"A":"b"}}), true, "[arguments] "),
        (json!({"command":"echo x", "cwd":elsewhere.to_string_lossy()}), true, "[access] "),
    ] {
        let (result, access, _dir) = refused_then_done(input.clone(), allow, OWN_DENIAL);
        let answer = result.unwrap_or_else(|e| panic!("{input}: {} {}", e.code, e.message));
        assert!(answer.text.starts_with(&format!("deny refused: {kind}")), "{input}: {}", answer.text);
        assert_eq!(access.take_refusal(), None, "Claude already has the reason");
        assert!(!access.worked(), "nothing ran");
    }
}

#[test]
fn a_denial_the_host_did_not_give_still_ends_the_run() {
    for denials in ["[{tool_name: 'Bash', tool_use_id: 'toolu-9', tool_input: {}}]", "[{tool_name: 'Bash'}]", "'toolu-1'",
        "[{tool_name: 'Bash', tool_use_id: 'toolu-1'}, {tool_name: 'Write', tool_use_id: 'toolu-9'}]"] {
        let (result, _, _dir) = refused_then_done(json!({"command":"echo no"}), false, denials);
        assert_eq!(result.err().map(|e| e.code), Some("tool_use"), "{denials}");
    }
}

#[test]
fn an_ungranted_native_tool_request_fails_closed_without_console_access() {
    let body = format!("init(['Bash', 'mcp__aether__echo']); {}; done('must not be accepted');",
        permission_request("Bash", "echo ungranted"));
    let (runner, _dir, _args_path) = fake_with_args(&body);
    let session = NativeSession::new(None);
    let req = request(&config(), 20, Duration::from_secs(5));

    let result = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session);

    assert!(result.is_err(), "a native permission event cannot create console authority on its own");
}

#[test]
fn native_console_permission_requests_reject_unknown_malformed_and_out_of_scope_calls() {
    let dir = Tmp::new();
    let access = crate::aether::native_console::Access::fixture(dir.0.join("workspace"), true);
    let mut session = NativeSession::new(None);
    session.console = Some(access.clone());
    let mut stream = Stream::new(10, "test-model");
    assert!(matches!(stream.feed_chat(&init(json!([{"name":"aether","status":"connected"}]),
        json!(["Bash", "Read", "mcp__aether__echo"])), Some(&session)), Event::Ignore));
    for request in [
        json!({"type":"control_request", "request_id":"r1", "request":{"subtype":"other", "tool_name":"Bash", "tool_use_id":"u1", "input":{"command":"echo x"}}}),
        json!({"type":"control_request", "request":{"subtype":"can_use_tool", "tool_name":"Bash", "tool_use_id":"u1", "input":{"command":"echo x"}}}),
        json!({"type":"control_request", "request_id":"r1", "request":{"subtype":"can_use_tool", "tool_name":"Write", "tool_use_id":"u1", "input":{"path":"x"}}}),
    ] {
        let event = stream.feed_chat(&line(request), Some(&session));
        assert!(matches!(event, Event::Fail(_)), "unknown or malformed permission must fail closed");
    }

    let (runner, _fake, _args_path) = fake_with_args(&format!(
        "init(['Bash', 'mcp__aether__echo']); {}; done('must not be accepted');",
        permission_request_input("Bash", json!({"command":"echo out of scope", "cwd": dir.0.to_string_lossy()}))));
    let mut session = NativeSession::new(None);
    session.console = Some(access.clone());
    let req = request(&config(), 20, Duration::from_secs(5));
    let result = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session);
    assert!(result.is_err(), "a path outside the granted folder must not reach Claude's shell");
    assert!(access.used(), "malformed and out-of-scope requests consume the one-shot access to prevent replay");
}

/// Waits (bounded) until the fake has started, so a loaded machine that boots node late does not eat the timing under test.
fn wait_for_beat(beat: &std::path::Path) {
    let until = Instant::now() + Duration::from_secs(10);
    while std::fs::metadata(beat).map(|m| m.len()).unwrap_or(0) == 0 && Instant::now() < until { std::thread::sleep(Duration::from_millis(20)); }
}

/// The fake is gone when its heartbeat stops growing (bounded: a fixed pause, no loop on the process).
fn assert_gone(dir: &Tmp) {
    assert!(beat_len(dir) > 0, "the fake never ran");
    std::thread::sleep(Duration::from_millis(100));
    let before = beat_len(dir);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(beat_len(dir), before, "the fake CLI is still alive");
}

fn run(runner: &ClaudeNativeRunner, req: &NativeRequest<'_>, cancel: &AtomicBool) -> (Result<NativeAnswer, AssistantError>, Vec<String>) {
    let seen = Mutex::new(Vec::new());
    let result = runner.run_native(req, cancel, &|t| seen.lock().unwrap().push(t.to_owned()));
    (result, seen.into_inner().unwrap())
}

#[test]
fn a_scripted_stream_gives_the_answer_the_deltas_in_order_and_the_one_user_message() {
    let (runner, dir) = fake(r#"
      emit({type: 'noise', n: 1}); init(); delta('Ho'); delta('la '); tool('m1'); delta('mundo');
      done('  Hola mundo  ' + JSON.stringify({message: input.message, type: input.type, argv: argv.length}));
    "#);
    let (result, deltas) = run(&runner, &request(&config(), 20, Duration::from_secs(20)), &AtomicBool::new(false));
    let answer = result.unwrap_or_else(|e| panic!("{} {}", e.code, e.message));
    assert_eq!(deltas, ["Ho", "la ", "mundo"]);
    assert!(answer.text.starts_with("Hola mundo"), "{}", answer.text);
    let seen: Value = serde_json::from_str(answer.text.trim_start_matches("Hola mundo")).unwrap();
    assert_eq!(seen["type"], "user");
    assert_eq!(seen["message"]["role"], "user");
    assert_eq!(seen["message"]["content"][0]["text"], "pregunta del usuario");
    assert_eq!(answer.model, "fake-model");
    assert_eq!(answer.usage.map(|u| (u.input, u.output)), Some((Some(8), Some(2))));
    assert_gone(&dir);
}

#[test]
fn local_cli_runner_returns_a_sanitized_transport_error() {
    let (runner, dir) = fake(r#"init(); emit({type: 'error', error: {type: 'api_error', message: 'socket hang up ECONNRESET private-token'}});"#);
    let (result, _) = run(&runner, &request(&config(), 20, Duration::from_secs(20)), &AtomicBool::new(false));
    let error = result.err().expect("transport error frame must fail the local CLI turn");
    assert_eq!(error.code, "network");
    assert!(error.message.contains("conexión"));
    assert!(!error.message.contains("private-token"));
    assert_gone(&dir);
}

#[test]
fn the_one_user_message_carries_the_turns_images_before_its_text() {
    let (runner, dir) = fake(r#"init(); done(JSON.stringify(input.message.content));"#);
    let images = [crate::aether::images::ImageInput { media_type: "image/webp", bytes: b"RIFF".to_vec() }];
    let req = NativeRequest { images: &images, ..request(&config(), 20, Duration::from_secs(20)) };
    let (result, _) = run(&runner, &req, &AtomicBool::new(false));
    let content: Value = serde_json::from_str(result.unwrap_or_else(|e| panic!("{} {}", e.code, e.message)).text.trim()).unwrap();
    assert_eq!(content, serde_json::json!([
        {"type": "image", "source": {"type": "base64", "media_type": "image/webp", "data": "UklGRg=="}},
        {"type": "text", "text": "pregunta del usuario"},
    ]));
    assert_gone(&dir);
}

#[test]
fn the_config_and_system_files_exist_during_the_run_and_the_token_never_reaches_an_error() {
    let (runner, dir) = fake(r#"
      init();
      const fs = require('fs');
      const cfg = flag('--mcp-config'), sys = flag('--system-prompt-file');
      const seen = {cfg: fs.readFileSync(cfg, 'utf8'), sys: fs.readFileSync(sys, 'utf8'), cwd: process.cwd(), cfgPath: cfg, sysPath: sys};
      process.stdout.write(JSON.stringify({type: 'result', subtype: 'success', is_error: false, result: JSON.stringify(seen), permission_denials: []}) + '\n');
    "#);
    let req = request(&config(), 20, Duration::from_secs(20));
    let (result, _) = run(&runner, &req, &AtomicBool::new(false));
    let seen: Value = serde_json::from_str(&result.unwrap_or_else(|e| panic!("{} {}", e.code, e.message)).text).unwrap();
    assert_eq!(serde_json::from_str::<Value>(seen["cfg"].as_str().unwrap()).unwrap(), config(), "the CLI read the turn's config from the file");
    assert_eq!(seen["sys"], "REGLAS DEL SISTEMA");
    let (cfg_path, sys_path) = (PathBuf::from(seen["cfgPath"].as_str().unwrap()), PathBuf::from(seen["sysPath"].as_str().unwrap()));
    let workspace = dir.0.join("workspace");
    assert!(cfg_path.starts_with(&workspace) && sys_path.starts_with(&workspace), "files live in the provider workspace");
    assert!(!cfg_path.exists(), "the config (it holds the token) is gone once the run ends");
    assert_eq!(std::fs::read_to_string(&sys_path).unwrap(), "REGLAS DEL SISTEMA", "the system file is content-named and shared, not secret");
    // Nothing else with the token is left in the workspace.
    for entry in std::fs::read_dir(&workspace).unwrap() {
        let path = entry.unwrap().path();
        assert!(!std::fs::read_to_string(&path).unwrap_or_default().contains(TOKEN), "{}", path.display());
    }
    assert_gone(&dir);

    // An error never carries the token (nor the raw provider text).
    let (runner, dir) = fake(&format!("init(); done('boom {TOKEN} ' + flag('--mcp-config').replace(/[0-9]/g, '#'), {{is_error: true}});"));
    let (result, _) = run(&runner, &req, &AtomicBool::new(false));
    let e = result.err().expect("an error result is an error");
    assert!(!e.message.contains(TOKEN) && !e.message.contains("mcp-"), "{}", e.message);
    assert_eq!((e.code, e.message.as_str()), ("provider", "Claude Code informó un error"));
    assert_gone(&dir);
}

#[test]
fn cancel_returns_promptly_with_the_child_gone() {
    let (runner, dir) = fake("init(); delta('empiezo'); setTimeout(() => done('tarde'), 60000);");
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let set_at: std::sync::Arc<Mutex<Option<Instant>>> = Default::default();
    let thread = {
        let (cancel, set_at, beat) = (cancel.clone(), set_at.clone(), dir.0.join("beat"));
        std::thread::spawn(move || { wait_for_beat(&beat); std::thread::sleep(Duration::from_millis(300)); *set_at.lock().unwrap() = Some(Instant::now()); cancel.store(true, Ordering::SeqCst); })
    };
    let started = Instant::now();
    let (result, _) = run(&runner, &request(&config(), 20, Duration::from_secs(30)), &cancel);
    let returned = Instant::now();
    thread.join().unwrap();
    assert_eq!(result.err().map(|e| e.code), Some("cancelled"));
    let set_at = set_at.lock().unwrap().expect("the flag was set before the run could end");
    assert!(returned.duration_since(set_at) < Duration::from_secs(1), "cancel took {:?}", returned.duration_since(set_at));
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_gone(&dir);
    // Already cancelled before the start: no child is even left behind.
    let (runner, dir) = fake("init(); setTimeout(() => done('x'), 60000);");
    let (result, _) = run(&runner, &request(&config(), 20, Duration::from_secs(30)), &AtomicBool::new(true));
    assert_eq!(result.err().map(|e| e.code), Some("cancelled"));
    if beat_len(&dir) > 0 { assert_gone(&dir); }
}

#[test]
fn native_idle_budget_renews_on_streamed_text() {
    let (runner, dir) = fake("init(); let n=0; const beat=setInterval(()=>{ if (++n === 6) { clearInterval(beat); done('final'); } else { delta('a'); } }, 300);");
    let (result, deltas) = run(&runner, &request(&config(), 20, Duration::from_millis(1400)), &AtomicBool::new(false));
    assert_eq!(result.unwrap().text, "final");
    assert_eq!(deltas.concat(), "aaaaa");
    assert_gone(&dir);
}

#[test]
fn the_idle_budget_stops_a_silent_cli() {
    let (runner, dir) = fake("init(); setTimeout(() => done('tarde'), 60000);");
    let started = Instant::now();
    let (result, _) = run(&runner, &request(&config(), 20, Duration::from_secs(6)), &AtomicBool::new(false));
    assert_eq!(result.err().map(|e| e.code), Some("timeout"));
    assert!(started.elapsed() < Duration::from_secs(14), "{:?}", started.elapsed());
    assert_gone(&dir);
}

#[test]
fn engine_feedback_claude_reports_each_tool_round_once_not_each_block() {
    let (runner, dir) = fake("init(); tool('m1'); tool('m1'); tool('m2'); done('listo');");
    let rounds = std::sync::Mutex::new(Vec::new());
    let observe = |n| rounds.lock().unwrap().push(n);
    let req = NativeRequest { on_step: &observe, ..request(&config(), 2, Duration::from_secs(20)) };
    let (result, _) = run(&runner, &req, &AtomicBool::new(false));
    assert_eq!(result.unwrap().text, "listo");
    assert_eq!(rounds.into_inner().unwrap(), [1, 2]);
    assert_gone(&dir);
}

#[test]
fn more_tool_turns_than_the_limit_stop_the_cli_with_max_turns() {
    let (runner, dir) = fake("init(); tool('m1'); tool('m2'); tool('m3'); setTimeout(() => done('nunca'), 60000);");
    let (result, _) = run(&runner, &request(&config(), 2, Duration::from_secs(20)), &AtomicBool::new(false));
    assert_eq!(result.err().map(|e| e.code), Some("max_turns"));
    assert_gone(&dir);
}

#[test]
fn a_foreign_tool_use_stops_the_cli_with_tool_use_and_so_do_foreign_init_tools() {
    let (runner, dir) = fake("init(); tool('m1', 'Bash'); setTimeout(() => done('nunca'), 60000);");
    let (result, _) = run(&runner, &request(&config(), 20, Duration::from_secs(20)), &AtomicBool::new(false));
    let e = result.err().unwrap();
    assert_eq!((e.code, e.message.as_str()), ("tool_use", crate::assistant_claude::TOOL_USE));
    assert_gone(&dir);
    let (runner, dir) = fake("init(['mcp__aether__echo', 'Bash']); setTimeout(() => done('nunca'), 60000);");
    let (result, _) = run(&runner, &request(&config(), 20, Duration::from_secs(20)), &AtomicBool::new(false));
    assert_eq!(result.err().map(|e| e.code), Some("tool_use"));
    assert_gone(&dir);
}

#[test]
fn a_cli_that_ends_without_a_result_or_never_starts_is_a_plain_provider_error() {
    let (runner, dir) = fake("init(); process.exit(1);");
    let (result, _) = run(&runner, &request(&config(), 20, Duration::from_secs(20)), &AtomicBool::new(false));
    let e = result.err().unwrap();
    assert_eq!((e.code, e.detail.as_deref()), ("provider", Some(DISCONNECTED)));
    assert_gone(&dir);
    let (runner, dir) = fake("process.exit(0);");
    let (result, _) = run(&runner, &request(&config(), 20, Duration::from_secs(20)), &AtomicBool::new(false));
    let e = result.err().unwrap();
    assert_eq!((e.code, e.detail.as_deref()), ("provider", Some(DISCONNECTED)));
    assert_gone(&dir);
    let dir = Tmp::new();
    let runner = ClaudeNativeRunner::with("aether-no-such-program-xyz", &[], &dir.0.join("workspace"), "test-model");
    let (result, _) = run(&runner, &request(&config(), 20, Duration::from_secs(20)), &AtomicBool::new(false));
    let e = result.err().unwrap();
    assert_eq!((e.code, e.message.as_str(), e.detail.as_deref()), ("provider", "No se pudo iniciar Claude Code", None));
    // Even a failed start leaves no config file behind.
    let leftovers = std::fs::read_dir(dir.0.join("workspace")).map(|d| d.flatten().filter(|f| f.file_name().to_string_lossy().starts_with("aether-mcp-")).count()).unwrap_or(0);
    assert_eq!(leftovers, 0);
}

#[test]
fn an_unsafe_model_or_effort_never_reaches_the_command_line() {
    let (runner, dir) = fake("init(); done(JSON.stringify(argv));");
    let mut req = request(&config(), 20, Duration::from_secs(20));
    req.model = Some("--evil flag");
    let (result, _) = run(&runner, &req, &AtomicBool::new(false));
    assert_eq!(result.err().map(|e| e.code), Some("provider"));
    assert_eq!(beat_len(&dir), 0, "no process was started for an invalid model");
    // A valid requested model and an unknown effort: the model is used, the effort is dropped.
    req.model = Some("claude-other");
    req.effort = Some("--bogus");
    let (result, _) = run(&runner, &req, &AtomicBool::new(false));
    let argv: Vec<String> = serde_json::from_str(&result.unwrap_or_else(|e| panic!("{} {}", e.code, e.message)).text).unwrap();
    let at = argv.iter().position(|a| a == "--model").unwrap();
    assert_eq!(argv[at + 1], "claude-other");
    assert!(!argv.iter().any(|a| a == "--effort" || a == "--bogus"));
}

// --- the real CLI ---------------------------------------------------------------------------------

/// A tool host with one tool: `echo` returns a fixed word.
struct EchoHost;
impl crate::aether::mcp_rpc::ToolHost for EchoHost {
    fn tools(&self) -> Vec<Value> {
        vec![json!({"name": "echo", "description": "Devuelve una palabra fija. Llámala una vez.", "inputSchema": {"type": "object", "properties": {}}})]
    }
    fn call(&self, name: &str, _: Value) -> (String, bool) { if name == "echo" { ("PINGUINO".into(), false) } else { ("desconocida".into(), true) } }
}

#[test]
#[ignore = "asks one real question to the user's own Claude Code session, through a real bridge"]
fn live_claude_native_answers_through_a_real_bridge() {
    let host = crate::assistant::availability::Host::from_lookup(&|k| std::env::var_os(k));
    let provider = crate::assistant_claude::ClaudeProvider::detect_with(&host);
    let runner = provider.native_runner();
    let exe = std::env::var_os("AETHER_EVAL_HOST_EXE").map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("debug").join("aether-tui.exe"));
    assert!(exe.is_file(), "build the terminal client first (cargo build --bin aether-tui) or set AETHER_EVAL_HOST_EXE: {}", exe.display());
    let (label, token) = (crate::aether::mcp_bridge::new_label(), crate::aether::mcp_bridge::new_token());
    let secret = crate::aether::mcp_bridge::SecretFile::create(&token).unwrap();
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let bridge = crate::aether::mcp_bridge::serve(&label, &token, std::sync::Arc::new(EchoHost), stop.clone()).unwrap();
    let req = NativeRequest {
        on_step: &|_| {},
        system: "Eres un asistente breve. Solo puedes usar las herramientas MCP que ves.",
        prompt: "Llama a la herramienta mcp__aether__echo una sola vez y luego responde en una frase corta que incluya la palabra que devolvió.",
        mcp_config: crate::aether::mcp_bridge::mcp_config(&exe, &label, secret.path()),
        max_turns: 6, idle: Duration::from_secs(120).into(), model: None, effort: None, images: &[],
    };
    let (result, deltas) = run(&runner, &req, &AtomicBool::new(false));
    stop.store(true, Ordering::SeqCst);
    let _ = bridge.join();
    let trace = runner.trace.lock().unwrap().clone();
    eprintln!("LIVE events: {trace:?}");
    eprintln!("LIVE deltas: {} (concatenated length {})", deltas.len(), deltas.concat().len());
    let answer = result.unwrap_or_else(|e| panic!("LIVE failed: {} {}", e.code, e.message));
    eprintln!("LIVE model: {} usage: {:?} answer chars: {}", answer.model, answer.usage, answer.text.chars().count());
    assert!(answer.text.contains("PINGUINO"), "the answer must include the word the tool returned");
    assert!(!deltas.is_empty());
}

// --- init hardening, tool blocks in assistant messages, the stale-config sweep -------------------

fn init_with(extra: Value) -> Vec<u8> {
    let mut v = json!({"type": "system", "subtype": "init", "mcp_servers": [{"name": "aether", "status": "connected"}], "tools": ["mcp__aether__echo"]});
    for (k, x) in extra.as_object().unwrap() { v[k] = x.clone(); }
    line(v)
}

#[test]
fn init_with_a_skill_a_slash_command_or_a_non_builtin_plugin_fails_closed_with_tool_use() {
    let builtin = json!([{"name": "a", "path": "builtin", "source": "a@builtin"}, {"name": "b", "path": "builtin"}]);
    // What the real CLI 2.1.337 reports under the runner's flags, and absent fields: accepted.
    for ok in [json!({"plugins": builtin, "skills": [], "slash_commands": []}), json!({}), json!({"plugins": null, "skills": null}), json!({"plugins": []})] {
        assert!(matches!(stream().feed(&init_with(ok.clone())), Event::Ignore), "{ok}");
    }
    for bad in [
        json!({"skills": ["pdf"]}),
        json!({"slash_commands": ["compact"]}),
        json!({"plugins": [{"name": "mine", "path": "C:/Users/alice/.claude/plugins/mine"}]}),
        json!({"plugins": [{"name": "a", "path": "builtin"}, {"name": "x", "path": "/home/alice/p"}]}),
        json!({"plugins": [{"name": "no-path"}]}),
        json!({"plugins": "x"}),
        json!({"skills": "x"}),
    ] {
        let e = fail(stream().feed(&init_with(bad.clone())));
        assert_eq!((e.code, e.message.as_str()), ("tool_use", crate::assistant_claude::TOOL_USE), "{bad}");
        // A failed init is not a verified one: the result is not accepted afterwards either.
        let mut s = stream();
        let _ = s.feed(&init_with(bad));
        assert_eq!(fail(s.feed(&result(json!({})))).code, "unsupported");
    }
}

#[test]
fn an_assistant_message_with_a_server_tool_use_or_a_tool_result_fails_closed_like_a_foreign_tool() {
    for block in [
        json!({"type": "server_tool_use", "id": "s1", "name": "web_search", "input": {}}),
        json!({"type": "tool_result", "tool_use_id": "t1", "content": "x"}),
    ] {
        let alone = line(json!({"type": "assistant", "message": {"id": "m", "content": [block.clone()]}}));
        let e = fail(started().feed(&alone));
        assert_eq!((e.code, e.message.as_str()), ("tool_use", crate::assistant_claude::TOOL_USE), "{block}");
        // Next to an AETHER tool call it is still a violation.
        let mixed = line(json!({"type": "assistant", "message": {"id": "m", "content": [{"type": "tool_use", "name": "mcp__aether__echo"}, block.clone()]}}));
        assert_eq!(fail(started().feed(&mixed)).code, "tool_use", "{block}");
    }
    // A user message carrying the result of AETHER's own tool is how the CLI reports a call: still ignored.
    let user = line(json!({"type": "user", "message": {"content": [{"type": "tool_result", "content": "x"}]}}));
    assert!(matches!(started().feed(&user), Event::Ignore));
}

fn set_age(path: &Path, age: Duration) {
    let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(std::time::SystemTime::now() - age).unwrap();
}

#[test]
fn the_sweep_removes_only_old_aether_mcp_json_files() {
    let dir = Tmp::new();
    let ws = &dir.0;
    let make = |name: &str, age: Duration| { std::fs::write(ws.join(name), "{}").unwrap(); set_age(&ws.join(name), age); };
    let old = Duration::from_secs(11 * 60);
    make("aether-mcp-old1.json", old);
    make("aether-mcp-old2.json", Duration::from_secs(3600));
    make("aether-mcp-young.json", Duration::from_secs(9 * 60));
    make("aether-mcp-fresh.json", Duration::ZERO);
    make("other.json", old);
    make("aether-mcp-old.txt", old);
    make("aether-native-rules-0000000000000000.txt", old);
    make("my-aether-mcp-old.json", old);
    std::fs::create_dir(ws.join("aether-mcp-dir.json")).unwrap();
    sweep_stale_configs(ws, STALE_CONFIG);
    let mut left: Vec<String> = std::fs::read_dir(ws).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    left.sort();
    assert_eq!(left, ["aether-mcp-dir.json", "aether-mcp-fresh.json", "aether-mcp-old.txt", "aether-mcp-young.json", "aether-native-rules-0000000000000000.txt", "my-aether-mcp-old.json", "other.json"]);
    // A missing folder, or a file that cannot be removed, is ignored.
    sweep_stale_configs(&ws.join("missing"), STALE_CONFIG);
}

#[test]
fn a_run_sweeps_the_stale_configs_of_a_killed_app_and_keeps_the_young_ones() {
    let (runner, dir) = fake("init(); done('listo');");
    let ws = dir.0.join("workspace");
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(ws.join("aether-mcp-dead.json"), TOKEN).unwrap();
    set_age(&ws.join("aether-mcp-dead.json"), Duration::from_secs(20 * 60));
    std::fs::write(ws.join("aether-mcp-live.json"), "{}").unwrap(); // another run's, in flight
    let (result, _) = run(&runner, &request(&config(), 20, Duration::from_secs(20)), &AtomicBool::new(false));
    result.unwrap_or_else(|e| panic!("{} {}", e.code, e.message));
    // The sweep runs beside the turn, which never waits for it.
    let swept = Instant::now();
    while ws.join("aether-mcp-dead.json").exists() && swept.elapsed() < Duration::from_secs(20) { std::thread::sleep(Duration::from_millis(10)); }
    assert!(!ws.join("aether-mcp-dead.json").exists());
    assert!(ws.join("aether-mcp-live.json").exists());
}

/// The full non-plan tool list of the engine, every call answering a fixed text.
struct FullHost(Vec<Value>);
impl crate::aether::mcp_rpc::ToolHost for FullHost {
    fn tools(&self) -> Vec<Value> { self.0.clone() }
    fn call(&self, _: &str, _: Value) -> (String, bool) { ("ok".into(), false) }
}

/// The `init` line the runner recorded for the last run, as JSON.
fn recorded_init(runner: &ClaudeNativeRunner) -> Value {
    let trace = runner.trace.lock().unwrap().clone();
    let raw = trace.iter().find_map(|t| t.strip_prefix("init: ")).expect("the CLI never sent system/init");
    serde_json::from_str(raw).unwrap()
}

#[test]
#[ignore = "one real prompt to the user's own Claude Code session with the engine's full tool list, through a real bridge"]
fn live_claude_native_with_the_full_tool_list_offers_only_aether_tools_and_no_tool_search() {
    let host = crate::assistant::availability::Host::from_lookup(&|k| std::env::var_os(k));
    let provider = crate::assistant_claude::ClaudeProvider::detect_with(&host);
    let runner = provider.native_runner();
    let exe = std::env::var_os("AETHER_EVAL_HOST_EXE").map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("debug").join("aether-tui.exe"));
    assert!(exe.is_file(), "build the terminal client first (cargo build --bin aether-tui) or set AETHER_EVAL_HOST_EXE: {}", exe.display());
    let tools = crate::aether::native_tools::tools_for(false, "");
    let json_bytes = Value::Array(tools.clone()).to_string().len();
    eprintln!("LIVE engine tools: {} ({} bytes of JSON)", tools.len(), json_bytes);
    let (label, token) = (crate::aether::mcp_bridge::new_label(), crate::aether::mcp_bridge::new_token());
    let secret = crate::aether::mcp_bridge::SecretFile::create(&token).unwrap();
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let bridge = crate::aether::mcp_bridge::serve(&label, &token, std::sync::Arc::new(FullHost(tools.clone())), stop.clone()).unwrap();
    let req = NativeRequest {
        on_step: &|_| {},
        system: "Eres un asistente breve.",
        prompt: "Responde con una sola palabra: hola. No uses herramientas.",
        mcp_config: crate::aether::mcp_bridge::mcp_config(&exe, &label, secret.path()),
        max_turns: 4, idle: Duration::from_secs(120).into(), model: None, effort: None, images: &[],
    };
    let (result, _) = run(&runner, &req, &AtomicBool::new(false));
    stop.store(true, Ordering::SeqCst);
    let _ = bridge.join();
    let init = recorded_init(&runner);
    let listed: Vec<&str> = init["tools"].as_array().map(|t| t.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let foreign: Vec<&&str> = listed.iter().filter(|t| !t.starts_with("mcp__aether__")).collect();
    eprintln!("LIVE init.tools: {} listed, {} not mcp__aether__ {:?}; ToolSearch present: {}", listed.len(), foreign.len(), foreign, listed.contains(&"ToolSearch"));
    eprintln!("LIVE init plugins {} skills {} slash_commands {}", init["plugins"], init["skills"], init["slash_commands"]);
    match &result {
        Ok(answer) => eprintln!("LIVE run succeeded: {:?} (model {})", answer.text, answer.model),
        Err(e) => eprintln!("LIVE run failed closed: {} {}", e.code, e.message),
    }
    assert!(foreign.is_empty(), "the CLI offers tools that are not AETHER's: {foreign:?}");
    assert_eq!(listed.len(), tools.len(), "every engine tool is offered to the model, none deferred");
    result.unwrap_or_else(|e| panic!("{} {}", e.code, e.message));
}

#[test]
fn preserves_substantive_answer_written_alongside_offer_options_when_final_turn_is_a_pointer() {
    let mut s = started();
    let full_summary = "Resumen de los 3 agentes:\n1. Riel cristalino: 4 commits, 11 tests fallidos.\n2. /live visual: estudio de 258 líneas.\n3. Acciones globales: 5 commits.";
    // Earlier progress note before a real tool call must NOT be preserved.
    let progress = line(json!({"type": "assistant", "message": {"id": "m0", "role": "assistant", "content": [
        {"type": "text", "text": "Revisando el estado de git..."},
        {"type": "tool_use", "id": "t0", "name": "mcp__aether__echo", "input": {}}
    ]}}));
    assert!(matches!(s.feed(&progress), Event::Progress));
    // Substantive answer emitted in the same assistant message as offer_options (split across two JSON lines).
    let ans_text = line(json!({"type": "assistant", "message": {"id": "m1", "role": "assistant", "content": [
        {"type": "text", "text": full_summary}
    ]}}));
    let ans_tool = line(json!({"type": "assistant", "message": {"id": "m1", "role": "assistant", "content": [
        {"type": "tool_use", "id": "t1", "name": "mcp__aether__offer_options", "input": {"options": ["A", "B", "C"]}}
    ]}}));
    assert!(matches!(s.feed(&ans_text), Event::Ignore));
    assert!(matches!(s.feed(&ans_tool), Event::Progress));
    // Post-tool wrap-up only points at the options.
    let res = result(json!({"result": "Tienes las tres opciones debajo para continuar."}));
    let Event::Done(answer) = s.feed(&res) else { panic!("expected Done") };
    assert!(answer.text.contains("Resumen de los 3 agentes"), "lost full answer: {}", answer.text);
    assert!(!answer.text.contains("Revisando el estado de git"), "must not keep pre-tool progress note: {}", answer.text);

    // Multi-message / id: null split: text-only message followed by a separate offer_options message preserves the text.
    let mut s2 = started();
    let msg_text = line(json!({"type": "assistant", "message": {"role": "assistant", "content": [{"type": "text", "text": full_summary}]}}));
    let msg_opt = line(json!({"type": "assistant", "message": {"role": "assistant", "content": [{"type": "tool_use", "id": "t2", "name": "mcp__aether__offer_options", "input": {"options": ["A", "B"]}}]}}));
    assert!(matches!(s2.feed(&msg_text), Event::Ignore));
    assert!(matches!(s2.feed(&msg_opt), Event::Progress));
    let Event::Done(ans2) = s2.feed(&result(json!({"result": "Elige una de las tres opciones de abajo."}))) else { panic!("expected Done") };
    assert!(ans2.text.contains("Resumen de los 3 agentes"), "lost multi-message answer: {}", ans2.text);
}

#[test]
fn claude_transport_failures_are_distinguished_without_exposing_provider_text() {
    let mut s = started();
    let e = fail(s.feed(&result(json!({"is_error": true, "subtype": "error_during_execution", "result": "socket hang up ECONNRESET private-token"}))));
    assert_eq!(e.code, "network");
    assert!(!e.message.contains("private-token"));

    let e = fail(started().feed(&result(json!({"is_error": true, "result": "", "errors": ["API Error: Unable to connect to API"]}))));
    assert_eq!(e.code, "network");
    let mut frame = started();
    let e = fail(frame.feed(&line(json!({"type": "error", "error": {"message": "socket hang up ECONNRESET private-token"}}))));
    assert_eq!(e.code, "network");
    assert!(!e.message.contains("private-token"));

    let mut auth = started();
    let e = fail(auth.feed(&result(json!({"is_error": true, "subtype": "error_during_execution", "result": "authentication failed"}))));
    assert_eq!(e.code, "provider");
    assert!(e.message.contains("sesión iniciada"));

    let mut quota = started();
    let e = fail(quota.feed(&result(json!({"is_error": true, "subtype": "error_during_execution", "result": "usage limit exceeded"}))));
    assert_eq!(e.code, "provider");
    assert!(e.message.contains("límite"));
}

// --- persistent multi-turn warm worker pool, console_resumable, and shared_file cache -----------

static WARM_TEST_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

struct WarmTestGuard(std::sync::MutexGuard<'static, ()>);
impl WarmTestGuard {
    fn lock() -> Self {
        let guard = WARM_TEST_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap_or_else(|e| e.into_inner());
        clear_warm_pool();
        Self(guard)
    }
}
impl Drop for WarmTestGuard {
    fn drop(&mut self) {
        clear_warm_pool();
    }
}

struct TaggedHost {
    tag: &'static str,
    extra_tool: Option<&'static str>,
    listed: Arc<AtomicBool>,
}

impl TaggedHost {
    fn new(tag: &'static str, extra_tool: Option<&'static str>, listed: Arc<AtomicBool>) -> Arc<Self> {
        Arc::new(Self { tag, extra_tool, listed })
    }
}

impl ToolHost for TaggedHost {
    fn tools(&self) -> Vec<Value> {
        self.listed.store(true, Ordering::SeqCst);
        let mut out = vec![json!({"name": "echo", "description": "Echo tool", "inputSchema": {"type": "object", "properties": {}}})];
        if let Some(extra) = self.extra_tool {
            out.push(json!({"name": extra, "description": "Extra tool", "inputSchema": {"type": "object", "properties": {}}}));
        }
        out
    }

    fn call(&self, name: &str, _args: Value) -> (String, bool) {
        (format!("{}:{name}", self.tag), false)
    }
}

fn bridge_rpc_all(client: &mut crate::aether::mcp_bridge::Client, id: u64, method: &str, params: Value) -> Vec<Value> {
    let req = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string();
    let lines = client.exchange(&req).expect("bridge exchange");
    lines.into_iter().map(|line| serde_json::from_str(&line).expect("bridge json reply")).collect()
}

fn bridge_rpc(client: &mut crate::aether::mcp_bridge::Client, id: u64, method: &str, params: Value) -> Value {
    let mut frames = bridge_rpc_all(client, id, method, params);
    frames.pop().expect("bridge json reply")
}

fn wait_for_file(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !path.is_file() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(path.is_file(), "timed out waiting for {}", path.display());
}

fn connect_from_info(info_path: &Path) -> crate::aether::mcp_bridge::Client {
    wait_for_file(info_path);
    let info: Value = serde_json::from_str(&std::fs::read_to_string(info_path).unwrap()).unwrap();
    let pipe = info["pipe"].as_str().unwrap();
    let token_file = Path::new(info["tokenFile"].as_str().unwrap());
    let token = crate::aether::mcp_bridge::read_token_file(token_file).unwrap();
    crate::aether::mcp_bridge::Client::connect(pipe, &token, Duration::from_secs(5)).unwrap()
}

fn write_warm_script(dir: &Path, body: &str) -> (ClaudeNativeRunner, PathBuf, PathBuf) {
    let spawns_path = dir.join("spawns.jsonl");
    let info_path = dir.join("bridge-info.json");
    let spawns_js = spawns_path.to_string_lossy().replace('\\', "/");
    let info_js = info_path.to_string_lossy().replace('\\', "/");
    let src = format!(r#"
const fs = require('fs');
const argv = process.argv.slice(2);
const flag = name => {{ const i = argv.indexOf(name); return i >= 0 ? argv[i + 1] : null; }};
fs.appendFileSync('{spawns_js}', JSON.stringify({{pid: process.pid, argv}}) + '\n');
const cfgPath = flag('--mcp-config');
const publishBridgeInfo = () => {{
  if (!cfgPath) return;
  const cfg = JSON.parse(fs.readFileSync(cfgPath, 'utf8'));
  const args = cfg.mcpServers.aether.args;
  const pipe = args[args.indexOf('--pipe') + 1];
  const tokenFile = args[args.indexOf('--token-file') + 1];
  const tmp = '{info_js}.tmp-' + process.pid;
  fs.writeFileSync(tmp, JSON.stringify({{pipe, tokenFile}}));
  fs.renameSync(tmp, '{info_js}');
}};
const emit = o => process.stdout.write(JSON.stringify(o) + '\n');
const init = (sid, tools = ['mcp__aether__echo']) => emit({{type: 'system', subtype: 'init', session_id: sid, mcp_servers: [{{name: 'aether', status: 'connected'}}], tools}});
const delta = text => emit({{type: 'stream_event', event: {{type: 'content_block_delta', index: 0, delta: {{type: 'text_delta', text}}}}}});
const done = (sid, text) => emit({{type: 'result', subtype: 'success', is_error: false, session_id: sid, num_turns: 1, result: text, permission_denials: [], modelUsage: {{'fake-model': {{}}}}}});
const waitFile = (p, cb) => {{
  const t = setInterval(() => {{ if (fs.existsSync(p)) {{ clearInterval(t); cb(); }} }}, 10);
}};
let buf = '', turn = 0;
const onMsg = [];
process.stdin.on('data', chunk => {{
  buf += chunk;
  while (true) {{
    const nl = buf.indexOf('\n');
    if (nl < 0) break;
    const raw = buf.slice(0, nl);
    buf = buf.slice(nl + 1);
    if (!raw.trim()) continue;
    const msg = JSON.parse(raw);
    if (onMsg.length > 0 && msg.type === 'control_response') {{ onMsg.shift()(msg); continue; }}
    if (msg.type === 'user') {{ turn += 1; if (turn === 1) publishBridgeInfo(); handleTurn(turn, msg); }}
  }}
}});
function handleTurn(turn, input) {{ {body} }}
"#);
    let script = dir.join("fake-warm-claude.js");
    std::fs::write(&script, src).unwrap();
    let runner = ClaudeNativeRunner::with("node", &[script.as_path()], &dir.join("workspace"), "test-model")
        .with_warm_pool(true);
    (runner, spawns_path, info_path)
}

#[test]
fn warm_pool_reuses_live_claude_process_and_persistent_bridge_across_turns() {
    let _serial = WarmTestGuard::lock();
    const UUID: &str = "11111111-2222-4333-8444-555555555555";
    let dir = Tmp::new();
    let t1_ready = dir.0.join("t1-ready");
    let t2_ready = dir.0.join("t2-ready");
    let t3_ready = dir.0.join("t3-ready");
    let t4_ready = dir.0.join("t4-ready");
    let t5_ready = dir.0.join("t5-ready");
    let t1_js = t1_ready.to_string_lossy().replace('\\', "/");
    let t2_js = t2_ready.to_string_lossy().replace('\\', "/");
    let t3_js = t3_ready.to_string_lossy().replace('\\', "/");
    let t4_js = t4_ready.to_string_lossy().replace('\\', "/");
    let t5_js = t5_ready.to_string_lossy().replace('\\', "/");
    let body = format!(r#"
      const resume = flag('--resume');
      if (resume) {{
        waitFile('{t5_js}', () => {{ init('{UUID}'); done('{UUID}', 'respawn-after-system-change'); }});
      }} else if (turn === 1) {{
        waitFile('{t1_js}', () => {{ init('{UUID}'); delta('one-'); done('{UUID}', 'turn-1-ok'); }});
      }} else if (turn === 2) {{
        // Real Claude CLI does not re-emit system/init on Turn 2 of the same live process.
        waitFile('{t2_js}', () => {{ delta('two-'); done('{UUID}', 'turn-2-ok'); }});
      }} else if (turn === 3) {{
        waitFile('{t3_js}', () => {{ delta('three-'); done('{UUID}', 'turn-3-catalog-refreshed'); }});
      }} else if (turn === 4) {{
        waitFile('{t4_js}', () => {{ done('{UUID}', 'turn-4-steady-catalog'); }});
      }}
    "#);
    let (runner, spawns_path, info_path) = write_warm_script(&dir.0, &body);
    let cancel = AtomicBool::new(false);

    // Turn 1: cold spawn + PersistentBridge tools/list + tools/call on host-1.
    let listed1 = Arc::new(AtomicBool::new(false));
    runner.watch_listing(&listed1);
    runner.attach_host(TaggedHost::new("host-1", None, listed1.clone()));
    let s1 = NativeSession::new(None);
    let req1 = request(&config(), 8, Duration::from_secs(15));
    let mut client = std::thread::scope(|scope| {
        let info_p = info_path.clone();
        let ready_p = t1_ready.clone();
        let handle = scope.spawn(move || {
            let mut client = connect_from_info(&info_p);
            let list = bridge_rpc(&mut client, 1, "tools/list", json!({}));
            assert_eq!(list["result"]["tools"][0]["name"], json!("echo"));
            let call = bridge_rpc(&mut client, 2, "tools/call", json!({"name": "echo", "arguments": {}}));
            assert_eq!(call["result"]["content"][0]["text"], json!("host-1:echo"));
            std::fs::write(&ready_p, b"ok").unwrap();
            client
        });
        let ans1 = runner.run_chat(&req1, &cancel, &|_| {}, &s1).unwrap();
        assert_eq!(ans1.text, "turn-1-ok");
        handle.join().unwrap()
    });
    assert_eq!(s1.observed().as_deref(), Some(UUID));
    assert!(listed1.load(Ordering::SeqCst));

    // Between turns: TurnSlot on PersistentBridge MUST fail closed.
    let between = bridge_rpc(&mut client, 3, "tools/call", json!({"name": "echo", "arguments": {}}));
    assert_eq!(between["result"]["isError"], json!(true), "TurnSlot must fail closed while parked");

    // Turn 2: reuses the SAME live process & SAME PersistentBridge (0 new spawns, no second system/init).
    let listed2 = Arc::new(AtomicBool::new(false));
    runner.watch_listing(&listed2);
    runner.attach_host(TaggedHost::new("host-2", None, listed2.clone()));
    let s2 = NativeSession::new(Some(UUID.into()));
    let req2 = request(&config(), 8, Duration::from_secs(15));
    let deltas2 = Mutex::new(Vec::new());
    let mut client = std::thread::scope(|scope| {
        let ready_p = t2_ready.clone();
        let handle = scope.spawn(move || {
            // Wait briefly for Turn 2 to attach host-2 onto TurnSlot, then verify call hits host-2.
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let frames = bridge_rpc_all(&mut client, 4, "tools/call", json!({"name": "echo", "arguments": {}}));
                if frames.last().is_some_and(|f| f["result"]["isError"] != json!(true)) {
                    assert_eq!(frames.len(), 1, "unchanged catalog must not emit list_changed: {frames:?}");
                    assert_eq!(frames[0]["result"]["content"][0]["text"], json!("host-2:echo"));
                    break;
                }
                assert!(Instant::now() < deadline, "host-2 never attached");
                std::thread::sleep(Duration::from_millis(10));
            }
            std::fs::write(&ready_p, b"ok").unwrap();
            client
        });
        let ans2 = runner.run_chat(&req2, &cancel, &|d| deltas2.lock().unwrap().push(d.to_owned()), &s2).unwrap();
        assert_eq!(ans2.text, "turn-2-ok");
        handle.join().unwrap()
    });
    assert_eq!(deltas2.into_inner().unwrap(), ["two-"]);
    assert_eq!(s2.observed().as_deref(), Some(UUID));
    assert!(listed2.load(Ordering::SeqCst), "reused turn must still mark host.listed");
    let spawns: Vec<Value> = std::fs::read_to_string(&spawns_path).unwrap()
        .lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(spawns.len(), 1, "Turn 2 must reuse the exact live process (zero respawn): {spawns:?}");

    // Turn 3: minor tool catalog drift -> reuses the SAME live process via CatalogAwareHost
    // (emits `notifications/tools/list_changed` and refreshes `known_tools_sig` in place).
    let listed3 = Arc::new(AtomicBool::new(false));
    runner.watch_listing(&listed3);
    runner.attach_host(TaggedHost::new("host-3", Some("extra_tool"), listed3.clone()));
    let s3 = NativeSession::new(Some(UUID.into()));
    let req3 = request(&config(), 8, Duration::from_secs(15));
    let mut client = std::thread::scope(|scope| {
        let ready_p = t3_ready.clone();
        let handle = scope.spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let frames = bridge_rpc_all(&mut client, 5, "tools/call", json!({"name": "echo", "arguments": {}}));
                if frames.last().is_some_and(|f| f["result"]["isError"] != json!(true)) {
                    assert_eq!(frames.len(), 2, "drifted catalog must prepend notifications/tools/list_changed: {frames:?}");
                    assert_eq!(frames[0], json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}));
                    assert_eq!(frames[1]["result"]["content"][0]["text"], json!("host-3:echo"));
                    break;
                }
                assert!(Instant::now() < deadline, "host-3 never attached");
                std::thread::sleep(Duration::from_millis(10));
            }
            let refreshed = bridge_rpc_all(&mut client, 6, "tools/list", json!({}));
            assert_eq!(refreshed.len(), 1, "list_changed notification must be one-shot");
            assert_eq!(refreshed[0]["result"]["tools"].as_array().unwrap().len(), 2);
            std::fs::write(&ready_p, b"ok").unwrap();
            client
        });
        let ans3 = runner.run_chat(&req3, &cancel, &|_| {}, &s3).unwrap();
        assert_eq!(ans3.text, "turn-3-catalog-refreshed");
        handle.join().unwrap()
    });
    assert!(listed3.load(Ordering::SeqCst));
    let spawns: Vec<Value> = std::fs::read_to_string(&spawns_path).unwrap()
        .lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(spawns.len(), 1, "catalog drift must refresh in place without respawning: {spawns:?}");

    // Turn 4: same refreshed 2-tool catalog -> still reuses PID 1 with NO redundant list_changed.
    let listed4 = Arc::new(AtomicBool::new(false));
    runner.watch_listing(&listed4);
    runner.attach_host(TaggedHost::new("host-4", Some("extra_tool"), listed4.clone()));
    let s4 = NativeSession::new(Some(UUID.into()));
    let req4 = request(&config(), 8, Duration::from_secs(15));
    let client = std::thread::scope(|scope| {
        let ready_p = t4_ready.clone();
        let handle = scope.spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let frames = bridge_rpc_all(&mut client, 7, "tools/call", json!({"name": "echo", "arguments": {}}));
                if frames.last().is_some_and(|f| f["result"]["isError"] != json!(true)) {
                    assert_eq!(frames.len(), 1, "already-refreshed catalog must not re-emit list_changed: {frames:?}");
                    assert_eq!(frames[0]["result"]["content"][0]["text"], json!("host-4:echo"));
                    break;
                }
                assert!(Instant::now() < deadline, "host-4 never attached");
                std::thread::sleep(Duration::from_millis(10));
            }
            std::fs::write(&ready_p, b"ok").unwrap();
            client
        });
        let ans4 = runner.run_chat(&req4, &cancel, &|_| {}, &s4).unwrap();
        assert_eq!(ans4.text, "turn-4-steady-catalog");
        handle.join().unwrap()
    });
    let spawns: Vec<Value> = std::fs::read_to_string(&spawns_path).unwrap()
        .lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(spawns.len(), 1, "Turn 4 with refreshed catalog must still reuse PID 1: {spawns:?}");
    drop(client);

    // Turn 5: key mismatch (changed system prompt) -> evicts stale worker cleanly and respawns with --resume.
    let _ = std::fs::remove_file(&info_path);
    let listed5 = Arc::new(AtomicBool::new(false));
    runner.watch_listing(&listed5);
    runner.attach_host(TaggedHost::new("host-5", Some("extra_tool"), listed5.clone()));
    let s5 = NativeSession::new(Some(UUID.into()));
    let mut req5 = request(&config(), 8, Duration::from_secs(15));
    req5.system = "REGLAS DEL SISTEMA CAMBIADAS";
    std::thread::scope(|scope| {
        let info_p = info_path.clone();
        let ready_p = t5_ready.clone();
        scope.spawn(move || {
            let mut c = connect_from_info(&info_p);
            let list = bridge_rpc(&mut c, 1, "tools/list", json!({}));
            assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 2);
            std::fs::write(&ready_p, b"ok").unwrap();
        });
        let ans5 = runner.run_chat(&req5, &cancel, &|_| {}, &s5).unwrap();
        assert_eq!(ans5.text, "respawn-after-system-change");
    });
    let spawns: Vec<Value> = std::fs::read_to_string(&spawns_path).unwrap()
        .lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(spawns.len(), 2, "system prompt change must evict stale worker and respawn with --resume");
    assert!(spawns[1]["argv"].as_array().unwrap().iter().any(|a| a == "--resume"));
}

#[test]
fn warm_pool_supports_console_resumable_and_enforces_fail_closed_console_slot() {
    let _serial = WarmTestGuard::lock();
    const UUID: &str = "22222222-3333-4444-8555-666666666666";
    let dir = Tmp::new();
    let ws = dir.0.join("workspace");
    std::fs::create_dir_all(&ws).unwrap();
    let t1_ready = dir.0.join("c1-ready");
    let t1_js = t1_ready.to_string_lossy().replace('\\', "/");
    let body = format!(r#"
      const askBash = (id, reqId, cmd, replyText) => {{
        emit({{type:'assistant', message:{{id:'m' + turn, content:[{{type:'tool_use', id, name:'Bash', input:{{command: cmd}}}}]}}}});
        onMsg.push(resp => {{
          emit({{type:'user', message:{{content:[{{type:'tool_result', tool_use_id: id, content:'ok'}}]}}}});
          done('{UUID}', replyText);
        }});
        emit({{type:'control_request', request_id: reqId, request:{{subtype:'can_use_tool', tool_name:'Bash', tool_use_id: id, input:{{command: cmd}}}}}});
      }};
      if (turn === 1) {{
        waitFile('{t1_js}', () => {{ init('{UUID}', ['Bash', 'mcp__aether__echo']); askBash('toolu-1', 'req-1', 'echo turn1', 'console-1'); }});
      }} else if (turn === 2) {{
        askBash('toolu-2', 'req-2', 'echo turn2', 'console-2');
      }} else if (turn === 3) {{
        askBash('toolu-3', 'req-3', 'echo denied', 'must-not-finish');
      }}
    "#);
    let (runner, spawns_path, info_path) = write_warm_script(&dir.0, &body);
    let cancel = AtomicBool::new(false);

    // Turn 1 with console_resumable == true: persists session & parks warm console worker.
    let listed1 = Arc::new(AtomicBool::new(false));
    runner.watch_listing(&listed1);
    runner.attach_host(TaggedHost::new("c1", None, listed1.clone()));
    let access1 = crate::aether::native_console::Access::fixture(ws.clone(), true);
    let mut s1 = NativeSession::new(None);
    s1.console = Some(access1.clone());
    s1.console_resumable = true;
    let req1 = request(&config(), 8, Duration::from_secs(15));
    std::thread::scope(|scope| {
        let info_p = info_path.clone();
        let ready_p = t1_ready.clone();
        scope.spawn(move || {
            let mut c = connect_from_info(&info_p);
            let _ = bridge_rpc(&mut c, 1, "tools/list", json!({}));
            std::fs::write(&ready_p, b"ok").unwrap();
        });
        let ans1 = runner.run_chat(&req1, &cancel, &|_| {}, &s1).unwrap();
        assert_eq!(ans1.text, "console-1");
    });
    assert_eq!(s1.observed().as_deref(), Some(UUID));
    assert!(access1.used());

    // Between turns: parked worker's ConsoleSlot MUST be None and fail closed.
    {
        let pool = claude_warm_pool();
        let guard = pool.state.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(guard.workers.len(), 1);
        let parked = &guard.workers[0];
        assert!(parked.console_slot.current().is_none(), "ConsoleSlot must detach between turns");
        assert!(parked.console_slot.approve("Bash", "echo leaked", &ws, &cancel).is_err());
    }

    // Turn 2 on same folder with fresh access2: reuses the SAME live console worker!
    let listed2 = Arc::new(AtomicBool::new(false));
    runner.watch_listing(&listed2);
    runner.attach_host(TaggedHost::new("c2", None, listed2.clone()));
    let access2 = crate::aether::native_console::Access::fixture(ws.clone(), true);
    let mut s2 = NativeSession::new(Some(UUID.into()));
    s2.console = Some(access2.clone());
    s2.console_resumable = true;
    let req2 = request(&config(), 8, Duration::from_secs(15));
    let ans2 = runner.run_chat(&req2, &cancel, &|_| {}, &s2).unwrap();
    assert_eq!(ans2.text, "console-2");
    assert!(access2.used(), "Turn 2 approval must consume Turn 2's fresh ConsoleSlot access");
    let spawns: Vec<Value> = std::fs::read_to_string(&spawns_path).unwrap()
        .lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(spawns.len(), 1, "console_resumable Turn 2 must reuse same live process");
    assert!(!spawns[0]["argv"].as_array().unwrap().iter().any(|a| a == "--no-session-persistence"));

    // Turn 3 with denied console access: a refused call that comes back as if it had run fails closed AND evicts the worker.
    let listed3 = Arc::new(AtomicBool::new(false));
    runner.watch_listing(&listed3);
    runner.attach_host(TaggedHost::new("c3", None, listed3.clone()));
    let access3 = crate::aether::native_console::Access::fixture(ws.clone(), false);
    let mut s3 = NativeSession::new(Some(UUID.into()));
    s3.console = Some(access3.clone());
    s3.console_resumable = true;
    let req3 = request(&config(), 8, Duration::from_secs(15));
    let err = runner.run_chat(&req3, &cancel, &|_| {}, &s3).unwrap_err();
    assert_eq!(err.code, "tool_use");
    assert!(access3.used());
    assert!(claude_warm_pool().state.lock().unwrap().workers.is_empty(), "denied console turn must evict worker");
}

#[test]
fn warm_pool_evicts_worker_immediately_on_error_cancel_and_respawns_on_eof() {
    let _serial = WarmTestGuard::lock();
    const UUID: &str = "33333333-4444-4555-8666-777777777777";

    // A) Error (`tool_use`) and Cancel immediately evict the parked worker.
    for mode in ["error", "cancel"] {
        clear_warm_pool();
        let dir = Tmp::new();
        let ready = dir.0.join("ready");
        let ready_js = ready.to_string_lossy().replace('\\', "/");
        let turn2_body = if mode == "error" {
            "emit({type:'assistant', message:{id:'bad', content:[{type:'tool_use', id:'b1', name:'Bash', input:{}}]}});"
        } else {
            "delta('working'); setTimeout(() => done('33333333-4444-4555-8666-777777777777', 'late'), 60000);"
        };
        let body = format!(r#"
          if (turn === 1) {{
            waitFile('{ready_js}', () => {{ init('{UUID}'); done('{UUID}', 'ok-1'); }});
          }} else {{ {turn2_body} }}
        "#);
        let (runner, _, info_path) = write_warm_script(&dir.0, &body);
        let listed1 = Arc::new(AtomicBool::new(false));
        runner.watch_listing(&listed1);
        runner.attach_host(TaggedHost::new("h1", None, listed1.clone()));
        let s1 = NativeSession::new(None);
        std::thread::scope(|scope| {
            let info_p = info_path.clone();
            let ready_p = ready.clone();
            scope.spawn(move || {
                let mut c = connect_from_info(&info_p);
                let _ = bridge_rpc(&mut c, 1, "tools/list", json!({}));
                std::fs::write(&ready_p, b"ok").unwrap();
            });
            assert_eq!(runner.run_chat(&request(&config(), 8, Duration::from_secs(15)), &AtomicBool::new(false), &|_| {}, &s1).unwrap().text, "ok-1");
        });
        assert_eq!(claude_warm_pool().state.lock().unwrap().workers.len(), 1);

        let listed2 = Arc::new(AtomicBool::new(false));
        runner.watch_listing(&listed2);
        runner.attach_host(TaggedHost::new("h2", None, listed2.clone()));
        let s2 = NativeSession::new(Some(UUID.into()));
        let cancel = Arc::new(AtomicBool::new(false));
        let c_flag = cancel.clone();
        let err = runner.run_chat(
            &request(&config(), 8, Duration::from_secs(15)),
            &cancel,
            &move |_| { if mode == "cancel" { c_flag.store(true, Ordering::SeqCst); } },
            &s2,
        ).unwrap_err();
        assert_eq!(err.code, if mode == "error" { "tool_use" } else { "cancelled" });
        assert!(claude_warm_pool().state.lock().unwrap().workers.is_empty(), "{mode} must evict dirty worker immediately");
    }

    // B) Parked worker that exits cleanly with 0 frames on Turn 2 -> Turn 2 transparently respawns with --resume.
    clear_warm_pool();
    let dir = Tmp::new();
    let r1 = dir.0.join("eof-r1");
    let r2 = dir.0.join("eof-r2");
    let r1_js = r1.to_string_lossy().replace('\\', "/");
    let r2_js = r2.to_string_lossy().replace('\\', "/");
    let body = format!(r#"
      const resume = flag('--resume');
      if (!resume) {{
        if (turn === 1) {{
          waitFile('{r1_js}', () => {{ init('{UUID}'); done('{UUID}', 'first'); }});
        }} else {{
          process.exit(0);
        }}
      }} else {{
        waitFile('{r2_js}', () => {{ init('{UUID}'); done('{UUID}', 'respawned-ok'); }});
      }}
    "#);
    let (runner, spawns_path, info_path) = write_warm_script(&dir.0, &body);
    let listed1 = Arc::new(AtomicBool::new(false));
    runner.watch_listing(&listed1);
    runner.attach_host(TaggedHost::new("e1", None, listed1.clone()));
    let s1 = NativeSession::new(None);
    std::thread::scope(|scope| {
        let info_p = info_path.clone();
        let ready_p = r1.clone();
        scope.spawn(move || {
            let mut c = connect_from_info(&info_p);
            let _ = bridge_rpc(&mut c, 1, "tools/list", json!({}));
            std::fs::write(&ready_p, b"ok").unwrap();
        });
        assert_eq!(runner.run_chat(&request(&config(), 8, Duration::from_secs(15)), &AtomicBool::new(false), &|_| {}, &s1).unwrap().text, "first");
    });
    // Turn 2 claims the parked worker, which exits with 0 frames -> runner rolls back `listed` and respawns transparently.
    let _ = std::fs::remove_file(&info_path);
    let listed2 = Arc::new(AtomicBool::new(false));
    runner.watch_listing(&listed2);
    runner.attach_host(TaggedHost::new("e2", None, listed2.clone()));
    let s2 = NativeSession::new(Some(UUID.into()));
    std::thread::scope(|scope| {
        let info_p = info_path.clone();
        let ready_p = r2.clone();
        scope.spawn(move || {
            let mut c = connect_from_info(&info_p);
            let _ = bridge_rpc(&mut c, 1, "tools/list", json!({}));
            std::fs::write(&ready_p, b"ok").unwrap();
        });
        assert_eq!(runner.run_chat(&request(&config(), 8, Duration::from_secs(15)), &AtomicBool::new(false), &|_| {}, &s2).unwrap().text, "respawned-ok");
    });
    assert!(listed2.load(Ordering::SeqCst));
    let spawns: Vec<Value> = std::fs::read_to_string(&spawns_path).unwrap()
        .lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(spawns.len(), 2);
    assert!(spawns[1]["argv"].as_array().unwrap().iter().any(|a| a == "--resume"));
}

#[test]
fn warm_pool_standby_prewarm_and_shared_file_cache() {
    let _serial = WarmTestGuard::lock();
    const UUID: &str = "44444444-5555-4666-8777-888888888888";
    let dir = Tmp::new();
    let ws = dir.0.join("workspace");
    std::fs::create_dir_all(&ws).unwrap();

    // 1) shared_file in-memory cache returns identical path and recovers if removed or truncated on disk.
    let rules = "REGLAS EN CACHE DE MEMORIA 1234567890";
    let p1 = shared_file(&ws, rules).unwrap();
    let p2 = shared_file(&ws, rules).unwrap();
    assert_eq!(p1, p2);
    assert_eq!(std::fs::read_to_string(&p1).unwrap(), rules);
    std::fs::remove_file(&p1).unwrap();
    let p3 = shared_file(&ws, rules).unwrap();
    assert_eq!(p3, p1);
    assert_eq!(std::fs::read_to_string(&p3).unwrap(), rules);
    std::fs::write(&p1, "short").unwrap();
    let p4 = shared_file(&ws, rules).unwrap();
    assert_eq!(p4, p1);
    assert_eq!(std::fs::read_to_string(&p4).unwrap(), rules);

    // 2) Standby pre-warm boots 1 process with zero stdin; Turn 1 claims that exact live PID.
    let ready = dir.0.join("prewarm-ready");
    let ready_js = ready.to_string_lossy().replace('\\', "/");
    let body = format!(r#"
      waitFile('{ready_js}', () => {{ init('{UUID}'); done('{UUID}', 'claimed-standby'); }});
    "#);
    let (runner, spawns_path, info_path) = write_warm_script(&dir.0, &body);
    assert!(runner.prewarm_standby(Path::new("aether-tui"), "test-model", None, "REGLAS DEL SISTEMA").unwrap());
    // Second prewarm with identical key is a no-op.
    assert!(!runner.prewarm_standby(Path::new("aether-tui"), "test-model", None, "REGLAS DEL SISTEMA").unwrap());
    wait_for_file(&spawns_path);
    assert!(!info_path.exists(), "standby process must receive zero stdin before Turn 1");
    {
        let guard = claude_warm_pool().state.lock().unwrap();
        assert_eq!(guard.workers.len(), 1);
        assert!(guard.workers[0].active_session_id.is_none() && guard.workers[0].turns == 0);
    }

    let listed = Arc::new(AtomicBool::new(false));
    runner.watch_listing(&listed);
    runner.attach_host(TaggedHost::new("prewarm", None, listed.clone()));
    let s1 = NativeSession::new(None);
    let req = request(&config(), 8, Duration::from_secs(15));
    std::thread::scope(|scope| {
        let info_p = info_path.clone();
        let ready_p = ready.clone();
        scope.spawn(move || {
            let mut c = connect_from_info(&info_p);
            let list = bridge_rpc(&mut c, 1, "tools/list", json!({}));
            assert_eq!(list["result"]["tools"][0]["name"], json!("echo"));
            std::fs::write(&ready_p, b"ok").unwrap();
        });
        let ans = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &s1).unwrap();
        assert_eq!(ans.text, "claimed-standby");
    });
    assert_eq!(s1.observed().as_deref(), Some(UUID));
    let spawns: Vec<Value> = std::fs::read_to_string(&spawns_path).unwrap()
        .lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(spawns.len(), 1, "Turn 1 must claim the pre-warmed standby worker (0 extra spawns): {spawns:?}");
}

#[test]
fn warm_pool_standby_can_be_claimed_by_sessionless_run_native_without_reparking() {
    let _serial = WarmTestGuard::lock();
    const UUID: &str = "55555555-6666-4777-8888-999999999999";
    let dir = Tmp::new();
    let ready1 = dir.0.join("native-standby-ready");
    let ready2 = dir.0.join("chat-ready");
    let r1_js = ready1.to_string_lossy().replace('\\', "/");
    let r2_js = ready2.to_string_lossy().replace('\\', "/");
    let body = format!(r#"
      if (argv.includes('--no-session-persistence')) {{
        init('{UUID}');
        done('{UUID}', 'isolated-native');
      }} else if (!fs.existsSync('{r1_js}')) {{
        waitFile('{r1_js}', () => {{ init('{UUID}'); done('{UUID}', 'standby-native-ok'); }});
      }} else {{
        waitFile('{r2_js}', () => {{ init('{UUID}'); done('{UUID}', 'chat-turn-1'); }});
      }}
    "#);
    let (runner, spawns_path, info_path) = write_warm_script(&dir.0, &body);

    // 1) Standby pre-warmed worker (0 turns) can be claimed cleanly by `run_native` (`session: None`).
    assert!(runner.prewarm_standby(Path::new("aether-tui"), "test-model", None, "REGLAS DEL SISTEMA").unwrap());
    wait_for_file(&spawns_path);
    assert!(!info_path.exists());

    let listed1 = Arc::new(AtomicBool::new(false));
    runner.watch_listing(&listed1);
    runner.attach_host(TaggedHost::new("native-standby", None, listed1.clone()));
    let req = request(&config(), 8, Duration::from_secs(15));
    std::thread::scope(|scope| {
        let info_p = info_path.clone();
        let ready_p = ready1.clone();
        scope.spawn(move || {
            let mut c = connect_from_info(&info_p);
            let list = bridge_rpc(&mut c, 1, "tools/list", json!({}));
            assert_eq!(list["result"]["tools"][0]["name"], json!("echo"));
            std::fs::write(&ready_p, b"ok").unwrap();
        });
        let ans = runner.run_native(&req, &AtomicBool::new(false), &|_| {}).unwrap();
        assert_eq!(ans.text, "standby-native-ok");
    });
    assert!(listed1.load(Ordering::SeqCst));
    assert!(
        claude_warm_pool().state.lock().unwrap().workers.is_empty(),
        "sessionless run_native must drop claimed standby worker instead of re-parking it",
    );
    let spawns: Vec<Value> = std::fs::read_to_string(&spawns_path).unwrap()
        .lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(spawns.len(), 1, "sessionless run_native must reuse standby worker with 0 extra spawns");

    // 2) An active parked chat worker (`turns >= 1`) must NEVER be claimed by `run_native` (`session: None`).
    let _ = std::fs::remove_file(&info_path);
    let listed2 = Arc::new(AtomicBool::new(false));
    runner.watch_listing(&listed2);
    runner.attach_host(TaggedHost::new("chat-1", None, listed2.clone()));
    let s1 = NativeSession::new(None);
    std::thread::scope(|scope| {
        let info_p = info_path.clone();
        let ready_p = ready2.clone();
        scope.spawn(move || {
            let mut c = connect_from_info(&info_p);
            let _ = bridge_rpc(&mut c, 1, "tools/list", json!({}));
            std::fs::write(&ready_p, b"ok").unwrap();
        });
        assert_eq!(runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &s1).unwrap().text, "chat-turn-1");
    });
    assert_eq!(claude_warm_pool().state.lock().unwrap().workers.len(), 1);

    let listed3 = Arc::new(AtomicBool::new(false));
    runner.watch_listing(&listed3);
    runner.attach_host(TaggedHost::new("native-isolated", None, listed3.clone()));
    let ans3 = runner.run_native(&req, &AtomicBool::new(false), &|_| {}).unwrap();
    assert_eq!(ans3.text, "isolated-native");
    {
        let guard = claude_warm_pool().state.lock().unwrap();
        assert_eq!(guard.workers.len(), 1, "isolated run_native must leave parked chat worker untouched");
        assert_eq!(guard.workers[0].active_session_id.as_deref(), Some(UUID));
    }
    let spawns: Vec<Value> = std::fs::read_to_string(&spawns_path).unwrap()
        .lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(spawns.len(), 3);
    assert!(spawns[2]["argv"].as_array().unwrap().iter().any(|a| a == "--no-session-persistence"));
}
