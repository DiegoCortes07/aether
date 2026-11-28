//! Asks a battery of questions to the real AETHER with one Claude Code model and writes the answers as JSON Lines for
//! `scripts/aether-compare.mjs` (docs/aether-compare.md). Ignored by default: every question spends real turns of the
//! user's own Claude subscription.
//!
//! ```text
//! AETHER_EVAL_BATTERY=battery.json AETHER_EVAL_OUT=aether.jsonl cargo test --lib -- --ignored --nocapture eval_live
//! ```
//!
//! - `AETHER_EVAL_BATTERY`: a JSON array of `{question, model?, expected?}` (required).
//! - `AETHER_EVAL_OUT`: where the records go (required); a `<out>.trace.jsonl` next to it keeps AETHER's events per question.
//! - `AETHER_EVAL_MODEL`: the Claude Code model (default `claude-haiku-5-5`); `AETHER_EVAL_EFFORT` its effort (optional).
//! - `AETHER_EVAL_ONLY`: 1-based question numbers to ask, as `1-6` or `7,9` (default: all).
//! - `AETHER_EVAL_CWD`: the working root AETHER may read (default: this repository).
//! - `AETHER_EVAL_AGENT`: a prompt. When set, a real `claude -p <prompt> --permission-mode dontAsk` starts in the working
//!   root before the first question, with no hooks and outside any terminal host, and the run waits (up to
//!   `AETHER_EVAL_AGENT_WAIT_SECS`, default 60) for the observer to see it. It is stopped when the run ends.
//!
//! The observer runs in this process over the real Claude projects folder (`~/.claude/projects`), with an ephemeral
//! collector port and empty roots for the other tools; AETHER's memory is in memory, with the working root as its only root.
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::aether::{workspace, Aether, AetherEvent};
use crate::assistant::availability::{tests_host, Host};
use crate::assistant::{Assistant, Limits, Provider};
use crate::monitor::Monitor;
use crate::model::Agent;
use crate::observer::capture::Roots;
use crate::observer::data_root::DataRoot;
use crate::observer::headless::{Config, Headless};
use crate::persistence::{AutonomySettings, Memory};

#[derive(serde::Deserialize)]
struct Question {
    question: String,
    #[serde(default)]
    expected: Vec<String>,
}

/// `1-6`, `7,9` or `1-3,8` as 1-based numbers; empty means all of them.
fn selected(spec: &str, total: usize) -> Vec<usize> {
    if spec.trim().is_empty() { return (1..=total).collect(); }
    let mut out = Vec::new();
    for part in spec.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (lo, hi) = part.split_once('-').unwrap_or((part, part));
        let (lo, hi): (usize, usize) = (lo.trim().parse().expect("a question number"), hi.trim().parse().expect("a question number"));
        out.extend((lo..=hi).filter(|n| (1..=total).contains(n)));
    }
    out
}

fn env(name: &str) -> Option<String> { std::env::var(name).ok().filter(|v| !v.trim().is_empty()) }

/// The Claude sessions the observer has seen in `cwd`, by id.
fn claude_sessions_in(headless: &Headless, cwd: &str) -> Vec<String> {
    let key = crate::claude_origin::project_key(cwd);
    let mut ids: Vec<String> = headless.events().snapshot().into_iter()
        .filter(|e| e.agent == Agent::Claude && e.project.as_deref().map(crate::claude_origin::project_key).as_deref() == Some(key.as_str()))
        .map(|e| e.session_id)
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

#[test]
#[ignore = "asks real questions to AETHER over the user's own Claude Code session"]
fn eval_live_answers_a_battery_with_one_claude_model() {
    let battery = env("AETHER_EVAL_BATTERY").expect("AETHER_EVAL_BATTERY: the questions, as a JSON array");
    let out_path = PathBuf::from(env("AETHER_EVAL_OUT").expect("AETHER_EVAL_OUT: where the answers go"));
    let model = env("AETHER_EVAL_MODEL").unwrap_or_else(|| "claude-haiku-5-5".into());
    let cwd = env("AETHER_EVAL_CWD").map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf());
    let cwd = std::path::absolute(&cwd).unwrap();
    let cwd_text = cwd.to_string_lossy().into_owned();
    let questions: Vec<Question> = serde_json::from_str(&std::fs::read_to_string(&battery).unwrap()).expect("a JSON array of questions");
    let only = selected(&env("AETHER_EVAL_ONLY").unwrap_or_default(), questions.len());

    // The real machine, on this thread: the CLI, the user's profile and its Claude projects folder.
    let host = Host::from_lookup(&|k| std::env::var_os(k));
    tests_host::set(host.clone());
    crate::aether::REAL_NATIVE_ROOTS.store(true, std::sync::atomic::Ordering::SeqCst);
    let scratch = std::env::temp_dir().join(format!("aether-eval-live-{}", uuid::Uuid::new_v4()));
    let dir = |name: &str| { let p = scratch.join(name); std::fs::create_dir_all(&p).unwrap(); p };
    let headless = Headless::start(&DataRoot::new(dir("data")).unwrap(), Config {
        addr: "127.0.0.1:0".into(),
        roots: Roots { claude: crate::tailer::claude_projects_dir(), agy: vec![dir("agy")], codex: vec![dir("codex")], pi: vec![dir("pi")] },
        capture_text: true,
        usage_pollers: false,
    }).expect("the in-process observer starts");

    let memory = Arc::new(Memory::open_in_memory().unwrap());
    memory.set_settings(&AutonomySettings::default(), 1).unwrap();
    memory.aether_add_root(&cwd_text, 1).unwrap();
    let claude: Arc<dyn Provider> = Arc::new(crate::assistant_claude::ClaudeProvider::detect_with(&host));
    let assistant = Arc::new(Assistant::new(headless.events_arc(), claude.clone(), None, Limits::from_env()));
    assistant.set_memory(memory.clone());
    assistant.set_claude(claude);
    assistant.set_engine_and_model("claude", &model, 1).expect("a Claude Code model of the table");
    if let Some(effort) = env("AETHER_EVAL_EFFORT") { assistant.set_effort("claude", &effort, 1).expect("an effort of the model"); }

    let trace: Arc<Mutex<Vec<(u128, serde_json::Value)>>> = Arc::default();
    let born = Instant::now();
    let sink = trace.clone();
    let aether = Aether::with(assistant, Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(move |e: &AetherEvent| {
        if matches!(e, AetherEvent::SayDelta { .. }) { return; }
        sink.lock().unwrap().push((born.elapsed().as_millis(), serde_json::to_value(e).unwrap_or_default()));
    }), Arc::new(workspace::SystemRunner), Duration::from_secs(60));

    // The live agent: a real CLI, no hooks, no terminal host.
    let before = claude_sessions_in(&headless, &cwd_text);
    let mut agent = env("AETHER_EVAL_AGENT").map(|prompt| {
        let program = crate::assistant::availability::locate("claude", &host).unwrap_or_else(|| PathBuf::from("claude"));
        let child = std::process::Command::new(program)
            .args(["-p", &prompt, "--model", &model, "--permission-mode", "dontAsk"])
            .current_dir(&cwd)
            .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
            .spawn().expect("the live agent starts");
        let wait = env("AETHER_EVAL_AGENT_WAIT_SECS").and_then(|s| s.parse().ok()).unwrap_or(60u64);
        let started = Instant::now();
        let mut detected = false;
        while started.elapsed() < Duration::from_secs(wait) {
            if claude_sessions_in(&headless, &cwd_text).iter().any(|id| !before.contains(id)) { detected = true; break; }
            std::thread::sleep(Duration::from_millis(250));
        }
        eprintln!("Live session detected by Tailer: {detected} (after {}ms)", started.elapsed().as_millis());
        child
    });

    let mut records = Vec::new();
    let mut traces = Vec::new();
    for n in only {
        let q = &questions[n - 1];
        trace.lock().unwrap().clear();
        let started = Instant::now();
        let answer = match aether.say(&q.question) { Ok(o) => o.reply, Err(e) => format!("ERROR: {}", e.message) };
        let ms = started.elapsed().as_millis() as u64;
        let tools: Vec<String> = trace.lock().unwrap().iter()
            .filter(|(_, v)| v.get("type").and_then(|t| t.as_str()) == Some("toolStart") || v.get("toolStart").is_some())
            .map(|(_, v)| v.to_string()).collect();
        eprintln!("[aether {n}] {ms}ms ({} chars, {} tool starts)", answer.chars().count(), tools.len());
        let mut record = serde_json::json!({
            "question": q.question, "model": model, "condition": "aether", "answer": answer,
            "durationMs": ms, "source": format!("aether-eval-q{n}"),
        });
        if !q.expected.is_empty() { record["expected"] = serde_json::json!(q.expected); }
        records.push(record);
        traces.push(serde_json::json!({ "q": n, "events": trace.lock().unwrap().iter().map(|(at, v)| serde_json::json!({"ms": at, "event": v})).collect::<Vec<_>>() }));
        // The agent's own session must still be visible for the next live question.
        if agent.is_some() { eprintln!("  claude sessions in cwd seen by the observer: {}", claude_sessions_in(&headless, &cwd_text).len()); }
    }

    if let Some(child) = agent.as_mut() { let _ = child.kill(); let _ = child.wait(); }
    let write = |path: &std::path::Path, rows: &[serde_json::Value]| {
        let mut f = std::fs::File::create(path).unwrap();
        for r in rows { writeln!(f, "{r}").unwrap(); }
    };
    write(&out_path, &records);
    write(&PathBuf::from(format!("{}.trace.jsonl", out_path.display())), &traces);
    headless.stop();
    let _ = std::fs::remove_dir_all(&scratch);
    eprintln!("Wrote {} records to {}", records.len(), out_path.display());
}

#[test]
fn question_numbers_are_ranges_and_lists_within_the_battery() {
    assert_eq!(selected("", 3), vec![1, 2, 3]);
    assert_eq!(selected("1-3,8", 10), vec![1, 2, 3, 8]);
    assert_eq!(selected("7, 9", 10), vec![7, 9]);
    assert_eq!(selected("9-12", 10), vec![9, 10]);
}
