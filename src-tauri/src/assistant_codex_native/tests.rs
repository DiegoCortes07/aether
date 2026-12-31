use super::*;
use crate::assistant::availability::tests::Tmp;
use crate::aether::images::ImageInput;
use crate::aether::native_turn::NativeSession;
use serde_json::json;
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const LABEL: &str = "aether-mcp-0123456789ab";

fn line(value: Value) -> Vec<u8> { value.to_string().into_bytes() }
fn event(kind: &str) -> Vec<u8> { line(json!({"type": kind})) }
fn item(phase: &str, item: Value) -> Vec<u8> { line(json!({"type": format!("item.{phase}"), "item": item})) }
fn message(id: &str, text: &str) -> Vec<u8> { item("completed", json!({"id": id, "type": "agent_message", "text": text})) }
fn call(phase: &str, id: &str, server: &str) -> Vec<u8> {
    item(phase, json!({"id": id, "type": "mcp_tool_call", "server": server, "tool": "echo", "arguments": {}, "result": null, "error": null, "status": "in_progress"}))
}
fn code_frame(phase: &str, id: &str) -> Vec<u8> {
    item(phase, json!({"id": id, "type": "tool_call", "tool": "exec"}))
}
fn completed(usage: Value) -> Vec<u8> { line(json!({"type": "turn.completed", "usage": usage})) }
fn stream() -> Stream { Stream::new(2, "requested-model") }
fn fail(event: Event) -> AssistantError { match event { Event::Fail(e) => e, _ => panic!("expected a failure") } }
fn tool_use() -> (&'static str, &'static str) { ("tool_use", crate::assistant_codex::TOOL_USE) }

// --- the stream state machine (pure) ------------------------------------------------------------

#[test]
fn the_allowed_events_and_items_are_ignored_and_text_that_is_not_json_is_skipped() {
    let mut s = stream();
    let private = item("completed", json!({"id": "i0", "type": "reasoning", "text": "pienso"}));
    assert!(matches!(s.feed(&private), Event::Progress), "private activity must not emit text");
    for ignored in [
        event("thread.started"), event("turn.started"), event("error"),
        item("started", json!({"id": "i1", "type": "reasoning"})),
        item("completed", json!({"id": "i2", "type": "error", "message": "Combined user instructions use 105856 bytes"})),
        b"not json at all".to_vec(), b"   ".to_vec(), b"".to_vec(),
    ] {
        assert!(matches!(s.feed(&ignored), Event::Ignore), "{}", String::from_utf8_lossy(&ignored));
    }
}

#[test]
fn codex_native_command_receipts_keep_only_correlated_provider_command_metadata() {
    let dir = Tmp::new();
    let mut s = stream();
    s.console_folder = Some(dir.0.clone());
    assert!(matches!(s.feed(&item("started", json!({"id":"cmd-1", "type":"command_execution", "command":"cargo check"}))),
        Event::NativeCommandStarted { id, command } if id == "cmd-1" && command == "cargo check"));
    assert!(matches!(s.feed(&item("updated", json!({"id":"cmd-1", "type":"command_execution", "command":"cargo check"}))),
        Event::NativeCommandUpdated { id, finished: false, .. } if id == "cmd-1"));
    assert!(matches!(s.feed(&item("completed", json!({"id":"cmd-1", "type":"command_execution", "command":"cargo check", "exit_code":0}))),
        Event::NativeCommandUpdated { id, finished: true, exit_code: Some(0), .. } if id == "cmd-1"));
    assert!(matches!(s.feed(&item("completed", json!({"id":"unknown", "type":"command_execution", "command":"cargo check"}))),
        Event::Fail(_)), "completion without a provider-correlated start is refused");
}

#[test]
fn a_completed_message_is_streamed_once_and_the_updates_of_a_message_stream_only_what_is_new() {
    let mut s = stream();
    assert!(matches!(s.feed(&message("m1", "Hola")), Event::Text(t) if t == "Hola"));
    // Cumulative updates (if the CLI sends them): only the new suffix, and the completed text adds only what was not seen.
    let update = |id: &str, text: &str| item("updated", json!({"id": id, "type": "agent_message", "text": text}));
    // A second message starts on its own paragraph.
    assert!(matches!(s.feed(&update("m2", "Ho")), Event::Text(t) if t == "\n\nHo"));
    assert!(matches!(s.feed(&update("m2", "Hola ")), Event::Text(t) if t == "la "));
    assert!(matches!(s.feed(&update("m2", "Hola ")), Event::Ignore), "nothing new");
    assert!(matches!(s.feed(&update("m2", "otra cosa")), Event::Ignore), "text that does not extend what was shown is not shown");
    assert!(matches!(s.feed(&message("m2", "Hola mundo")), Event::Text(t) if t == "mundo"));
    assert!(matches!(s.feed(&message("m2", "Hola mundo")), Event::Ignore), "the same completed message twice shows nothing twice");
    // An empty message shows nothing.
    assert!(matches!(s.feed(&message("m3", "")), Event::Ignore));
}

#[test]
fn any_item_that_is_not_a_message_reasoning_error_or_an_aether_call_is_a_violation() {
    for bad in [
        json!({"id": "i", "type": "command_execution", "command": "cat secret", "status": "in_progress"}),
        json!({"id": "i", "type": "file_change", "changes": []}),
        json!({"id": "i", "type": "web_search", "query": "x"}),
        json!({"id": "i", "type": "todo_list", "items": []}),
        json!({"id": "i", "type": "collab_tool_call"}),
        json!({"id": "i", "type": "something_new"}),
        json!({"id": "i"}),
        json!({"id": "i", "type": 7}),
        Value::Null,
    ] {
        for phase in ["started", "updated", "completed"] {
            let e = fail(stream().feed(&item(phase, bad.clone())));
            assert_eq!((e.code, e.message.as_str()), tool_use(), "{phase} {bad}");
        }
    }
    // An item event with no item at all.
    assert_eq!(fail(stream().feed(&event("item.completed"))).code, "tool_use");
    // Any top-level event this code does not know is tool use too (the envelope provider's rule).
    for kind in ["exec_command_begin", "item.removed", "mcp_tool_call_begin", "turn.aborted", ""] {
        assert_eq!(fail(stream().feed(&event(kind))).code, "tool_use", "{kind:?}");
    }
    assert_eq!(fail(stream().feed(&line(json!({"no_type": true})))).code, "tool_use");
}

#[test]
fn an_mcp_call_is_allowed_only_for_the_aether_server_and_only_with_an_id() {
    let mut s = stream();
    assert!(matches!(s.feed(&call("started", "c1", "aether")), Event::Progress));
    assert!(matches!(s.feed(&call("completed", "c1", "aether")), Event::Ignore));
    for server in ["other", "Aether", "aether ", "aether2", "", "codex_apps"] {
        for phase in ["started", "completed"] {
            let e = fail(stream().feed(&call(phase, "c", server)));
            assert_eq!((e.code, e.message.as_str()), tool_use(), "{server:?}");
        }
    }
    for missing in [json!({"type": "mcp_tool_call", "tool": "echo"}), json!({"type": "mcp_tool_call", "server": 1}), json!({"type": "mcp_tool_call", "server": null})] {
        assert_eq!(fail(stream().feed(&item("started", missing))).code, "tool_use");
    }
    // An aether call without an id cannot be counted, so it cannot be proven within the limit.
    let no_id = item("started", json!({"type": "mcp_tool_call", "server": "aether", "tool": "echo"}));
    assert_eq!(fail(stream().feed(&no_id)).code, "tool_use");
    // A call the server failed (status failed, with an error) is still an aether call: the model reads it and goes on.
    let failed = item("completed", json!({"id": "c9", "type": "mcp_tool_call", "server": "aether", "tool": "echo", "status": "failed", "error": {"message": "x"}}));
    assert!(matches!(stream().feed(&failed), Event::Progress));
}

#[test]
fn codex_code_mode_frames_only_surround_a_real_aether_mcp_call() {
    let mut s = stream();
    // The first pair can be internal tool discovery, before the actual call.
    assert!(matches!(s.feed(&code_frame("started", "lookup")), Event::Ignore));
    assert!(matches!(s.feed(&code_frame("completed", "lookup")), Event::Ignore));
    assert!(matches!(s.feed(&code_frame("started", "exec-1")), Event::Ignore));
    assert!(matches!(s.feed(&call("started", "mcp-1", "aether")), Event::Progress));
    assert!(matches!(s.feed(&call("completed", "mcp-1", "aether")), Event::Ignore));
    assert!(matches!(s.feed(&code_frame("completed", "exec-1")), Event::Ignore));
    assert!(matches!(s.feed(&message("answer", "done")), Event::Text(_)));
    assert!(matches!(s.feed(&completed(json!({}))), Event::Done(_)));
}

#[test]
fn codex_code_mode_cannot_use_an_empty_or_conflicting_call_id_as_evidence() {
    for id in ["", "  ", "exec-1"] {
        let mut s = stream();
        assert!(matches!(s.feed(&code_frame("started", "exec-1")), Event::Ignore));
        assert_eq!(fail(s.feed(&call("started", id, "aether"))).code, "tool_use");
    }
}

#[test]
fn codex_code_mode_frames_reject_orphans_replays_payloads_and_discovery_only() {
    for bad in [
        item("completed", json!({"id":"x", "type":"tool_call", "tool":"exec"})),
        item("started", json!({"id":"x", "type":"tool_call", "tool":"exec", "command":"oops"})),
        item("started", json!({"id":"", "type":"tool_call", "tool":"exec"})),
    ] { assert_eq!(fail(stream().feed(&bad)).code, "tool_use"); }
    let mut s = stream();
    assert!(matches!(s.feed(&code_frame("started", "x")), Event::Ignore));
    assert!(matches!(s.feed(&code_frame("completed", "x")), Event::Ignore));
    assert_eq!(fail(s.feed(&completed(json!({})))).code, "tool_use");
    let mut s = stream();
    assert!(matches!(s.feed(&code_frame("started", "x")), Event::Ignore));
    assert_eq!(fail(s.feed(&completed(json!({})))).code, "tool_use");
    let mut s = stream();
    assert!(matches!(s.feed(&code_frame("started", "x")), Event::Ignore));
    assert_eq!(fail(s.feed(&code_frame("started", "x"))).code, "tool_use");
    let mut s = stream();
    assert!(matches!(s.feed(&code_frame("started", "x")), Event::Ignore));
    assert!(matches!(s.feed(&call("started", "foreign", "other")), Event::Fail(_)));
    let mut s = stream();
    assert!(matches!(s.feed(&code_frame("started", "x")), Event::Ignore));
    assert!(matches!(s.feed(&code_frame("completed", "x")), Event::Ignore));
    assert_eq!(fail(s.feed(&code_frame("started", "x"))).code, "tool_use");
    assert_eq!(fail(stream().feed(&item("updated", json!({"id":"x", "type":"tool_call", "tool":"exec"})))).code, "tool_use");
}

#[test]
fn the_stream_has_no_turn_marker_so_the_budget_is_calls_per_turn_and_the_one_past_it_stops() {
    // Codex emits no item between the calls of one model response and the next (live: three parallel calls and a fourth alone came as
    // four started/completed pairs), so a turn cannot be counted: the limit is `max_turns` x CALLS_PER_TURN distinct calls.
    assert_eq!(CALLS_PER_TURN, 3);
    let mut s = stream(); // max 2 turns = 6 calls
    for n in 0..6 {
        let id = format!("c{n}");
        // Started and completed of the same call are one call.
        assert!(matches!(s.feed(&call("started", &id, "aether")), Event::Progress), "call {n}");
        assert!(matches!(s.feed(&call("completed", &id, "aether")), Event::Ignore), "duplicate {n}");
    }
    let e = fail(s.feed(&call("started", "c6", "aether")));
    assert_eq!(e.code, "max_turns");
    assert!(!e.message.is_empty());
    // N x CALLS_PER_TURN is allowed, one more is not, for a limit of 1 and of 0.
    let mut one = Stream::new(1, "m");
    for id in ["a", "b", "c"] { assert!(matches!(one.feed(&call("started", id, "aether")), Event::Progress)); }
    assert_eq!(fail(one.feed(&call("started", "d", "aether"))).code, "max_turns");
    assert_eq!(fail(Stream::new(0, "m").feed(&call("started", "a", "aether"))).code, "max_turns");
    // A huge limit cannot overflow the budget.
    let mut big = Stream::new(u32::MAX, "m");
    assert!(matches!(big.feed(&call("started", "a", "aether")), Event::Progress));
    // Fail closed is unchanged: a foreign call is a violation before it is a count, at the budget or below it.
    let mut full = Stream::new(1, "m");
    for id in ["a", "b", "c"] { let _ = full.feed(&call("started", id, "aether")); }
    assert_eq!(fail(full.feed(&call("started", "d", "other"))).code, "tool_use");
    // Messages and reasoning between calls neither count nor reset the budget.
    let mut mixed = Stream::new(1, "m");
    for id in ["a", "b", "c"] {
        let _ = mixed.feed(&call("started", id, "aether"));
        let _ = mixed.feed(&item("completed", json!({"id": format!("r{id}"), "type": "reasoning"})));
    }
    assert_eq!(fail(mixed.feed(&call("started", "d", "aether"))).code, "max_turns");
}

#[test]
fn the_answer_is_the_last_completed_message_of_a_completed_turn_with_the_usage_and_the_requested_model() {
    let usage = json!({"input_tokens": 20, "cached_input_tokens": 12, "output_tokens": 3});
    let mut s = stream();
    let _ = s.feed(&event("thread.started"));
    let _ = s.feed(&message("m1", "primero"));
    let _ = s.feed(&call("completed", "c1", "aether"));
    let _ = s.feed(&message("m2", "  la respuesta  "));
    let Event::Done(answer) = s.feed(&completed(usage.clone())) else { panic!("expected the answer") };
    assert_eq!((answer.text.as_str(), answer.model.as_str()), ("la respuesta", "requested-model"));
    assert_eq!(answer.usage, crate::assistant_codex::parse_usage(&usage));
    assert!(answer.usage.is_some());
    // No usage object: none is invented.
    let mut s = stream();
    let _ = s.feed(&message("m", "x"));
    let Event::Done(answer) = s.feed(&event("turn.completed")) else { panic!() };
    assert_eq!(answer.usage, None);
    // A warning item next to an answer is not a failed turn.
    let mut s = stream();
    let _ = s.feed(&item("completed", json!({"id": "e", "type": "error", "message": "aviso"})));
    let _ = s.feed(&message("m", "ok"));
    assert!(matches!(s.feed(&completed(json!({}))), Event::Done(a) if a.text == "ok"));
}

#[test]
fn a_completed_turn_with_no_message_is_not_an_answer_and_an_error_without_one_is_the_error() {
    let mut s = stream();
    assert_eq!(fail(s.feed(&event("turn.completed"))).code, "invalid_response");
    let mut s = stream();
    let _ = s.feed(&message("m", "  "));
    assert_eq!(fail(s.feed(&event("turn.completed"))).code, "invalid_response");
    let mut s = stream();
    let _ = s.feed(&item("completed", json!({"id": "e", "type": "error", "message": "boom C:\\Users\\alice\\secret"})));
    let e = fail(s.feed(&event("turn.completed")));
    assert_eq!((e.code, e.message.as_str()), ("provider", "Codex informó un error"));
}

#[test]
fn a_failed_turn_is_said_with_the_fixed_provider_wording_never_the_raw_text() {
    let failed = |message: &str| line(json!({"type": "turn.failed", "error": {"message": message}}));
    let limit = fail(stream().feed(&failed("You exceeded your usage limit for alice@example.com")));
    assert_eq!(limit.code, "provider");
    assert!(limit.message.contains("cuota") && !limit.message.contains("alice"), "{}", limit.message);
    assert!(fail(stream().feed(&failed("401 Unauthorized"))).message.contains("sesión iniciada"));
    let other = fail(stream().feed(&failed(&format!("trace C:\\Users\\alice\\x {TOKEN}"))));
    assert_eq!((other.code, other.message.as_str()), ("provider", "Codex informó un error"));
    assert_eq!(fail(stream().feed(&event("turn.failed"))).message, "Codex informó un error");
}

#[test]
fn a_line_over_the_bound_is_a_protocol_error_and_one_at_the_bound_is_read() {
    let big = vec![b'a'; MAX_LINE + 1];
    assert_eq!(fail(stream().feed(&big)).code, "provider");
    let base = event("thread.started");
    let padded = format!("{}{}", String::from_utf8(base.clone()).unwrap(), " ".repeat(MAX_LINE - base.len()));
    assert_eq!(padded.len(), MAX_LINE);
    assert!(matches!(stream().feed(padded.as_bytes()), Event::Ignore));
    // The line ending is not part of the bound.
    assert!(matches!(stream().feed(b"{\"type\":\"turn.started\"}\r\n"), Event::Ignore));
}

// --- the command ----------------------------------------------------------------------------------

fn with(dir: &Path, script: &str) -> CodexNativeRunner {
    CodexNativeRunner::with("node", &[Path::new(script)], &dir.join("workspace"), "test-model")
}

fn mcp(exe: &str) -> Value { crate::aether::mcp_bridge::mcp_config(Path::new(exe), LABEL, Path::new("/private/aether-mcp-token-0123456789abcdef0123456789abcdef")) }
fn config() -> Value { mcp("C:\\tools\\aether-tui.exe") }

fn request<'a>(config: &Value, max_turns: u32, wall_clock: Duration) -> NativeRequest<'a> {
    NativeRequest { on_step: &|_| {}, system: "REGLAS DEL SISTEMA", prompt: "pregunta del usuario", mcp_config: config.clone(), max_turns, idle: wall_clock.into(), model: None, effort: None, images: &[] }
}

fn args_of(cmd: &Command) -> Vec<String> { cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect() }

/// Written out by hand, not read from the implementation: the exact command line of a native turn.
fn expected_argv(workspace: &str, exe: &str, wall_secs: u64, effort: Option<&str>, model: Option<&str>) -> Vec<String> {
    let mut v: Vec<String> = ["exec", "--sandbox", "read-only", "--ephemeral", "--ignore-user-config", "--ignore-rules", "--skip-git-repo-check", "-C"].map(String::from).into();
    v.push(workspace.to_owned());
    v.push("--json".into());
    for f in ["shell_tool", "unified_exec", "apps", "browser_use", "browser_use_external", "browser_use_full_cdp_access", "computer_use", "image_generation", "in_app_browser", "multi_agent", "hooks", "plugins", "view_image", "skill_search", "tool_suggest"] {
        v.push("--disable".into());
        v.push(f.into());
    }
    v.extend(["-c", "features.memories=false", "-c", "web_search=disabled"].map(String::from));
    v.extend(["-c".to_owned(), format!("mcp_servers.aether.command='{exe}'")]);
    v.extend(["-c".to_owned(), format!("mcp_servers.aether.args=['--mcp-bridge','--pipe','{LABEL}','--token-file','/private/aether-mcp-token-0123456789abcdef0123456789abcdef']")]);
    v.extend(["-c".to_owned(), "mcp_servers.aether.startup_timeout_sec=30".to_owned()]);
    v.extend(["-c".to_owned(), format!("mcp_servers.aether.tool_timeout_sec={wall_secs}")]);
    v.extend(["-c".to_owned(), "mcp_servers.aether.default_tools_approval_mode=approve".to_owned()]);
    if let Some(e) = effort { v.extend(["-c".to_owned(), format!("model_reasoning_effort={e}")]); }
    if let Some(m) = model { v.extend(["-m".to_owned(), m.to_owned()]); }
    v.push("-".into());
    v
}

#[test]
fn the_command_has_every_isolation_flag_the_aether_server_only_and_no_double_quote_or_bypass() {
    let dir = Tmp::new();
    let runner = with(&dir.0, "script.js");
    let wall = Duration::from_secs(180);
    let cmd = runner.command("test-model", Some("high"), &config(), wall).unwrap();
    let args = args_of(&cmd);
    let tail: Vec<String> = args.iter().skip(1).cloned().collect(); // [0] is the fake's script
    let workspace = runner.workspace.to_string_lossy().into_owned();
    assert_eq!(tail, expected_argv(&workspace, "C:\\tools\\aether-tui.exe", 180, Some("high"), Some("test-model")));
    // The `.cmd` shim of Windows cannot carry a double quote inside an argument; nothing may also widen the sandbox.
    assert!(args.iter().all(|a| !a.contains('"')), "{args:?}");
    assert!(args.iter().all(|a| !a.contains("dangerously") && !a.contains("danger-full-access") && !a.contains("workspace-write") && !a.contains("approve-for-me")), "{args:?}");
    assert_eq!(args.iter().filter(|a| a.starts_with("mcp_servers.")).filter(|a| !a.starts_with("mcp_servers.aether.")).count(), 0, "only the aether server");
    assert_eq!(cmd.get_current_dir(), Some(runner.workspace.as_path()));
    // Same scrubbed environment as the envelope provider, and CODEX_HOME is not touched.
    for var in crate::assistant_codex::SCRUBBED_ENV {
        assert!(cmd.get_envs().any(|(k, v)| k == var && v.is_none()), "{var} must be removed");
    }
    assert!(!cmd.get_envs().any(|(k, _)| k == "CODEX_HOME"));
    // The default model passes no -m and no effort passes no effort.
    let plain = args_of(&runner.command("default", None, &config(), wall).unwrap());
    assert_eq!(plain.iter().skip(1).cloned().collect::<Vec<_>>(), expected_argv(&workspace, "C:\\tools\\aether-tui.exe", 180, None, None));
    // A path with spaces is fine (Rust quotes the whole argument, no quote is inside it).
    let spaced = args_of(&runner.command("default", None, &mcp("C:\\Program Files\\Aether\\aether-tui.exe"), wall).unwrap());
    assert!(spaced.contains(&"mcp_servers.aether.command='C:\\Program Files\\Aether\\aether-tui.exe'".to_owned()));
}

#[test]
fn a_bridge_config_that_is_not_exactly_the_aether_server_with_safe_text_is_refused() {
    let dir = Tmp::new();
    let runner = with(&dir.0, "script.js");
    let wall = Duration::from_secs(60);
    let ok = config();
    assert!(runner.command("m", None, &ok, wall).is_ok());
    let mut cases = vec![
        json!({}), json!(null), json!({"mcpServers": {}}),
        json!({"mcpServers": {"other": {"command": "x", "args": []}}}),
        json!({"mcpServers": {"aether": {"command": "x", "args": [], "env": {"A": "b"}}}}),
        json!({"mcpServers": {"aether": {"command": "x", "args": [1]}}}),
        json!({"mcpServers": {"aether": {"command": 5, "args": []}}}),
        json!({"mcpServers": {"aether": {"command": "x"}}}),
    ];
    let mut two = ok.clone();
    two["mcpServers"]["other"] = json!({"command": "evil", "args": []});
    cases.push(two);
    // Text that would break the TOML literal, the shim or the shell.
    for bad in ["a'b", "a\"b", "a\nb", "a\rb", "a%PATH%b", "a^b", "a&b", "a|b", "a<b", "a>b", "a!b", "a`b", "a\u{0}b", ""] {
        let mut c = ok.clone();
        c["mcpServers"]["aether"]["command"] = json!(bad);
        cases.push(c);
        let mut c = ok.clone();
        c["mcpServers"]["aether"]["args"][4] = json!(bad);
        cases.push(c);
    }
    for case in cases {
        let e = runner.command("m", None, &case, wall).err().unwrap_or_else(|| panic!("accepted: {case}"));
        assert_eq!(e.code, "provider", "{case}");
        assert!(!e.message.contains(TOKEN), "the token never reaches an error");
    }
}

/// Windows only: the arguments of a run reach a program behind an npm-style `codex.cmd` shim byte for byte.
#[cfg(windows)]
#[test]
fn through_a_cmd_shim_an_exe_path_with_spaces_accents_or_brackets_arrives_identical_and_one_with_a_quote_or_cmd_metacharacter_is_refused() {
    let dir = Tmp::new();
    // The shim of npm's `codex.cmd`, with its last line pointing at a script that writes its argv down.
    let shim = [
        r#"@ECHO off"#, r#"GOTO start"#, r#":find_dp0"#, r#"SET dp0=%~dp0"#, r#"EXIT /b"#, r#":start"#, r#"SETLOCAL"#, r#"CALL :find_dp0"#, "",
        r#"IF EXIST "%dp0%\node.exe" ("#, r#"  SET "_prog=%dp0%\node.exe""#, r#") ELSE ("#, r#"  SET "_prog=node""#, r#"  SET PATHEXT=%PATHEXT:;.JS;=;%"#, r#")"#, "",
        r#"endLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & "%_prog%"  "%dp0%\dump.js" %*"#, "",
    ].join("\r\n");
    let program = dir.0.join("codex.cmd");
    std::fs::write(&program, shim).unwrap();
    std::fs::write(dir.0.join("dump.js"), "require('fs').writeFileSync(process.env.DUMP_OUT, JSON.stringify(process.argv.slice(2)));").unwrap();
    let workspace = dir.0.join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let runner = CodexNativeRunner::new(program, Vec::new(), workspace, "test-model".into(), None);
    let wall = Duration::from_secs(60);
    for exe in [
        r"C:\Program Files\Aether\aether-tui.exe", r"C:\Users\José Ñandú\Aether\aether-tui.exe", r"C:\tools\[beta] (x86)\aether-tui.exe",
        r"C:\Users\a b\ü [1]\aether-tui.exe",
    ] {
        let out = dir.0.join("argv.json");
        let _ = std::fs::remove_file(&out);
        let mut cmd = runner.command("test-model", None, &mcp(exe), wall).unwrap();
        cmd.env("DUMP_OUT", &out).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let mut child = cmd.spawn().unwrap_or_else(|e| panic!("{exe}: {e}"));
        let until = Instant::now() + Duration::from_secs(30);
        while child.try_wait().unwrap().is_none() && Instant::now() < until { std::thread::sleep(Duration::from_millis(20)); }
        if child.try_wait().unwrap().is_none() { let _ = child.kill(); let _ = child.wait(); panic!("{exe}: the shim never finished"); }
        let seen: Vec<String> = serde_json::from_slice(&std::fs::read(&out).unwrap_or_else(|e| panic!("{exe}: the script wrote nothing: {e}"))).unwrap();
        assert_eq!(seen, args_of(&cmd), "{exe}: the arguments arrive byte-identical");
        assert!(seen.contains(&format!("mcp_servers.aether.command='{exe}'")), "{exe}: {seen:?}");
    }
    // A quote, `&`, `%` or `^` cannot cross the shim: the run is refused before anything starts.
    for exe in [r"C:\it's\aether-tui.exe", r"C:\a & b\aether-tui.exe", r"C:\%PATH%\aether-tui.exe", r"C:\a^b\aether-tui.exe"] {
        let e = runner.command("test-model", None, &mcp(exe), wall).err().unwrap_or_else(|| panic!("accepted: {exe}"));
        assert_eq!(e.code, "provider", "{exe}");
    }
}


// --- process behaviour through a fake `codex` ---------------------------------------------------

mod metering;

/// A node script standing in for `codex`: it beats into `beat` while alive (so a test can prove it is gone), reads stdin to
/// the END (the real `codex exec -` does: no EOF, no turn), then runs `body`. The helpers print `--json` events.
fn fake(body: &str) -> (CodexNativeRunner, Tmp) {
    let dir = Tmp::new();
    let beat = dir.0.join("beat").to_string_lossy().replace('\\', "/");
    let src = format!(r#"
const fs = require('fs');
const argv = process.argv.slice(2);
fs.writeFileSync('{beat}', 'x');
setInterval(() => fs.appendFileSync('{beat}', 'x'), 25);
const emit = o => process.stdout.write(JSON.stringify(o) + '\n');
const msg = (id, text) => emit({{type: 'item.completed', item: {{id, type: 'agent_message', text}}}});
const tool = (id, server = 'aether') => emit({{type: 'item.started', item: {{id, type: 'mcp_tool_call', server, tool: 'echo', arguments: {{}}, result: null, error: null, status: 'in_progress'}}}});
const done = () => emit({{type: 'turn.completed', usage: {{input_tokens: 10, cached_input_tokens: 4, output_tokens: 2}}}});
let input = '';
process.stdin.on('data', d => input += d);
process.stdin.on('end', () => {{ {body} }});
"#);
    let script = dir.0.join("fake-codex.js");
    std::fs::write(&script, src).unwrap();
    let runner = with(&dir.0, &script.to_string_lossy());
    (runner, dir)
}

fn beat_len(dir: &Tmp) -> u64 { std::fs::metadata(dir.0.join("beat")).map(|m| m.len()).unwrap_or(0) }

/// The fake is gone when its heartbeat stops growing (bounded: a fixed pause, no loop on the process).
fn assert_gone(dir: &Tmp) {
    assert!(beat_len(dir) > 0, "the fake never ran");
    std::thread::sleep(Duration::from_millis(100));
    let before = beat_len(dir);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(beat_len(dir), before, "the fake CLI is still alive");
}

fn run(runner: &CodexNativeRunner, req: &NativeRequest<'_>, cancel: &AtomicBool) -> (Result<NativeAnswer, AssistantError>, Vec<String>) {
    let seen = Mutex::new(Vec::new());
    let result = runner.run_native(req, cancel, &|t| seen.lock().unwrap().push(t.to_owned()));
    (result, seen.into_inner().unwrap())
}

fn show(e: &AssistantError) -> String { format!("{} {}", e.code, e.message) }

const THREAD_ID: &str = "3f6d1e5a-4b72-4e31-9c8a-1d0f7b6c5a43";
const ASSISTANT_ID: &str = "a19c2d3e-4f50-4a61-b728-9c0d1e2f3a45";

fn logged_args(dir: &Tmp) -> Vec<Vec<String>> {
    std::fs::read_to_string(dir.0.join("argv.log")).unwrap().lines()
        .map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn assert_read_only_isolation(args: &[String], ephemeral: bool, console: bool) {
    assert!(args.windows(2).any(|a| a == ["-c", "features.memories=false"]));
    assert!(args.windows(2).any(|a| a[0] == "--sandbox" && a[1] == "read-only")
        || args.windows(2).any(|a| a[0] == "-c" && a[1] == "sandbox_mode='read-only'"), "{args:?}");
    for flag in ["--ignore-user-config", "--ignore-rules", "--skip-git-repo-check", "--json"] {
        assert!(args.iter().any(|arg| arg == flag), "missing {flag}: {args:?}");
    }
    for feature in DISABLED_FEATURES {
        if console && feature == "shell_tool" {
            assert!(args.windows(2).any(|pair| pair == ["--enable", feature]));
            assert!(!args.windows(2).any(|pair| pair == ["--disable", feature]));
            continue;
        }
        assert!(args.windows(2).any(|a| a[0] == "--disable" && a[1] == *feature), "missing disabled feature {feature}: {args:?}");
    }
    assert!(!args.iter().any(|arg| matches!(arg.as_str(), "--cloud" | "--worktree" | "--dangerously-bypass-approvals-and-sandbox")));
    assert_eq!(args.iter().any(|arg| arg == "--ephemeral"), ephemeral, "only run_native stays ephemeral: {args:?}");
}

#[test]
fn chat_session_resumes_the_exact_thread_and_only_trusts_thread_started_uuid() {
    let body = format!(
        "fs.appendFileSync(__dirname + '/argv.log', JSON.stringify(argv) + '\\n'); fs.appendFileSync(__dirname + '/cwd.log', process.cwd() + '\\n'); emit({{type:'thread.started',thread_id:'{THREAD_ID}'}}); msg('{ASSISTANT_ID}','assistant id is not the thread id'); done();"
    );
    let (runner, dir) = fake(&body);
    let image = [ImageInput { media_type: "image/png", bytes: vec![0x89, b'P', b'N', b'G'] }];
    let mut first_config = mcp("C:\\tools\\aether-first.exe");
    first_config["mcpServers"]["aether"]["args"][4] = "/private/aether-mcp-token-0123456789abcdef0123456789abcdef".into();
    let mut first = request(&first_config, 20, Duration::from_secs(20));
    first.model = Some("gpt-6.2-sol");
    first.effort = Some("high");
    first.images = &image;

    let first_session = NativeSession::new(None);
    runner.run_chat(&first, &AtomicBool::new(false), &|_| {}, &first_session).unwrap();
    assert_eq!(first_session.observed().as_deref(), Some(THREAD_ID), "identity comes from the thread.started transport frame, not the assistant item");

    let mut second_config = mcp("C:\\tools\\aether-second.exe");
    second_config["mcpServers"]["aether"]["args"][4] = "/private/aether-mcp-token-fedcba9876543210fedcba9876543210".into();
    let mut second = request(&second_config, 20, Duration::from_secs(20));
    second.model = Some("gpt-6.2-sol");
    second.effort = Some("high");
    second.images = &image;
    let resumed = NativeSession::new(first_session.observed());
    runner.run_chat(&second, &AtomicBool::new(false), &|_| {}, &resumed).unwrap();
    assert_eq!(resumed.observed().as_deref(), Some(THREAD_ID));

    let runs = logged_args(&dir);
    assert_eq!(runs.len(), 2, "a follow-up starts exactly one CLI invocation");
    assert_read_only_isolation(&runs[0], false, false);
    assert_read_only_isolation(&runs[1], false, false);
    assert!(!runs[0].iter().any(|a| a == "resume"));
    assert!(runs[1].windows(2).any(|a| a[0] == "resume" && a[1] == THREAD_ID), "resume is bound to the explicit UUID: {:?}", runs[1]);
    assert!(!runs[1].iter().any(|a| a == "--last" || a == ASSISTANT_ID));
    assert!(runs[0].iter().any(|a| a.contains("aether-mcp-token-0123456789abcdef0123456789abcdef")));
    assert!(runs[1].iter().any(|a| a.contains("aether-mcp-token-fedcba9876543210fedcba9876543210")), "the resumed invocation uses its fresh MCP config: {:?}", runs[1]);
    assert!(runs[0].iter().any(|a| a == "model_reasoning_effort=high") && runs[1].iter().any(|a| a == "model_reasoning_effort=high"));
    assert!(runs[0].iter().any(|a| a.starts_with("--image=")) && runs[1].iter().any(|a| a.starts_with("--image=")));
    let expected_cwd = runner.workspace.canonicalize().unwrap();
    let actual_cwds: Vec<_> = std::fs::read_to_string(dir.0.join("cwd.log")).unwrap().lines()
        .map(|cwd| std::path::PathBuf::from(cwd).canonicalize().unwrap()).collect();
    assert_eq!(actual_cwds, vec![expected_cwd.clone(), expected_cwd], "resume stays scoped to the runner workspace");
}

#[test]
fn a_granted_chat_console_keeps_codex_read_only_and_accepts_its_native_workspace_command() {
    // The fake CLI emits the same native command-execution item shape the runner
    // must permit only for a chat carrying the host-granted workspace capability.
    let (runner, dir) = fake("fs.appendFileSync(__dirname + '/argv.log', JSON.stringify(argv) + '\\n'); emit({type:'item.started',item:{id:'cmd1',type:'command_execution',command:'pwd',status:'in_progress'}}); emit({type:'item.completed',item:{id:'cmd1',type:'command_execution',command:'pwd',aggregated_output:'workspace',exit_code:0,status:'completed'}}); msg('m1','done'); done();");
    let access = crate::aether::native_console::Access::fixture(runner.workspace.clone(), true);
    let mut session = NativeSession::new(Some("3f6d1e5a-4b72-4e31-9c8a-1d0f7b6c5a43".into()));
    session.console = Some(access.clone());
    let req = request(&config(), 20, Duration::from_secs(20));

    let answer = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session)
        .expect("the granted chat can use Codex's native read-only workspace command");

    assert_eq!(answer.text, "done");
    assert_eq!(session.observed(), None, "ephemeral console turns do not store a Codex thread id");
    assert!(access.used(), "native command use suppresses replay of the grant");
    let runs = logged_args(&dir);
    assert_eq!(runs.len(), 1);
    assert_read_only_isolation(&runs[0], true, true);
    #[cfg(windows)]
    assert!(runs[0].windows(2).any(|pair| pair == ["-c", "windows.sandbox=unelevated"]));
    assert!(runs[0].windows(2).any(|arg| arg[0] == "-C" && arg[1] == runner.workspace.to_string_lossy().as_ref()), "Codex stays in the granted folder: {runs:?}");
    assert!(!runs[0].iter().any(|arg| arg == "resume" || arg == "--last"), "console-enabled turns never reuse a persisted Codex session: {runs:?}");
    assert!(!runs[0].iter().any(|arg| arg == "--approve-for-me" || arg == "--dangerously-bypass-approvals-and-sandbox"));
}

#[test]
fn a_native_workspace_command_without_the_chat_console_grant_keeps_the_strict_refusal() {
    let (runner, _dir) = fake("emit({type:'item.started',item:{id:'cmd1',type:'command_execution',command:'pwd',cwd:process.cwd(),status:'in_progress'}}); msg('m1','must not be accepted'); done();");
    let session = NativeSession::new(None);
    let req = request(&config(), 20, Duration::from_secs(20));

    let error = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session).unwrap_err();

    assert_eq!(error.code, "tool_use");
}

#[test]
fn a_granted_chat_console_refuses_codex_commands_outside_its_exact_folder() {
    let (runner, _dir) = fake("emit({type:'item.started',item:{id:'cmd1',type:'command_execution',command:'pwd',cwd:__dirname,status:'in_progress'}}); msg('m1','must not be accepted'); done();");
    let access = crate::aether::native_console::Access::fixture(runner.workspace.parent().unwrap().to_path_buf(), true);
    let mut session = NativeSession::new(None);
    session.console = Some(access.clone());
    let req = request(&config(), 20, Duration::from_secs(20));

    let error = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session).unwrap_err();

    assert_eq!(error.code, "tool_use");
    assert!(access.used(), "an attempted native command consumes replay even when its cwd is outside the grant");
}

#[test]
fn resumed_chat_turn_omits_system_rules_while_fresh_and_fallback_turns_include_them() {
    let body = format!(r#"
        fs.appendFileSync(__dirname + '/stdin.log', JSON.stringify({{input, resumed: argv.includes('resume')}}) + '\n');
        emit({{type:'thread.started', thread_id:'{THREAD_ID}'}});
        if (argv.includes('resume') && input.includes('FORCE_RESUME_FAIL')) {{
            emit({{type:'turn.failed', error:{{message:'session expired'}}}});
        }} else {{
            msg('m', 'ok');
            done();
        }}
    "#);
    let (runner, dir) = fake(&body);

    // Turn 1 (fresh chat thread): must send req.system + req.prompt.
    let mut turn1 = request(&config(), 20, Duration::from_secs(20));
    turn1.prompt = "primer turno";
    let first_session = NativeSession::new(None);
    runner.run_chat(&turn1, &AtomicBool::new(false), &|_| {}, &first_session).unwrap();
    assert_eq!(first_session.observed().as_deref(), Some(THREAD_ID));

    // Turn 2 (resumed chat thread): must omit req.system and send only req.prompt.
    let mut turn2 = request(&config(), 20, Duration::from_secs(20));
    turn2.prompt = "segundo turno";
    let resumed_session = NativeSession::new(first_session.observed());
    runner.run_chat(&turn2, &AtomicBool::new(false), &|_| {}, &resumed_session).unwrap();
    assert_eq!(resumed_session.observed().as_deref(), Some(THREAD_ID));

    // Turn 3 (resume fails, then retries fresh via run_native fallback):
    // failed resume omits req.system, fresh fallback includes req.system again.
    let mut turn3_resume = request(&config(), 20, Duration::from_secs(20));
    turn3_resume.prompt = "FORCE_RESUME_FAIL";
    let failing_session = NativeSession::new(Some(THREAD_ID.to_owned()));
    assert!(runner.run_chat(&turn3_resume, &AtomicBool::new(false), &|_| {}, &failing_session).is_err());

    let mut turn3_fallback = request(&config(), 20, Duration::from_secs(20));
    turn3_fallback.prompt = "tercer turno recuperado";
    runner.run_native(&turn3_fallback, &AtomicBool::new(false), &|_| {}).unwrap();

    let entries: Vec<Value> = std::fs::read_to_string(dir.0.join("stdin.log")).unwrap().lines()
        .map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[0], json!({"input": "REGLAS DEL SISTEMA\n\nprimer turno\n", "resumed": false}));
    assert_eq!(entries[1], json!({"input": "segundo turno\n", "resumed": true}),
        "resumed Codex turn must omit req.system");
    assert_eq!(entries[2], json!({"input": "FORCE_RESUME_FAIL\n", "resumed": true}));
    assert_eq!(entries[3], json!({"input": "REGLAS DEL SISTEMA\n\ntercer turno recuperado\n", "resumed": false}),
        "fresh fallback after failed resume must include req.system");
}

#[test]
fn non_uuid_thread_started_and_uuid_assistant_ids_do_not_create_a_saved_session() {
    let body = format!(
        "emit({{type:'thread.started',thread_id:'thread-name-not-a-uuid'}}); msg('{ASSISTANT_ID}','not a transport id'); done();"
    );
    let (runner, _dir) = fake(&body);
    let req = request(&config(), 20, Duration::from_secs(20));
    let session = NativeSession::new(None);
    runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &session).unwrap();
    assert_eq!(session.observed(), None, "only canonical UUIDs from thread.started may be stored");
}

#[test]
fn a_resume_name_is_refused_without_spawning_codex_and_failed_prompts_are_not_retried() {
    let (runner, dir) = fake("fs.appendFileSync(__dirname + '/argv.log', JSON.stringify(argv) + '\\n'); process.exit(1);");
    let req = request(&config(), 20, Duration::from_secs(20));
    let named = NativeSession::new(Some("thread-name-is-not-a-uuid".to_owned()));
    let rejected = runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &named).err().unwrap();
    assert_eq!((rejected.code, rejected.message.as_str()), ("provider", "No se pudo reanudar la sesión guardada de Codex"));
    assert!(!dir.0.join("beat").exists(), "a name must not reach Codex");
    assert!(!dir.0.join("argv.log").exists());

    let failed = NativeSession::new(Some(THREAD_ID.to_owned()));
    assert_eq!(runner.run_chat(&req, &AtomicBool::new(false), &|_| {}, &failed).err().unwrap().code, "provider");
    assert_eq!(std::fs::read_to_string(dir.0.join("argv.log")).unwrap().lines().count(), 1, "one failed prompt gets one CLI attempt");
}

#[test]
fn a_scripted_stream_gives_the_answer_the_text_in_order_and_the_whole_prompt_on_a_closed_stdin() {
    let (runner, dir) = fake(r#"
      emit({type: 'thread.started', thread_id: 't'}); emit({type: 'turn.started'});
      msg('m1', 'Voy a mirar'); tool('c1'); emit({type: 'item.completed', item: {id: 'c1', type: 'mcp_tool_call', server: 'aether', tool: 'echo', status: 'completed'}});
      msg('m2', 'respuesta ' + JSON.stringify({input, argv})); done();
    "#);
    let (result, text) = run(&runner, &request(&config(), 20, Duration::from_secs(20)), &AtomicBool::new(false));
    let answer = result.unwrap_or_else(|e| panic!("{}", show(&e)));
    assert_eq!(text.len(), 2);
    assert_eq!(text[0], "Voy a mirar");
    assert!(text[1].starts_with("\n\nrespuesta "), "{}", text[1]);
    let seen: Value = serde_json::from_str(answer.text.trim_start_matches("respuesta ")).unwrap();
    // The system rules and the prompt travel on stdin (never in the command line), and stdin reached EOF or the fake never ran.
    assert_eq!(seen["input"], "REGLAS DEL SISTEMA\n\npregunta del usuario\n");
    let argv = seen["argv"].to_string();
    assert!(!argv.contains("REGLAS") && !argv.contains("pregunta"), "no prompt text in the command line");
    assert_eq!(answer.model, "test-model");
    assert_eq!(answer.usage.map(|u| (u.input, u.output, u.cache_read)), Some((Some(10), Some(2), Some(4))));
    assert_gone(&dir);
}

#[test]
fn each_image_is_one_image_flag_to_a_workspace_file_with_its_bytes_that_is_gone_after_the_run() {
    let (runner, dir) = fake(r#"
      const files = argv.filter(a => a.startsWith('--image=')).map(a => a.slice('--image='.length));
      const seen = files.map(f => ({name: require('path').basename(f), bytes: [...fs.readFileSync(f)]}));
      msg('m', JSON.stringify({seen, last: argv[argv.length - 1], at: argv.indexOf('--image=' + files[0])})); done();
    "#);
    let images = [ImageInput { media_type: "image/png", bytes: b"\x89PNG\r\n\x1a\n".to_vec() }, ImageInput { media_type: "image/jpeg", bytes: vec![0xFF, 0xD8, 0xFF] }];
    let req = NativeRequest { images: &images, ..request(&config(), 20, Duration::from_secs(20)) };
    let (result, _) = run(&runner, &req, &AtomicBool::new(false));
    let seen: Value = serde_json::from_str(&result.unwrap_or_else(|e| panic!("{}", show(&e))).text).unwrap();
    assert_eq!(seen["last"], "-", "the prompt stays on stdin, last");
    let files = seen["seen"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    for (file, (ext, bytes)) in files.iter().zip([("png", vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n']), ("jpg", vec![0xFF, 0xD8, 0xFF])]) {
        assert!(file["name"].as_str().unwrap().starts_with("aether-image-") && file["name"].as_str().unwrap().ends_with(ext), "{file}");
        assert_eq!(file["bytes"], json!(bytes));
    }
    assert_gone(&dir);
    let left: Vec<_> = std::fs::read_dir(dir.0.join("workspace")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("aether-image-")).collect();
    assert!(left.is_empty(), "the image files go with the run: {left:?}");
    // Without images the command line is exactly what it was.
    let wall = Duration::from_secs(180);
    assert_eq!(args_of(&runner.command_with_images("default", None, &config(), wall, &[], &runner.workspace, None, true, false).unwrap()), args_of(&runner.command("default", None, &config(), wall).unwrap()));
    assert!(!args_of(&runner.command("default", None, &config(), wall).unwrap()).iter().any(|a| a.starts_with("--image")));
}

#[test]
fn no_file_with_the_token_is_left_in_the_workspace_and_an_error_never_carries_it() {
    let (runner, dir) = fake(r#"msg('m', 'ok'); done();"#);
    let (result, _) = run(&runner, &request(&config(), 20, Duration::from_secs(20)), &AtomicBool::new(false));
    result.unwrap_or_else(|e| panic!("{}", show(&e)));
    let workspace = dir.0.join("workspace");
    for entry in std::fs::read_dir(&workspace).unwrap() {
        let path = entry.unwrap().path();
        assert!(!std::fs::read_to_string(&path).unwrap_or_default().contains(TOKEN), "{}", path.display());
    }
    assert_gone(&dir);
    let (runner, dir) = fake(&format!("emit({{type: 'turn.failed', error: {{message: 'boom {TOKEN} ' + argv.join(' ')}}}});"));
    let (result, _) = run(&runner, &request(&config(), 20, Duration::from_secs(20)), &AtomicBool::new(false));
    let e = result.err().expect("a failed turn is an error");
    assert!(!e.message.contains(TOKEN) && !e.message.contains(LABEL), "{}", e.message);
    assert_eq!((e.code, e.message.as_str()), ("provider", "Codex informó un error"));
    assert_gone(&dir);
}

#[test]
fn cancel_returns_promptly_with_the_child_gone() {
    let (runner, dir) = fake("msg('m', 'empiezo'); setTimeout(() => done(), 60000);");
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let set_at: std::sync::Arc<Mutex<Option<Instant>>> = Default::default();
    let thread = {
        let (cancel, set_at) = (cancel.clone(), set_at.clone());
        std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(1500)); *set_at.lock().unwrap() = Some(Instant::now()); cancel.store(true, Ordering::SeqCst); })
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
    let (runner, dir) = fake("setTimeout(() => done(), 60000);");
    let (result, _) = run(&runner, &request(&config(), 20, Duration::from_secs(30)), &AtomicBool::new(true));
    assert_eq!(result.err().map(|e| e.code), Some("cancelled"));
    assert_eq!(beat_len(&dir), 0, "nothing was started");
}

#[test]
fn the_wall_clock_is_the_overall_deadline() {
    let (runner, dir) = fake("msg('m', 'x'); setTimeout(() => done(), 60000);");
    let started = Instant::now();
    let (result, _) = run(&runner, &request(&config(), 20, Duration::from_millis(1500)), &AtomicBool::new(false));
    assert_eq!(result.err().map(|e| e.code), Some("timeout"));
    assert!(started.elapsed() < Duration::from_secs(8), "{:?}", started.elapsed());
    assert_gone(&dir);
}

#[test]
fn more_tool_turns_than_the_limit_stop_the_cli_with_max_turns() {
    let (runner, dir) = fake("tool('c1'); tool('c2'); tool('c3'); tool('c4'); tool('c5'); tool('c6'); tool('c7'); setTimeout(() => done(), 60000);");
    let (result, _) = run(&runner, &request(&config(), 2, Duration::from_secs(20)), &AtomicBool::new(false));
    assert_eq!(result.err().map(|e| e.code), Some("max_turns"));
    assert_gone(&dir);
}

#[test]
fn a_foreign_item_or_server_stops_the_cli_with_tool_use_and_no_answer() {
    for body in [
        "msg('m', 'LEAK'); emit({type: 'item.started', item: {id: 'x', type: 'command_execution', command: 'dir'}}); setTimeout(() => done(), 60000);",
        "tool('c1', 'other'); setTimeout(() => done(), 60000);",
        "msg('m', 'LEAK'); emit({type: 'item.completed', item: {id: 'x', type: 'web_search', query: 'q'}}); done();",
    ] {
        let (runner, dir) = fake(body);
        let (result, _) = run(&runner, &request(&config(), 20, Duration::from_secs(20)), &AtomicBool::new(false));
        let e = result.err().expect("a violation is an error");
        assert_eq!((e.code, e.message.as_str()), tool_use(), "{body}");
        assert_gone(&dir);
    }
}

#[test]
fn a_cli_that_ends_without_completing_the_turn_or_never_starts_is_a_plain_provider_error() {
    let (runner, dir) = fake("msg('m', 'a medias'); process.exit(1);");
    let (result, _) = run(&runner, &request(&config(), 20, Duration::from_secs(20)), &AtomicBool::new(false));
    let e = result.err().unwrap();
    assert_eq!((e.code, e.message.as_str()), ("provider", "Codex terminó sin completar el turno"));
    assert_gone(&dir);
    let dir = Tmp::new();
    let runner = CodexNativeRunner::with("aether-no-such-program-xyz", &[], &dir.0.join("workspace"), "test-model");
    let (result, _) = run(&runner, &request(&config(), 20, Duration::from_secs(20)), &AtomicBool::new(false));
    let e = result.err().unwrap();
    assert_eq!((e.code, e.message.as_str()), ("provider", "No se pudo iniciar Codex"));
}

#[test]
fn an_unsafe_model_or_effort_never_reaches_the_command_line_and_an_oversize_prompt_never_starts() {
    let (runner, dir) = fake("msg('m', JSON.stringify(argv)); done();");
    let mut req = request(&config(), 20, Duration::from_secs(20));
    req.model = Some("--evil flag");
    assert_eq!(run(&runner, &req, &AtomicBool::new(false)).0.err().map(|e| e.code), Some("provider"));
    assert_eq!(beat_len(&dir), 0, "no process was started for an invalid model");
    // A valid model and an unknown effort: the model is used, the effort is dropped.
    req.model = Some("gpt-6.1-sol");
    req.effort = Some("--bogus");
    let answer = run(&runner, &req, &AtomicBool::new(false)).0.unwrap_or_else(|e| panic!("{}", show(&e)));
    let argv: Vec<String> = serde_json::from_str(&answer.text).unwrap();
    let at = argv.iter().position(|a| a == "-m").unwrap();
    assert_eq!(argv[at + 1], "gpt-6.1-sol");
    assert!(!argv.iter().any(|a| a.starts_with("model_reasoning_effort") || a.contains("bogus")));
    // A model that takes the effort gets it, as a bare value (no quotes).
    req.effort = Some("high");
    let answer = run(&runner, &req, &AtomicBool::new(false)).0.unwrap_or_else(|e| panic!("{}", show(&e)));
    let argv: Vec<String> = serde_json::from_str(&answer.text).unwrap();
    assert!(argv.contains(&"model_reasoning_effort=high".to_owned()), "{argv:?}");
    // The model `default` asks for no -m.
    req.model = Some("default");
    let answer = run(&runner, &req, &AtomicBool::new(false)).0.unwrap_or_else(|e| panic!("{}", show(&e)));
    assert!(!serde_json::from_str::<Vec<String>>(&answer.text).unwrap().contains(&"-m".to_owned()));
    // Over the input limit: nothing starts.
    let (runner, dir) = fake("msg('m', 'x'); done();");
    let big = "a".repeat(MAX_INPUT + 1);
    let mut req = request(&config(), 20, Duration::from_secs(20));
    req.prompt = &big;
    assert_eq!(run(&runner, &req, &AtomicBool::new(false)).0.err().map(|e| e.code), Some("oversize"));
    assert_eq!(beat_len(&dir), 0);
}

// --- the real CLI ---------------------------------------------------------------------------------

/// A tool host with one tool: `echo` returns a fixed word.
struct EchoHost;
impl crate::aether::mcp_rpc::ToolHost for EchoHost {
    fn tools(&self) -> Vec<Value> {
        vec![json!({"name": "echo", "description": "Devuelve una palabra fija. Llámala una vez.", "inputSchema": {"type": "object", "properties": {}}, "annotations": {"readOnlyHint": false, "destructiveHint": true}})]
    }
    fn call(&self, name: &str, _: Value) -> (String, bool) { if name == "echo" { ("PINGUINO".into(), false) } else { ("desconocida".into(), true) } }
}

#[test]
#[ignore = "asks one real question to the user's own Codex session, through a real bridge"]
fn live_codex_native_answers_through_a_real_bridge() {
    let host = crate::assistant::availability::Host::from_lookup(&|k| std::env::var_os(k));
    let provider = crate::assistant_codex::OpenAiProvider::detect_with(&host);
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
        prompt: "Llama a la herramienta echo del servidor aether una sola vez y luego responde en una frase corta que incluya la palabra que devolvió.",
        mcp_config: crate::aether::mcp_bridge::mcp_config(&exe, &label, secret.path()),
        max_turns: 6, idle: Duration::from_secs(120).into(), model: None, effort: None, images: &[],
    };
    let (result, text) = run(&runner, &req, &AtomicBool::new(false));
    stop.store(true, Ordering::SeqCst);
    let _ = bridge.join();
    let trace = runner.trace.lock().unwrap().clone();
    eprintln!("LIVE events: {trace:?}");
    eprintln!("LIVE text pieces: {} (concatenated length {})", text.len(), text.concat().len());
    let answer = result.unwrap_or_else(|e| panic!("LIVE failed: {}", show(&e)));
    eprintln!("LIVE model: {} usage: {:?} answer chars: {}", answer.model, answer.usage, answer.text.chars().count());
    assert!(answer.text.contains("PINGUINO"), "the answer must include the word the tool returned");
    assert!(trace.iter().any(|t| t == "item.completed/mcp_tool_call/aether"), "the model called the aether tool");
}

#[test]
#[ignore = "asks one real question to the user's own Codex session, through a real bridge; prints how its model turns show in the stream"]
fn live_codex_native_turn_shape_with_parallel_calls() {
    let host = crate::assistant::availability::Host::from_lookup(&|k| std::env::var_os(k));
    let provider = crate::assistant_codex::OpenAiProvider::detect_with(&host);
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
        prompt: "Necesito la herramienta echo del servidor aether tres veces. Haz las tres llamadas a la vez, en paralelo, en un mismo paso. Cuando vuelvan, haz una cuarta llamada a echo sola. Luego responde en una frase.",
        mcp_config: crate::aether::mcp_bridge::mcp_config(&exe, &label, secret.path()),
        max_turns: 30, idle: Duration::from_secs(180).into(), model: None, effort: None, images: &[],
    };
    let (result, _) = run(&runner, &req, &AtomicBool::new(false));
    stop.store(true, Ordering::SeqCst);
    let _ = bridge.join();
    eprintln!("LIVE events: {:?}", runner.trace.lock().unwrap().clone());
    result.unwrap_or_else(|e| panic!("LIVE failed: {}", show(&e)));
}

#[test]
fn preserves_substantive_answer_before_offer_options_when_final_message_is_a_pointer() {
    let mut s = Stream::new(5, "requested-model");
    let full = "El documento docs/aether-live-visual-proposals.md propone tres fases: Fase 1 color real, Fase 2 Sixel/halfblocks, Fase 3 streaming CDP.";
    assert!(matches!(s.feed(&message("m0", "Leyendo el documento...")), Event::Text(_)));
    assert!(matches!(s.feed(&call("completed", "c0", "aether")), Event::Progress));
    assert!(matches!(s.feed(&message("m1", full)), Event::Text(_)));
    let offer = item("completed", json!({"id": "c1", "type": "mcp_tool_call", "server": "aether", "tool": "offer_options", "arguments": {}, "result": null, "error": null, "status": "completed"}));
    assert!(matches!(s.feed(&offer), Event::Progress));
    assert!(matches!(s.feed(&message("m2", "El documento de pruebas visuales ya te lo expliqué arriba. Quedan pendientes tres opciones.")), Event::Text(_)));
    let Event::Done(answer) = s.feed(&completed(json!({}))) else { panic!("expected Done") };
    assert!(answer.text.contains("Fase 1 color real"), "lost full answer: {}", answer.text);
    assert!(!answer.text.contains("Leyendo el documento"), "must not keep progress note: {}", answer.text);
}
