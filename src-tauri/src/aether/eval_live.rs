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
//! - `AETHER_EVAL_ENGINE`: `claude` (the Claude Code CLI, default), `anthropic-api`, `openai` (the Codex CLI), `openai-api`, `deepseek` or `agy` (Antigravity), keys from the user's
//!   credential store as in the app; `AETHER_EVAL_MODEL` its model (default `claude-haiku-5-5`, DeepSeek's first one for
//!   `deepseek`); `AETHER_EVAL_EFFORT` its effort (optional).
//! - `AETHER_EVAL_ONLY`: 1-based question numbers to ask, as `1-6` or `7,9` (default: all).
//! - `AETHER_EVAL_CWD`: the working root AETHER may read (default: this repository).
//! - `AETHER_EVAL_AGENT`: a prompt. When set, a real `claude -p <prompt> --permission-mode dontAsk` starts in the working
//!   root before the first question, with no hooks and outside any terminal host, and the run waits (up to
//!   `AETHER_EVAL_AGENT_WAIT_SECS`, default 60) for the observer to see it. It is stopped when the run ends.
//! - `AETHER_EVAL_BASELINE_OUT`: also ask each question, at the moment it goes to AETHER, to a plain `claude -p`
//!   (Haiku 5.5) in the working root, and write its answers there; the next question waits for both, so both answer
//!   about the same moment of the same agent.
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

/// The question a dumped prompt belongs to (`q<n>`).
static DUMP_TAG: Mutex<String> = Mutex::new(String::new());

/// One provider call of a turn, as the trace keeps it: how long it took, what went in and what came out.
type CallLog = Arc<Mutex<Vec<serde_json::Value>>>;

/// The real provider, timed: every model call of a turn lands in the trace (`<out>.trace.jsonl`, `calls`).
struct Recorded { inner: Arc<dyn Provider>, log: CallLog }
impl Provider for Recorded {
    fn name(&self) -> &'static str { self.inner.name() }
    fn model(&self) -> String { self.inner.model() }
    fn readiness(&self) -> Result<(), String> { self.inner.readiness() }
    fn with_model(&self, model: &str) -> Option<Arc<dyn Provider>> {
        self.inner.with_model(model).map(|inner| Arc::new(Recorded { inner, log: self.log.clone() }) as Arc<dyn Provider>)
    }
    fn effort(&self) -> Option<String> { self.inner.effort() }
    fn with_effort(&self, effort: &str) -> Option<Arc<dyn Provider>> {
        self.inner.with_effort(effort).map(|inner| Arc::new(Recorded { inner, log: self.log.clone() }) as Arc<dyn Provider>)
    }
    fn run(&self, prompt: &str, stop: &std::sync::atomic::AtomicBool, limits: &Limits) -> Result<crate::assistant::ProviderReply, crate::assistant::AssistantError> {
        // `AETHER_EVAL_DUMP`: a folder that keeps every prompt as sent, to replay one step on its own.
        if let Some(dir) = env("AETHER_EVAL_DUMP") {
            let n = self.log.lock().unwrap().len();
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(PathBuf::from(dir).join(format!("{}-{n:02}.txt", DUMP_TAG.lock().unwrap())), prompt);
        }
        let started = Instant::now();
        let reply = self.inner.run(prompt, stop, limits);
        let usage = reply.as_ref().ok().and_then(|r| r.usage.as_ref());
        self.log.lock().unwrap().push(serde_json::json!({
            "ms": started.elapsed().as_millis() as u64, "promptBytes": prompt.len(),
            "outputTokens": usage.and_then(|u| u.output), "cacheRead": usage.and_then(|u| u.cache_read),
            "replyChars": reply.as_ref().map(|r| r.response.chars().count()).unwrap_or(0),
            "reply": reply.as_ref().map(|r| r.response.chars().take(600).collect::<String>()).unwrap_or_default(),
            // And its end: why a reply was taken as unusable is usually there (a cut envelope, a tool call).
            "replyTail": reply.as_ref().map(|r| { let n = r.response.chars().count(); r.response.chars().skip(n.saturating_sub(400)).collect::<String>() }).unwrap_or_default(),
            "error": reply.as_ref().err().map(|e| e.code),
        }));
        reply
    }
}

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

/// The live agent of a run: a process of its own, or a session of AETHER's terminal host.
enum LiveAgent { Process(std::process::Child), Hosted(String) }

/// The real terminal host as AETHER's terminals (as `first_task_live` wires it).
struct HostedTerminals { client: crate::terminal::client::TerminalClient }
impl crate::assistant::actions::Terminals for HostedTerminals {
    fn list(&self) -> Result<Vec<crate::terminal::protocol::SessionInfo>, crate::terminal::protocol::TermError> { self.client.list() }
    fn programs(&self) -> Result<Vec<crate::terminal::protocol::ProgramInfo>, crate::terminal::protocol::TermError> { self.client.programs() }
    fn write_guarded(&self, id: &str, bytes: &[u8], owner: &crate::terminal::protocol::ExpectedOwner) -> Result<(), crate::terminal::protocol::TermError> {
        self.client.write_guarded(id, &crate::terminal::base64::encode(bytes), owner)
    }
    fn kill(&self, id: &str) -> Result<(), crate::terminal::protocol::TermError> { self.client.kill(id) }
    fn tail(&self, id: &str, lines: usize) -> Result<Vec<String>, crate::terminal::protocol::TermError> { self.client.tail(id, lines) }
    fn spawn(&self, program: &str, cwd: &str, title: &str) -> Result<String, crate::terminal::protocol::TermError> { self.client.spawn(program, cwd, Some(title), 120, 30).map(|s| s.id) }
    fn spawn_launch(&self, program: &str, cwd: &str, title: &str, options: &crate::terminal::protocol::LaunchOptions) -> Result<String, crate::terminal::protocol::TermError> {
        self.client.spawn_launch(program, cwd, Some(title), None, options, 120, 30).map(|s| s.id)
    }
}

/// A build of Radar that understands `--terminal-host`: `AETHER_EVAL_HOST_EXE`, else `target/debug` or `target/release`.
fn host_exe() -> PathBuf {
    if let Some(exe) = env("AETHER_EVAL_HOST_EXE") { return PathBuf::from(exe); }
    let target = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target");
    ["debug", "release"].iter().map(|profile| target.join(profile).join("aether-tui.exe")).find(|exe| exe.is_file())
        .expect("build the terminal client first (cargo build --bin aether-tui) or set AETHER_EVAL_HOST_EXE")
}

#[test]
#[ignore = "asks real questions to AETHER over the user's own Claude Code session"]
fn eval_live_answers_a_battery_with_one_claude_model() {
    let battery = env("AETHER_EVAL_BATTERY").expect("AETHER_EVAL_BATTERY: the questions, as a JSON array");
    let out_path = PathBuf::from(env("AETHER_EVAL_OUT").expect("AETHER_EVAL_OUT: where the answers go"));
    let engine = env("AETHER_EVAL_ENGINE").unwrap_or_else(|| "claude".into());
    let model = env("AETHER_EVAL_MODEL").unwrap_or_else(|| match engine.as_str() {
        "deepseek" | "openai-api" | "openai" => crate::assistant::models::default_model(&engine).unwrap_or_default().to_owned(),
        "agy" => crate::assistant_agy::DEFAULT_MODEL.to_owned(),
        _ => "claude-haiku-5-5".into(),
    });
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
    let calls: CallLog = Arc::default();
    let recorded = |inner: Arc<dyn Provider>| Arc::new(Recorded { inner, log: calls.clone() }) as Arc<dyn Provider>;
    let claude = recorded(Arc::new(crate::assistant_claude::ClaudeProvider::detect_with(&host)));
    // Antigravity is the assistant's primary provider, as in the app; the other engines hop over it.
    let primary = if engine == "agy" { recorded(Arc::new(crate::assistant_agy::AgyProvider::detect())) } else { claude.clone() };
    let assistant = Arc::new(Assistant::new(headless.events_arc(), primary, None, Limits::from_env()));
    assistant.set_memory(memory.clone());
    assistant.set_claude(claude);
    // The engine AETHER thinks with, wired as the app wires it, keys read from the user's own credential store.
    match engine.as_str() {
        "claude" | "agy" => {}
        // The Codex CLI with the user's own ChatGPT login (no API key).
        "openai" => assistant.set_openai(recorded(Arc::new(crate::assistant_codex::OpenAiProvider::detect_with(&host)))),
        "openai-api" => {
            let api = crate::assistant::api::Engine::OpenAi;
            assistant.set_api(api, recorded(api.configure_system().expect("the OpenAI API provider")));
        }
        "anthropic-api" => {
            let api = crate::assistant::api::Engine::Anthropic;
            assistant.set_api(api, recorded(api.configure_system().expect("the Anthropic API provider")));
        }
        "deepseek" => {
            let service = Arc::new(crate::deepseek_balance::Service::system());
            let key: crate::assistant_deepseek::KeySource = Arc::new(move || service.stored_key());
            assistant.set_deepseek(recorded(Arc::new(crate::assistant_deepseek::DeepseekProvider::new(key, Arc::new(crate::assistant_deepseek::SpendLog::new())))));
        }
        other => panic!("AETHER_EVAL_ENGINE: claude, anthropic-api, openai, openai-api, deepseek or agy, not {other}"),
    }
    // `AETHER_EVAL_HOSTED=1`: a terminal host of its own, wired as AETHER's terminals, where the live agent then runs.
    let hosted = (env("AETHER_EVAL_HOSTED").as_deref() == Some("1")).then(|| {
        let client = crate::terminal::client::TerminalClient::new(crate::terminal::client::ClientConfig { exe: host_exe(), base_dir: dir("host"), host_env: vec![] }, Arc::new(|_| {}));
        Arc::new(HostedTerminals { client })
    });
    if let Some(terminals) = &hosted { assistant.set_terminals(terminals.clone()); }
    assistant.set_engine_and_model(&engine, &model, 1).expect("a model of the engine's table");
    if let Some(effort) = env("AETHER_EVAL_EFFORT") { assistant.set_effort(&engine, &effort, 1).expect("an effort of the model"); }
    eprintln!("engine {engine}, model {model}, effort {:?}", assistant.engine_effort(&engine));

    let trace: Arc<Mutex<Vec<(u128, serde_json::Value)>>> = Arc::default();
    let born = Instant::now();
    let sink = trace.clone();
    let aether = Aether::with(assistant, Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(move |e: &AetherEvent| {
        if matches!(e, AetherEvent::SayDelta { .. }) { return; }
        sink.lock().unwrap().push((born.elapsed().as_millis(), serde_json::to_value(e).unwrap_or_default()));
    }), Arc::new(workspace::SystemRunner), Duration::from_secs(60));
    // As in the app: the reads the question names run before the first model step.
    aether.set_prefetch(env("AETHER_EVAL_PREFETCH").as_deref() != Some("off"));

    // The live agent: a real CLI with no hooks and no terminal host, or (`AETHER_EVAL_HOSTED=1`) interactive Claude Code in
    // AETHER's own terminal host, its task typed by AETHER's delivery as when the user asks AETHER to start one.
    let before = claude_sessions_in(&headless, &cwd_text);
    let mut agent = env("AETHER_EVAL_AGENT").map(|prompt| {
        let agent_model = env("AETHER_EVAL_AGENT_MODEL").unwrap_or_else(|| "claude-haiku-5-5".into());
        let child = match &hosted {
            Some(terminals) => {
                // The folder's own Claude settings let it write its files (as a user who trusts the folder would set).
                let settings = cwd.join(".claude");
                std::fs::create_dir_all(&settings).unwrap();
                // Its edits, and the read-only commands it starts with; anything else asks, as for the user.
                std::fs::write(settings.join("settings.local.json"), r#"{"permissions":{"defaultMode":"acceptEdits","allow":["Bash(ls:*)","Bash(pwd)","Bash(git status:*)","Bash(git log:*)","Bash(git diff:*)","Bash(cat:*)","Bash(node:*)","Bash(which:*)"]}}"#).unwrap();
                let options = crate::terminal::protocol::LaunchOptions { model: Some(agent_model.clone()), ..Default::default() };
                let id = crate::assistant::actions::Terminals::spawn_launch(terminals.as_ref(), "claude", &cwd_text, "agente", &options).expect("the host starts Claude Code");
                // A new folder first asks whether it is trusted, «No, exit» selected and «Yes, I trust this folder»
                // below it: the user moves down to yes and confirms with Enter before giving the task.
                let asked = Instant::now();
                while asked.elapsed() < Duration::from_secs(30) {
                    let screen = crate::assistant::actions::Terminals::tail(terminals.as_ref(), &id, 40).unwrap_or_default().join("\n").to_lowercase();
                    if screen.contains("trust") { std::thread::sleep(Duration::from_millis(1500)); let _ = terminals.client.write_bytes(&id, b"\x1b[B"); std::thread::sleep(Duration::from_millis(400)); let _ = terminals.client.write_bytes(&id, b"\r"); std::thread::sleep(Duration::from_millis(1500)); break; }
                    std::thread::sleep(Duration::from_millis(300));
                }
                let show = |when: &str| {
                    let screen = crate::assistant::actions::Terminals::tail(terminals.as_ref(), &id, 25).unwrap_or_default();
                    eprintln!("--- hosted screen {when}:\n{}", screen.iter().filter(|l| !l.trim().is_empty()).map(|l| format!("  | {l}")).collect::<Vec<_>>().join("\n"));
                };
                show("after the trust prompt");
                // The task goes in once Claude Code shows its input line, not while it is still loading.
                let loading = Instant::now();
                while loading.elapsed() < Duration::from_secs(30) {
                    let screen = crate::assistant::actions::Terminals::tail(terminals.as_ref(), &id, 40).unwrap_or_default().join("\n").to_lowercase();
                    if screen.contains("accept edits") || screen.contains("for shortcuts") || screen.contains("try \"") { break; }
                    std::thread::sleep(Duration::from_millis(300));
                }
                // Typed as the user types it in the terminal: the question here is what AETHER sees of a hosted agent,
                // not its delivery (which waits for a readiness signal the app's hooks give and this run has none of).
                let _ = terminals.client.write_bytes(&id, prompt.as_bytes());
                std::thread::sleep(Duration::from_millis(600));
                let _ = terminals.client.write_bytes(&id, b"\r");
                LiveAgent::Hosted(id)
            }
            None => LiveAgent::Process(std::process::Command::new(crate::assistant::availability::locate("claude", &host).unwrap_or_else(|| PathBuf::from("claude")))
                // `AETHER_EVAL_AGENT_PERMISSION=acceptEdits` lets the agent write files in its folder (a real piece of work).
                .args(["-p", &prompt, "--model", &agent_model, "--permission-mode", &env("AETHER_EVAL_AGENT_PERMISSION").unwrap_or_else(|| "dontAsk".into())])
                .current_dir(&cwd)
                .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
                .spawn().expect("the live agent starts")),
        };
        let wait = env("AETHER_EVAL_AGENT_WAIT_SECS").and_then(|s| s.parse().ok()).unwrap_or(60u64);
        let started = Instant::now();
        let mut detected = false;
        while started.elapsed() < Duration::from_secs(wait) {
            if claude_sessions_in(&headless, &cwd_text).iter().any(|id| !before.contains(id)) { detected = true; break; }
            std::thread::sleep(Duration::from_millis(250));
        }
        eprintln!("Live session detected by Tailer: {detected} (after {}ms)", started.elapsed().as_millis());
        // `AETHER_EVAL_AGENT_WARMUP_SECS`: the agent works this long before the first question (it is mid-task then).
        if let Some(warmup) = env("AETHER_EVAL_AGENT_WARMUP_SECS").and_then(|s| s.parse::<u64>().ok()) {
            std::thread::sleep(Duration::from_secs(warmup.saturating_sub(started.elapsed().as_secs())));
        }
        child
    });

    // `AETHER_EVAL_BASELINE_OUT`: each question also goes, at the same moment as to AETHER, to a plain `claude -p` in the
    // working root (it may read every file the agent writes); the next question waits for both answers, so both answer
    // about the same moment of the same agent. `--no-session-persistence`: its sessions write no transcript, so the
    // observer never takes them for the agent.
    let baseline_out = env("AETHER_EVAL_BASELINE_OUT").map(PathBuf::from);
    let claude = crate::assistant::availability::locate("claude", &host).unwrap_or_else(|| PathBuf::from("claude"));
    let mut baseline_rows = Vec::new();

    // What AETHER said while it handed the task over (its delivery reports whether it typed it).
    for (at, event) in trace.lock().unwrap().iter() {
        eprintln!("[delivery {at} ms] {}", crate::assistant::clean(&event.to_string(), 300));
    }
    let mut records = Vec::new();
    let mut traces = Vec::new();
    for n in only {
        let q = &questions[n - 1];
        trace.lock().unwrap().clear();
        calls.lock().unwrap().clear();
        *DUMP_TAG.lock().unwrap() = format!("q{n}");
        let base = baseline_out.as_ref().map(|_| {
            let (q, program, cwd) = (q.question.clone(), claude.clone(), cwd.clone());
            std::thread::spawn(move || {
                let started = Instant::now();
                let output = std::process::Command::new(&program)
                    .args(["-p", &q, "--model", "claude-haiku-5-5", "--output-format", "json", "--no-session-persistence", "--permission-mode", "dontAsk"])
                    .current_dir(&cwd).stdin(std::process::Stdio::null()).output();
                let ms = started.elapsed().as_millis() as u64;
                let answer = output.ok().and_then(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout).ok())
                    .and_then(|v| v["result"].as_str().map(|s| s.trim().to_owned())).unwrap_or_else(|| "ERROR: no answer".into());
                eprintln!("[baseline {n}] {ms}ms ({} chars)", answer.chars().count());
                serde_json::json!({"question": q, "model": "claude-haiku-5-5", "condition": "baseline", "answer": answer, "durationMs": ms, "source": format!("baseline-live-q{n}")})
            })
        });
        let started = Instant::now();
        let answer = match aether.say(&q.question) { Ok(o) => o.reply, Err(e) => format!("ERROR: {}", e.message) };
        let ms = started.elapsed().as_millis() as u64;
        if let Some(row) = base.and_then(|h| h.join().ok()) { baseline_rows.push(row); }
        let tools: Vec<String> = trace.lock().unwrap().iter()
            .filter(|(_, v)| v.get("type").and_then(|t| t.as_str()) == Some("toolStart") || v.get("toolStart").is_some())
            .map(|(_, v)| v.to_string()).collect();
        eprintln!("[aether {n}] {ms}ms ({} chars, {} tool starts)", answer.chars().count(), tools.len());
        let mut record = serde_json::json!({
            "question": q.question, "model": model, "condition": "aether", "answer": answer,
            "durationMs": ms, "source": format!("aether-eval-{engine}-q{n}"),
        });
        if !q.expected.is_empty() { record["expected"] = serde_json::json!(q.expected); }
        records.push(record);
        traces.push(serde_json::json!({ "q": n, "calls": calls.lock().unwrap().clone(), "events":trace.lock().unwrap().iter().map(|(at, v)| serde_json::json!({"ms": at, "event": v})).collect::<Vec<_>>() }));
        // The agent's own session must still be visible for the next live question.
        if agent.is_some() { eprintln!("  claude sessions in cwd seen by the observer: {}", claude_sessions_in(&headless, &cwd_text).len()); }
    }

    match agent.as_mut() {
        Some(LiveAgent::Process(child)) => { let _ = child.kill(); let _ = child.wait(); }
        Some(LiveAgent::Hosted(id)) => if let Some(terminals) = &hosted {
            let _ = crate::assistant::actions::Terminals::kill(terminals.as_ref(), id);
            std::thread::sleep(Duration::from_millis(500));
            let _ = terminals.client.shutdown_host();
        },
        None => {}
    }
    let write = |path: &std::path::Path, rows: &[serde_json::Value]| {
        let mut f = std::fs::File::create(path).unwrap();
        for r in rows { writeln!(f, "{r}").unwrap(); }
    };
    write(&out_path, &records);
    write(&PathBuf::from(format!("{}.trace.jsonl", out_path.display())), &traces);
    if let Some(path) = baseline_out { write(&path, &baseline_rows); }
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
