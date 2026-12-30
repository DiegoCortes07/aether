//! Explicit external benchmark only. Ordinary tests never discover a real
//! catalog, touch a provider account, or launch a CLI.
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
            .with_warm_pool(false);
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
            .with_warm_pool(false);
            Some(Box::new(runner))
        }
        _ => None,
    }
}

fn record(out: &mut File, row: Value) {
    writeln!(out, "{row}").expect("write source comparison");
    out.flush().expect("flush source comparison");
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
