use super::*;
use crate::assistant_claude::tests::{assert_cli_env, cli_env_presence_js, in_synthetic_cli_parent};
use crate::assistant::availability::{tests::Tmp, tests_host, Host, CLI_MISSING, NO_SESSION};
use serde_json::Value;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

fn line(v: Value) -> String { v.to_string() }
fn started() -> String { line(serde_json::json!({"type":"thread.started","thread_id":"t-1"})) }
fn item(kind: &str, extra: Value) -> String {
    let mut item = serde_json::json!({"id":"item_0","type":kind});
    for (k, x) in extra.as_object().unwrap() { item[k] = x.clone(); }
    line(serde_json::json!({"type":"item.completed","item":item}))
}
fn message(text: &str) -> String { item("agent_message", serde_json::json!({"text": text})) }
fn done() -> String { line(serde_json::json!({"type":"turn.completed","usage":{"input_tokens":1,"output_tokens":1}})) }
fn stream(lines: &[String]) -> Vec<u8> { lines.join("\n").into_bytes() }

// --- event validation (pure) --------------------------------------------------------------------

#[test]
fn a_completed_turn_with_only_messages_and_reasoning_is_the_answer() {
    let ok = stream(&[started(), line(serde_json::json!({"type":"turn.started"})), item("reasoning", serde_json::json!({"text":"thinking"})), message("first"), message("  final answer  "), done()]);
    use crate::assistant::usage::Usage;
    assert_eq!(parse_stream(&ok, "default").unwrap(), ProviderReply { response: "final answer".into(), model: "default".into(), usage: Some(Usage { input: Some(1), output: Some(1), ..Usage::default() }) });
}

#[test]
fn last_completed_usage_object_preserves_cached_input_and_unknowns() {
    use crate::assistant::usage::Usage;
    use serde_json::json;
    let no_usage = line(json!({"type":"turn.completed"}));
    let non_object = line(json!({"type":"turn.completed","usage":[]}));
    let completed = |usage: Value| line(json!({"type":"turn.completed","usage":usage}));
    let cases = [
        (vec![done(), completed(json!({"input_tokens":20,"cached_input_tokens":12,"output_tokens":3,"reasoning_output_tokens":2})), no_usage.clone(), non_object.clone()],
            Some(Usage { input: Some(20), output: Some(3), cache_read: Some(12), cache_miss: Some(8), ..Usage::default() })),
        (vec![completed(json!({"input_tokens":0,"cached_input_tokens":0,"output_tokens":0,"reasoning_output_tokens":0}))],
            Some(Usage { input: Some(0), output: Some(0), cache_read: Some(0), cache_miss: Some(0), ..Usage::default() })),
        (vec![done(), completed(json!({"cached_input_tokens":5}))],
            Some(Usage { cache_read: Some(5), ..Usage::default() })),
        (vec![no_usage, non_object], None),
    ];
    let actual = cases.each_ref().map(|(events, _)| {
        let mut lines = vec![started(), message("answer")];
        lines.extend_from_slice(events);
        parse_stream(&stream(&lines), "default").unwrap().usage
    });
    assert_eq!(actual, cases.map(|(_, expected)| expected));
}

#[test]
fn any_tool_item_discards_the_answer_with_the_fixed_error_even_when_the_turn_completed() {
    for kind in ["command_execution", "file_change", "mcp_tool_call", "web_search", "collab_tool_call", "something_new"] {
        for phase in ["item.started", "item.updated", "item.completed"] {
            let tool = line(serde_json::json!({"type":phase,"item":{"id":"item_1","type":kind,"command":"type secret.txt"}}));
            let e = parse_stream(&stream(&[started(), tool, message("LEAKED"), done()]), "default").unwrap_err();
            assert_eq!((e.code, e.message.as_str()), ("tool_use", TOOL_USE), "{kind} {phase}");
            assert_eq!(e.message, "Codex intentó usar herramientas; respuesta descartada.");
            assert!(!format!("{e:?}").contains("LEAKED") && !e.message.contains("secret"));
        }
    }
}

#[test]
fn a_stream_that_never_proves_a_completed_answer_is_a_failure() {
    assert_eq!(parse_stream(&stream(&[started(), message("x")]), "default").unwrap_err().code, "provider", "no turn.completed");
    assert_eq!(parse_stream(&stream(&[started(), done()]), "default").unwrap_err().code, "invalid_response", "no message");
    assert_eq!(parse_stream(&stream(&[started(), message("  "), done()]), "default").unwrap_err().code, "invalid_response");
    assert_eq!(parse_stream(b"", "default").unwrap_err().code, "unsupported");
    assert_eq!(parse_stream(b"plain text, not jsonl", "default").unwrap_err().code, "unsupported");
}

#[test]
fn failures_become_short_fixed_sentences_never_the_raw_text() {
    let failed = |text: &str| stream(&[started(), line(serde_json::json!({"type":"turn.failed","error":{"message":text}}))]);
    assert!(parse_stream(&failed("You exceeded your current quota, 429, for alice@example.com"), "default").unwrap_err().message.contains("cuota"));
    assert!(parse_stream(&failed("Not logged in: please sign in"), "default").unwrap_err().message.contains("sesión iniciada"));
    let other = parse_stream(&failed("stack trace C:\\Users\\alice\\secret.txt"), "default").unwrap_err();
    assert_eq!((other.code, other.message.as_str()), ("provider", "Codex informó un error"));
}

/// Codex 0.169 reports warnings (for example that the user's global instructions exceed project_doc_max_bytes) as an `error` item
/// BEFORE the turn. That is not a failed turn: the model answered and `turn.completed` came. Found with gpt-6.1-terra and gpt-6.1-sol, which
/// AETHER dropped in favour of DeepSeek (odd/tasks/aether-effort-models.md S7, L9).
#[test]
fn a_non_fatal_error_item_does_not_discard_a_completed_turn_with_an_answer() {
    let warning = item("error", serde_json::json!({"message":"Combined user instructions use 105856 bytes, above the 32768-byte `project_doc_max_bytes` setting."}));
    let ok = stream(&[line(serde_json::json!({"type":"thread.started","thread_id":"t"})), warning.clone(), started(), message("OK"), done()]);
    let reply = parse_stream(&ok, "gpt-6.1-terra").unwrap();
    assert_eq!((reply.response.as_str(), reply.model.as_str()), ("OK", "gpt-6.1-terra"));
}

#[test]
fn an_error_item_still_fails_a_turn_that_did_not_complete_or_gave_no_answer_and_never_echoes_its_text() {
    let private = || item("error", serde_json::json!({"message":"private text"}));
    let not_completed = parse_stream(&stream(&[started(), private(), message("answer")]), "default").unwrap_err();
    assert_eq!((not_completed.code, not_completed.message.as_str()), ("provider", "Codex informó un error"));
    let no_answer = parse_stream(&stream(&[started(), private(), done()]), "default").unwrap_err();
    assert!(!no_answer.message.contains("private text"), "{}", no_answer.message);
    assert_eq!(no_answer.code, "provider", "an error and no answer is still the error, not an empty reply");
    let failed = stream(&[started(), private(), message("answer"), line(serde_json::json!({"type":"turn.failed","error":{"message":"x"}}))]);
    assert!(parse_stream(&failed, "default").is_err(), "a failed turn is never accepted");
    let tool = stream(&[started(), private(), item("command_execution", serde_json::json!({"command":"ls"})), message("answer"), done()]);
    assert_eq!(parse_stream(&tool, "default").unwrap_err().code, "tool_use", "tool use is still refused");
}

// --- process behaviour through a fake `codex` ---------------------------------------------------

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("agent-radar-codex-test-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A node script standing in for `codex`: reads the prompt from stdin, then runs `body`.
fn fake(body: &str) -> (OpenAiProvider, PathBuf) {
    let dir = scratch("fake");
    let script = dir.join("fake-codex.js");
    let src = format!("let input='';process.stdin.on('data',d=>input+=d);process.stdin.on('end',()=>{{const argv=process.argv.slice(2);const out=o=>console.log(JSON.stringify(o));const reply=text=>{{out({{type:'thread.started',thread_id:'t'}});out({{type:'item.completed',item:{{id:'i',type:'agent_message',text}}}});out({{type:'turn.completed',usage:{{}}}});}};{body}}});");
    std::fs::write(&script, src).unwrap();
    (OpenAiProvider::with("node", &[&script], &dir.join("workspace"), "default"), dir)
}

fn limits() -> Limits { Limits { input_bytes: 10_000, output_bytes: 100_000, timeout: Duration::from_secs(10) } }

/// Written out by hand, not read from the implementation: the exact command line of a turn.
fn expected_argv(workspace: &str, model: Option<&str>) -> Vec<String> {
    let mut v: Vec<String> = ["exec", "--sandbox", "read-only", "--ephemeral", "--ignore-user-config", "--ignore-rules", "--skip-git-repo-check", "-C"].map(String::from).into();
    v.push(workspace.to_owned());
    v.push("--json".into());
    for f in ["shell_tool", "unified_exec", "apps", "browser_use", "browser_use_external", "browser_use_full_cdp_access", "computer_use", "image_generation", "in_app_browser", "multi_agent", "hooks", "plugins", "view_image", "skill_search", "tool_suggest"] {
        v.push("--disable".into());
        v.push(f.into());
    }
    v.extend(["-c", "features.memories=false", "-c", "web_search=disabled"].map(String::from));
    if let Some(m) = model { v.extend(["-m".to_owned(), m.to_owned()]); }
    v.push("-".into());
    v
}

#[test]
fn only_a_native_public_search_enables_live_web_on_the_isolated_command() {
    let (mut p, dir) = fake(r#"
        require('fs').writeFileSync('seen.json', JSON.stringify({argv,input}));
        out({type:'thread.started',thread_id:'t'});
        out({type:'item.completed',item:{type:'web_search',id:'s',query:'Venus',results:[
            {title:'Venus',url:'https://science.nasa.gov/venus/'}
        ]}});
        out({type:'item.completed',item:{type:'agent_message',id:'m',text:'Venus tiene una atmósfera densa.'}});
        out({type:'turn.completed'});
    "#);
    let _cleanup = Tmp(dir);
    p.model = "test-model".into();
    p.effort = Some("high".into());
    let lookup = p.native_search().unwrap();
    let folder = p.workspace.join("web-search");
    let seen = folder.join("seen.json");
    assert!(lookup.execute("Venus", &AtomicBool::new(true)).is_err());
    assert!(!seen.exists());

    let result = lookup.execute("Venus", &AtomicBool::new(false)).unwrap();
    assert!(result.sources[0].url.contains("science.nasa.gov/venus"));
    assert!(result.summary.contains("atmósfera densa"));
    let request: Value = serde_json::from_slice(&std::fs::read(seen).unwrap()).unwrap();
    let mut expected = expected_argv(folder.to_str().unwrap(), Some("test-model"));
    let mode = expected.iter().position(|arg| arg == "web_search=disabled").unwrap();
    // Native search turns cap heavy reasoning effort (`high` -> `low`) so they finish inside the search budget.
    expected.splice(mode..=mode, ["web_search=\"live\"", "-c", "model_reasoning_effort=\"low\""].map(String::from));
    assert_eq!(request["argv"], serde_json::json!(expected));
    assert!(request["input"].as_str().unwrap().ends_with("\nVenus"));
}

#[test]
fn the_prompt_travels_on_stdin_every_isolation_flag_is_present_and_it_runs_in_the_empty_workspace() {
    const AUTH: &[&str] = &["CODEX_API_KEY", "OPENAI_BASE_URL", "OPENAI_API_BASE", "OPENAI_ORG_ID", "OPENAI_PROJECT_ID"];
    if !in_synthetic_cli_parent(AUTH) { return; }
    let env = cli_env_presence_js(AUTH);
    let (p, dir) = fake(&format!("reply(JSON.stringify({{argv,input,env:{env},cwd:process.cwd(),entries:require('fs').readdirSync('.')}}));"));
    let _cleanup = Tmp(dir);
    let prompt = "line one \"quoted\" & | > echo hacked\nsecond line with 日本語";
    let reply = p.run(prompt, &AtomicBool::new(false), &limits()).unwrap();
    let seen: Value = serde_json::from_str(&reply.response).unwrap();
    assert_eq!(seen["input"], prompt, "the whole prompt is on stdin");
    let argv: Vec<String> = seen["argv"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect();
    let workspace = argv[argv.iter().position(|a| a == "-C").unwrap() + 1].clone();
    assert!(std::fs::canonicalize(&workspace).unwrap().ends_with("workspace"));
    assert_eq!(argv, expected_argv(&workspace, None), "the default model passes no -m");
    assert!(!seen["argv"].to_string().contains("hacked"), "no prompt text in the command line");
    assert_eq!(std::fs::canonicalize(seen["cwd"].as_str().unwrap()).unwrap(), std::fs::canonicalize(&workspace).unwrap(), "-C and the working directory are the same empty folder");
    assert_eq!(seen["entries"], serde_json::json!([]));
    assert_cli_env(&seen["env"], AUTH);
}

#[test]
fn a_chosen_model_is_what_the_cli_is_asked_for_and_the_original_provider_keeps_its_own() {
    let (p, dir) = fake("reply(JSON.stringify({argv}));");
    let chosen = p.with_model("o3").expect("codex can be rebuilt for a model");
    assert_eq!((chosen.name(), chosen.model()), ("openai", "o3".to_owned()));
    assert_eq!(p.model(), "default");
    let seen: Value = serde_json::from_str(&chosen.run("hola", &AtomicBool::new(false), &limits()).unwrap().response).unwrap();
    let argv: Vec<String> = seen["argv"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect();
    let workspace = argv[argv.iter().position(|a| a == "-C").unwrap() + 1].clone();
    assert_eq!(argv, expected_argv(&workspace, Some("o3")));
    assert!(p.with_model("--evil").is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn tool_use_in_the_stream_returns_the_fixed_error_and_never_the_answer() {
    let (p, dir) = fake("out({type:'item.started',item:{id:'i',type:'command_execution',command:'dir'}});reply('LEAKED ANSWER');");
    let e = p.run("hi", &AtomicBool::new(false), &limits()).unwrap_err();
    assert_eq!((e.code, e.message.as_str()), ("tool_use", TOOL_USE));
    assert!(!format!("{e:?}").contains("LEAKED"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn exit_code_zero_is_not_success_and_a_failing_exit_still_explains_itself() {
    let (p, dir) = fake("console.log('plain text, not jsonl');");
    assert_eq!(p.run("hi", &AtomicBool::new(false), &limits()).unwrap_err().code, "unsupported");
    std::fs::remove_dir_all(&dir).unwrap();
    let (p, dir) = fake("out({type:'turn.failed',error:{message:'rate limit 429'}});process.exitCode=1;");
    let e = p.run("hi", &AtomicBool::new(false), &limits()).unwrap_err();
    assert!(e.code == "provider" && e.message.contains("cuota"), "{e:?}");
    std::fs::remove_dir_all(&dir).unwrap();
    let (p, dir) = fake("process.stderr.write('C:/Users/alice/secret');process.exitCode=3;");
    assert_eq!(p.run("hi", &AtomicBool::new(false), &limits()).unwrap_err().message, "Codex terminó con un error");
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
    let (p, dir) = fake("reply('x');");
    let tiny = Limits { input_bytes: 10, ..limits() };
    assert_eq!(p.run("this prompt is longer than ten bytes", &AtomicBool::new(false), &tiny).unwrap_err().code, "oversize");
    assert!(!dir.join("workspace").exists(), "refused before touching the filesystem");
    std::fs::remove_dir_all(&dir).unwrap();
    let workspace = scratch("missing");
    let missing = OpenAiProvider::with(workspace.join("no-such-codex.exe").to_str().unwrap(), &[], &workspace.join("w"), "default");
    assert_eq!(missing.run("hi", &AtomicBool::new(false), &limits()).unwrap_err().message, "No se pudo iniciar Codex");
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
    touch(&format!("bin/{}", if cfg!(windows) { "codex.cmd" } else { "codex" }));
    tests_host::set(host());
    assert_eq!(p.readiness().unwrap_err(), NO_SESSION);
    touch("home/.codex/auth.json");
    assert_eq!(p.readiness(), Ok(()));
    tests_host::set(Host::default());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn every_feature_the_invocation_turns_off_is_one_codex_lists() {
    // `codex features list` (0.167.0) names these; a rename in a later version shows up here as a reviewed edit, not silently.
    let known = "shell_tool unified_exec apps browser_use browser_use_external browser_use_full_cdp_access computer_use image_generation in_app_browser multi_agent hooks plugins view_image skill_search tool_suggest";
    assert_eq!(DISABLED_FEATURES.join(" "), known);
}

// --- verifier follow-ups (D3, live) ---------------------------------------------------------------

#[test]
fn an_unknown_top_level_event_or_a_null_item_is_refused() {
    for event in [
        line(serde_json::json!({"type":"exec_command_begin","command":["type","secret.txt"]})),
        line(serde_json::json!({"type":"item.completed","item":null})),
        line(serde_json::json!({"type":"item.started"})),
        line(serde_json::json!({"type":"mcp_tool_call_begin"})),
        line(serde_json::json!({"no_type":true})),
    ] {
        let e = parse_stream(&stream(&[started(), event.clone(), message("LEAKED"), done()]), "default").unwrap_err();
        assert_eq!((e.code, e.message.as_str()), ("tool_use", TOOL_USE), "{event}");
    }
    let notice = line(serde_json::json!({"type":"error","message":"Reconnecting... 1/5"}));
    assert_eq!(parse_stream(&stream(&[started(), notice, message("ok"), done()]), "default").unwrap().response, "ok", "a reconnect notice is harmless");
}

/// Real `codex`, the user's own session, ONE turn. Run by hand: see docs/aether-providers.md.
#[test]
#[ignore = "real turn with the user's own session"]
fn codex_answers_a_synthetic_prompt_without_any_tool() {
    let host = Host::from_lookup(&|k| std::env::var_os(k));
    let provider = OpenAiProvider::detect_with(&host);
    let started = Instant::now();
    let reply = provider.run("Responde únicamente con la palabra LISTO.", &AtomicBool::new(false), &Limits::default()).expect("one tool-less turn");
    println!("model = {}, took {:?}, answer = {:?}", reply.model, started.elapsed(), reply.response);
    assert!(reply.response.contains("LISTO"), "{:?}", reply.response);
}

// --- reasoning effort (T3; S3, S4) -------------------------------------------------------------

fn argv_of(p: &dyn Provider) -> (Vec<String>, String) {
    let seen: Value = serde_json::from_str(&p.run("hola", &AtomicBool::new(false), &limits()).unwrap().response).unwrap();
    let argv: Vec<String> = seen["argv"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect();
    let workspace = argv[argv.iter().position(|a| a == "-C").unwrap() + 1].clone();
    (argv, workspace)
}

#[test]
fn a_chosen_effort_is_a_toml_string_in_one_c_argument_after_web_search_and_before_the_model() {
    let (p, dir) = fake("reply(JSON.stringify({argv}));");
    let chosen = p.with_model("gpt-6-sol").unwrap().with_effort("ULTRA").expect("gpt-6-sol accepts ultra");
    assert_eq!((chosen.name(), chosen.model(), chosen.effort()), ("openai", "gpt-6-sol".to_owned(), Some("ultra".to_owned())), "the table's spelling");
    let (argv, workspace) = argv_of(&*chosen);
    let mut expected = expected_argv(&workspace, Some("gpt-6-sol"));
    let at = expected.iter().position(|a| a == "web_search=disabled").unwrap() + 1;
    expected.insert(at, "model_reasoning_effort=\"ultra\"".into());
    expected.insert(at, "-c".into());
    assert_eq!(argv, expected);
    assert_eq!(p.effort(), None, "the original provider keeps none");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_default_model_takes_an_effort_too_and_without_one_the_command_line_is_unchanged() {
    let (p, dir) = fake("reply(JSON.stringify({argv}));");
    let chosen = p.with_effort("max").expect("the default Codex model accepts max");
    let (argv, workspace) = argv_of(&*chosen);
    let mut expected = expected_argv(&workspace, None);
    let at = expected.iter().position(|a| a == "web_search=disabled").unwrap() + 1;
    expected.splice(at..at, ["-c".to_owned(), "model_reasoning_effort=\"max\"".to_owned()]);
    assert_eq!(argv, expected, "still no -m");
    let (plain, workspace) = argv_of(&p);
    assert_eq!(plain, expected_argv(&workspace, None), "no effort chosen: byte-identical to before");
    assert!(!plain.iter().any(|a| a.contains("model_reasoning_effort")));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_effort_the_model_lacks_or_a_non_token_is_refused_and_a_model_change_keeps_only_a_valid_one() {
    let (p, dir) = fake("reply(JSON.stringify({argv}));");
    for bad in ["ultra", "", "--evil", "high\"", "none", " high"] {
        assert!(p.with_effort(bad).is_none(), "{bad:?}: the default Codex model has no ultra and no other spelling");
    }
    assert!(p.with_model("gpt-6-luna").unwrap().with_effort("ultra").is_none(), "gpt-6-luna has no ultra");
    assert!(p.with_model("o3").unwrap().with_effort("high").is_none(), "an unlisted model has no efforts");
    let sol = p.with_model("gpt-6-sol").unwrap().with_effort("ultra").unwrap();
    assert_eq!(sol.with_model("gpt-6-astra").unwrap().effort(), Some("ultra".to_owned()), "gpt-6-astra still accepts it");
    assert_eq!(sol.with_model("gpt-6-luna").unwrap().effort(), None, "gpt-6-luna does not: the effort is dropped, never passed");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(windows)]
#[test]
fn the_quoted_effort_value_survives_a_cmd_shim() {
    let dir = scratch("shim");
    let js = dir.join("fake.js");
    std::fs::write(&js, "let i='';process.stdin.on('data',d=>i+=d);process.stdin.on('end',()=>{const o=x=>console.log(JSON.stringify(x));o({type:'item.completed',item:{id:'i',type:'agent_message',text:JSON.stringify(process.argv.slice(2))}});o({type:'turn.completed',usage:{}});});").unwrap();
    let cmd = dir.join("codex.cmd");
    std::fs::write(&cmd, format!("@node \"{}\" %*\r\n", js.display())).unwrap();
    let p = OpenAiProvider::with(cmd.to_str().unwrap(), &[], &dir.join("w"), "gpt-6-sol").with_effort("high").unwrap();
    let seen: Vec<String> = serde_json::from_str(&p.run("hola", &AtomicBool::new(false), &limits()).unwrap().response).unwrap();
    let at = seen.iter().position(|a| a.starts_with("model_reasoning_effort")).unwrap();
    assert_eq!((seen[at - 1].as_str(), seen[at].as_str()), ("-c", "model_reasoning_effort=\"high\""), "the double quotes of the TOML string reach Codex");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_401_inside_a_path_or_an_id_is_not_a_missing_login() {
    for raw in ["boom C:/ws/codex-1a401b2c.json", "request_id req_0401abc failed", "4010 files"] {
        assert_eq!(provider_error(raw).message, "Codex informó un error", "{raw}");
    }
    for raw in ["HTTP 401", "error: 401", "status=401.", "Unauthorized"] {
        assert_eq!(provider_error(raw).message, "Codex no tiene la sesión iniciada", "{raw}");
    }
}

#[test]
fn a_429_inside_a_path_or_an_id_is_not_a_rate_limit() {
    for raw in ["boom C:/ws/codex-1a429b2c.json", "request_id req_0429abc failed", "4290 files"] {
        assert_eq!(provider_error(raw).message, "Codex informó un error", "{raw}");
    }
    for raw in ["HTTP 429 Too Many Requests", "error: 429", "(429)", "status=429."] {
        assert!(provider_error(raw).message.contains("límite"), "{raw}");
    }
}

/// docs/aether-images.md: each image is a file of the run, named by `--image=` and gone when it ends.
#[test]
fn images_go_as_files_of_the_run_that_are_removed_after_it() {
    let (p, dir) = fake("const fs=require('fs');const files=argv.filter(a=>a.startsWith('--image=')).map(a=>a.slice(8));reply(JSON.stringify({files,held:files.map(f=>fs.readFileSync(f,'utf8')),last:argv[argv.length-1],input}));");
    let _cleanup = Tmp(dir);
    let images = [ImageInput { media_type: "image/png", bytes: b"uno".to_vec() }, ImageInput { media_type: "image/webp", bytes: b"dos".to_vec() }];
    let reply = p.run_streaming_with_images("¿qué ves?", &images, &AtomicBool::new(false), &limits(), &mut |_| {}).unwrap();
    let seen: Value = serde_json::from_str(&reply.response).unwrap();
    assert_eq!((&seen["held"], &seen["last"], &seen["input"]), (&serde_json::json!(["uno", "dos"]), &serde_json::json!("-"), &serde_json::json!("¿qué ves?")));
    let files: Vec<PathBuf> = seen["files"].as_array().unwrap().iter().map(|f| PathBuf::from(f.as_str().unwrap())).collect();
    assert_eq!(files.iter().map(|f| f.extension().unwrap().to_str().unwrap()).collect::<Vec<_>>(), ["png", "webp"]);
    assert!(files.iter().all(|f| !f.exists()), "{files:?}");
}
