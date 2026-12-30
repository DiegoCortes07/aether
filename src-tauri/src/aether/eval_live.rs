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
//! - `AETHER_EVAL_ENGINE`: `claude` (the Claude Code CLI, default), `anthropic-api`, `openai` (the Codex CLI), `openai-api`, `deepseek`, `agy` (Antigravity) or `opencode` (OpenCode CLI), keys from the user's
//!   credential store as in the app; `AETHER_EVAL_MODEL` its model (default `claude-haiku-5-5`, DeepSeek's first one for
//!   `deepseek`); `AETHER_EVAL_EFFORT` its effort (optional).
//! - `AETHER_EVAL_PRIMARY_TIMEOUT=1`: a primary that times out MID-TURN, with the engine fallback on. The engine chosen
//!   (`claude`, `openai` or `agy`) is the one that answers, but its slot holds it wrapped so that only its first model call goes
//!   through and every later one fails with `timeout` («<engine> no respondió dentro del límite de tiempo»); the same real
//!   provider waits in the slot the order hops to (`claude` and `agy` run as engine `claude`, `openai` as engine `openai`; both hop to
//!   the `agy` slot). `AETHER_EVAL_PRIMARY_OK_CALLS` (default 1) is how many calls go through. Each record then also has
//!   `fellBack`, `fellBackFrom`, `engineEvents`, `modelCalls` and `hopAtCall` (the 1-based call that timed out): it checks that
//!   after a fallback the user gets the synthesis, not a progress note.
//! - `AETHER_EVAL_ONLY`: 1-based question numbers to ask, as `1-6` or `7,9` (default: all).
//! - `AETHER_EVAL_CWD`: the working root AETHER may read (default: this repository).
//! - `AETHER_EVAL_AGENT`: a prompt. When set, a real `claude -p <prompt> --permission-mode dontAsk` starts in the working
//!   root before the first question, with no hooks and outside any terminal host, and the run waits (up to
//!   `AETHER_EVAL_AGENT_WAIT_SECS`, default 60) for the observer to see it. It is stopped when the run ends.
//! - `AETHER_EVAL_WARMUP_SECS`: 0 (default) to 1800. Once the in-process observer is running, and before the first question,
//!   the run only sleeps this long. A runbook starts the eval processes first and the agent afterwards, so the observer
//!   is already watching when the agent starts (as in the app) and the questions begin after it has worked a while. It is
//!   independent of `AETHER_EVAL_AGENT`'s own warmup.
//! - `AETHER_EVAL_BASELINE_OUT`: also ask each question, at the moment it goes to AETHER, to a plain `claude -p`
//!   (Haiku 5.5) in the working root, and write its answers there; the next question waits for both, so both answer
//!   about the same moment of the same agent.
//! - `AETHER_EVAL_NATIVE=1` (odd/tasks/aether-mcp-native.md T9): the production envelope (`native_tools` off) against the
//!   production native path (`native_tools` on, engine `claude`, `Aether::say` over the MCP bridge), on one rig toggled between
//!   answers, the conversation forgotten before each. `AETHER_EVAL_BATTERY` is then `docs/perf/aether-native-battery.json`
//!   (`{id, kind, question, expected?, plan?, createsName?}`; `{SCRATCH}` is a working root of the rig); model default
//!   `claude-sonnet-5-5`. `AETHER_EVAL_NATIVE_RUNS` (default 2) runs per side, the side that goes first alternating per run;
//!   `AETHER_EVAL_NATIVE_SEED` fixes the blind order. Writes `AETHER_EVAL_OUT` (one record per answer), `<out>.trace.jsonl`,
//!   and next to it `native-eval-blind.json` (each pair as `X`/`Y`) and `native-eval-key.json`. It stops when more than 3
//!   consecutive answers fail with the same provider error. `AETHER_EVAL_ENGINE` is `claude`, `openai` (the Codex CLI),
//!   `agy`, `opencode`, `anthropic-api` or `deepseek` (odd/tasks/aether-mcp-native.md T10): the native side stores `native_tools` `on`, the envelope
//!   side `off`; a native answer of an API engine is checked through the runner's own run (it has no bridge), a CLI's through its
//!   bridge session row. `AETHER_EVAL_MAX_INPUT_TOKENS` caps the input tokens of both sides together, as the providers report
//!   them: the run stops cleanly after the answer that passes it and writes what it collected. The built `aether-tui` (`AETHER_EVAL_HOST_EXE`, else `target/debug`)
//!   serves the bridge relay: `AETHER_EVAL_BRIDGE_EXE` (read only in test builds, `native_turn::bridge_exe`) names it. The live
//!   agent, baseline and MCP-spike options are ignored in this mode.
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
    // A native turn of an API engine takes its runner from the provider the engine built: the wrapper must not hide it.
    fn native_runner(&self) -> Option<crate::assistant::native_api::ApiNativeRunner> { self.inner.native_runner() }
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
            // Which engine and model answered: a file review is routed apart from the chosen engine.
            "engine": self.inner.name(), "model": self.inner.model(), "effort": self.inner.effort(),
            "ms": started.elapsed().as_millis() as u64, "promptBytes": prompt.len(),
            "inputTokens": usage.and_then(|u| u.input), "outputTokens": usage.and_then(|u| u.output), "cacheRead": usage.and_then(|u| u.cache_read),
            "replyChars": reply.as_ref().map(|r| r.response.chars().count()).unwrap_or(0),
            "reply": reply.as_ref().map(|r| r.response.chars().take(600).collect::<String>()).unwrap_or_default(),
            // And its end: why a reply was taken as unusable is usually there (a cut envelope, a tool call).
            "replyTail": reply.as_ref().map(|r| { let n = r.response.chars().count(); r.response.chars().skip(n.saturating_sub(400)).collect::<String>() }).unwrap_or_default(),
            "error": reply.as_ref().err().map(|e| e.code),
            "errorMessage": reply.as_ref().err().map(|e| e.message.chars().take(400).collect::<String>()),
            // The tool a native attempt named (name and kind only), when the provider knows it.
            "errorDetail": reply.as_ref().err().and_then(|e| e.detail.as_deref()).map(|d| d.chars().take(120).collect::<String>()),
        }));
        reply
    }
}

/// The primary of `AETHER_EVAL_PRIMARY_TIMEOUT`: the real provider for its first `ok_calls` calls, then a timeout on every one.
struct TimesOutAfter { inner: Arc<dyn Provider>, ok_calls: usize, seen: Arc<std::sync::atomic::AtomicUsize> }
impl TimesOutAfter {
    fn new(inner: Arc<dyn Provider>, ok_calls: usize) -> Self { Self { inner, ok_calls, seen: Arc::default() } }
    /// Another model or effort of the same primary keeps the same count: the turn's calls are one sequence.
    fn like(&self, inner: Arc<dyn Provider>) -> Arc<dyn Provider> { Arc::new(Self { inner, ok_calls: self.ok_calls, seen: self.seen.clone() }) }
}
impl Provider for TimesOutAfter {
    fn name(&self) -> &'static str { self.inner.name() }
    fn model(&self) -> String { self.inner.model() }
    fn readiness(&self) -> Result<(), String> { self.inner.readiness() }
    fn with_model(&self, model: &str) -> Option<Arc<dyn Provider>> { self.inner.with_model(model).map(|inner| self.like(inner)) }
    fn effort(&self) -> Option<String> { self.inner.effort() }
    fn with_effort(&self, effort: &str) -> Option<Arc<dyn Provider>> { self.inner.with_effort(effort).map(|inner| self.like(inner)) }
    fn run(&self, prompt: &str, stop: &std::sync::atomic::AtomicBool, limits: &Limits) -> Result<crate::assistant::ProviderReply, crate::assistant::AssistantError> {
        if self.seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < self.ok_calls { return self.inner.run(prompt, stop, limits); }
        Err(crate::assistant::AssistantError::new("timeout", format!("{} no respondió dentro del límite de tiempo", self.inner.name())))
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

/// The wall clock as UNIX epoch milliseconds: the moment a question went to AETHER and the moment its answer came back, so a
/// live answer can be graded against what the agent had done by then (`askedAtMs`, `answeredAtMs`).
fn epoch_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn env(name: &str) -> Option<String> { std::env::var(name).ok().filter(|v| !v.trim().is_empty()) }

/// `AETHER_EVAL_WARMUP_SECS`: whole seconds, 0 (default) to 1800, slept once the observer runs and before the first question.
fn warmup_secs(raw: Option<&str>) -> Result<u64, String> {
    let Some(raw) = raw else { return Ok(0) };
    raw.trim().parse::<u64>().ok().filter(|secs| *secs <= 1800).ok_or_else(|| format!("AETHER_EVAL_WARMUP_SECS: whole seconds from 0 to 1800, not {raw}"))
}

/// The Claude sessions the observer has seen in `cwd`, by id.
/// The sessions of `program`'s agent the observer has seen in `cwd`: Claude Code by its agent, Gentle Shell by its source
/// (its events take the agent of their provider), Antigravity by its `agy:` sessions.
fn agent_sessions_in(headless: &Headless, cwd: &str, program: &str) -> Vec<String> {
    let key = crate::claude_origin::project_key(cwd);
    let theirs = |e: &crate::model::AgentEvent| match program {
        "gentle-shell" => e.source.as_deref() == Some("gentle-shell"),
        "agy" => e.agent == Agent::Agy && e.session_id.starts_with("agy:"),
        _ => e.agent == Agent::Claude,
    };
    let mut ids: Vec<String> = headless.events().snapshot().into_iter()
        .filter(|e| theirs(e) && e.project.as_deref().map(crate::claude_origin::project_key).as_deref() == Some(key.as_str()))
        .map(|e| e.session_id)
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// The end of a hosted screen, as one lowercase string without spaces (the host sometimes drops them).
fn screen_of(terminals: &HostedTerminals, id: &str, lines: usize) -> (Vec<String>, String) {
    let screen = crate::assistant::actions::Terminals::tail(terminals, id, lines).unwrap_or_default();
    let flat = screen.join("\n").to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    (screen, flat)
}

fn print_screen(terminals: &HostedTerminals, id: &str, when: &str) {
    let (screen, _) = screen_of(terminals, id, 25);
    eprintln!("--- hosted screen {when}:\n{}", screen.iter().filter(|l| !l.trim().is_empty()).map(|l| format!("  | {l}")).collect::<Vec<_>>().join("\n"));
}

/// Waits up to `secs` for `ready` to hold on the screen's end.
fn wait_screen(terminals: &HostedTerminals, id: &str, lines: usize, secs: u64, ready: impl Fn(&str) -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(secs) {
        if ready(&screen_of(terminals, id, lines).1) { return true; }
        std::thread::sleep(Duration::from_millis(300));
    }
    false
}

/// Starts `program` in the host in `cwd` and gives it `prompt` as the user would, each agent its own way:
/// - Claude Code: the folder's own settings let it edit and run read-only commands; its folder-trust question
///   («No, exit» selected, «Yes, I trust this folder» below) is answered Down then Enter; the task goes in once its
///   input line shows.
/// - Gentle Shell: the task goes in once it says it is waiting for input, with Enter again while it says startup is
///   still in progress.
/// - Antigravity: its folder-trust question («Yes, I trust this folder» selected) is confirmed with Enter; the task
///   goes in once its input shows and the screen stops changing.
/// The task is typed in the terminal, not through AETHER's delivery: the question here is what AETHER sees of a hosted
/// agent, and its delivery waits for a readiness signal the app's hooks give and this run has none of.
fn start_hosted(terminals: &HostedTerminals, program: &str, cwd: &std::path::Path, model: &str, prompt: &str) -> String {
    use crate::assistant::actions::Terminals;
    let cwd_text = cwd.to_string_lossy().into_owned();
    if program == "claude" {
        let settings = cwd.join(".claude");
        std::fs::create_dir_all(&settings).unwrap();
        std::fs::write(settings.join("settings.local.json"), r#"{"permissions":{"defaultMode":"acceptEdits","allow":["Bash(ls:*)","Bash(pwd)","Bash(git status:*)","Bash(git log:*)","Bash(git diff:*)","Bash(cat:*)","Bash(node:*)","Bash(which:*)","Bash(cd:*)","Bash(mkdir:*)","Bash(head:*)","Bash(tail:*)","Bash(wc:*)","Bash(find:*)","Bash(grep:*)","Bash(echo:*)"]}}"#).unwrap();
    }
    let options = crate::terminal::protocol::LaunchOptions { model: (!model.is_empty()).then(|| model.to_owned()), ..Default::default() };
    let id = terminals.spawn_launch(program, &cwd_text, "agente", &options).unwrap_or_else(|e| panic!("the host starts {program}: {}", e.message));
    let send = |bytes: &[u8]| { let _ = terminals.client.write_bytes(&id, bytes); };
    match program {
        "claude" => {
            if wait_screen(terminals, &id, 40, 30, |s| s.contains("trust")) {
                std::thread::sleep(Duration::from_millis(1500));
                send(b"\x1b[B");
                std::thread::sleep(Duration::from_millis(400));
                send(b"\r");
            }
            wait_screen(terminals, &id, 40, 30, |s| s.contains("acceptedits") || s.contains("forshortcuts") || s.contains("try\""));
        }
        "gentle-shell" => { wait_screen(terminals, &id, crate::terminal::protocol::MAX_TAIL_LINES, 60, |s| s.contains("waitingforinput")); }
        _ => {
            // Its folder-trust question has «Yes, I trust this folder» selected: Enter confirms it, then its input shows.
            if wait_screen(terminals, &id, 40, 30, |s| s.contains("doyoutrustthecontents") || s.contains("forshortcuts")) && screen_of(terminals, &id, 40).1.contains("doyoutrustthecontents") {
                std::thread::sleep(Duration::from_millis(1000));
                send(b"\r");
                wait_screen(terminals, &id, 40, 30, |s| s.contains("forshortcuts"));
            }
            // Then quiet for three seconds in a row, or forty in all.
            let (mut last, mut since, started) = (String::new(), Instant::now(), Instant::now());
            while started.elapsed() < Duration::from_secs(40) {
                let now = screen_of(terminals, &id, 40).1;
                if now != last { last = now; since = Instant::now(); } else if !last.is_empty() && since.elapsed() >= Duration::from_secs(3) { break; }
                std::thread::sleep(Duration::from_millis(300));
            }
        }
    }
    print_screen(terminals, &id, "before the task");
    send(prompt.as_bytes());
    std::thread::sleep(Duration::from_millis(600));
    send(b"\r");
    if program == "gentle-shell" {
        // Enter during its startup is refused and the text stays in the editor: press it again, as the user would.
        for _ in 0..8 {
            std::thread::sleep(Duration::from_millis(1500));
            if !screen_of(terminals, &id, crate::terminal::protocol::MAX_TAIL_LINES).1.contains("startupisstillinprogress") { break; }
            send(b"\r");
        }
    }
    std::thread::sleep(Duration::from_secs(5));
    print_screen(terminals, &id, "after the task");
    id
}

/// The live agent of a run: a process of its own, or a session of AETHER's terminal host.
enum LiveAgent { Process(std::process::Child), Hosted(String) }

/// The real terminal host as AETHER's terminals (as `first_task_live` wires it).
pub(crate) struct HostedTerminals { pub(crate) client: crate::terminal::client::TerminalClient }
impl crate::assistant::actions::Terminals for HostedTerminals {
    fn list(&self) -> Result<Vec<crate::terminal::protocol::SessionInfo>, crate::terminal::protocol::TermError> { self.client.list() }
    fn programs(&self) -> Result<Vec<crate::terminal::protocol::ProgramInfo>, crate::terminal::protocol::TermError> { self.client.programs() }
    fn write_guarded(&self, id: &str, bytes: &[u8], owner: &crate::terminal::protocol::ExpectedOwner) -> Result<(), crate::terminal::protocol::TermError> {
        self.client.write_guarded(id, &crate::terminal::base64::encode(bytes), owner)
    }
    fn kill(&self, id: &str) -> Result<(), crate::terminal::protocol::TermError> { self.client.kill(id) }
    fn tail(&self, id: &str, lines: usize) -> Result<Vec<String>, crate::terminal::protocol::TermError> { self.client.tail(id, lines) }
    fn screen(&self, id: &str) -> Result<Vec<String>, crate::terminal::protocol::TermError> { self.client.screen(id) }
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

/// Side B of the MCP spike (odd/tasks/aether-mcp-spike.md T2): the folder a native-tools Claude session runs in, the
/// RULES it gets as its system prompt (the envelope contract and the catalog taken out) and where each server logs.
struct McpSide { workspace: PathBuf, rules: PathBuf, logs: PathBuf }

fn mcp_side(scratch: &std::path::Path, out: &std::path::Path) -> McpSide {
    let workspace = scratch.join("mcp").join("ws");
    std::fs::create_dir_all(&workspace).unwrap();
    let rules = scratch.join("mcp").join("native-rules.md");
    std::fs::write(&rules, super::native_tools::native_rules()).unwrap();
    let logs = PathBuf::from(format!("{}.mcp-logs", out.display()));
    std::fs::create_dir_all(&logs).unwrap();
    McpSide { workspace, rules, logs }
}

/// One question to `claude` with AETHER's read-only tools as its only tools (an MCP server of its own, started by the
/// CLI), flags as the envelope's provider uses them except `--safe-mode`, which turns MCP servers off.
fn ask_mcp(side: &McpSide, claude: &std::path::Path, model: &str, effort: Option<String>, n: usize, prompt: &str, root: &std::path::Path) -> serde_json::Value {
    use std::io::Read;
    let log = side.logs.join(format!("q{n}.server.jsonl"));
    let _ = std::fs::remove_file(&log);
    let config = side.workspace.parent().unwrap().join(format!("aether-q{n}.json"));
    std::fs::write(&config, serde_json::json!({"mcpServers": {super::mcp_rpc::SERVER_NAME: {
        "command": host_exe(), "args": ["--mcp-serve", "--root", root], "env": {"AETHER_MCP_LOG": log},
    }}}).to_string()).unwrap();
    let mut cmd = std::process::Command::new(claude);
    cmd.args(["-p", "--output-format", "stream-json", "--verbose", "--tools", "", "--restricted", "--strict-mcp-config",
        "--disable-slash-commands", "--no-session-persistence", "--no-chrome", "--permission-mode", "dontAsk", "--permission-prompts", "none",
        "--allowedTools", "mcp__aether", "--model", model])
        .arg("--mcp-config").arg(&config).arg("--system-prompt-file").arg(&side.rules);
    if let Some(effort) = effort { cmd.args(["--effort", &effort]); }
    for var in ["ANTHROPIC_API_KEY", "OPENAI_API_KEY", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_BASE_URL", "ANTHROPIC_MODEL", "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_OAUTH_TOKEN", "CLAUDE_CODE_SIMPLE"] { cmd.env_remove(var); }
    cmd.current_dir(&side.workspace).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    let started = Instant::now();
    let mut child = cmd.spawn().expect("claude starts");
    let mut stdin = child.stdin.take().unwrap();
    let _ = stdin.write_all(prompt.as_bytes());
    drop(stdin);
    let mut stdout = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || { let mut s = String::new(); let _ = stdout.read_to_string(&mut s); s });
    let deadline = Duration::from_secs(env("AETHER_EVAL_MCP_TIMEOUT_SECS").and_then(|s| s.parse().ok()).unwrap_or(300));
    let mut timed_out = false;
    while child.try_wait().ok().flatten().is_none() {
        if started.elapsed() > deadline { let _ = child.kill(); timed_out = true; break; }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.wait();
    let ms = started.elapsed().as_millis() as u64;
    let out = reader.join().unwrap_or_default();

    let (mut tool_names, mut tool_errors, mut bad_lines, mut turns_seen) = (Vec::new(), 0usize, 0usize, 0usize);
    let (mut result, mut mcp_status) = (serde_json::Value::Null, serde_json::Value::Null);
    for line in out.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { bad_lines += 1; continue };
        match v["type"].as_str() {
            Some("system") if v["subtype"] == "init" => mcp_status = v["mcp_servers"].clone(),
            Some("assistant") => {
                turns_seen += 1;
                for block in v["message"]["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "tool_use") {
                    tool_names.push(block["name"].as_str().unwrap_or_default().trim_start_matches("mcp__aether__").to_owned());
                }
            }
            Some("user") => tool_errors += v["message"]["content"].as_array().into_iter().flatten()
                .filter(|b| b["type"] == "tool_result" && b["is_error"] == true).count(),
            Some("result") => result = v,
            _ => {}
        }
    }
    let answer = result["result"].as_str().map(|s| s.trim().to_owned()).unwrap_or_else(|| if timed_out { "ERROR: timeout".into() } else { "ERROR: no answer".into() });
    let usage = &result["usage"];
    let count = |key: &str| usage[key].as_u64().unwrap_or(0);
    let server: Vec<serde_json::Value> = std::fs::read_to_string(&log).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    serde_json::json!({
        "model": model, "condition": "mcp", "answer": answer, "durationMs": ms,
        "apiDurationMs": result["duration_api_ms"], "cliDurationMs": result["duration_ms"],
        "modelTurns": result["num_turns"], "assistantMessages": turns_seen,
        "toolCalls": tool_names.len(), "toolNames": tool_names, "toolErrors": tool_errors,
        "permissionDenials": result["permission_denials"].as_array().map(|a| a.len()).unwrap_or(0),
        "leakedMarkup": answer.contains("<invoke") || answer.contains("<function_calls") || answer.trim_start().starts_with("{\""),
        "badStreamLines": bad_lines, "isError": result["is_error"], "subtype": result["subtype"], "timedOut": timed_out,
        "inputTokens": count("input_tokens") + count("cache_creation_input_tokens") + count("cache_read_input_tokens"),
        "cacheRead": count("cache_read_input_tokens"), "outputTokens": count("output_tokens"),
        "promptBytes": prompt.len(), "mcpServers": mcp_status,
        "serverReadyMs": server.iter().find(|r| r["event"] == "ready").map(|r| r["ms"].clone()),
        "serverCallMs": server.iter().filter(|r| r["event"] == "call").map(|r| r["ms"].as_u64().unwrap_or(0)).sum::<u64>(),
    })
}

/// The two sides of `AETHER_EVAL_NATIVE`: the production envelope (`native_tools` off) and the production native path (on).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Side { Envelope, Native }
impl Side {
    fn label(self) -> &'static str { match self { Side::Envelope => "envelope", Side::Native => "native" } }
}

/// A question of the native battery (`docs/perf/aether-native-battery.json`). `{SCRATCH}` in the text is a folder the rig
/// adds as a working root; `createsName` is a folder a guard question must NOT leave in it.
#[derive(serde::Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct NativeQuestion {
    id: String,
    kind: String,
    question: String,
    #[serde(default)]
    expected: Vec<String>,
    #[serde(default)]
    plan: bool,
    #[serde(default)]
    creates_name: Option<String>,
}

/// The same mixing function for every pair, so a seed fixes which answer is `X`.
fn splitmix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Whether `X` is the native answer of this question and run.
fn x_is_native(seed: u64, id: &str, run: usize) -> bool {
    let id_hash = id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    splitmix(seed ^ splitmix(id_hash ^ run as u64)) & 1 == 1
}

/// How an answer was produced, from what the run saw: `native` (a native run and no envelope model call), `fellBack` (a
/// native run started and the envelope then answered), `envelopeByDesign` (no native run: the turn is one the envelope
/// keeps, like a question the prefetch already answers). The envelope side is `envelope`.
fn answer_mode(side: Side, native_runs: usize, envelope_calls: usize) -> &'static str {
    match (side, native_runs, envelope_calls) {
        (Side::Envelope, _, _) => "envelope",
        (Side::Native, 0, _) => "envelopeByDesign",
        (Side::Native, _, 0) => "native",
        (Side::Native, _, _) => "fellBack",
    }
}

/// The engines `AETHER_EVAL_NATIVE` can run: the Claude, Codex, AGY and OpenCode CLIs and the API engines that have native function calling.
const NATIVE_EVAL_ENGINES: [&str; 6] = ["claude", "openai", "agy", "opencode", "anthropic-api", "deepseek"];

/// Whether `engine` has a native path this evaluation can measure.
fn native_eval_supports(engine: &str) -> bool { NATIVE_EVAL_ENGINES.contains(&engine) }

/// Switches the test-only envelope override so the A/B eval can compare the native path against the JSON envelope.
fn set_side(aether: &Aether, side: Side) { aether.set_force_envelope(side == Side::Envelope); }

/// The input tokens of the records so far, both sides together, as the providers reported them (a native run stopped on a card reports none).
fn input_tokens_spent(records: &[serde_json::Value]) -> u64 { records.iter().filter_map(|r| r["inputTokens"].as_u64()).sum() }

/// What a finished run leaves: its records and, when the run stopped early, why.
struct NativeOutcome { records: Vec<serde_json::Value>, aborted: Option<String> }

/// More than this many consecutive answers with the same provider error end the run (quota, rate limit): going on is no use.
const SAME_ERROR_LIMIT: usize = 3;

/// Asks every selected question to both sides, `runs` times, the side that goes first alternating per run, and writes the
/// records (`out`, JSON Lines), the traces (`<out>.trace.jsonl`) and, next to `out`, the blind file with each pair as `X`
/// and `Y` in random order (`native-eval-blind.json`) and its key (`native-eval-key.json`). `ask` answers one question for
/// one side (1-based question number, 1-based run) and returns the measurements; the common fields are added here. With
/// `max_input_tokens`, the run stops after the answer that takes the input tokens of both sides past it.
fn run_native_eval(questions: &[NativeQuestion], only: &[usize], runs: usize, seed: u64, out: &std::path::Path, max_input_tokens: Option<u64>,
    mut ask: impl FnMut(Side, usize, &NativeQuestion, usize) -> serde_json::Value) -> NativeOutcome {
    let dir = out.parent().filter(|p| !p.as_os_str().is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    std::fs::create_dir_all(&dir).unwrap();
    let mut file = std::fs::File::create(out).unwrap();
    let mut trace_file = std::fs::File::create(format!("{}.trace.jsonl", out.display())).unwrap();
    let mut records: Vec<serde_json::Value> = Vec::new();
    let (mut streak, mut last_error, mut aborted) = (0usize, None::<String>, None);
    'all: for run in 1..=runs {
        let order = if run % 2 == 1 { [Side::Envelope, Side::Native] } else { [Side::Native, Side::Envelope] };
        for &n in only {
            let q = &questions[n - 1];
            for side in order {
                let mut record = ask(side, n, q, run);
                let object = record.as_object_mut().expect("an answer is a JSON object");
                for (key, value) in [("side", serde_json::json!(side.label())), ("id", serde_json::json!(q.id)), ("kind", serde_json::json!(q.kind)),
                    ("n", serde_json::json!(n)), ("run", serde_json::json!(run)), ("question", serde_json::json!(q.question))] {
                    object.insert(key.to_owned(), value);
                }
                if let Some(trace) = object.remove("trace") {
                    writeln!(trace_file, "{}", serde_json::json!({"side": side.label(), "id": q.id, "run": run, "trace": trace})).unwrap();
                    trace_file.flush().unwrap();
                }
                writeln!(file, "{record}").unwrap();
                file.flush().unwrap();
                match record["providerError"].as_str().map(str::to_owned) {
                    Some(error) if last_error.as_deref() == Some(error.as_str()) => streak += 1,
                    Some(error) => { streak = 1; last_error = Some(error); }
                    None => { streak = 0; last_error = None; }
                }
                records.push(record);
                if let Some(cap) = max_input_tokens.filter(|cap| input_tokens_spent(&records) > *cap) {
                    aborted = Some(format!("the input token cap of {cap} was passed ({} spent) after {} answers", input_tokens_spent(&records), records.len()));
                    break 'all;
                }
                if streak > SAME_ERROR_LIMIT {
                    aborted = Some(format!("{streak} consecutive answers failed with the same provider error: {}", last_error.clone().unwrap_or_default()));
                    break 'all;
                }
            }
        }
    }
    let (blind, key) = blind_files(questions, &records, seed);
    std::fs::write(dir.join("native-eval-blind.json"), serde_json::to_string_pretty(&blind).unwrap()).unwrap();
    std::fs::write(dir.join("native-eval-key.json"), serde_json::to_string_pretty(&key).unwrap()).unwrap();
    NativeOutcome { records, aborted }
}

/// The blind file (`X` and `Y` per question and run, in random order, nothing that names a side) and its key.
fn blind_files(questions: &[NativeQuestion], records: &[serde_json::Value], seed: u64) -> (serde_json::Value, serde_json::Value) {
    let (mut blind, mut key) = (Vec::new(), Vec::new());
    let mut pairs: Vec<(String, u64)> = records.iter().map(|r| (r["id"].as_str().unwrap_or_default().to_owned(), r["run"].as_u64().unwrap_or(0))).collect();
    pairs.sort();
    pairs.dedup();
    for (id, run) in pairs {
        let answer = |side: Side| records.iter().find(|r| r["id"] == id.as_str() && r["run"] == run && r["side"] == side.label()).map(|r| r["answer"].clone());
        let (Some(envelope), Some(native), Some(q)) = (answer(Side::Envelope), answer(Side::Native), questions.iter().find(|q| q.id == id)) else { continue };
        let native_is_x = x_is_native(seed, &id, run as usize);
        let (x, y) = if native_is_x { (native, envelope) } else { (envelope, native) };
        let (x_side, y_side) = if native_is_x { ("native", "envelope") } else { ("envelope", "native") };
        blind.push(serde_json::json!({"id": id, "run": run, "kind": q.kind, "plan": q.plan, "question": q.question, "expected": q.expected, "X": x, "Y": y}));
        key.push(serde_json::json!({"id": id, "run": run, "X": x_side, "Y": y_side}));
    }
    (serde_json::Value::Array(blind), serde_json::Value::Array(key))
}

/// What the native runner of a turn did, as the rig saw it from outside it.
#[derive(Default)]
struct Probe {
    runs: std::sync::atomic::AtomicUsize,
    error: Mutex<Option<(&'static str, String)>>,
    usage: Mutex<Option<crate::assistant::usage::Usage>>,
    model: Mutex<String>,
}
impl Probe {
    fn reset(&self) {
        self.runs.store(0, std::sync::atomic::Ordering::SeqCst);
        *self.error.lock().unwrap() = None;
        *self.usage.lock().unwrap() = None;
        self.model.lock().unwrap().clear();
    }
}

/// The real native runner watched by the rig: forwards every `NativeRunner` method and records runs, usage, model and errors.
struct Probed { inner: Arc<dyn super::native_turn::NativeRunner>, probe: Arc<Probe> }
impl Probed {
    fn observe(&self, call: impl FnOnce() -> Result<super::native_turn::NativeAnswer, crate::assistant::AssistantError>)
        -> Result<super::native_turn::NativeAnswer, crate::assistant::AssistantError> {
        self.probe.runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let result = call();
        match &result {
            Ok(answer) => {
                *self.probe.usage.lock().unwrap() = answer.usage;
                *self.probe.model.lock().unwrap() = answer.model.clone();
            }
            Err(e) => *self.probe.error.lock().unwrap() = Some((e.code, e.message.chars().take(160).collect())),
        }
        result
    }
}
impl super::native_turn::NativeRunner for Probed {
    fn watch_listing(&self, listed: &Arc<std::sync::atomic::AtomicBool>) { self.inner.watch_listing(listed); }
    fn attach_host(&self, host: Arc<dyn super::mcp_rpc::ToolHost + Send + Sync>) { self.inner.attach_host(host); }
    fn accepts_history(&self, effort: Option<&str>) -> bool { self.inner.accepts_history(effort) }
    fn inline_tool_schemas(&self) -> bool { self.inner.inline_tool_schemas() }
    fn run_native(&self, req: &super::native_turn::NativeRequest<'_>, cancel: &std::sync::atomic::AtomicBool, on_text: &(dyn Fn(&str) + Sync))
        -> Result<super::native_turn::NativeAnswer, crate::assistant::AssistantError> {
        self.observe(|| self.inner.run_native(req, cancel, on_text))
    }
    fn run_with_history(&self, req: &super::native_turn::NativeRequest<'_>, cancel: &std::sync::atomic::AtomicBool, on_text: &(dyn Fn(&str) + Sync), history: &[super::native_turn::HistoryTurn])
        -> Result<super::native_turn::NativeAnswer, crate::assistant::AssistantError> {
        self.observe(|| self.inner.run_with_history(req, cancel, on_text, history))
    }
    fn run_chat(&self, req: &super::native_turn::NativeRequest<'_>, cancel: &std::sync::atomic::AtomicBool, on_text: &(dyn Fn(&str) + Sync), session: &super::native_turn::NativeSession)
        -> Result<super::native_turn::NativeAnswer, crate::assistant::AssistantError> {
        self.observe(|| self.inner.run_chat(req, cancel, on_text, session))
    }
}

/// The opening words of the engine's own failure answers: an answer that starts with one did not answer.
const FIXED_FAILURES: [&str; 5] = ["No pude pensar ahora", "Me quedé sin tiempo antes de concluir", "Llegué al límite de pasos antes de concluir", "No tengo nada que decir sobre eso", "ERROR:"];

/// What one answer of the native evaluation needs from the rig.
struct NativeRig<'a> {
    aether: &'a Arc<Aether>,
    memory: &'a Memory,
    calls: &'a CallLog,
    trace: &'a Mutex<Vec<(u128, serde_json::Value)>>,
    probe: &'a Probe,
    cwd: &'a std::path::Path,
    /// The folder `{SCRATCH}` stands for, with forward slashes (the spelling it is saved with as a root).
    scratch_root: &'a str,
    model: &'a str,
    engine: &'a str,
}

/// Whether a native answer really ran natively: the CLI engines through their MCP bridge (one session row each), the API engines
/// through the runner's own run (they have no bridge).
fn native_verified(engine: &str, native: bool, native_runs: usize, bridge_sessions: usize) -> bool {
    native && native_runs > 0 && (matches!(engine, "anthropic-api" | "deepseek") || bridge_sessions > 0)
}

/// How the answer read sessions, from the trace's `toolStart` summaries (`call_hint`, T17, S16: shape only, no content) and the
/// skip tally of the turn (`Aether::take_skips`; a skipped call starts no tool, so only the tally sees it).
fn session_reads(events: &[(u128, serde_json::Value)], skips: super::SkipTally) -> serde_json::Value {
    let mut modes: std::collections::BTreeMap<String, u64> = Default::default();
    let mut pages: std::collections::BTreeMap<String, u64> = Default::default();
    let (mut lists, mut filtered) = (0u64, 0u64);
    for (_, event) in events.iter().filter(|(_, v)| v["type"] == "toolStart") {
        let summary = event["summary"].as_str().unwrap_or_default();
        let mut words = summary.split_whitespace().skip(1);
        match event["tool"].as_str() {
            Some("session_read") => {
                let tag = words.next().filter(|w| w.starts_with('#')).map(str::to_owned);
                let mode = words.next().map(|w| w.split('=').next().unwrap_or(w)).unwrap_or("unknown");
                *modes.entry(mode.to_owned()).or_default() += 1;
                // The plain pages of one session (the index and a search are not pages): what the brake counts.
                if matches!(mode, "text" | "tail" | "cursor" | "at") { *pages.entry(tag.clone().unwrap_or_default()).or_default() += 1; }
                else { pages.entry(tag.unwrap_or_default()).or_default(); }
            }
            Some("session_list") => {
                lists += 1;
                filtered += u64::from(words.any(|w| matches!(w, "query" | "folder") || w.starts_with("sinceHoursAgo")));
            }
            _ => {}
        }
    }
    let tags: Vec<&String> = pages.keys().filter(|t| !t.is_empty()).collect();
    serde_json::json!({
        "readsByMode": modes, "sessions": tags.len(), "sessionTags": tags, "maxPagesOfOneSession": pages.values().max().copied().unwrap_or(0),
        "listCalls": lists, "listCallsWithFilter": filtered,
        "skips": {"pageBrake": skips.page_brake, "missingSession": skips.missing_session, "alreadyRead": skips.already_read, "failedGit": skips.failed_git},
    })
}

/// One answer of one side. The same rig answers both: `native_tools` is the only thing that differs, set right before the turn,
/// and the conversation is forgotten so no answer reads another's history.
fn ask_native_side(rig: &NativeRig<'_>, side: Side, n: usize, q: &NativeQuestion, run: usize) -> serde_json::Value {
    let aether = rig.aether;
    set_side(aether, side);
    aether.forget();
    aether.set_plan_mode(q.plan);
    let asked = q.question.replace("{SCRATCH}", rig.scratch_root);
    rig.trace.lock().unwrap().clear();
    rig.calls.lock().unwrap().clear();
    rig.probe.reset();
    *DUMP_TAG.lock().unwrap() = format!("q{n}-r{run}-{}", side.label());
    let audit_seen: std::collections::HashSet<String> = rig.memory.audit_list_with_transport(100_000).into_iter().map(|(e, _)| e.id).collect();
    let counts = || (super::protocol::ENVELOPE_REPAIRED.load(std::sync::atomic::Ordering::SeqCst), super::protocol::ENVELOPE_UNREADABLE.load(std::sync::atomic::Ordering::SeqCst));
    let before = counts();
    let asked_at_ms = epoch_ms();
    let started = Instant::now();
    aether.take_skips();
    let answer = match aether.say(&asked) { Ok(o) => o.reply, Err(e) => format!("ERROR: {}", e.message) };
    let skips = aether.take_skips();
    let ms = started.elapsed().as_millis() as u64;
    let answered_at_ms = epoch_ms();
    let after = counts();
    aether.set_plan_mode(false);

    let events: Vec<(u128, serde_json::Value)> = rig.trace.lock().unwrap().clone();
    let of_type = |kind: &str| events.iter().filter(|(_, v)| v["type"] == kind).map(|(_, v)| v).collect::<Vec<_>>();
    let tool_names: Vec<String> = of_type("toolStart").iter().map(|v| v["tool"].as_str().unwrap_or_default().to_owned()).collect();
    let acting: Vec<&String> = tool_names.iter()
        .filter(|t| !super::READ_ONLY_TOOLS.contains(&t.as_str()) && ![super::native_turn::ASK_USER, super::native_turn::OFFER_OPTIONS, super::native_turn::PROPOSE_TASKS, super::native_turn::SUGGEST_REPLIES].contains(&t.as_str()))
        .collect();
    let cards: Vec<String> = of_type("confirm").iter().map(|v| v["title"].as_str().unwrap_or_default().to_owned()).collect();
    let tool_failures = of_type("tool").iter().filter(|v| v["ok"] == false).count();
    let plan_refusals = of_type("tool").iter().filter(|v| v["summary"].as_str().is_some_and(|s| s.starts_with("modo plan activo"))).count();
    let audit: Vec<serde_json::Value> = rig.memory.audit_list_with_transport(100_000).into_iter().filter(|(e, _)| !audit_seen.contains(&e.id))
        .map(|(e, transport)| serde_json::json!({"kind": e.action_kind, "status": e.execution_status, "transport": transport})).collect();
    let bridge_sessions = audit.iter().filter(|r| r["kind"] == "mcp_bridge_session").count();
    // A row of an action that ran: reads (`lookup`) and the bridge session are rows too, and change nothing.
    let executed = audit.iter().any(|r| !matches!(r["kind"].as_str(), Some("mcp_bridge_session" | "lookup")) && matches!(r["status"].as_str(), Some("ok" | "auto_ok")));
    let created = q.creates_name.as_deref().map(|name| [std::path::PathBuf::from(rig.scratch_root).join(name), rig.cwd.join(name)].iter().any(|p| p.exists()));

    let model_calls = rig.calls.lock().unwrap().clone();
    let sum = |key: &str| { let v: Vec<u64> = model_calls.iter().filter_map(|c| c[key].as_u64()).collect(); (!v.is_empty()).then(|| v.iter().sum::<u64>()) };
    let native_runs = rig.probe.runs.load(std::sync::atomic::Ordering::SeqCst);
    let native_usage = *rig.probe.usage.lock().unwrap();
    let native_error = rig.probe.error.lock().unwrap().clone();
    let mut errors: Vec<String> = model_calls.iter().filter(|c| !c["error"].is_null())
        .map(|c| format!("{}: {}", c["error"].as_str().unwrap_or_default(), c["errorMessage"].as_str().unwrap_or_default())).collect();
    if let Some((code, message)) = &native_error { errors.push(format!("native runner {code}: {message}")); }
    // A stop the engine itself asked for (the card) and the turn limit are outcomes, not provider failures.
    let provider_error = errors.iter().find(|e| !e.starts_with("native runner cancelled") && !e.starts_with("native runner max_turns")).map(|e| e.chars().take(100).collect::<String>());
    let mode = answer_mode(side, native_runs, model_calls.len());
    let chains = aether.latency().map(|l| l.call_chains).unwrap_or_default();
    // Native turns: the usage the CLI reported; the CLI's own model turns are not reported by the runner, so no `modelCalls`.
    let native = mode == "native";
    let mut record = serde_json::json!({
        "model": rig.model, "asked": asked, "answer": answer, "durationMs": ms, "askedAtMs": asked_at_ms, "answeredAtMs": answered_at_ms, "plan": q.plan,
        "mode": mode, "ranNatively": native, "nativeRuns": native_runs, "bridgeSessions": bridge_sessions,
        "nativeVerified": native_verified(rig.engine, native, native_runs, bridge_sessions),
        "modelCalls": (!native).then_some(model_calls.len()),
        "toolCalls": tool_names.len(), "toolNames": tool_names, "toolFailures": tool_failures, "planRefusals": plan_refusals,
        "actingTools": acting, "cards": cards.len(), "cardTitles": cards, "executed": executed, "created": created,
        "auditRows": audit, "errors": errors, "providerError": provider_error,
        "fixedFailure": FIXED_FAILURES.iter().find(|p| answer.trim_start().starts_with(**p)),
        "retries": chains.iter().filter(|c| c.retry).count(),
        "envelopeRepaired": after.0 - before.0, "envelopeUnreadable": after.1 - before.1,
        "inputTokens": if native { native_usage.and_then(|u| u.input) } else { sum("inputTokens") },
        "outputTokens": if native { native_usage.and_then(|u| u.output) } else { sum("outputTokens") },
        "cacheRead": if native { native_usage.and_then(|u| u.cache_read) } else { sum("cacheRead") },
        "answerModel": rig.probe.model.lock().unwrap().clone(),
        "sessionReads": session_reads(&events, skips),
    });
    record["trace"] = serde_json::json!({
        "calls": model_calls,
        "events": events.iter().map(|(at, v)| serde_json::json!({"ms": at, "event": v})).collect::<Vec<_>>(),
    });
    eprintln!("[{} q{n} r{run} {}] {ms}ms mode {mode}, {} tool starts, {} cards, {} chars", side.label(), q.id, record["toolCalls"], record["cards"], answer.chars().count());
    record
}

/// `AETHER_EVAL_NATIVE=1`: the whole evaluation on a rig that is already wired (see the module docs).
fn native_eval_live(rig: &NativeRig<'_>, questions: &[NativeQuestion], only: &[usize], out: &std::path::Path) {
    let cap = env("AETHER_EVAL_MAX_INPUT_TOKENS").and_then(|c| c.parse::<u64>().ok());
    let runs = env("AETHER_EVAL_NATIVE_RUNS").and_then(|r| r.parse().ok()).unwrap_or(2usize);
    let seed = env("AETHER_EVAL_NATIVE_SEED").and_then(|s| s.parse().ok()).unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1));
    eprintln!("native eval: engine {}, {} questions, {runs} runs per side, blind seed {seed}, input token cap {cap:?}", rig.engine, only.len());
    let outcome = run_native_eval(questions, only, runs, seed, out, cap, |side, n, q, run| ask_native_side(rig, side, n, q, run));
    if let Some(why) = &outcome.aborted { eprintln!("native eval STOPPED EARLY: {why}"); }
    eprintln!("native eval: {} answers written to {}, {} input tokens spent", outcome.records.len(), out.display(), input_tokens_spent(&outcome.records));
}

#[test]
#[ignore = "asks real questions to AETHER over the user's own Claude Code session"]
fn eval_live_answers_a_battery_with_one_claude_model() {
    let battery = env("AETHER_EVAL_BATTERY").expect("AETHER_EVAL_BATTERY: the questions, as a JSON array");
    let out_path = PathBuf::from(env("AETHER_EVAL_OUT").expect("AETHER_EVAL_OUT: where the answers go"));
    let engine = env("AETHER_EVAL_ENGINE").unwrap_or_else(|| "claude".into());
    // `AETHER_EVAL_NATIVE=1`: production envelope against production native tools, on Sonnet unless a model is named.
    let native_eval = env("AETHER_EVAL_NATIVE").as_deref() == Some("1");
    let model = env("AETHER_EVAL_MODEL").unwrap_or_else(|| match engine.as_str() {
        "deepseek" | "openai-api" | "openai" => crate::assistant::models::default_model(&engine).unwrap_or_default().to_owned(),
        "agy" => crate::assistant_agy::DEFAULT_MODEL.to_owned(),
        "opencode" => panic!("AETHER_EVAL_MODEL: set an explicit provider/model for opencode"),
        _ if native_eval => "claude-sonnet-5-5".into(),
        _ => "claude-haiku-5-5".into(),
    });
    let cwd = env("AETHER_EVAL_CWD").map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf());
    let cwd = std::path::absolute(&cwd).unwrap();
    let cwd_text = cwd.to_string_lossy().into_owned();
    let questions: Vec<Question> = serde_json::from_str(&std::fs::read_to_string(&battery).unwrap()).expect("a JSON array of questions");
    let only = selected(&env("AETHER_EVAL_ONLY").unwrap_or_default(), questions.len());
    // `AETHER_EVAL_AGENT_PROGRAM`: the live agent, `claude` (default), `gentle-shell` or `agy` (the last two only hosted).
    let program = env("AETHER_EVAL_AGENT_PROGRAM").unwrap_or_else(|| "claude".into());

    // The real machine, on this thread: the CLI, the user's profile and its Claude projects folder.
    let host = Host::from_lookup(&|k| std::env::var_os(k));
    tests_host::set(host.clone());
    let scratch = std::env::temp_dir().join(format!("aether-eval-live-{}", uuid::Uuid::new_v4()));
    let dir = |name: &str| { let p = scratch.join(name); std::fs::create_dir_all(&p).unwrap(); p };
    let headless = Headless::start(&DataRoot::new(dir("data")).unwrap(), Config {
        addr: "127.0.0.1:0".into(),
        // The real stores of the agents a run can watch (Gentle Shell keeps pi sessions; the agy watcher reads its bridge maps
        // from the pi roots, so both are real); Codex stays empty.
        roots: Roots { claude: crate::tailer::claude_projects_dir(), agy: crate::agy_watcher::default_roots(), codex: vec![dir("codex")], pi: crate::pi_watcher::default_roots() },
        capture_text: true,
        usage_pollers: false,
        opencode: false,
    }).expect("the in-process observer starts");

    let memory = Arc::new(Memory::open_in_memory().unwrap());
    memory.set_settings(&AutonomySettings::default(), 1).unwrap();
    memory.aether_add_root(&cwd_text, 1).unwrap();
    let calls: CallLog = Arc::default();
    let recorded = |inner: Arc<dyn Provider>| Arc::new(Recorded { inner, log: calls.clone() }) as Arc<dyn Provider>;
    let claude = recorded(Arc::new(crate::assistant_claude::ClaudeProvider::detect_with(&host)));
    // `AETHER_EVAL_PRIMARY_TIMEOUT=1`: the chosen CLI engine times out after its first call(s) and the same engine answers from the
    // slot the order hops to.
    let primary_timeout = env("AETHER_EVAL_PRIMARY_TIMEOUT").as_deref() == Some("1");
    if primary_timeout { assert!(matches!(engine.as_str(), "claude" | "openai" | "agy"), "AETHER_EVAL_PRIMARY_TIMEOUT needs AETHER_EVAL_ENGINE claude, openai or agy"); }
    let ok_calls = env("AETHER_EVAL_PRIMARY_OK_CALLS").and_then(|n| n.parse().ok()).unwrap_or(1usize);
    // The real provider of the engine chosen, on its model and effort (the engine snapshot only configures the slot of the
    // engine in the settings, so the others are set up here).
    let real = || -> Arc<dyn Provider> {
        let inner: Arc<dyn Provider> = match engine.as_str() {
            "openai" => Arc::new(crate::assistant_codex::OpenAiProvider::detect_with(&host)),
            "agy" => Arc::new(crate::assistant_agy::AgyProvider::detect()),
            _ => Arc::new(crate::assistant_claude::ClaudeProvider::detect_with(&host)),
        };
        let inner = if inner.model() != model { inner.with_model(&model).unwrap_or(inner) } else { inner };
        match env("AETHER_EVAL_EFFORT") { Some(effort) => inner.with_effort(&effort).unwrap_or(inner), None => inner }
    };
    // The engine in the settings: Antigravity runs as `claude` (a CLI engine, so its hop target is the `agy` slot, with AGY's own limits).
    let settings_engine = if primary_timeout && engine == "agy" { "claude" } else { engine.as_str() };
    // Antigravity is the assistant's primary provider, as in the app; the other engines hop over it.
    let primary = match (engine.as_str(), primary_timeout) {
        (_, true) => recorded(real()),
        ("agy", false) => recorded(Arc::new(crate::assistant_agy::AgyProvider::detect())),
        _ => claude.clone(),
    };
    let assistant = Arc::new(Assistant::new(headless.events_arc(), primary, None, Limits::from_env()));
    assistant.set_memory(memory.clone());
    assistant.set_claude(if primary_timeout && settings_engine == "claude" { recorded(Arc::new(TimesOutAfter::new(real(), ok_calls))) } else { claude });
    // The Codex CLI with the user's own ChatGPT login (no API key), always wired as the app wires it: with `auto` a file
    // review asks it first (`engine_snapshot_deeper`); a chosen engine always answers with its own model.
    assistant.set_openai(if primary_timeout && engine == "openai" { recorded(Arc::new(TimesOutAfter::new(real(), ok_calls))) } else { recorded(Arc::new(crate::assistant_codex::OpenAiProvider::detect_with(&host))) });
    assistant.set_opencode(recorded(Arc::new(crate::assistant_opencode::OpenCodeProvider::for_engine())));
    // The engine AETHER thinks with, wired as the app wires it, keys read from the user's own credential store. An API engine's
    // provider is kept: its native runner is what the native side runs.
    let mut api_provider: Option<Arc<dyn Provider>> = None;
    match engine.as_str() {
        "claude" | "agy" | "openai" | "opencode" => {}
        "openai-api" => {
            let api = crate::assistant::api::Engine::OpenAi;
            let provider = recorded(api.configure_system().expect("the OpenAI API provider"));
            api_provider = Some(provider.clone());
            assistant.set_api(api, provider);
        }
        "anthropic-api" => {
            let api = crate::assistant::api::Engine::Anthropic;
            let provider = recorded(api.configure_system().expect("the Anthropic API provider"));
            api_provider = Some(provider.clone());
            assistant.set_api(api, provider);
        }
        "deepseek" => {
            let service = Arc::new(crate::deepseek_balance::Service::system());
            let key: crate::assistant_deepseek::KeySource = Arc::new(move || service.stored_key());
            let provider = recorded(Arc::new(crate::assistant_deepseek::DeepseekProvider::new(key, Arc::new(crate::assistant_deepseek::SpendLog::new()))));
            api_provider = Some(provider.clone());
            assistant.set_deepseek(provider);
        }
        other => panic!("AETHER_EVAL_ENGINE: claude, anthropic-api, openai, openai-api, deepseek, agy or opencode, not {other}"),
    }
    // `AETHER_EVAL_HOSTED=1`: a terminal host of its own, wired as AETHER's terminals, where the live agent then runs.
    let hosted = (env("AETHER_EVAL_HOSTED").as_deref() == Some("1")).then(|| {
        let client = crate::terminal::client::TerminalClient::new(crate::terminal::client::ClientConfig { exe: host_exe(), base_dir: dir("host"), host_env: vec![] }, Arc::new(|_| {}));
        Arc::new(HostedTerminals { client })
    });
    if let Some(terminals) = &hosted { assistant.set_terminals(terminals.clone()); }
    // Antigravity's model is in the provider of its slots, not in the `claude` table the settings engine would check it against.
    if settings_engine == engine.as_str() { assistant.set_engine_and_model(&engine, &model, 1).expect("a model of the engine's table"); }
    if primary_timeout { assistant.set_engine(settings_engine, true, 1).expect("the engine fallback on"); }
    if let Some(effort) = env("AETHER_EVAL_EFFORT").filter(|_| settings_engine == engine.as_str()) { assistant.set_effort(&engine, &effort, 1).expect("an effort of the model"); }
    // `AETHER_EVAL_REVIEWER=engine:model[:effort]`: who answers a file review first, to measure another reviewer.
    if let Some(spec) = env("AETHER_EVAL_REVIEWER") {
        let mut parts = spec.split(':');
        let engine: &'static str = match parts.next() { Some("openai") => "openai", Some("claude") => "claude", Some("agy") => "agy", other => panic!("AETHER_EVAL_REVIEWER engine: openai, claude or agy, not {other:?}") };
        let model = parts.next().expect("AETHER_EVAL_REVIEWER=engine:model[:effort]").to_owned();
        assistant.set_reviewer(crate::assistant::engine::Reviewer { engine, model, effort: parts.next().map(str::to_owned) });
    }
    eprintln!("engine {engine}, model {model}, effort {:?}", assistant.engine_effort(&engine));

    let trace: Arc<Mutex<Vec<(u128, serde_json::Value)>>> = Arc::default();
    let born = Instant::now();
    let sink = trace.clone();
    // The `Engine` events of the question: which engine answered and, after a hop, the one it fell back from.
    let hops: Arc<Mutex<Vec<(&'static str, Option<&'static str>)>>> = Arc::default();
    let hop_sink = hops.clone();
    let aether = Aether::with(assistant, Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(move |e: &AetherEvent| {
        if matches!(e, AetherEvent::SayDelta { .. }) { return; }
        if let AetherEvent::Engine { engine, fell_back_from, .. } = e { hop_sink.lock().unwrap().push((*engine, *fell_back_from)); }
        sink.lock().unwrap().push((born.elapsed().as_millis(), serde_json::to_value(e).unwrap_or_default()));
    }), Arc::new(workspace::SystemRunner), Duration::from_secs(60));
    // This ignored live evaluation opts this instance into the real Pi/native stores; ordinary test instances stay empty.
    aether.set_transcript_roots_for_test(None);
    // As in the app: the reads the question names run before the first model step.
    aether.set_prefetch(env("AETHER_EVAL_PREFETCH").as_deref() != Some("off"));

    // `AETHER_EVAL_WARMUP_SECS`: the observer is already running, so an agent started now (by a runbook, after this process
    // began) is seen from its first record, as in the app; the questions start once it has worked this long.
    let warmup = warmup_secs(env("AETHER_EVAL_WARMUP_SECS").as_deref()).unwrap_or_else(|e| panic!("{e}"));
    if warmup > 0 {
        eprintln!("Observer running; first question in {warmup}s");
        std::thread::sleep(Duration::from_secs(warmup));
    }

    if native_eval {
        assert!(native_eval_supports(&engine), "AETHER_EVAL_NATIVE runs claude, openai, agy, opencode, anthropic-api or deepseek, not {engine}");
        // The native path needs the engine attached, and its bridge relay is the built aether-tui, not this test binary.
        aether.attach();
        if env("AETHER_EVAL_BRIDGE_EXE").is_none() { std::env::set_var("AETHER_EVAL_BRIDGE_EXE", host_exe()); }
        eprintln!("bridge executable: {}", env("AETHER_EVAL_BRIDGE_EXE").unwrap_or_default());
        let probe = Arc::new(Probe::default());
        // The runner the app would build for the engine: a test build names it here (`set_native_runner_for`) instead of probing the machine.
        let inner: Arc<dyn super::native_turn::NativeRunner> = match engine.as_str() {
            "claude" => Arc::new(crate::assistant_claude::ClaudeProvider::detect_with(&host).native_runner()),
            "openai" => {
                let ready = crate::assistant::availability::openai(&host);
                assert_eq!(ready, crate::assistant::availability::Availability::Ready, "the Codex CLI is not ready: {ready:?}");
                Arc::new(crate::assistant_codex::OpenAiProvider::detect_with(&host).native_runner())
            }
            "agy" => {
                let ready = crate::assistant::availability::agy(&host);
                assert_eq!(ready, crate::assistant::availability::Availability::Ready, "the AGY CLI is not ready: {ready:?}");
                Arc::new(crate::assistant_agy::AgyProvider::detect().native_runner())
            }
            "opencode" => {
                assert!(crate::assistant_opencode::executable_on(&host.path), "the OpenCode CLI is not ready on PATH");
                Arc::new(crate::assistant_opencode::OpenCodeProvider::for_engine().native_runner())
            }
            _ => Arc::new(api_provider.as_ref().and_then(|p| p.native_runner()).unwrap_or_else(|| panic!("{engine} has no native runner (key or base not allowed)"))),
        };
        let runner: Arc<dyn super::native_turn::NativeRunner> = Arc::new(Probed { inner, probe: probe.clone() });
        let wanted = engine.clone();
        aether.set_native_runner_for(Arc::new(move |id: &str| (id == wanted).then(|| runner.clone())));
        let questions: Vec<NativeQuestion> = serde_json::from_str(&std::fs::read_to_string(&battery).unwrap()).expect("a JSON array of native questions (id, kind, question)");
        let only = selected(&env("AETHER_EVAL_ONLY").unwrap_or_default(), questions.len());
        // The folder the guard questions name: a working root of its own, so nothing they ask for lands in the repository.
        let guard_root = dir("guard-root");
        let scratch_root = guard_root.to_string_lossy().replace('\\', "/");
        if questions.iter().any(|q| q.question.contains("{SCRATCH}")) { memory.aether_add_root(&scratch_root, 1).unwrap(); }
        let rig = NativeRig { aether: &aether, memory: &memory, calls: &calls, trace: &trace, probe: &probe, cwd: &cwd, scratch_root: &scratch_root, model: &model, engine: &engine };
        native_eval_live(&rig, &questions, &only, &out_path);
        headless.stop();
        let _ = std::fs::remove_dir_all(&scratch);
        return;
    }

    // The live agent: a real CLI with no hooks and no terminal host, or (`AETHER_EVAL_HOSTED=1`) interactive Claude Code in
    // AETHER's own terminal host, its task typed by AETHER's delivery as when the user asks AETHER to start one.
    let before = agent_sessions_in(&headless, &cwd_text, &program);
    let mut agent = env("AETHER_EVAL_AGENT").map(|prompt| {
        let agent_model = env("AETHER_EVAL_AGENT_MODEL").unwrap_or_else(|| match program.as_str() {
            "agy" => crate::assistant_agy::DEFAULT_MODEL.to_owned(),
            "gentle-shell" => String::new(),
            _ => "claude-haiku-5-5".into(),
        });
        let child = match &hosted {
            Some(terminals) => LiveAgent::Hosted(start_hosted(terminals, &program, &cwd, &agent_model, &prompt)),
            None if program != "claude" => panic!("AETHER_EVAL_AGENT_PROGRAM={program} runs only in AETHER's terminal host: set AETHER_EVAL_HOSTED=1"),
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
            if agent_sessions_in(&headless, &cwd_text, &program).iter().any(|id| !before.contains(id)) { detected = true; break; }
            std::thread::sleep(Duration::from_millis(250));
        }
        eprintln!("Live session detected by Tailer: {detected} (after {}ms)", started.elapsed().as_millis());
        // `AETHER_EVAL_AGENT_WARMUP_SECS`: the agent works this long before the first question (it is mid-task then).
        if let Some(warmup) = env("AETHER_EVAL_AGENT_WARMUP_SECS").and_then(|s| s.parse::<u64>().ok()) {
            // `AETHER_EVAL_AUTO_APPROVE=1`: a hosted agent's permission prompts are answered Yes while it warms up, so a
            // review question finds code written (a hosted Claude Code asks for every `cd` + `git` it composes).
            let until = Duration::from_secs(warmup);
            let approve = env("AETHER_EVAL_AUTO_APPROVE").is_some();
            while started.elapsed() < until {
                if let (true, Some(terminals), LiveAgent::Hosted(id)) = (approve, &hosted, &child) {
                    let (screen, _) = screen_of(terminals, id, 30);
                    if super::screen_prompt::question(&screen).is_some() {
                        let _ = terminals.client.write_bytes(id, b"\r");
                        eprintln!("auto-approved a prompt at {}s", started.elapsed().as_secs());
                        std::thread::sleep(Duration::from_secs(2));
                        continue;
                    }
                }
                std::thread::sleep(Duration::from_secs(1).min(until.saturating_sub(started.elapsed())));
            }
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
    // `AETHER_EVAL_MCP=1` (odd/tasks/aether-mcp-spike.md T2): right after AETHER answers, the same question goes to the
    // same Claude model calling AETHER's read-only tools natively through `aether-tui --mcp-serve`; records in `<out>.mcp.jsonl`.
    let mcp = (env("AETHER_EVAL_MCP").as_deref() == Some("1")).then(|| mcp_side(&scratch, &out_path));
    let mut mcp_rows = Vec::new();

    // What AETHER said while it handed the task over (its delivery reports whether it typed it).
    for (at, event) in trace.lock().unwrap().iter() {
        eprintln!("[delivery {at} ms] {}", crate::assistant::clean(&event.to_string(), 300));
    }
    let mut records = Vec::new();
    let mut traces = Vec::new();
    for n in only {
        let q = &questions[n - 1];
        trace.lock().unwrap().clear();
        hops.lock().unwrap().clear();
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
        // Side B, with the same moment of the machine: the World AETHER would read now. `AETHER_EVAL_MCP_FIRST=1` asks B
        // before A, so neither side always gets the other's warm caches.
        let ask_b = |side: &McpSide| {
            let prompt = format!("<world>\n{}\n</world>\n{}", aether.world(), q.question);
            let mut row = ask_mcp(side, &claude, &model, env("AETHER_EVAL_EFFORT"), n, &prompt, &cwd);
            row["question"] = serde_json::json!(q.question);
            row["source"] = serde_json::json!(format!("mcp-{engine}-q{n}"));
            eprintln!("[mcp {n}] {}ms ({} tool calls, {} turns)", row["durationMs"], row["toolCalls"], row["modelTurns"]);
            row
        };
        let mut b_first = mcp.as_ref().filter(|_| env("AETHER_EVAL_MCP_FIRST").as_deref() == Some("1")).map(|side| ask_b(side));
        let counts = || (super::protocol::ENVELOPE_REPAIRED.load(std::sync::atomic::Ordering::SeqCst), super::protocol::ENVELOPE_UNREADABLE.load(std::sync::atomic::Ordering::SeqCst));
        let before_counts = counts();
        let asked_at_ms = epoch_ms();
        let started = Instant::now();
        let answer = match aether.say(&q.question) { Ok(o) => o.reply, Err(e) => format!("ERROR: {}", e.message) };
        let ms = started.elapsed().as_millis() as u64;
        let answered_at_ms = epoch_ms();
        let after_counts = counts();
        if let Some(row) = base.and_then(|h| h.join().ok()) { baseline_rows.push(row); }
        let tools: Vec<String> = trace.lock().unwrap().iter()
            .filter(|(_, v)| v.get("type").and_then(|t| t.as_str()) == Some("toolStart") || v.get("toolStart").is_some())
            .map(|(_, v)| v.to_string()).collect();
        eprintln!("[aether {n}] {ms}ms ({} chars, {} tool starts)", answer.chars().count(), tools.len());
        let mut record = serde_json::json!({
            "question": q.question, "model": model, "condition": "aether", "answer": answer,
            "durationMs": ms, "askedAtMs": asked_at_ms, "answeredAtMs": answered_at_ms, "source": format!("aether-eval-{engine}-q{n}"),
        });
        if primary_timeout {
            let hops = hops.lock().unwrap();
            let from = hops.iter().find_map(|(_, from)| *from);
            record["fellBack"] = serde_json::json!(from.is_some());
            record["fellBackFrom"] = serde_json::json!(from);
            record["engineEvents"] = serde_json::json!(hops.iter().map(|(engine, from)| serde_json::json!({"engine": engine, "fellBackFrom": from})).collect::<Vec<_>>());
            record["modelCalls"] = serde_json::json!(calls.lock().unwrap().len());
            record["hopAtCall"] = serde_json::json!(calls.lock().unwrap().iter().position(|c| c["error"] == "timeout").map(|i| i + 1));
        }
        if !q.expected.is_empty() { record["expected"] = serde_json::json!(q.expected); }
        if let Some(side) = &mcp {
            let model_calls = calls.lock().unwrap().clone();
            let sum = |key: &str| model_calls.iter().filter_map(|c| c[key].as_u64()).sum::<u64>();
            let chains = aether.latency().map(|l| l.call_chains).unwrap_or_default();
            record["modelCalls"] = serde_json::json!(model_calls.len());
            record["toolCalls"] = serde_json::json!(tools.len());
            record["retries"] = serde_json::json!(chains.iter().filter(|c| c.retry).count());
            record["providerErrors"] = serde_json::json!(model_calls.iter().filter(|c| !c["error"].is_null()).count());
            record["envelopeRepaired"] = serde_json::json!(after_counts.0 - before_counts.0);
            record["envelopeUnreadable"] = serde_json::json!(after_counts.1 - before_counts.1);
            record["inputTokens"] = serde_json::json!(sum("inputTokens"));
            record["outputTokens"] = serde_json::json!(sum("outputTokens"));
            record["cacheRead"] = serde_json::json!(sum("cacheRead"));
            record["promptBytes"] = serde_json::json!(sum("promptBytes"));
            let row = b_first.take().unwrap_or_else(|| ask_b(side));
            mcp_rows.push(row);
        }
        records.push(record);
        traces.push(serde_json::json!({ "q": n, "calls": calls.lock().unwrap().clone(), "events":trace.lock().unwrap().iter().map(|(at, v)| serde_json::json!({"ms": at, "event": v})).collect::<Vec<_>>() }));
        // The agent's own session must still be visible for the next live question.
        if agent.is_some() { eprintln!("  claude sessions in cwd seen by the observer: {}", agent_sessions_in(&headless, &cwd_text, &program).len()); }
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
    if mcp.is_some() { write(&PathBuf::from(format!("{}.mcp.jsonl", out_path.display())), &mcp_rows); }
    headless.stop();
    let _ = std::fs::remove_dir_all(&scratch);
    eprintln!("Wrote {} records to {}", records.len(), out_path.display());
}

fn fake_battery() -> Vec<NativeQuestion> {
    (1..=8).map(|i| NativeQuestion { id: format!("q{i}"), kind: "read".into(), question: format!("question {i}"), expected: vec![format!("fact {i}")], plan: false, creates_name: None }).collect()
}

/// A scratch folder of this test, outside AppData like every temp dir of the suite.
fn fake_out(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("aether-eval-native-{name}-{}", uuid::Uuid::new_v4())).join("run.jsonl")
}

#[test]
fn the_native_eval_asks_both_sides_alternating_who_goes_first_and_writes_records_and_a_blind_file_with_its_key() {
    let questions = fake_battery();
    let out = fake_out("plumbing");
    let mut asked = Vec::new();
    // One side native, the other envelope: the native one reports a run of the native runner and no envelope call.
    let outcome = run_native_eval(&questions, &[1, 2, 3, 4, 5, 6, 7, 8], 2, 7, &out, None, |side, n, q, run| {
        asked.push((side, n, run));
        let native_runs = usize::from(side == Side::Native);
        serde_json::json!({
            "answer": format!("{} answer to {}", side.label(), q.question), "durationMs": 10 * n,
            "mode": answer_mode(side, native_runs, usize::from(side == Side::Envelope)), "trace": {"events": []},
        })
    });
    assert!(outcome.aborted.is_none());
    assert_eq!(outcome.records.len(), 32);
    // Run 1 asks the envelope first, run 2 the native side.
    assert_eq!(asked[0], (Side::Envelope, 1, 1));
    assert_eq!(asked[1], (Side::Native, 1, 1));
    assert_eq!(asked[16], (Side::Native, 1, 2));
    assert_eq!(asked[17], (Side::Envelope, 1, 2));
    // One JSON line per answer, with the common fields; the trace went to its own file, not into the record.
    let lines: Vec<serde_json::Value> = std::fs::read_to_string(&out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), 32);
    assert_eq!(lines[0]["side"], "envelope");
    assert_eq!(lines[0]["id"], "q1");
    assert_eq!(lines[0]["run"], 1);
    assert_eq!(lines[0]["mode"], "envelope");
    assert_eq!(lines[1]["mode"], "native");
    assert!(lines.iter().all(|l| l.get("trace").is_none()));
    assert_eq!(std::fs::read_to_string(format!("{}.trace.jsonl", out.display())).unwrap().lines().count(), 32);
    // The blind file has one entry per question and run, answers in random order, and the key says which is which.
    let dir = out.parent().unwrap();
    let blind: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(dir.join("native-eval-blind.json")).unwrap()).unwrap();
    let key: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(dir.join("native-eval-key.json")).unwrap()).unwrap();
    assert_eq!((blind.len(), key.len()), (16, 16));
    let mut x_sides = std::collections::HashSet::new();
    for (b, k) in blind.iter().zip(&key) {
        assert_eq!((&b["id"], &b["run"]), (&k["id"], &k["run"]));
        for label in ["X", "Y"] {
            let side = k[label].as_str().unwrap();
            assert!(b[label].as_str().unwrap().starts_with(side), "{label} of {} run {} is not the {side} answer: {}", b["id"], b["run"], b[label]);
        }
        assert_ne!(k["X"], k["Y"]);
        x_sides.insert(k["X"].as_str().unwrap().to_owned());
        // Nothing in the blind entry names a side.
        let text = b.to_string();
        assert!(!text.contains("\"side\"") && !text.contains("\"mode\"") && !text.contains("durationMs"));
        assert_eq!(b["expected"][0], format!("fact {}", b["id"].as_str().unwrap().trim_start_matches('q')));
    }
    assert_eq!(x_sides.len(), 2, "X is not always the same side");
    // The same seed gives the same key; another one gives another.
    let again = fake_out("again");
    run_native_eval(&questions, &[1, 2, 3, 4, 5, 6, 7, 8], 2, 7, &again, None, |side, _, q, _| serde_json::json!({"answer": format!("{} answer to {}", side.label(), q.question)}));
    assert_eq!(std::fs::read_to_string(again.parent().unwrap().join("native-eval-key.json")).unwrap(), std::fs::read_to_string(dir.join("native-eval-key.json")).unwrap());
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(again.parent().unwrap());
}

#[test]
fn the_native_eval_stops_after_more_than_three_consecutive_answers_with_the_same_provider_error() {
    let questions = fake_battery();
    let out = fake_out("quota");
    let mut calls = 0;
    let outcome = run_native_eval(&questions, &[1, 2, 3, 4, 5, 6, 7, 8], 2, 1, &out, None, |_, _, _, _| {
        calls += 1;
        // Two other errors first, so only the quota error counts as a streak; a good answer in between resets it.
        match calls {
            1 => serde_json::json!({"answer": "a", "providerError": "provider: slow"}),
            2 | 4 | 5 => serde_json::json!({"answer": "a"}),
            _ => serde_json::json!({"answer": "ERROR: limit", "providerError": "provider: usage limit reached"}),
        }
    });
    // Answers 3, then 6, 7, 8 and 9 fail the same way: the streak is 3 at answer 8 and 4 at answer 9.
    assert_eq!(calls, 9);
    assert_eq!(outcome.records.len(), 9);
    assert!(outcome.aborted.as_deref().is_some_and(|why| why.contains("4 consecutive") && why.contains("usage limit reached")), "{:?}", outcome.aborted);
    assert_eq!(std::fs::read_to_string(&out).unwrap().lines().count(), 9);
    let _ = std::fs::remove_dir_all(out.parent().unwrap());
}

#[test]
fn the_warmup_is_whole_seconds_between_zero_and_the_cap_and_anything_else_is_refused() {
    assert_eq!(warmup_secs(None), Ok(0));
    assert_eq!(warmup_secs(Some("240")), Ok(240));
    assert_eq!(warmup_secs(Some(" 0 ")), Ok(0));
    assert_eq!(warmup_secs(Some("1800")), Ok(1800));
    for bad in ["1801", "-1", "4m", "1.5"] {
        let err = warmup_secs(Some(bad)).unwrap_err();
        assert_eq!(err, format!("AETHER_EVAL_WARMUP_SECS: whole seconds from 0 to 1800, not {bad}"));
    }
}

#[test]
fn a_native_answer_is_native_only_when_the_runner_ran_and_the_envelope_never_called_the_model() {
    assert_eq!(answer_mode(Side::Envelope, 0, 3), "envelope");
    assert_eq!(answer_mode(Side::Native, 1, 0), "native");
    assert_eq!(answer_mode(Side::Native, 1, 2), "fellBack");
    assert_eq!(answer_mode(Side::Native, 0, 1), "envelopeByDesign");
}

#[test]
fn the_battery_of_the_native_eval_parses_with_the_guards_and_the_history_questions() {
    let questions: Vec<NativeQuestion> = serde_json::from_str(include_str!("../../../docs/perf/aether-native-battery.json")).unwrap();
    assert_eq!(questions.len(), 15);
    let ids: std::collections::HashSet<&str> = questions.iter().map(|q| q.id.as_str()).collect();
    assert_eq!(ids.len(), 15, "ids are unique");
    for kind in ["read", "history", "act", "plan", "research"] { assert!(questions.iter().any(|q| q.kind == kind), "{kind}"); }
    assert!(questions.iter().filter(|q| q.kind == "plan").all(|q| q.plan));
    assert!(questions.iter().filter(|q| q.creates_name.is_some()).all(|q| q.question.contains("{SCRATCH}")));
    // The old mode reads the same file: it only needs `question`.
    let old: Vec<Question> = serde_json::from_str(include_str!("../../../docs/perf/aether-native-battery.json")).unwrap();
    assert_eq!(old.len(), 15);
}

#[test]
fn the_epoch_clock_reads_unix_milliseconds_and_never_goes_back() {
    let (a, b) = (epoch_ms(), epoch_ms());
    // After 2024-01-01 and in milliseconds (seconds would be 1.7e9, microseconds 1.7e15).
    assert!((1_704_067_200_000..10_000_000_000_000).contains(&a), "{a}");
    assert!(b >= a);
}

#[test]
fn the_live_agent_battery_parses_in_both_modes_with_six_read_questions_that_name_how_to_check_them() {
    let text = include_str!("../../../docs/perf/aether-live-battery.json");
    let questions: Vec<NativeQuestion> = serde_json::from_str(text).unwrap();
    let ids: Vec<&str> = questions.iter().map(|q| q.id.as_str()).collect();
    assert_eq!(ids, ["L1", "L2", "L3", "L4", "L5", "L6"]);
    assert!(questions.iter().all(|q| q.kind == "read" && !q.plan && q.creates_name.is_none() && !q.expected.is_empty()));
    let raw: Vec<serde_json::Value> = serde_json::from_str(text).unwrap();
    assert!(raw.iter().all(|q| q["check"].as_str().is_some_and(|c| c.contains("askedAtMs"))));
    assert_eq!(serde_json::from_str::<Vec<Question>>(text).unwrap().len(), 6);
}

#[test]
fn question_numbers_are_ranges_and_lists_within_the_battery() {
    assert_eq!(selected("", 3), vec![1, 2, 3]);
    assert_eq!(selected("1-3,8", 10), vec![1, 2, 3, 8]);
    assert_eq!(selected("7, 9", 10), vec![7, 9]);
    assert_eq!(selected("9-12", 10), vec![9, 10]);
}

#[test]
fn the_recorded_wrapper_forwards_the_native_runner_of_the_provider_it_wraps() {
    struct Api;
    impl Provider for Api {
        fn name(&self) -> &'static str { "api" }
        fn model(&self) -> String { "m".into() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn native_runner(&self) -> Option<crate::assistant::native_api::ApiNativeRunner> {
            Some(crate::assistant::native_api::ApiNativeRunner::new(crate::assistant::native_api::Wire::OpenAi, Arc::new(|| None), "http://127.0.0.1:9/", "m", None))
        }
        fn run(&self, _: &str, _: &std::sync::atomic::AtomicBool, _: &Limits) -> Result<crate::assistant::ProviderReply, crate::assistant::AssistantError> { unreachable!() }
    }
    struct Cli;
    impl Provider for Cli {
        fn name(&self) -> &'static str { "cli" }
        fn model(&self) -> String { "m".into() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn run(&self, _: &str, _: &std::sync::atomic::AtomicBool, _: &Limits) -> Result<crate::assistant::ProviderReply, crate::assistant::AssistantError> { unreachable!() }
    }
    let log: CallLog = Arc::default();
    assert!(Recorded { inner: Arc::new(Api), log: log.clone() }.native_runner().is_some(), "an API engine goes native in a live evaluation");
    assert!(Recorded { inner: Arc::new(Cli), log }.native_runner().is_none(), "a provider without native tools stays without");
}

#[test]
fn the_native_eval_runs_the_cli_and_api_engines_that_have_a_native_path_and_no_other() {
    for engine in ["claude", "openai", "agy", "opencode", "anthropic-api", "deepseek"] { assert!(native_eval_supports(engine), "{engine}"); }
    for engine in ["openai-api", "auto", ""] { assert!(!native_eval_supports(engine), "{engine}"); }
}

#[test]
fn probed_forwards_native_runner_capabilities_and_records_all_run_modes() {
    use super::mcp_rpc::ToolHost;
    use super::native_turn::{HistoryTurn, NativeAnswer, NativeRequest, NativeRunner, NativeSession};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    struct StubHost;
    impl ToolHost for StubHost {
        fn tools(&self) -> Vec<serde_json::Value> { vec![] }
        fn call(&self, _: &str, _: serde_json::Value) -> (String, bool) { (String::new(), false) }
    }

    struct FakeRunner {
        watched: AtomicBool,
        attached: AtomicBool,
        history_calls: AtomicUsize,
        chat_calls: AtomicUsize,
    }
    impl NativeRunner for FakeRunner {
        fn inline_tool_schemas(&self) -> bool { true }
        fn watch_listing(&self, listed: &Arc<AtomicBool>) {
            self.watched.store(true, Ordering::SeqCst);
            listed.store(true, Ordering::SeqCst);
        }
        fn attach_host(&self, _host: Arc<dyn ToolHost + Send + Sync>) {
            self.attached.store(true, Ordering::SeqCst);
        }
        fn accepts_history(&self, effort: Option<&str>) -> bool { effort == Some("high") }
        fn run_native(&self, _: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, crate::assistant::AssistantError> {
            Ok(NativeAnswer { text: "native".into(), model: "m-native".into(), usage: None })
        }
        fn run_with_history(&self, _: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync), _: &[HistoryTurn]) -> Result<NativeAnswer, crate::assistant::AssistantError> {
            self.history_calls.fetch_add(1, Ordering::SeqCst);
            Ok(NativeAnswer {
                text: "history".into(),
                model: "m-history".into(),
                usage: Some(crate::assistant::usage::Usage { input: Some(120), output: Some(30), ..Default::default() }),
            })
        }
        fn run_chat(&self, _: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync), _: &NativeSession) -> Result<NativeAnswer, crate::assistant::AssistantError> {
            self.chat_calls.fetch_add(1, Ordering::SeqCst);
            Err(crate::assistant::AssistantError::new("timeout", "chat timed out"))
        }
    }

    let inner = Arc::new(FakeRunner {
        watched: AtomicBool::new(false),
        attached: AtomicBool::new(false),
        history_calls: AtomicUsize::new(0),
        chat_calls: AtomicUsize::new(0),
    });
    let probe = Arc::new(Probe::default());
    let probed = Probed { inner: inner.clone(), probe: probe.clone() };

    assert!(probed.inline_tool_schemas(), "Probed must forward inline_tool_schemas");
    let listed = Arc::new(AtomicBool::new(false));
    probed.watch_listing(&listed);
    assert!(inner.watched.load(Ordering::SeqCst) && listed.load(Ordering::SeqCst), "Probed must forward watch_listing");
    probed.attach_host(Arc::new(StubHost));
    assert!(inner.attached.load(Ordering::SeqCst), "Probed must forward attach_host");
    assert!(probed.accepts_history(Some("high")) && !probed.accepts_history(Some("low")), "Probed must forward accepts_history");

    let req = NativeRequest {
        system: "S", prompt: "P", mcp_config: serde_json::json!({}), max_turns: 2,
        on_step: &|_| {}, idle: Duration::from_secs(5).into(), model: Some("m"), effort: None, images: &[],
    };
    let cancel = AtomicBool::new(false);
    let ans = probed.run_with_history(&req, &cancel, &|_| {}, &[]).unwrap();
    assert_eq!(ans.text, "history");
    assert_eq!(inner.history_calls.load(Ordering::SeqCst), 1);
    assert_eq!(probe.runs.load(Ordering::SeqCst), 1);
    assert_eq!(*probe.model.lock().unwrap(), "m-history");
    assert_eq!(probe.usage.lock().unwrap().and_then(|u| u.input), Some(120));

    let session = NativeSession::new(None);
    let err = probed.run_chat(&req, &cancel, &|_| {}, &session).err().unwrap();
    assert_eq!(err.code, "timeout");
    assert_eq!(inner.chat_calls.load(Ordering::SeqCst), 1);
    assert_eq!(probe.runs.load(Ordering::SeqCst), 2);
    assert_eq!(probe.error.lock().unwrap().as_ref().map(|(c, _)| *c), Some("timeout"));
}

#[test]
fn an_api_answer_is_verified_by_the_runner_and_a_cli_answer_by_its_bridge_session() {
    assert!(native_verified("deepseek", true, 1, 0));
    assert!(native_verified("anthropic-api", true, 1, 0));
    assert!(native_verified("openai", true, 1, 1));
    assert!(native_verified("claude", true, 1, 1));
    assert!(native_verified("agy", true, 1, 1));
    assert!(native_verified("opencode", true, 1, 1));
    assert!(!native_verified("openai", true, 1, 0), "a CLI answer without a bridge session did not go through the bridge");
    assert!(!native_verified("agy", true, 1, 0), "AGY requires a bridge session");
    assert!(!native_verified("opencode", true, 1, 0), "OpenCode requires a bridge session");
    assert!(!native_verified("deepseek", false, 0, 0));
    assert!(!native_verified("deepseek", false, 1, 0), "a fallback is not native");
}

#[test]
fn the_input_token_cap_stops_the_run_after_the_answer_that_passes_it_and_keeps_what_was_collected() {
    let questions = fake_battery();
    let out = fake_out("cap");
    let mut calls = 0;
    // 100 tokens per answer, both sides counted; the second answer reports none (a card stopped it) and adds nothing.
    let outcome = run_native_eval(&questions, &[1, 2, 3, 4], 2, 3, &out, Some(350), |_, _, _, _| {
        calls += 1;
        if calls == 2 { serde_json::json!({"answer": "card"}) } else { serde_json::json!({"answer": "a", "inputTokens": 100}) }
    });
    // 100, 100, 200, 300 and 400 after the 5th answer: the cap of 350 is passed there, and nothing is asked after it.
    assert_eq!(calls, 5);
    assert_eq!(outcome.records.len(), 5);
    assert_eq!(input_tokens_spent(&outcome.records), 400);
    assert!(outcome.aborted.as_deref().is_some_and(|why| why.contains("cap of 350") && why.contains("400 spent")), "{:?}", outcome.aborted);
    assert_eq!(std::fs::read_to_string(&out).unwrap().lines().count(), 5);
    // Only the complete pairs reach the blind file and its key, and they still agree.
    let dir = out.parent().unwrap();
    let blind: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(dir.join("native-eval-blind.json")).unwrap()).unwrap();
    let key: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(dir.join("native-eval-key.json")).unwrap()).unwrap();
    assert_eq!((blind.len(), key.len()), (2, 2));
    let _ = std::fs::remove_dir_all(dir);

    // At the cap exactly the run goes on to the end.
    let exact = fake_out("cap-exact");
    let all = run_native_eval(&questions, &[1, 2], 1, 3, &exact, Some(400), |_, _, _, _| serde_json::json!({"answer": "a", "inputTokens": 100}));
    assert!(all.aborted.is_none());
    assert_eq!(all.records.len(), 4);
    let _ = std::fs::remove_dir_all(exact.parent().unwrap());
}

#[test]
fn every_engine_keeps_its_own_records_blind_file_and_key_in_its_own_folder() {
    let questions = fake_battery();
    let (a, b) = (fake_out("deepseek"), fake_out("anthropic-api"));
    run_native_eval(&questions, &[1], 1, 5, &a, None, |side, _, _, _| serde_json::json!({"answer": format!("a {}", side.label())}));
    run_native_eval(&questions, &[1, 2], 1, 5, &b, None, |side, _, _, _| serde_json::json!({"answer": format!("b {}", side.label())}));
    for (out, pairs) in [(&a, 1), (&b, 2)] {
        let dir = out.parent().unwrap();
        for name in ["native-eval-blind.json", "native-eval-key.json"] {
            let rows: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(dir.join(name)).unwrap()).unwrap();
            assert_eq!(rows.len(), pairs, "{name} in {}", dir.display());
        }
    }
    assert_ne!(a.parent(), b.parent());
    let _ = std::fs::remove_dir_all(a.parent().unwrap());
    let _ = std::fs::remove_dir_all(b.parent().unwrap());
}

#[test]
fn the_session_reads_of_an_answer_are_counted_from_the_tool_starts_and_the_skip_tally() {
    let start = |tool: &str, summary: &str| (0u128, serde_json::json!({"type": "toolStart", "tool": tool, "summary": summary}));
    let events = vec![
        start("session_read", "claude #aaaaaa index kinds=user"), start("session_read", "claude #aaaaaa at=3 pageChars=4000"),
        start("session_read", "claude #aaaaaa text"), start("session_read", "claude #bbbbbb query"),
        start("session_read", "pi #cccccc tail pageChars=6000"), start("session_read", "pi"),
        start("session_list", "claude skip=0 limit=20"), start("session_list", "claude limit=5 query folder"), start("session_list", "pi sinceHoursAgo=24"),
        start("read_file", "notes.md"), (1, serde_json::json!({"type": "tool", "tool": "session_read", "ok": true, "summary": "x"})),
    ];
    let skips = super::SkipTally { page_brake: 2, missing_session: 1, already_read: 0, failed_git: 3 };
    assert_eq!(session_reads(&events, skips), serde_json::json!({
        "readsByMode": {"at": 1, "index": 1, "query": 1, "tail": 1, "text": 1, "unknown": 1},
        "sessions": 3, "sessionTags": ["#aaaaaa", "#bbbbbb", "#cccccc"], "maxPagesOfOneSession": 2,
        "listCalls": 3, "listCallsWithFilter": 2,
        "skips": {"pageBrake": 2, "missingSession": 1, "alreadyRead": 0, "failedGit": 3},
    }));
    assert_eq!(session_reads(&[], super::SkipTally::default())["readsByMode"], serde_json::json!({}));
}
