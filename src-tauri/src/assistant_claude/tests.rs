use super::*;
use crate::assistant::availability::{tests::Tmp, tests_host, Host, CLI_MISSING, NO_SESSION};
use serde_json::Value;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

fn result_json(extra: Value) -> String {
    let mut v = serde_json::json!({"type":"result","subtype":"success","is_error":false,"num_turns":1,"result":"  answer  ","permission_denials":[],"modelUsage":{"claude-sonnet-x":{}}});
    for (k, x) in extra.as_object().unwrap() { v[k] = x.clone(); }
    v.to_string()
}

// --- output validation (pure) -------------------------------------------------------------------

#[test]
fn a_one_turn_result_is_the_answer_and_names_the_model_the_cli_used() {
    assert_eq!(parse_output(result_json(serde_json::json!({})).as_bytes(), "sonnet").unwrap(), ProviderReply { response: "answer".into(), model: "claude-sonnet-x".into(), usage: None });
    let bare = result_json(serde_json::json!({"modelUsage": null}));
    assert_eq!(parse_output(bare.as_bytes(), "sonnet").unwrap().model, "sonnet", "without usage the requested model is reported");
    let array = format!("[{{\"type\":\"system\",\"subtype\":\"init\"}},{}]", result_json(serde_json::json!({})));
    assert_eq!(parse_output(array.as_bytes(), "sonnet").unwrap().response, "answer");
}

#[test]
fn result_usage_counts_the_whole_prompt_and_preserves_unknowns() {
    use crate::assistant::usage::Usage;
    use serde_json::json;
    let cases = [
        (json!({"usage":{"input_tokens":8,"output_tokens":3,"cache_read_input_tokens":12,"cache_creation_input_tokens":5}}),
            Some(Usage { input: Some(25), output: Some(3), cache_read: Some(12), cache_write: Some(5), cache_miss: Some(13), elapsed_ms: None })),
        (json!({"usage":{"input_tokens":0,"output_tokens":0,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}),
            Some(Usage { input: Some(0), output: Some(0), cache_read: Some(0), cache_write: Some(0), cache_miss: Some(0), elapsed_ms: None })),
        (json!({"usage":{"input_tokens":2,"cache_read_input_tokens":3}}),
            Some(Usage { cache_read: Some(3), ..Usage::default() })),
        (json!({"usage":{"input_tokens":2,"cache_creation_input_tokens":3}}),
            Some(Usage { cache_write: Some(3), cache_miss: Some(5), ..Usage::default() })),
        (json!({"usage":{"cache_read_input_tokens":3,"cache_creation_input_tokens":2}}),
            Some(Usage { cache_read: Some(3), cache_write: Some(2), ..Usage::default() })),
        (json!({"usage":null}), None),
        (json!({}), None),
    ];
    let actual = cases.each_ref().map(|(fields, _)| parse_output(result_json(fields.clone()).as_bytes(), "sonnet").unwrap().usage);
    assert_eq!(actual, cases.map(|(_, expected)| expected));
}

#[test]
fn any_sign_of_tool_use_discards_the_answer_with_a_fixed_error() {
    let cases = [
        result_json(serde_json::json!({"num_turns": 2})),
        result_json(serde_json::json!({"permission_denials": [{"tool_name":"Bash","tool_input":{"command":"echo SECRET"}}]})),
        format!("[{{\"type\":\"assistant\",\"message\":{{\"content\":[{{\"type\":\"tool_use\",\"name\":\"Read\",\"input\":{{}}}}]}}}},{}]", result_json(serde_json::json!({"usage":{"input_tokens":1}}))),
        format!("[{{\"type\":\"user\",\"message\":{{\"content\":[{{\"type\":\"tool_result\",\"content\":\"file text\"}}]}}}},{}]", result_json(serde_json::json!({}))),
    ];
    for out in cases {
        let e = parse_output(out.as_bytes(), "sonnet").unwrap_err();
        assert_eq!((e.code, e.message.as_str()), ("tool_use", TOOL_USE), "{out}");
        assert!(!e.message.contains("answer") && !e.message.contains("SECRET"));
    }
}

#[test]
fn an_output_that_cannot_prove_a_single_toolless_turn_is_refused() {
    let no_turns = serde_json::json!({"type":"result","subtype":"success","is_error":false,"result":"x"}).to_string();
    for out in [no_turns, "plain text".into(), "".into(), "{}".into(), "[]".into(), serde_json::json!({"type":"system"}).to_string()] {
        assert_eq!(parse_output(out.as_bytes(), "sonnet").unwrap_err().code, "unsupported", "{out}");
    }
}

#[test]
fn errors_and_empty_answers_become_short_fixed_sentences_never_the_raw_text() {
    let err = |text: &str| parse_output(result_json(serde_json::json!({"is_error": true, "subtype": "error", "result": text})).as_bytes(), "sonnet").unwrap_err();
    assert!(err("Claude AI usage limit reached|1700000000 for alice@example.com").message.contains("límite"));
    assert!(err("Invalid API key · Please run /login").message.contains("sesión iniciada"));
    let other = err("stack trace C:\\Users\\alice\\secret.txt");
    assert_eq!((other.code, other.message.as_str()), ("provider", "Claude Code informó un error"));
    assert_eq!(parse_output(result_json(serde_json::json!({"result": " \n"})).as_bytes(), "sonnet").unwrap_err().code, "invalid_response");
    assert_eq!(parse_output(result_json(serde_json::json!({"subtype": "error_max_turns"})).as_bytes(), "sonnet").unwrap_err().code, "provider");
}

// --- process behaviour through a fake `claude` --------------------------------------------------

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("agent-radar-claude-test-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A node script standing in for `claude`: reads the prompt from stdin, then runs `body`.
fn fake(body: &str) -> (ClaudeProvider, PathBuf) {
    let dir = scratch("fake");
    let script = dir.join("fake-claude.js");
    let src = format!("let input='';process.stdin.on('data',d=>input+=d);process.stdin.on('end',()=>{{const argv=process.argv.slice(2);const out=o=>process.stdout.write(JSON.stringify(o));const ok=text=>out({{type:'result',subtype:'success',is_error:false,num_turns:1,result:text,permission_denials:[]}});{body}}});");
    std::fs::write(&script, src).unwrap();
    (ClaudeProvider::with("node", &[&script], &dir.join("workspace"), "test-model"), dir)
}

fn limits() -> Limits { Limits { input_bytes: 10_000, output_bytes: 100_000, timeout: Duration::from_secs(10) } }

const EXPECTED_ARGV: [&str; 17] = [
    "-p", "--output-format", "json", "--tools", "", "--restricted", "--safe-mode", "--strict-mcp-config", "--disable-slash-commands",
    "--no-session-persistence", "--no-chrome", "--permission-mode", "dontAsk", "--permission-prompts", "none", "--model", "test-model",
];

/// odd/tasks/aether-haiku-latency-live-detection.md S6: AETHER's rules go as the session's system prompt (cached by the
/// API between steps), the rest of the prompt through stdin; any other prompt keeps the argv and stdin it had.
#[test]
fn aether_s_rules_go_as_a_system_prompt_file_and_only_the_rest_through_stdin() {
    let (p, dir) = fake("const at=argv.indexOf('--system-prompt-file');ok(JSON.stringify({argv,input,system:at<0?null:require('fs').readFileSync(argv[at+1],'utf8'),entries:require('fs').readdirSync('.')}));");
    let _cleanup = Tmp(dir);
    let rules = crate::aether::stable_prompt_prefix();
    let rest = "<world>\nsin datos\n</world>\nUser: hola";
    let big = Limits { input_bytes: 1 << 20, ..limits() };
    let reply = p.run(&format!("{rules}{rest}"), &AtomicBool::new(false), &big).unwrap();
    let seen: Value = serde_json::from_str(&reply.response).unwrap();
    assert_eq!(seen["input"], rest, "only what changes goes through stdin");
    assert_eq!(seen["system"].as_str(), Some(rules), "the file holds the rules byte for byte");
    let argv: Vec<&str> = seen["argv"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(&argv[..17], &EXPECTED_ARGV[..], "every guard flag stays");
    assert_eq!(argv[17], "--system-prompt-file");
    assert_eq!(argv.len(), 19);
    assert_eq!(seen["entries"].as_array().unwrap().len(), 1, "one rules file in Radar's own folder, no temp left: {}", seen["entries"]);
    // Again: the same file, not another one.
    let again: Value = serde_json::from_str(&p.run(&format!("{rules}otra"), &AtomicBool::new(false), &big).unwrap().response).unwrap();
    assert_eq!(again["argv"][18], seen["argv"][18]);
    assert_eq!(again["entries"].as_array().unwrap().len(), 1);
    // A prompt that is not AETHER's keeps everything on stdin and no system prompt.
    let other: Value = serde_json::from_str(&p.run("hola", &AtomicBool::new(false), &big).unwrap().response).unwrap();
    assert_eq!((other["input"].as_str(), other["system"].is_null()), (Some("hola"), true));
    assert_eq!(other["argv"].as_array().unwrap().len(), 17);
}

// Shared only by the four inference subprocess fixtures. Re-exec just the calling
// test so all injected environment variables belong to an isolated test parent.
const DIRECT_KEYS: [&str; 2] = ["ANTHROPIC_API_KEY", "OPENAI_API_KEY"];
const SENTINEL: &str = "OPENAI_AETHER_TEST_SENTINEL"; // catches prefix-wide removal too
const SYNTHETIC: &str = "aether-synthetic-not-a-key";

fn env_names<'a>(provider_scrubs: &'a [&'static str]) -> impl Iterator<Item = &'static str> + 'a {
    DIRECT_KEYS.into_iter().chain(provider_scrubs.iter().copied()).chain([SENTINEL])
}

pub(crate) fn in_synthetic_cli_parent(provider_scrubs: &[&'static str]) -> bool {
    const MARKER: &str = "AETHER_TEST_INFERENCE_CHILD_ENV";
    let thread = std::thread::current();
    let test = thread.name().expect("libtest runs this fixture on a named thread");
    if std::env::var_os(MARKER).as_deref() == Some(std::ffi::OsStr::new(test)) {
        for name in env_names(provider_scrubs) {
            assert!(std::env::var_os(name).as_deref() == Some(std::ffi::OsStr::new(SYNTHETIC)), "missing synthetic injection: {name}");
        }
        return true;
    }
    let case_modes: &[bool] = if cfg!(windows) { &[false, true] } else { &[false] };
    for &mixed_case in case_modes {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", test, "--format", "pretty", "--color", "never"]).env(MARKER, test);
        for name in env_names(provider_scrubs) {
            let name = if mixed_case && name == DIRECT_KEYS[0] { "Anthropic_Api_Key" }
                else if mixed_case && name == DIRECT_KEYS[1] { "OpenAI_Api_Key" } else { name };
            cmd.env(name, SYNTHETIC);
        }
        let out = cmd.output().unwrap();
        let report = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && report.contains("test result: ok. 1 passed"),
            "synthetic parent ({test}, mixed_case={mixed_case}) exited {}:\n{report}\n{}", out.status, String::from_utf8_lossy(&out.stderr));
    }
    false
}

pub(crate) fn cli_env_presence_js(provider_scrubs: &[&'static str]) -> String {
    let names = serde_json::json!(env_names(provider_scrubs).collect::<Vec<_>>());
    format!("Object.fromEntries({names}.map(name => [name, process.env[name] !== undefined]))")
}

pub(crate) fn assert_cli_env(seen: &Value, provider_scrubs: &[&'static str]) {
    use crate::assistant::api::Engine;
    for (engine, name) in [Engine::Anthropic, Engine::OpenAi].into_iter().zip(DIRECT_KEYS) {
        // Inspect only our synthetic parent injection. Give the actual direct
        // KeySource a fake lookup, never the application's credential reader.
        let retained = std::env::var_os(name).as_deref() == Some(std::ffi::OsStr::new(SYNTHETIC));
        let api = engine.configure(move |requested| match requested {
            "AETHER_ANTHROPIC_MODEL" | "AETHER_OPENAI_MODEL" => Some("synthetic-model".into()),
            key if key == name && retained => Some(SYNTHETIC.into()),
            _ => None,
        }).unwrap();
        assert_eq!(api.readiness(), Ok(()), "{name} remains available to its parent direct API");
    }
    let expected: Value = env_names(provider_scrubs).map(|name| (name.to_owned(), Value::Bool(name == SENTINEL)))
        .collect::<serde_json::Map<_, _>>().into();
    assert_eq!(*seen, expected, "only the unrelated sentinel must reach the CLI");
}

#[test]
fn the_prompt_travels_on_stdin_every_isolation_flag_is_present_and_it_runs_in_the_empty_workspace() {
    const AUTH: &[&str] = &[
        "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_BASE_URL", "ANTHROPIC_MODEL", "ANTHROPIC_CUSTOM_HEADERS",
        "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY", "ANTHROPIC_BEDROCK_BASE_URL", "ANTHROPIC_VERTEX_BASE_URL",
        "CLAUDE_CODE_OAUTH_TOKEN", "CLAUDE_CODE_SIMPLE",
    ];
    if !in_synthetic_cli_parent(AUTH) { return; }
    let env = cli_env_presence_js(AUTH);
    let (p, dir) = fake(&format!("ok(JSON.stringify({{argv,input,env:{env},cwd:process.cwd(),entries:require('fs').readdirSync('.')}}));"));
    let _cleanup = Tmp(dir);
    let prompt = "line one \"quoted\" & | > echo hacked\nsecond line with 日本語";
    let reply = p.run(prompt, &AtomicBool::new(false), &limits()).unwrap();
    let seen: Value = serde_json::from_str(&reply.response).unwrap();
    assert_eq!(seen["input"], prompt, "the whole prompt is on stdin");
    let argv: Vec<&str> = seen["argv"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(argv, EXPECTED_ARGV);
    assert!(!seen["argv"].to_string().contains("hacked"), "no prompt text in the command line");
    assert!(std::fs::canonicalize(seen["cwd"].as_str().unwrap()).unwrap().ends_with("workspace"), "runs only in Radar's own folder");
    assert_eq!(seen["entries"], serde_json::json!([]), "the workspace is empty: no project to read");
    assert_eq!(reply.model, "test-model");
    assert_cli_env(&seen["env"], AUTH);
}

#[test]
fn tool_use_in_the_output_returns_the_fixed_error_and_never_the_answer() {
    let (p, dir) = fake("out({type:'result',subtype:'success',is_error:false,num_turns:3,result:'LEAKED ANSWER',permission_denials:[]});");
    let e = p.run("hi", &AtomicBool::new(false), &limits()).unwrap_err();
    assert_eq!((e.code, e.message.as_str()), ("tool_use", TOOL_USE));
    assert!(!format!("{e:?}").contains("LEAKED"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn exit_code_zero_is_not_success_and_a_failing_exit_still_explains_itself() {
    let cases: [(&str, &str); 3] = [
        ("ok('');", "invalid_response"),
        ("console.log('plain text, not json');", "unsupported"),
        ("ok('fine');", "ok"),
    ];
    for (body, code) in cases {
        let (p, dir) = fake(body);
        let got = p.run("hi", &AtomicBool::new(false), &limits());
        assert_eq!(got.map(|_| "ok").unwrap_or_else(|e| e.code), code, "{body}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
    let (p, dir) = fake("out({type:'result',subtype:'success',is_error:true,num_turns:1,result:'rate limit reached',permission_denials:[]});process.exitCode=1;");
    let e = p.run("hi", &AtomicBool::new(false), &limits()).unwrap_err();
    assert!(e.code == "provider" && e.message.contains("límite"), "{e:?}");
    std::fs::remove_dir_all(&dir).unwrap();
    let (p, dir) = fake("process.stderr.write('C:/Users/alice/secret');process.exitCode=3;");
    assert_eq!(p.run("hi", &AtomicBool::new(false), &limits()).unwrap_err().message, "Claude Code terminó con un error");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn hangs_floods_and_cancellation_are_bounded() {
    let (p, dir) = fake("setInterval(()=>{},100);");
    let start = Instant::now();
    let slow = Limits { timeout: Duration::from_millis(400), ..limits() };
    assert_eq!(p.run("hi", &AtomicBool::new(false), &slow).unwrap_err().code, "timeout");
    assert!(start.elapsed() < Duration::from_secs(5));
    let stop = Arc::new(AtomicBool::new(false));
    let gate = stop.clone();
    let signal = std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(300)); gate.store(true, Ordering::SeqCst); });
    let start = Instant::now();
    assert_eq!(p.run("hi", &stop, &limits()).unwrap_err().code, "cancelled");
    signal.join().unwrap();
    assert!(start.elapsed() < Duration::from_secs(5));
    std::fs::remove_dir_all(&dir).unwrap();
    let (flood, dir) = fake("process.stdout.write('x'.repeat(500000));setInterval(()=>{},100);");
    let small = Limits { output_bytes: 50_000, ..limits() };
    assert_eq!(flood.run("hi", &AtomicBool::new(false), &small).unwrap_err().code, "oversize");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn input_over_the_limit_never_starts_a_process_and_a_missing_cli_is_reported() {
    let (p, dir) = fake("ok('x');");
    let tiny = Limits { input_bytes: 10, ..limits() };
    assert_eq!(p.run("this prompt is longer than ten bytes", &AtomicBool::new(false), &tiny).unwrap_err().code, "oversize");
    assert!(!dir.join("workspace").exists(), "refused before touching the filesystem");
    std::fs::remove_dir_all(&dir).unwrap();
    let workspace = scratch("missing");
    let missing = ClaudeProvider::with(workspace.join("no-such-claude.exe").to_str().unwrap(), &[], &workspace.join("w"), "m");
    assert_eq!(missing.run("hi", &AtomicBool::new(false), &limits()).unwrap_err().message, "No se pudo iniciar Claude Code");
    std::fs::remove_dir_all(&workspace).unwrap();
}

#[test]
fn readiness_is_the_passive_availability_with_its_fixed_reasons() {
    let d = Tmp::new();
    let touch = |rel: &str| { let p = d.0.join(rel); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, "x").unwrap(); };
    let (p, dir) = fake("");
    let host = || Host { path: vec![d.0.join("bin")], home: Some(d.0.join("home")), ..Host::default() };
    tests_host::set(Host::default());
    assert_eq!(p.readiness().unwrap_err(), CLI_MISSING);
    touch(&format!("bin/{}", if cfg!(windows) { "claude.exe" } else { "claude" }));
    tests_host::set(host());
    assert_eq!(p.readiness().unwrap_err(), NO_SESSION);
    touch("home/.claude/.credentials.json");
    assert_eq!(p.readiness(), Ok(()));
    tests_host::set(Host::default());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_chosen_model_is_what_the_cli_is_asked_for_and_the_original_provider_keeps_its_own() {
    let (p, dir) = fake("ok(JSON.stringify({argv}));");
    let chosen = p.with_model("opus").expect("claude can be rebuilt for a model");
    assert_eq!((chosen.name(), chosen.model()), ("claude", "opus".to_owned()));
    assert_eq!(p.model(), "test-model");
    let seen: Value = serde_json::from_str(&chosen.run("hola", &AtomicBool::new(false), &limits()).unwrap().response).unwrap();
    let argv: Vec<&str> = seen["argv"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(argv.iter().position(|a| *a == "--model").map(|i| argv[i + 1]), Some("opus"));
    assert_eq!(argv.iter().filter(|a| **a == "--model").count(), 1);
    assert!(p.with_model("--evil").is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

// --- verifier follow-ups (D2, D4, shim, live) -----------------------------------------------------

#[test]
fn several_models_in_the_usage_never_report_the_auxiliary_one() {
    let two = result_json(serde_json::json!({"modelUsage": {"claude-haiku-aux": {}, "claude-sonnet-x": {}}}));
    assert_eq!(parse_output(two.as_bytes(), "sonnet").unwrap().model, "sonnet", "ambiguous usage: the model the turn was asked for");
    let one = result_json(serde_json::json!({"modelUsage": {"claude-sonnet-x": {}}}));
    assert_eq!(parse_output(one.as_bytes(), "sonnet").unwrap().model, "claude-sonnet-x", "a single model is named unambiguously");
}

#[test]
fn an_error_before_any_turn_is_a_provider_error_not_tool_use() {
    let out = result_json(serde_json::json!({"is_error": true, "subtype": "error", "num_turns": 0, "result": "Not logged in · Please run /login"}));
    let e = parse_output(out.as_bytes(), "sonnet").unwrap_err();
    assert_eq!((e.code, e.message.as_str()), ("provider", "Claude Code no tiene la sesión iniciada"));
    for denials in [serde_json::json!({"a": 1}), serde_json::json!("denied"), serde_json::json!([null]), serde_json::json!(1)] {
        let out = result_json(serde_json::json!({"permission_denials": denials}));
        assert_eq!(parse_output(out.as_bytes(), "sonnet").unwrap_err().code, "tool_use", "{denials}");
    }
}

#[cfg(windows)]
#[test]
fn the_empty_tools_argument_and_the_prompt_survive_a_cmd_shim() {
    let dir = scratch("shim");
    let js = dir.join("fake.js");
    std::fs::write(&js, "let i='';process.stdin.on('data',d=>i+=d);process.stdin.on('end',()=>process.stdout.write(JSON.stringify({type:'result',subtype:'success',is_error:false,num_turns:1,result:JSON.stringify({argv:process.argv.slice(2),i}),permission_denials:[]})));").unwrap();
    let cmd = dir.join("claude.cmd");
    std::fs::write(&cmd, format!("@node \"{}\" %*\r\n", js.display())).unwrap();
    let p = ClaudeProvider::with(cmd.to_str().unwrap(), &[], &dir.join("w"), "sonnet");
    let reply = p.run("hola \"x\" & y", &AtomicBool::new(false), &limits()).unwrap();
    let seen: Value = serde_json::from_str(&reply.response).unwrap();
    let argv: Vec<&str> = seen["argv"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    let at = argv.iter().position(|a| *a == "--tools").unwrap();
    assert_eq!(argv[at + 1], "", "the empty argument that disables every tool is not lost");
    assert_eq!(seen["i"], "hola \"x\" & y");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Real `claude`, the user's own session, ONE turn. Run by hand: see docs/aether-providers.md.
#[test]
#[ignore = "real turn with the user's own session"]
fn claude_answers_a_synthetic_prompt_without_any_tool() {
    let host = Host::from_lookup(&|k| std::env::var_os(k));
    let provider = ClaudeProvider::detect_with(&host);
    let started = Instant::now();
    // `Ok` already proves `num_turns == 1`, no permission denial and no tool message (parse_output refuses anything else).
    let reply = provider.run("Responde únicamente con la palabra LISTO.", &AtomicBool::new(false), &Limits::default()).expect("one tool-less turn");
    println!("model = {}, took {:?}, answer = {:?}", reply.model, started.elapsed(), reply.response);
    assert!(reply.response.contains("LISTO"), "{:?}", reply.response);
}

// --- reasoning effort (T3; S3, S4) -------------------------------------------------------------

#[test]
fn a_chosen_effort_is_one_effort_argument_next_to_the_model_and_the_original_keeps_none() {
    let (p, dir) = fake("ok(JSON.stringify({argv}));");
    let chosen = p.with_model("claude-opus-5-5").unwrap().with_effort("XHigh").expect("opus 5.5 accepts xhigh");
    assert_eq!((chosen.name(), chosen.model(), chosen.effort()), ("claude", "claude-opus-5-5".to_owned(), Some("xhigh".to_owned())), "the table's spelling");
    assert_eq!(p.effort(), None);
    let seen: Value = serde_json::from_str(&chosen.run("hola", &AtomicBool::new(false), &limits()).unwrap().response).unwrap();
    let argv: Vec<&str> = seen["argv"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    let mut expected: Vec<&str> = EXPECTED_ARGV[..15].to_vec();
    expected.extend(["--model", "claude-opus-5-5", "--effort", "xhigh"]);
    assert_eq!(argv, expected);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn without_an_effort_the_command_line_is_byte_identical_to_before() {
    let (p, dir) = fake("ok(JSON.stringify({argv}));");
    let seen: Value = serde_json::from_str(&p.run("hola", &AtomicBool::new(false), &limits()).unwrap().response).unwrap();
    let argv: Vec<&str> = seen["argv"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(argv, EXPECTED_ARGV);
    let model_only = p.with_model("claude-opus-5-5").unwrap();
    let seen: Value = serde_json::from_str(&model_only.run("hola", &AtomicBool::new(false), &limits()).unwrap().response).unwrap();
    assert!(!seen["argv"].to_string().contains("--effort"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_effort_the_model_lacks_or_a_non_token_is_refused_and_a_model_change_keeps_only_a_valid_one() {
    let (p, dir) = fake("ok(JSON.stringify({argv}));");
    assert!(p.with_effort("high").is_none(), "test-model is not in the table: no efforts");
    let opus46 = p.with_model("claude-opus-4-6").unwrap();
    for bad in ["xhigh", "ultra", "", "--evil", "none", " high", "high\n"] {
        assert!(opus46.with_effort(bad).is_none(), "{bad:?}");
    }
    assert_eq!(opus46.with_effort("max").unwrap().effort(), Some("max".to_owned()));
    let opus55 = p.with_model("claude-opus-5-5").unwrap().with_effort("xhigh").unwrap();
    assert_eq!(opus55.with_model("claude-opus-4-6").unwrap().effort(), None, "Opus 4.6 has no xhigh: dropped, never passed");
    assert_eq!(opus55.with_model("claude-fable-5-2").unwrap().effort(), Some("xhigh".to_owned()));
    assert_eq!(p.with_model("opus").unwrap().with_effort("high").unwrap().model(), "opus", "an old alias still resolves its efforts");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_429_inside_a_path_or_an_id_is_not_a_rate_limit() {
    for raw in ["boom C:/ws/aether-mcp-1a429b2c.json", "request_id req_0429abc failed", "4290 files"] {
        assert_eq!(provider_error(raw).message, "Claude Code informó un error", "{raw}");
    }
    for raw in ["HTTP 429 Too Many Requests", "error: 429", "(429)", "status=429."] {
        assert!(provider_error(raw).message.contains("límite"), "{raw}");
    }
}

/// docs/aether-images.md: a message with images goes as one stream-json message with its image blocks before the text, under
/// the same guard flags; the answer is the stream's, held to the same single toolless turn.
#[test]
fn images_go_as_blocks_of_one_stream_json_message_with_every_guard_flag() {
    let images = [ImageInput { media_type: "image/png", bytes: b"abc".to_vec() }, ImageInput { media_type: "image/gif", bytes: vec![0; 2_000_000] }];
    let ask = |body: &str| {
        let (p, dir) = fake(body);
        let _cleanup = Tmp(dir);
        p.run_streaming_with_images("¿qué ves?", &images, &AtomicBool::new(false), &limits(), &mut |_| {})
    };
    let reply = ask("const m=JSON.parse(input);m.message.content[1].source.data=m.message.content[1].source.data.length;console.log(JSON.stringify({type:'system',subtype:'init'}));ok(JSON.stringify({argv,m,lines:input.trim().split('\\n').length}));").unwrap();
    let seen: Value = serde_json::from_str(&reply.response).unwrap();
    let mut expected: Vec<&str> = vec!["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"];
    expected.extend(&EXPECTED_ARGV[3..]);
    assert_eq!(seen["argv"], serde_json::json!(expected));
    assert_eq!(seen["lines"], 1);
    assert_eq!(seen["m"], serde_json::json!({"type": "user", "message": {"role": "user", "content": [
        {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "YWJj"}},
        {"type": "image", "source": {"type": "base64", "media_type": "image/gif", "data": 2_666_668}},
        {"type": "text", "text": "¿qué ves?"},
    ]}}), "whole, however large");
    let used = ask("console.log(JSON.stringify({type:'assistant',message:{content:[{type:'tool_use',name:'Read',input:{}}]}}));ok('LEAKED');").unwrap_err();
    assert_eq!(used.code, "tool_use");
    assert_eq!(ask("console.log('not json');ok('x');").unwrap_err().code, "unsupported");
}
