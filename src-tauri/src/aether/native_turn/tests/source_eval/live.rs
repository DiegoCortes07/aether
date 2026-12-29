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

fn source(engine: &str) -> Source {
    match registry::get(engine).and_then(|row| row.model_source) {
        Some(id @ (Source::Claude | Source::Codex | Source::Agy | Source::OpenCode)) => id,
        _ => panic!("expected a supported CLI catalog"),
    }
}

fn ids<'a>(snapshot: &'a Snapshot, selector: &str) -> Vec<&'a str> {
    snapshot.list.as_deref().unwrap_or_default().iter()
        .map(|row| row.id.as_str()).filter(|&id| selector == "*" || selector == id)
        .collect::<BTreeSet<_>>().into_iter().collect()
}

fn runnable(engine: &str, id: &str) -> bool {
    valid_model(id) && (engine != "opencode" || id.contains('/'))
}

fn fits_limit(models: usize, limit: usize) -> bool {
    models > 0 && models <= limit / CHALLENGES.len()
}

fn status(requested: &str, connected: bool, result: &Result<NativeAnswer, AssistantError>) -> &'static str {
    match result {
        Err(_) => "provider_error",
        Ok(_) if !connected => "no_catalog_delivery",
        Ok(answer) if answer.model.is_empty() => "unreported_model",
        Ok(answer) if answer.model != requested => "model_mismatch",
        Ok(answer) if answer.text.trim().is_empty() => "empty_answer",
        Ok(_) => "scored",
    }
}

fn runner(host: &Host, engine: &str) -> Option<Box<dyn NativeRunner>> {
    match engine {
        "claude" if availability::claude(host) == Availability::Ready =>
            Some(Box::new(crate::assistant_claude::ClaudeProvider::detect_with(host).native_runner())),
        "openai" if availability::openai(host) == Availability::Ready =>
            Some(Box::new(crate::assistant_codex::OpenAiProvider::detect_with(host).native_runner())),
        "agy" if availability::agy(host) == Availability::Ready =>
            Some(Box::new(crate::assistant_agy::AgyProvider::detect().native_runner().with_warm_pool(false))),
        "opencode" if crate::assistant_opencode::executable_on(&host.path) =>
            Some(Box::new(crate::assistant_opencode::OpenCodeProvider::for_engine().native_runner().with_warm_pool(false))),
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
            "runnerModel":answer.map(|a| a.model.as_str()).filter(|m| valid_model(m)),
            "listed":listed, "inlineSchemas":inline, "catalogSize":lab.tools.len(),
            "systemBytes":system.len(), "promptBytes":prompt.len(), "elapsedMs":started.elapsed().as_millis(),
            "reads":reads,
        }));
        Trial { label: score.unwrap_or(state), scored: score.is_some() }
    })
}

fn compare(out: &mut File, exe: &Path, host: &Host, engine: &str, model: &str) -> bool {
    let mut outcomes = Vec::new();
    let mut scored = 0;
    let mut found = 0;
    for case in CHALLENGES {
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
    outcomes.resize(CHALLENGES.len(), "not_run");
    println!("{engine} | {model} | {} | {found}/{scored}", outcomes.join(" | "));
    record(out, json!({
        "type":"model", "engine":engine, "model":model, "outcomes":outcomes,
        "found":found, "scored":scored, "expected":CHALLENGES.len()
    }));
    scored == CHALLENGES.len()
}

fn setting(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name} explicitly"))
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

fn prepare(engines: &[&str]) -> (PathBuf, String, usize) {
    let exe = absolute("AETHER_EVAL_BRIDGE_EXE");
    assert!(exe.is_file(), "supply the matching aether-tui binary");
    let selector = setting("AETHER_SOURCE_MODEL");
    assert!(selector == "*" || valid_model(&selector), "expected one exact model ID or *");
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
    let live = (mode == "live").then(|| prepare(&engines));
    let selector = live.as_ref().map_or("*", |(_, id, _)| id.as_str());
    let mut out = OpenOptions::new().create_new(true).write(true).open(absolute("AETHER_SOURCE_OUT"))
        .expect("use a new JSONL report path");
    let cases = CHALLENGES.map(|case| format!("{case:?}"));
    record(&mut out, json!({
        "type":"run", "version":1, "revision":revision, "whenMs":crate::collector::now_ms(),
        "mode":mode, "engines":engines, "selector":selector, "cases":cases,
        "limit":live.as_ref().map(|(_, _, n)| n)
    }));

    // Read each catalog once. A missing source must not trigger a fallback or
    // prevent collecting a report for the other engines.
    let mut catalogs = Vec::new();
    let mut missing = 0;
    let mut eligible = 0;
    for engine in engines {
        let from = source(engine);
        let snapshot = match discovery::try_live(from) {
            Ok(data) => data,
            Err(issue) => Snapshot { issue: Some(issue), ..Snapshot::default() },
        };
        let all = ids(&snapshot, "*");
        let selected = ids(&snapshot, selector);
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
    let needed = eligible * cases.len();
    println!("Planned {needed} cases; {missing} missing catalogs or selections");
    let Some((exe, selector, limit)) = live else {
        record(&mut out, json!({"type":"inventory", "needed":needed, "missing":missing}));
        return;
    };
    if !fits_limit(eligible, limit) {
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
        for id in ids(&snapshot, &selector) {
            if compare(&mut out, &exe, &host, engine, id) { complete += 1; } else { incomplete += 1; }
        }
    }
    record(&mut out, json!({
        "type":"coverage", "missing":missing, "completeModels":complete, "incompleteModels":incomplete
    }));
    assert!(missing == 0 && incomplete == 0, "incomplete coverage; inspect the report before comparing");
}
