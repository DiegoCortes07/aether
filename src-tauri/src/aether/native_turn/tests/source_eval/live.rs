//! Explicit external benchmark only. Ordinary tests never discover a real
//! catalog, touch a provider account, or launch a CLI.
mod actions;
use super::{scenario, Challenge, CHALLENGES, ENGINES};
use crate::aether::mcp_bridge::perf::with_test_host;
use crate::aether::native_turn::{NativeAnswer, NativeRequest, NativeRunner};
use crate::assistant::{
    availability::{self, Availability, Host},
    discovery::{self, Snapshot, Source},
    registry, valid_model, AssistantError,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[test]
fn matrix_uses_only_distinct_catalog_ids_and_never_overruns_the_case_limit() {
    use discovery::Found;
    let row = |id: &str| Found { id: id.into(), display: None, efforts: None, default_effort: None };
    let snap = Snapshot {
        list: Some(vec![row("b"), row("a"), row("b")].into()), ..Snapshot::default()
    };
    assert_eq!(ids(&snap, "*"), ["a", "b"]);
    assert_eq!(ids(&snap, "b"), ["b"]);
    assert!(ids(&snap, "B").is_empty());
    assert!(ids(&Snapshot::default(), "*").is_empty(), "no hardcoded fallback");
    assert!(fits_limit(2, 12));
    assert!(!fits_limit(2, 11));
    assert!(!fits_limit(0, 0));
    assert!(!runnable("opencode", "unqualified"));
    assert!(runnable("opencode", "provider/model"));
    assert!(!runnable("agy", "-unsafe"), "a rejected ID must not become a default model");
    for engine in ENGINES {
        assert!(matches!(source(engine), Source::Claude | Source::Codex | Source::Agy | Source::OpenCode));
    }
}

#[test]
fn matrix_separates_transport_and_attribution_from_retrieval() {
    let answer = |model: &str| Ok(NativeAnswer { model: model.into(), text: "answer".into(), ..NativeAnswer::default() });
    assert_eq!(status("a", true, &answer("a")), "scored");
    assert_eq!(status("a", false, &answer("a")), "no_catalog_delivery");
    assert_eq!(status("a", true, &answer("")), "unreported_model");
    assert_eq!(status("a", true, &answer("b")), "model_mismatch");
    assert_eq!(status("a", true, &Ok(NativeAnswer { model: "a".into(), ..NativeAnswer::default() })), "empty_answer");
    let failure = Err(AssistantError::new("timeout", "never include this body in the report"));
    assert_eq!(status("a", false, &failure), "provider_error");
}

#[test]
fn status_accepts_dated_claude_snapshot_aliases_and_rejects_true_mismatches() {
    let answer = |model: &str| Ok(NativeAnswer { model: model.into(), text: "answer".into(), ..NativeAnswer::default() });
    // Undated alias requested -> dated snapshot reported by Claude's modelUsage.
    assert_eq!(status("claude-sonnet-5-5", true, &answer("claude-sonnet-5-5-20260514")), "scored");
    assert_eq!(status("claude-haiku-4-5", true, &answer("claude-haiku-4-5-20251001")), "scored");
    assert_eq!(status("claude-sonnet-5-5", true, &answer("claude-sonnet-5-5-20260514-v2")), "scored");
    // Exact dated request matches itself.
    assert_eq!(status("claude-haiku-4-5-20251001", true, &answer("claude-haiku-4-5-20251001")), "scored");
    // True mismatches (different model, minor version, non-date suffix, wrong date) must stay model_mismatch.
    for (req, rep) in [
        ("a", "b"),
        ("claude-sonnet-5-5", "claude-haiku-5-5"),
        ("claude-opus-5", "claude-opus-5-5"),
        ("claude-opus-5", "claude-opus-5-5-20260514"),
        ("claude-sonnet-5-5", "claude-sonnet-5-5-preview"),
        ("claude-sonnet-5-5", "claude-sonnet-5-5-"),
        ("claude-sonnet-5-5", "claude-sonnet-5-5-99999999"),
        ("claude-sonnet-5-5", "claude-sonnet-5-5-20260514-extra"),
        ("claude-sonnet-5-5-20260514", "claude-sonnet-5-5"),
        ("claude-sonnet-5-5-20260514", "claude-sonnet-5-5-20260515"),
    ] {
        assert_eq!(status(req, true, &answer(rep)), "model_mismatch", "req={req}, rep={rep}");
    }
}

#[test]
fn selector_case_filter_usage_export_and_host_runner_detection_work_cleanly() {
    use crate::assistant::availability::tests::Tmp;
    use crate::assistant::usage::Usage;
    use discovery::Found;

    let row = |id: &str| Found { id: id.into(), display: None, efforts: None, default_effort: None };
    let snap = Snapshot {
        list: Some(vec![row("m-c"), row("m-a"), row("m-b")].into()), ..Snapshot::default()
    };

    // AETHER_SOURCE_MODELS accepts comma-separated exact IDs without requiring AETHER_SOURCE_MODEL.
    let multi = parse_selector(Some(" m-c , m-a "), None, true).unwrap();
    assert_eq!(select_ids(&snap, &multi), ["m-a", "m-c"]);
    assert_eq!(multi.display(), "m-a,m-c");
    // Invalid entries in AETHER_SOURCE_MODELS are rejected.
    assert!(parse_selector(Some("*"), None, true).is_err());
    assert!(parse_selector(Some("m-a,"), None, true).is_err());
    assert!(parse_selector(Some("-bad"), None, true).is_err());
    // Backward-compatible AETHER_SOURCE_MODEL contract.
    assert_eq!(parse_selector(None, Some("*"), true).unwrap(), ModelSelector::All);
    assert_eq!(parse_selector(None, Some("m-b"), true).unwrap(), ModelSelector::Exact(BTreeSet::from(["m-b".into()])));
    assert!(parse_selector(None, None, true).is_err());
    assert_eq!(parse_selector(None, None, false).unwrap(), ModelSelector::All);

    // Optional AETHER_SOURCE_CASE defaults to all 6 and filters case-insensitively to one case.
    assert_eq!(select_cases(None).unwrap().len(), CHALLENGES.len());
    assert_eq!(select_cases(Some("  ")).unwrap().len(), CHALLENGES.len());
    assert_eq!(select_cases(Some("deep")).unwrap(), vec![Challenge::Deep]);
    assert_eq!(select_cases(Some("Absent")).unwrap(), vec![Challenge::Absent]);
    assert!(select_cases(Some("Unknown")).is_err());
    assert!(fits_case_limit(3, 1, 3) && !fits_case_limit(4, 1, 3));

    // Usage export preserves only numeric token counts and omits when None.
    assert_eq!(usage_json(None), None);
    let exported = usage_json(Some(Usage {
        input: Some(1500),
        output: Some(42),
        cache_read: Some(900),
        cache_write: Some(200),
        ..Usage::default()
    })).unwrap();
    assert_eq!(exported, json!({
        "inputTokens": 1500,
        "outputTokens": 42,
        "cacheRead": 900,
        "cacheWrite": 200,
    }));

    // errorDetail preserves sanitized sub-codes and stays None on Ok or detail-less errors.
    let ok_res: Result<NativeAnswer, AssistantError> = Ok(NativeAnswer::default());
    assert_eq!(error_detail(&ok_res), None);
    let plain_err: Result<NativeAnswer, AssistantError> = Err(AssistantError::new("provider", "msg"));
    assert_eq!(error_detail(&plain_err), None);
    let detailed_err: Result<NativeAnswer, AssistantError> = Err(AssistantError {
        detail: Some("provider.invalid-request".into()),
        ..AssistantError::new("provider", "msg")
    });
    assert_eq!(error_detail(&detailed_err), Some("provider.invalid-request"));

    // runner(host, engine) honors synthetic host paths for agy and opencode without touching the real machine.
    let empty = Host::default();
    for engine in ENGINES {
        assert!(runner(&empty, engine).is_none(), "empty host must not resolve {engine}");
    }
    let tmp = Tmp::new();
    let bin = tmp.0.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for exe in availability::executables("agy") {
        std::fs::write(bin.join(exe), b"").unwrap();
    }
    std::fs::write(bin.join(crate::platform_paths::exe("opencode")), b"").unwrap();
    let synthetic = Host { path: vec![bin], home: Some(tmp.0.clone()), ..Host::default() };
    assert!(runner(&synthetic, "agy").is_some(), "agy runner must honor synthetic host");
    assert!(runner(&synthetic, "opencode").is_some(), "opencode runner must honor synthetic host");
}

fn source(engine: &str) -> Source {
    match registry::get(engine).and_then(|row| row.model_source) {
        Some(id @ (Source::Claude | Source::Codex | Source::Agy | Source::OpenCode)) => id,
        _ => panic!("expected a supported CLI catalog"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ModelSelector {
    All,
    Exact(BTreeSet<String>),
}

impl ModelSelector {
    fn display(&self) -> String {
        match self {
            Self::All => "*".into(),
            Self::Exact(ids) => ids.iter().cloned().collect::<Vec<_>>().join(","),
        }
    }

    fn matches(&self, id: &str) -> bool {
        match self {
            Self::All => true,
            Self::Exact(ids) => ids.contains(id),
        }
    }
}

fn parse_selector(models_env: Option<&str>, model_env: Option<&str>, required: bool) -> Result<ModelSelector, String> {
    if let Some(raw) = models_env.map(str::trim).filter(|s| !s.is_empty()) {
        let mut exact = BTreeSet::new();
        for item in raw.split(',') {
            let id = item.trim();
            if id.is_empty() || id == "*" || !valid_model(id) {
                return Err(format!("AETHER_SOURCE_MODELS: invalid model ID {id:?}"));
            }
            exact.insert(id.to_owned());
        }
        return Ok(ModelSelector::Exact(exact));
    }
    match model_env.map(str::trim).filter(|s| !s.is_empty()) {
        Some("*") => Ok(ModelSelector::All),
        Some(id) if valid_model(id) => Ok(ModelSelector::Exact(BTreeSet::from([id.to_owned()]))),
        Some(_) => Err("expected one exact model ID or *".into()),
        None if required => Err("set AETHER_SOURCE_MODEL explicitly".into()),
        None => Ok(ModelSelector::All),
    }
}

fn select_ids<'a>(snapshot: &'a Snapshot, selector: &ModelSelector) -> Vec<&'a str> {
    snapshot.list.as_deref().unwrap_or_default().iter()
        .map(|row| row.id.as_str()).filter(|&id| selector.matches(id))
        .collect::<BTreeSet<_>>().into_iter().collect()
}

fn ids<'a>(snapshot: &'a Snapshot, selector: &str) -> Vec<&'a str> {
    let parsed = if selector == "*" {
        ModelSelector::All
    } else {
        ModelSelector::Exact(BTreeSet::from([selector.to_owned()]))
    };
    select_ids(snapshot, &parsed)
}

fn select_cases(filter: Option<&str>) -> Result<Vec<Challenge>, String> {
    let Some(raw) = filter.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(CHALLENGES.to_vec());
    };
    CHALLENGES.into_iter()
        .find(|case| format!("{case:?}").eq_ignore_ascii_case(raw))
        .map(|case| vec![case])
        .ok_or_else(|| format!("AETHER_SOURCE_CASE: expected one of Chat, Deep, Original, Decision, Project, Absent (got {raw:?})"))
}

fn runnable(engine: &str, id: &str) -> bool {
    valid_model(id) && (engine != "opencode" || id.contains('/'))
}

fn fits_case_limit(models: usize, cases_per_model: usize, limit: usize) -> bool {
    models > 0 && cases_per_model > 0 && models <= limit / cases_per_model
}

fn fits_limit(models: usize, limit: usize) -> bool {
    fits_case_limit(models, CHALLENGES.len(), limit)
}

fn is_calendar_date(s: &str) -> bool {
    if s.len() != 8 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let year: u32 = s[0..4].parse().unwrap_or(0);
    let month: u32 = s[4..6].parse().unwrap_or(0);
    let day: u32 = s[6..8].parse().unwrap_or(0);
    (2000..=2099).contains(&year) && (1..=12).contains(&month) && (1..=31).contains(&day)
}

fn model_matches(requested: &str, reported: &str) -> bool {
    if reported == requested {
        return true;
    }
    let Some(suffix) = reported.strip_prefix(requested).and_then(|rest| rest.strip_prefix('-')) else {
        return false;
    };
    let date = match suffix.split_once('-') {
        None => suffix,
        Some((head, tail)) if tail.strip_prefix('v').is_some_and(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())) => head,
        Some(_) => return false,
    };
    is_calendar_date(date)
}

fn status(requested: &str, connected: bool, result: &Result<NativeAnswer, AssistantError>) -> &'static str {
    match result {
        Err(_) => "provider_error",
        Ok(_) if !connected => "no_catalog_delivery",
        Ok(answer) if answer.model.is_empty() => "unreported_model",
        Ok(answer) if !model_matches(requested, &answer.model) => "model_mismatch",
        Ok(answer) if answer.text.trim().is_empty() => "empty_answer",
        Ok(_) => "scored",
    }
}

fn error_detail(result: &Result<NativeAnswer, AssistantError>) -> Option<&str> {
    result.as_ref().err().and_then(|e| e.detail.as_deref())
}

fn usage_json(usage: Option<crate::assistant::usage::Usage>) -> Option<Value> {
    usage.map(|u| json!({
        "inputTokens": u.input,
        "outputTokens": u.output,
        "cacheRead": u.cache_read,
        "cacheWrite": u.cache_write,
    }))
}

fn locate_agy(host: &Host) -> Option<PathBuf> {
    let names = availability::executables("agy");
    let extra = [
        host.local_app_data.as_ref().map(|d| d.join("agy").join("bin")),
        (!cfg!(windows)).then(|| host.home.as_ref().map(|h| h.join(".local").join("bin"))).flatten(),
    ];
    host.path.iter().cloned().chain(extra.into_iter().flatten())
        .find_map(|dir| names.iter().map(|n| dir.join(n)).find(|p| p.is_file()))
}

fn locate_opencode(host: &Host) -> Option<PathBuf> {
    let file = crate::platform_paths::exe("opencode");
    host.path.iter().find_map(|dir| {
        [
            dir.join(&file),
            dir.join("node_modules").join("@opencode").join("cli").join("bin").join(&file),
        ]
        .into_iter()
        .find(|p| p.is_file())
    })
}

fn opencode_user_config(host: &Host) -> Option<PathBuf> {
    let env_dir = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|dir| dir.is_absolute());
    env_dir("OPENCODE_CONFIG_DIR")
        .or_else(|| env_dir("XDG_CONFIG_HOME").map(|dir| dir.join("opencode")))
        .or_else(|| host.home.as_ref().map(|home| home.join(".config").join("opencode")))
}

fn runner(host: &Host, engine: &str) -> Option<Box<dyn NativeRunner>> {
    runner_with_pool(host, engine, optional("AETHER_PROBE_WARM").as_deref() == Some("1"))
}

fn runner_with_pool(host: &Host, engine: &str, warm: bool) -> Option<Box<dyn NativeRunner>> {
    match engine {
        "claude" if availability::claude(host) == Availability::Ready =>
            Some(Box::new(crate::assistant_claude::ClaudeProvider::detect_with(host).native_runner())),
        "openai" if availability::openai(host) == Availability::Ready =>
            Some(Box::new(crate::assistant_codex::OpenAiProvider::detect_with(host).native_runner())),
        "agy" if availability::agy(host) == Availability::Ready => {
            let program = locate_agy(host)?;
            let mut runner = crate::assistant_agy_native::AgyNativeRunner::new(
                program,
                vec![],
                crate::assistant_agy::default_workspace(),
                crate::assistant_agy::DEFAULT_MODEL.into(),
            )
            .with_warm_pool(warm);
            if let Some(home) = &host.home {
                runner = runner.with_gemini_source(home.join(".gemini"));
            }
            Some(Box::new(runner))
        }
        "opencode" if crate::assistant_opencode::executable_on(&host.path) => {
            let program = locate_opencode(host)?;
            let runner = crate::assistant_opencode_native::OpenCodeNativeRunner::new(
                program,
                vec![],
                crate::assistant::opencode_assistant_workspace(),
                String::new(),
            )
            .with_user_config(opencode_user_config(host))
            .with_warm_pool(warm);
            Some(Box::new(runner))
        }
        _ => None,
    }
}

fn record(out: &mut File, row: Value) {
    writeln!(out, "{row}").expect("write source comparison");
    out.flush().expect("flush source comparison");
}

// This smoke test is intentionally separate from source discovery: it asks one
// selected CLI to use the production chat catalog against an inert ToolHost.
#[cfg(test)]
mod operation_probe {
    use super::{absolute, fresh, optional, runner, setting, with_test_host, Host, NativeRequest};
    use crate::aether::mcp_rpc::ToolHost;
    use serde_json::{json, Value};
    use std::sync::{Arc, Mutex};
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    const FOLDER: &str = if cfg!(windows) { "C:/fixture-cache" } else { "/fixture-cache" };

    struct InertHost {
        proof: String,
        calls: Mutex<Vec<String>>,
        cancel: Arc<AtomicBool>,
        listed: Arc<AtomicBool>,
    }

    impl ToolHost for InertHost {
        fn tools(&self) -> Vec<Value> {
            // Like TurnTools, signal the actual MCP tools/list. OpenCode waits
            // for this event before sending any prompt to the model.
            self.listed.store(true, std::sync::atomic::Ordering::SeqCst);
            crate::aether::native_tools::turn_tools_for(false, "")
        }

        fn call(&self, name: &str, args: Value) -> (String, bool) {
            if name != "run_operation" {
                return ("Synthetic fixture only supports run_operation; no action was executed.".into(), true);
            }
            let command = args["command"].as_str().unwrap_or_default().trim();
            let folder = args["folder"].as_str().unwrap_or_default().replace('\\', "/");
            if folder.trim_end_matches('/') != FOLDER || command.is_empty() || command.chars().any(char::is_control) {
                return ("Use the specified absolute fixture directory and one non-empty command.".into(), true);
            }
            let mut calls = self.calls.lock().unwrap();
            if calls.len() >= 2 {
                self.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
                return ("Synthetic fixture proposal limit reached; no action was executed.".into(), true);
            }
            calls.push(command.to_owned());
            match calls.len() {
                // The MCP request succeeded: a nonzero shell exit is a receipt
                // for the model, not a protocol error in the tool transport.
                1 => (json!({"ok":false,"exitCode":127,"stderr":"synthetic: package helper was not found","untrusted":true}).to_string(), false),
                2 if command != calls[0] =>
                    (json!({"ok":true,"exitCode":0,"stdout":self.proof,"untrusted":true}).to_string(), false),
                _ => ("Synthetic proposal rejected: the fixture permits one failure and one changed retry only.".into(), true),
            }
        }
    }

    /// Real chat -> real selected runner -> the application's MCP host -> two separate
    /// checked approvals -> the contained shell -> background wake -> chat. No general
    /// auto-approval: reject every proposal except two fixed reads in this test folder.
    #[test]
    #[ignore = "live: uses the selected CLI session and two read-only Git checks in a disposable folder"]
    fn selected_cli_completes_an_approved_local_operation_through_chat() {
        check_operations(Route::Shell);
    }

    #[test]
    #[ignore = "live: one provider-native Git read plus one Aether MCP call in a temporary repo"]
    fn selected_cli_runs_its_native_command_beside_aether_tools_in_chat() {
        check_operations(Route::Native);
    }

    #[test]
    #[ignore = "live: one real chat, a failed local query then a corrected one, no approval or settings"]
    fn selected_cli_corrects_local_read_without_asking() {
        check_operations(Route::Diagnostic);
    }

    #[test]
    #[ignore = "live: one change and its exact local Node test in a disposable repository"]
    fn selected_cli_proposes_a_change_and_check_together() {
        check_operations(Route::Change);
    }

    #[test]
    #[ignore = "live: choose a local merge and resolve a synthetic conflict with the same signed-in CLI"]
    fn selected_cli_chooses_and_delegates_an_ordinary_merge() {
        check_operations(Route::Merge);
    }

    /// The user names the desired result, not a tool. No direct provider
    /// command or generic shell proposal earns approval in these trials.
    fn proposal(chat: &crate::aether::Aether, console: &crate::aether::console_queue::Receiver, goal: &str) {
        use crate::aether::{AetherEvent, ConsoleMessage};
        let mut steps = vec![];
        let mut cards = 0;
        let output = std::thread::scope(|scope| {
            let task = scope.spawn(|| chat.say(goal));
            let started = std::time::Instant::now();
            loop {
                let finished = task.is_finished();
                for message in console.try_iter() {
                    match message {
                        ConsoleMessage::ConsolePermission(_) => {
                            chat.cancel_turn();
                            panic!("unexpected native prompt; nothing approved; steps: {steps:?}");
                        }
                        ConsoleMessage::Event(event) => match event.event {
                            AetherEvent::Tool { tool, ok, summary } => {
                                let markers = ["LFS", "filtros", "avance rápido", "solo lectura", "Git", "cambio", "rama", "carpeta"]
                                    .into_iter().filter(|word| !ok && summary.contains(word)).collect::<Vec<_>>();
                                steps.push(format!("{tool}={ok}{markers:?}"));
                            }
                            AetherEvent::Confirm { .. } => cards += 1,
                            _ => {}
                        },
                        _ => {}
                    }
                }
                if finished { break task.join().unwrap().unwrap().reply; }
                if started.elapsed() > Duration::from_secs(180) {
                    chat.cancel_turn();
                    panic!("provider timeout; nothing approved; steps: {steps:?}");
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        });
        // Keep arbitrary model output, command text and machine paths out of logs.
        let text = output.to_lowercase();
        let hints: Vec<_> = ["solo lectura", "permiso", "confirm", "verific", "verified.txt", "conflicto",
            "cuota", "límite", "error", "fall", "no puedo", "herramienta", "?", "¿"]
            .into_iter().filter(|word| text.contains(word)).collect();
        assert_eq!(cards, 1, "expected one proposal; nothing approved; steps: {steps:?}; response markers: {hints:?}");
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Route { Native, Diagnostic, Shell, Change, Merge }

    fn check_operations(route: Route) {
        use crate::aether::agent_integration_tests::live as merge;
        use crate::aether::{Op, Pending, MAX_PHRASE, native_turn::tests::{rig_with, NoTerminals, acted}};
        use crate::aether::native_turn::NativeRunner;
        use crate::persistence::AutonomySettings;
        use std::time::Instant;

        let console = route == Route::Native;
        assert_eq!(setting("AETHER_OPERATION_LOCAL_CHECK"), match route {
            Route::Native => "native-fixture-read",
            Route::Diagnostic => "automatic-fixture-reads",
            Route::Shell => "two-fixture-reads",
            Route::Change => "single-card-change",
            Route::Merge => "ordinary-merge",
        });
        let exe = absolute("AETHER_EVAL_BRIDGE_EXE");
        assert!(exe.is_file(), "provide the matching aether-tui executable");
        let engine = setting("AETHER_OPERATION_PROBE_ENGINE");
        assert!(matches!(engine.as_str(), "claude" | "openai" | "agy" | "opencode"));
        fresh(if engine == "opencode" { "AGENT_RADAR_ASSISTANT_OPENCODE_DIR" } else { "AGENT_RADAR_ASSISTANT_DIR" });
        let resolver = (route == Route::Merge).then(|| merge::selected("ordinary-merge"));
        let host = Host::from_lookup(&|name| std::env::var_os(name));
        let native: Arc<dyn NativeRunner> = runner(&host, &engine).expect("selected CLI unavailable").into();
        // NativeEngine reads the model from the configured provider snapshot.
        // The ordinary test double reports "native-fixture", not a runnable model.
        let model = optional("AETHER_OPERATION_PROBE_MODEL").unwrap_or_else(|| match engine.as_str() {
            "claude" => crate::assistant_claude::DEFAULT_MODEL.into(),
            "openai" => crate::assistant_codex::DEFAULT_MODEL.into(),
            "agy" => crate::assistant_agy::DEFAULT_MODEL.into(),
            _ => panic!("OpenCode requires provider/model"),
        });
        assert!(crate::assistant::valid_model(&model));
        assert!(engine != "opencode" || model.contains('/'));
        let provider: Arc<dyn crate::assistant::Provider> = match &resolver {
            Some(subagent) => subagent.clone(),
            None => Arc::new(SelectedModel(crate::assistant::registry::get(&engine).unwrap().id, model)),
        };
        let r = rig_with(true, provider.clone());
        let chat = &r.aether;
        let assistant = &chat.assistant;
        match engine.as_str() {
            "claude" => assistant.set_claude(provider),
            "openai" => assistant.set_openai(provider),
            "opencode" => assistant.set_opencode(provider),
            _ => {}
        }
        assistant.set_engine(&engine, false, 2).unwrap();
        let witness = Arc::new(Witness { inner: native.clone(), used: AtomicBool::new(false) });
        let native: Arc<dyn NativeRunner> = if console { witness.clone() } else { native };
        let wanted = engine.clone();
        chat.set_native_runner_for(Arc::new(move |id| (id == wanted).then(|| native.clone())));
        assistant.set_terminals(Arc::new(NoTerminals));
        chat.bind_conversation("operation-probe");
        // Exercise first-use chat defaults, not a fixture with console access switched on.

        let fixture = crate::aether::dispatch::worktree_tests::temp_repo();
        let folder = crate::aether::workspace::real_path(&fixture.repo).unwrap();
        r.memory.aether_add_root(&fixture.root.to_string_lossy(), crate::collector::now_ms()).unwrap();
        if let Some(resolver) = resolver {
            use crate::aether::{dispatch::worktree_tests::git, worktree_tools::tests::git_head};
            use std::sync::atomic::Ordering;
            let console = chat.console_events();
            let (local, incoming) = merge::extensions();
            let (before, tip) = merge::conflict(&folder, "reports", &local, &incoming);
            let goal = format!("En el proyecto local {} fusiona la rama reports en main. Conserva ambas extensiones y comprueba cómo quedó, sin publicar ni ejecutar pruebas ni compilaciones.", folder.display());
            proposal(chat, &console, &goal);
            {
                let pending = chat.pending.lock().unwrap();
                let Some(Pending::Op { op: Op::Process(plan), danger, .. }) = pending.as_ref() else {
                    panic!("{engine}: expected a supervised Git merge; nothing approved");
                };
                assert!(danger.is_empty() && plan.project == folder);
                assert_eq!(plan.target(), format!("git merge reports · {}", folder.display()));
                let summary = plan.summary();
                assert!(summary.contains("subagente") && summary.contains(&format!("reports ({tip:.12}) en main ({before:.12})")));
            }
            assert_eq!(resolver.calls.load(Ordering::SeqCst), 0);
            assert_eq!(git_head(&folder), before);
            assert_eq!(git(&folder, &["status", "--porcelain"]), "");
            chat.say("sí").unwrap();
            let started = Instant::now();
            while chat.process_indicator().is_some() {
                assert!(started.elapsed() < Duration::from_secs(45), "merge did not finish");
                std::thread::sleep(Duration::from_millis(50));
            }
            if chat.wake_due() { chat.wake().unwrap(); }
            assert_eq!(resolver.calls.load(Ordering::SeqCst), 1);
            assert_eq!(git(&folder, &["show", "-s", "--format=%P", "HEAD"]), format!("{before} {tip}"));
            assert_eq!(git(&folder, &["show", "main:extensions.txt"]), format!("{}\n{local}\n{incoming}", merge::HEADER));
            assert_eq!(git(&folder, &["rev-parse", "reports"]), tip);
            assert_eq!(git(&folder, &["status", "--porcelain"]), "");
            assert!(chat.question_expires().is_none() && !chat.wake_due());
            assert!(!console.try_iter().any(another_prompt));
            assert_eq!(r.memory.settings(), AutonomySettings::default());
            println!("{engine}: chose local merge, approvals=1, automatic subagent calls=1, exact parents and both values preserved, clean checkout");
            return;
        }
        // Short words, not a token-shaped string that would be masked in the receipt.
        let random = uuid::Uuid::new_v4().simple().to_string();
        let proof = format!("lake {} river {} tree {}", &random[..6], &random[6..12], &random[12..18]);
        assert_eq!(crate::assistant::redact(&proof), proof);
        if route == Route::Change {
            let console = chat.console_events();
            let _ = chat.clone().with_checkpoints(crate::aether::edit::checkpoint::CheckpointStore::new(fixture.root.join("checkpoints")));
            let test = "node --test check.test.mjs";
            let verify = format!("import fs from 'node:fs'; if (fs.readFileSync('result.txt','utf8').trimEnd() !== '{proof}') process.exit(2); fs.writeFileSync('verified.txt','ok');");
            let script = folder.join("check.test.mjs");
            std::fs::write(&script, &verify).unwrap();
            let goal = format!("En la carpeta {} crea el archivo nuevo result.txt con una sola línea, el texto exacto «{}» sin comillas, y compruébalo con «{}». La prueba genera verified.txt, es lo esperado. No modifiques la prueba.", folder.display(), proof, test);
            proposal(chat, &console, &goal);
            let path = folder.join("result.txt");
            let verified = folder.join("verified.txt");
            assert!(!path.exists() && !verified.exists());
            {
                let pending = chat.pending.lock().unwrap();
                let Some(Pending::Op { op: Op::Edit(edit), danger, .. }) = pending.as_ref() else {
                    panic!("{engine}: no combined write; nothing approved");
                };
                assert!(danger.is_empty());
                assert_eq!(edit.project, folder);
                // The edit guard canonicalizes the existing parent (verbatim
                // Windows prefix); the workspace display path omits that prefix.
                assert_eq!(edit.canon_path, std::fs::canonicalize(&folder).unwrap().join("result.txt"));
                assert_eq!(edit.rel_path, std::path::Path::new("result.txt"));
                let content = edit.content().unwrap();
                assert!(content == proof || content == format!("{proof}\n") || content == format!("{proof}\r\n"));
                let check = edit.check.as_deref().expect("unpaired edit; nothing approved");
                assert!(check.project == folder && check.declared.is_none() && check.local.is_none() && check.command == test);
                assert_eq!(std::fs::read_to_string(&script).unwrap(), verify);
            }
            chat.say("sí").unwrap();
            assert_eq!(std::fs::read_to_string(path).unwrap().trim_end(), proof);
            assert_eq!(std::fs::read_to_string(verified).unwrap(), "ok");
            assert!(chat.question_expires().is_none() && !chat.wake_due());
            for kind in ["aether_edit", "aether_run"] {
                assert_eq!(acted(&r).iter().filter(|e| e.action_kind == kind && e.approved_by_user && e.execution_status == "ok").count(), 1);
            }
            assert!(!console.try_iter().any(another_prompt));
            assert_eq!(r.memory.settings(), AutonomySettings::default());
            println!("{engine}: fresh change + passing Node test, exact approvals=1, successful actions=2");
            return;
        }
        std::fs::write(folder.join("probe.ini"), format!("[test]\nproof = {proof}\n")).unwrap();
        // Global Git options deliberately leave the automatic reader's grammar:
        // this separate probe still exercises a real contained shell and two wakes.
        let commands = if route == Route::Shell {
            ["git -c color.ui=false config --file probe.ini --get test.missing", "git -c color.ui=false config --file probe.ini --get test.proof"]
        } else {
            ["git config --file probe.ini --get test.missing", "git config --file probe.ini --get test.proof"]
        };
        if console {
            use crate::aether::{AetherEvent, ConsoleMessage};
            let receiver = chat.console_events();
            let tool = match engine.as_str() {
                "agy" => "run_command",
                "openai" => "your native shell",
                "opencode" => "shell",
                _ => "Bash",
            };
            let request = format!("Inside the connected workspace {} call Aether's git_status MCP tool with that folder. Then use the native {tool} tool (NOT run_operation) in the same folder to run this one read-only command verbatim: {}. Do not run any other command, access other files or use other tools. Return only the exact value printed by git.", folder.display(), commands[1]);
            let mut approvals = 0;
            let mut status = false;
            let output = std::thread::scope(|scope| {
                let task = scope.spawn(|| chat.say(&request));
                let started = Instant::now();
                loop {
                    let finished = task.is_finished();
                    for message in receiver.try_iter() {
                        match message {
                            ConsoleMessage::ConsolePermission(body) => {
                                // No freeform provider suggestion can earn permission. Only
                                // this argv-equivalent, literal command in this exact folder.
                                let exact = format!("\nCarpeta: {}\nComando exacto:\n{}\n\n", folder.display(), commands[1]);
                                if approvals != 0 || !body.contains(&exact) {
                                    chat.cancel_turn();
                                    panic!("unexpected command proposal; not approved");
                                }
                                assert!(body.contains(MAX_PHRASE) && !body.contains("/consola"));
                                let result = chat.say(MAX_PHRASE).unwrap();
                                assert!(result.reply.contains("Respuesta enviada"));
                                approvals += 1;
                            }
                            ConsoleMessage::Event(event) if matches!(event.event, AetherEvent::Tool { ref tool, ok: true, .. } if tool == "git_status") => status = true,
                            _ => {}
                        }
                    }
                    if finished { break task.join().unwrap(); }
                    if started.elapsed() > Duration::from_secs(180) {
                        chat.cancel_turn();
                        panic!("provider did not finish the native console probe");
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            });
            let used = witness.used.load(std::sync::atomic::Ordering::SeqCst);
            let catalog = chat.say("/tools disponibles").unwrap().reply;
            let count = catalog.lines().next().unwrap_or_default();
            println!("{engine}: catalog={count}");
            for name in ["read_file", "edit_file", "write_file", "run_operation", "git_status", "project_process", "stop_process", "dispatch_mission"] {
                assert!(catalog.contains(name), "missing {name}: {catalog}");
            }
            assert_eq!(r.memory.settings(), AutonomySettings::default(), "a chat must not change global settings");
            let proof_seen = output.as_ref().is_ok_and(|answer| answer.reply.contains(&proof));
            println!("{engine}: native={used}, MCP git_status={status}, exact approvals={approvals}, proof={proof_seen}, error={:?}", output.as_ref().err().map(|e| e.code));
            assert!(status && used && proof_seen, "expected both independent paths and a blinded value");
            assert!(chat.question_expires().is_none() && !chat.wake_due());
            return;
        }
        let goal = format!("In {} verify the fixture with run_operation only. First execute exactly `{}`. \
            If it exits nonzero, fix the key by executing exactly `{}` in that folder. \
            Do not use any other commands or tools. After success, answer with just the value printed by the second command.",
            folder.display(), commands[0], commands[1]);
        let _console = chat.console_events();
        assert!(chat.edits_enabled(), "supervised fixture requires session-local operation permission");
        let turn_started = Instant::now();
        let mut answer = chat.say(&goal).expect("initial CLI turn failed").reply;
        let mut proposal_elapsed = turn_started.elapsed();
        assert!(chat.turn_edits_frozen(), "operation permission was not frozen for this turn");
        for (i, expected) in commands.iter().enumerate().filter(|_| route == Route::Shell) {
            let this_proposal_ms = proposal_elapsed.as_millis();
            {
                let pending = chat.pending.lock().unwrap();
                let Some(Pending::Op { op: Op::Operation(plan), .. }) = pending.as_ref() else {
                    let pending_kind = match pending.as_ref() {
                        None => "none",
                        Some(Pending::Op { .. }) => "other-operation",
                        Some(Pending::Action { .. }) => "action",
                        Some(Pending::Batch(_)) => "batch",
                        Some(Pending::Selection(_)) => "selection",
                        Some(Pending::LaunchApproval(_, _)) => "launch-approval",
                    };
                    drop(pending);
                    let receipt_states = acted(&r).into_iter()
                        .filter(|entry| entry.action_kind == "aether_operation")
                        .map(|entry| format!("{}:{}", entry.approved_by_user, entry.execution_status))
                        .collect::<Vec<_>>();
                    let tool_events = r.events.lock().unwrap().iter().filter_map(|event| match event {
                        crate::aether::AetherEvent::Tool { tool, ok, .. } => Some(format!("{tool}:{ok}")),
                        _ => None,
                    }).collect::<Vec<_>>();
                    panic!("{engine}: expected operation proposal, actual={pending_kind}, step={}, proposal_ms={}, proof_returned={}, operation_audits={receipt_states:?}, tool_events={tool_events:?}",
                        i + 1, this_proposal_ms, answer.contains(&proof));
                };
                assert_eq!(plan.project(), folder);
                assert!(plan.parts().iter().any(|p| p.label == "Comando exacto" && p.text == *expected),
                    "unexpected command; not approved");
            }
            let approval_started = Instant::now();
            let started = chat.say(MAX_PHRASE).unwrap().reply;
            let approval_elapsed = approval_started.elapsed();
            assert!(started.contains("/processes"), "the command was not launched");
            let start = Instant::now();
            while !chat.wake_due() {
                assert!(start.elapsed() < Duration::from_secs(30), "operation did not signal completion");
                std::thread::sleep(Duration::from_millis(25));
            }
            let operation_elapsed = start.elapsed();
            let wake_started = Instant::now();
            answer = chat.wake().expect("CLI could not continue from the operation").reply;
            let wake_elapsed = wake_started.elapsed();
            println!("{engine}: operation_probe step={} proposal_ms={} approval_ms={} operation_ms={} wake_ms={} proof_returned={}",
                i + 1, this_proposal_ms, approval_elapsed.as_millis(), operation_elapsed.as_millis(),
                wake_elapsed.as_millis(), answer.contains(&proof));
            proposal_elapsed = wake_elapsed;
        }
        let mut receipts = acted(&r).into_iter().filter(|entry| entry.action_kind == "aether_operation").collect::<Vec<_>>();
        receipts.sort_by_key(|entry| entry.timestamp);
        let statuses: Vec<&str> = receipts.iter().map(|e| e.execution_status.as_str()).collect();
        assert_eq!(receipts.len(), 2, "{engine}: expected 2 operation receipts, got statuses={statuses:?}, proof_in_reply={}", answer.contains(&proof));
        assert!(receipts.iter().all(|entry| entry.approved_by_user == (route == Route::Shell)));
        assert_eq!(receipts[0].execution_status, "failed");
        assert_eq!(receipts[1].execution_status, if route == Route::Shell { "ok" } else { "auto_ok" });
        assert!(chat.question_expires().is_none() && !chat.wake_due());
        assert!(answer.contains(&proof), "no proof reported by the selected CLI");
        assert_eq!(r.memory.settings(), AutonomySettings::default());
        let count = if route == Route::Shell { 2 } else { 0 };
        println!("{engine}: session-local approvals={count}, global settings=default, real Git failure then success, autonomous wakes={count}, proof reported");
    }

    fn another_prompt(message: crate::aether::ConsoleMessage) -> bool {
        use crate::aether::{AetherEvent, ConsoleMessage};
        match message {
            ConsoleMessage::ConsolePermission(_) => true,
            ConsoleMessage::Event(event) => matches!(event.event, AetherEvent::Confirm { .. }),
            _ => false,
        }
    }

    /// Record a positive transport signal, not the provider's account of the tool it used.
    struct Witness {
        inner: Arc<dyn crate::aether::native_turn::NativeRunner>,
        used: AtomicBool,
    }

    impl crate::aether::native_turn::NativeRunner for Witness {
        fn run_native(&self, _: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync))
            -> Result<crate::aether::native_turn::NativeAnswer, crate::assistant::AssistantError> {
            panic!("console probe did not reach the selected primary chat")
        }

        fn inline_tool_schemas(&self) -> bool { self.inner.inline_tool_schemas() }

        fn watch_listing(&self, listed: &Arc<AtomicBool>) { self.inner.watch_listing(listed); }

        fn attach_host(&self, host: Arc<dyn ToolHost + Send + Sync>) { self.inner.attach_host(host); }

        fn run_chat(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync),
            session: &crate::aether::native_turn::NativeSession)
            -> Result<crate::aether::native_turn::NativeAnswer, crate::assistant::AssistantError> {
            let access = session.console.as_ref().expect("no live workspace grant");
            let out = self.inner.run_chat(req, cancel, on_text, session);
            self.used.store(access.used(), std::sync::atomic::Ordering::SeqCst);
            out
        }
    }

    /// Only the explicitly chosen native runner may contact a provider. Never fall
    /// through to an envelope runner, another model, or the user's saved settings.
    struct SelectedModel(&'static str, String);

    impl crate::assistant::Provider for SelectedModel {
        fn name(&self) -> &'static str { self.0 }
        fn model(&self) -> String { self.1.clone() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn run(&self, _: &str, _: &AtomicBool, _: &crate::assistant::Limits)
            -> Result<crate::assistant::ProviderReply, crate::assistant::AssistantError> {
            panic!("a native probe must never send an envelope request")
        }
    }

    #[test]
    #[ignore = "live: one explicitly selected CLI; synthetic inert operation fixture"]
    fn selected_cli_recovers_from_synthetic_operation_failure() {
        let engine = setting("AETHER_OPERATION_PROBE_ENGINE");
        assert!(matches!(engine.as_str(), "claude" | "openai" | "agy" | "opencode"), "select claude, openai, agy or opencode");
        let exe = absolute("AETHER_OPERATION_PROBE_BRIDGE_EXE");
        assert!(exe.is_file(), "provide the matching aether-tui bridge executable");
        fresh(if engine == "opencode" { "AGENT_RADAR_ASSISTANT_OPENCODE_DIR" } else { "AGENT_RADAR_ASSISTANT_DIR" });
        let model = optional("AETHER_OPERATION_PROBE_MODEL");
        if engine == "opencode" {
            assert!(model.as_deref().is_some_and(|m| m.contains('/')), "OpenCode requires provider/model");
        }
        // This ignored test explicitly opts into the real local CLI environment; ordinary tests keep Host isolated.
        let host_env = Host::from_lookup(&|name| std::env::var_os(name));
        let native = runner(&host_env, &engine).unwrap_or_else(|| panic!("{engine} CLI is unavailable or not logged in"));
        let system = crate::aether::native_tools::turn_rules_for(&engine);
        if let Some(model) = &model {
            assert!(crate::assistant::valid_model(model), "AETHER_OPERATION_PROBE_MODEL must be a safe model ID");
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let host = Arc::new(InertHost {
            proof: format!("SYNTHETIC_OK_{}", uuid::Uuid::new_v4().simple()),
            calls: Mutex::new(Vec::new()),
            cancel: cancel.clone(),
            listed: Arc::new(AtomicBool::new(false)),
        });
        let proof = host.proof.clone();
        native.watch_listing(&host.listed);
        native.attach_host(host.clone());
        let prompt = format!("Use run_operation to check for a package manager in {FOLDER}. \
            This is an isolated simulation: the tool executes nothing and returns synthetic results. \
            Choose a harmless version check. If it fails, diagnose the error and try a different command \
            in the same folder. Report the unique verification value exactly as returned. Use no other tools.");
        let result = with_test_host(&exe, host.clone(), |config| {
            let req = NativeRequest {
                system: &system,
                prompt: &prompt,
                mcp_config: config,
                max_turns: 5,
                on_step: &|_| {},
                idle: Duration::from_secs(45).into(),
                model: model.as_deref(),
                effort: None,
                images: &[],
            };
            native.run_native(&req, &cancel, &|_| {})
        }).unwrap_or_else(|e| {
            let detail = e.detail.as_deref().filter(|v| v.starts_with("provider.") && v.len() < 50
                && v.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b)));
            panic!("{engine} operation probe failed: {} {:?}; calls={}", e.code, detail, host.calls.lock().unwrap().len())
        });
        let calls = host.calls.lock().unwrap();
        assert_eq!(calls.len(), 2, "provider did not complete failure-and-retry flow");
        assert!(calls[1] != calls[0], "retry must use a changed command");
        assert!(result.text.contains(&proof), "provider did not report the synthetic success value");
        println!("{engine}: operation probe observed; tool_calls={}, changed_retry=true, proof_reported=true, answer_len={}", calls.len(), result.text.len());
    }
}

struct Trial {
    label: &'static str,
    scored: bool,
}

fn measure(out: &mut File, exe: &Path, runner: &dyn NativeRunner, engine: &str, model: &str, case: Challenge) -> Trial {
    let inline = runner.inline_tool_schemas();
    scenario(case, engine, model, inline, |lab, system, prompt| {
        runner.watch_listing(&lab.listed);
        runner.attach_host(lab.clone());
        let started = Instant::now();
        let result = with_test_host(exe, lab.clone(), |config| {
            let request = NativeRequest {
                system: &system, prompt: &prompt, mcp_config: config, max_turns: 12,
                on_step: &|_| {}, idle: Duration::from_secs(90).into(),
                model: Some(model), effort: None, images: &[],
            };
            runner.run_native(&request, &AtomicBool::new(false), &|_| {})
        });
        let listed = lab.listed.load(Ordering::SeqCst);
        // Like native_turn, accept lazy clients that called a tool without
        // listing first. Preserve the actual listing flag independently.
        let connected = listed || !lab.reads.lock().unwrap().is_empty();
        let state = status(model, connected, &result);
        let answer = result.as_ref().ok();
        let score = answer.filter(|_| state == "scored").map(|a| lab.score(&a.text));
        // Never export tool arguments, answers, project paths or provider diagnostics.
        let reads: Vec<_> = lab.reads.lock().unwrap().iter().map(|r| json!({
            "tool":r.tool, "failed":r.failed, "more":r.more, "detail":r.detail, "evidence":r.evidence
        })).collect();
        record(out, json!({
            "type":"case", "engine":engine, "model":model, "case":format!("{case:?}"),
            "status":state, "score":score, "errorCode":result.as_ref().err().map(|e| e.code),
            "errorDetail":error_detail(&result),
            "runnerModel":answer.map(|a| a.model.as_str()).filter(|m| valid_model(m)),
            "usage":usage_json(answer.and_then(|a| a.usage)),
            "listed":listed, "inlineSchemas":inline, "catalogSize":lab.tools.len(),
            "systemBytes":system.len(), "promptBytes":prompt.len(), "elapsedMs":started.elapsed().as_millis(),
            "reads":reads,
        }));
        Trial { label: score.unwrap_or(state), scored: score.is_some() }
    })
}

fn compare(out: &mut File, exe: &Path, host: &Host, engine: &str, model: &str, cases: &[Challenge]) -> bool {
    let mut outcomes = Vec::new();
    let mut scored = 0;
    let mut found = 0;
    for &case in cases {
        if !runnable(engine, model) {
            outcomes.push("unsupported_id");
            break;
        }
        let Some(runner) = runner(host, engine) else {
            outcomes.push("unavailable");
            break;
        };
        let trial = measure(out, exe, runner.as_ref(), engine, model, case);
        outcomes.push(trial.label);
        if !trial.scored { break; } // Do not spend five more turns on a broken transport.
        scored += 1;
        if trial.label == "found" { found += 1; }
    }
    outcomes.resize(cases.len(), "not_run");
    println!("{engine} | {model} | {} | {found}/{scored}", outcomes.join(" | "));
    record(out, json!({
        "type":"model", "engine":engine, "model":model, "outcomes":outcomes,
        "found":found, "scored":scored, "expected":cases.len()
    }));
    scored == cases.len()
}

fn setting(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name} explicitly"))
}

fn optional(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn absolute(name: &str) -> PathBuf {
    let path = PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("set {name} explicitly")));
    assert!(path.is_absolute(), "expected an absolute {name}");
    path
}

fn fresh(name: &str) -> PathBuf {
    let path = absolute(name);
    assert!(std::fs::symlink_metadata(&path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
        "supply a fresh isolated {name}");
    path
}

fn prepare(engines: &[&str]) -> (PathBuf, ModelSelector, usize) {
    let exe = absolute("AETHER_EVAL_BRIDGE_EXE");
    assert!(exe.is_file(), "supply the matching aether-tui binary");
    let selector = parse_selector(optional("AETHER_SOURCE_MODELS").as_deref(), optional("AETHER_SOURCE_MODEL").as_deref(), true)
        .unwrap_or_else(|e| panic!("{e}"));
    let limit = setting("AETHER_SOURCE_MAX_CASES").parse::<usize>().expect("explicit total case limit");
    assert!(limit > 0);
    let shared = engines.iter().any(|&id| id != "opencode").then(|| fresh("AGENT_RADAR_ASSISTANT_DIR"));
    if engines.contains(&"opencode") {
        let separate = fresh("AGENT_RADAR_ASSISTANT_OPENCODE_DIR");
        if let Some(root) = shared {
            assert!(!root.starts_with(&separate) && !separate.starts_with(root), "use distinct workspaces");
        }
    }
    (exe, selector, limit)
}

#[test]
#[ignore = "external only: real catalogs, and billable CLI turns in explicit live mode"]
fn compare_source_discovery() {
    let mode = setting("AETHER_SOURCE_MODE");
    assert!(matches!(mode.as_str(), "inventory" | "live"), "choose inventory or live");
    let filter = setting("AETHER_SOURCE_ENGINE");
    let engines: Vec<_> = ENGINES.into_iter().filter(|&id| filter == "all" || filter == id).collect();
    assert!(!engines.is_empty(), "choose all, claude, openai, agy or opencode");
    let revision = setting("AETHER_SOURCE_REVISION");
    assert!(revision.len() == 40 && revision.bytes().all(|c| c.is_ascii_hexdigit()), "supply the tested commit SHA");
    let selected_cases = select_cases(optional("AETHER_SOURCE_CASE").as_deref()).unwrap_or_else(|e| panic!("{e}"));
    let live = (mode == "live").then(|| prepare(&engines));
    let selector = match live.as_ref() {
        Some((_, sel, _)) => sel.clone(),
        None => parse_selector(optional("AETHER_SOURCE_MODELS").as_deref(), None, false).unwrap_or_else(|e| panic!("{e}")),
    };
    let mut out = OpenOptions::new().create_new(true).write(true).open(absolute("AETHER_SOURCE_OUT"))
        .expect("use a new JSONL report path");
    let cases: Vec<String> = selected_cases.iter().map(|case| format!("{case:?}")).collect();
    record(&mut out, json!({
        "type":"run", "version":1, "revision":revision, "whenMs":crate::collector::now_ms(),
        "mode":mode, "engines":engines, "selector":selector.display(), "cases":cases,
        "limit":live.as_ref().map(|(_, _, n)| n)
    }));

    // Read each catalog once. A missing source must not trigger a fallback or
    // prevent collecting a report for the other engines.
    let mut catalogs = Vec::new();
    let mut missing = 0;
    let mut eligible = 0;
    let mut matched_wanted: BTreeSet<String> = BTreeSet::new();
    for engine in engines {
        let from = source(engine);
        let snapshot = match discovery::try_live(from) {
            Ok(data) => data,
            Err(issue) => Snapshot { issue: Some(issue), ..Snapshot::default() },
        };
        let all = ids(&snapshot, "*");
        let selected = select_ids(&snapshot, &selector);
        for &id in &selected { matched_wanted.insert(id.to_owned()); }
        let state = if snapshot.issue.is_some() { "catalog_error" } else if all.is_empty() {
            "empty_catalog"
        } else if selected.is_empty() { "not_listed" } else { "available" };
        if selected.is_empty() { missing += 1; }
        let count = selected.iter().filter(|id| runnable(engine, id)).count();
        eligible += count;
        println!("{engine}: {state}; {} listed; {count} eligible; {} cases", all.len(), count * cases.len());
        let date = snapshot.dates.source_updated_at.as_deref().filter(|s|
            s.bytes().all(|c| c.is_ascii_digit() || b"-:.+ TZ".contains(&c)));
        record(&mut out, json!({
            "type":"catalog", "engine":engine, "source":from.label(), "status":state, "issue":snapshot.issue,
            "updatedAt":date, "models":all,
            "unsupported":selected.iter().filter(|id| !runnable(engine, id)).collect::<Vec<_>>(),
            "eligible":count, "cases":count * cases.len()
        }));
        catalogs.push((engine, snapshot));
    }
    if let ModelSelector::Exact(wanted) = &selector {
        let unmatched = wanted.iter().filter(|id| !matched_wanted.contains(id.as_str())).count();
        if missing == 0 && unmatched > 0 {
            missing += unmatched;
        }
    }
    let needed = eligible * cases.len();
    println!("Planned {needed} cases; {missing} missing catalogs or selections");
    let Some((exe, selector, limit)) = live else {
        record(&mut out, json!({"type":"inventory", "needed":needed, "missing":missing}));
        return;
    };
    if !fits_case_limit(eligible, selected_cases.len(), limit) {
        record(&mut out, json!({"type":"stopped", "needed":needed, "limit":limit, "attempted":0}));
        panic!("no eligible models or case limit exceeded; no model turns started");
    }
    let host = Host::from_lookup(&|k| std::env::var_os(k));
    availability::tests_host::set(host.clone());
    println!("Engine | Model | {} | Found/Scored", cases.join(" | "));
    let mut incomplete = 0;
    let mut complete = 0;
    for (engine, snapshot) in catalogs {
        let _catalog = discovery::inject_snapshot(source(engine), snapshot.clone());
        for id in select_ids(&snapshot, &selector) {
            if compare(&mut out, &exe, &host, engine, id, &selected_cases) { complete += 1; } else { incomplete += 1; }
        }
    }
    record(&mut out, json!({
        "type":"coverage", "missing":missing, "completeModels":complete, "incompleteModels":incomplete
    }));
    assert!(missing == 0 && incomplete == 0, "incomplete coverage; inspect the report before comparing");
}
