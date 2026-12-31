//! Codex CLI with native tool calls over the MCP bridge (odd/tasks/aether-mcp-native.md T7, S1/S5/S6/S8).
//!
//! `codex exec` runs with the envelope provider's isolation unchanged (read-only sandbox, no user config, every tool feature off)
//! plus ONE MCP server, AETHER's bridge, registered through `-c mcp_servers.aether.*` overrides (`--ignore-user-config` ignores
//! `config.toml`, so the server can only come from the command line). The model calls AETHER's tools itself and every call reaches
//! `Aether::dispatch_call` through `mcp_bridge` (S8): that is the only gate, so the one MCP server is approved as a whole
//! (`default_tools_approval_mode=approve`, scoped to `aether`) and the sandbox is never widened.
//!
//! Every override value is a TOML literal string in single quotes: the `codex.cmd` shim of Windows cannot carry a double quote inside
//! an argument, and a literal string needs no escaping. The stream is read by `Stream`, a pure state machine fed line by line that
//! denies by default (the envelope's `parse_stream` rule): anything but messages, reasoning, error notices and calls to the `aether`
//! server stops the CLI. A chat with a host-granted folder adds only Codex's native command events inside that folder; its sandbox
//! remains read-only. Codex has no `--max-turns` and its stream has no turn marker (see `CALLS_PER_TURN`): the runner counts the model's tool calls against
//! `max_turns` x `CALLS_PER_TURN` and stops the CLI past that budget.
use crate::aether::mcp_rpc::{ToolHost, SERVER_NAME};
use crate::aether::native_turn::{NativeAnswer, NativeRequest, NativeRunner, NativeSession};
use crate::assistant::{valid_model, AssistantError};
use crate::assistant_codex::{parse_usage, provider_error, DEFAULT_MODEL, DISABLED_FEATURES, EXTRA_DISABLED_FEATURES, SCRUBBED_ENV, TOOL_USE};
use crate::opencode_process::{Failure, PersistentChild, MAX_INPUT};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::Duration;

mod app_server;
#[cfg(test)]
pub(crate) use app_server::clear_warm_pool;
#[allow(unused_imports)]
pub(crate) use app_server::prewarm_codex_worker;
pub(crate) mod metering;
pub(crate) use metering::Counters;
use metering::Clock;

/// A stream line longer than this is a protocol error, not something to keep reading.
pub(crate) const MAX_LINE: usize = 1 << 20;
/// Tool calls the budget allows per `max_turns` unit. The other runners count model messages, but `codex exec --json` shows no
/// boundary between the model's responses: the calls of one response and of the next are plain started/completed pairs (measured live:
/// three parallel calls and a fourth alone, no reasoning or message item between any of them), so a turn cannot be told from a call.
/// Counting every call against `max_turns` left Codex far below the others (22-24 calls lost answers at 20). The envelope runs at most
/// 3 reads per step (`BUDGETED_CALLS_PER_STEP`; 6 calls at most): 3 keeps that read budget (20 turns = 60 calls, more than twice the
/// 24 an answer ever needed) and still stops a loop (one answer repeated the same tool 18 times; one run made 79 `session_list`
/// calls); the wall clock bounds the rest.
pub(crate) const CALLS_PER_TURN: u64 = 3;
/// How often the run looks at the cancel flag and the clock while the model works.
const POLL: Duration = Duration::from_millis(25);
/// How long Codex waits for the bridge to answer `initialize` (its own default is 10 s; the relay starts an executable).
const STARTUP_TIMEOUT_SECS: u64 = 30;

fn tool_use() -> AssistantError { AssistantError::new("tool_use", TOOL_USE) }
fn provider(message: &'static str) -> AssistantError { AssistantError::new("provider", message) }

fn same_local_folder(reported: &str, granted: &Path) -> bool {
    let Ok(reported) = Path::new(reported).canonicalize() else { return false };
    let Ok(granted) = granted.canonicalize() else { return false };
    reported == granted
}

/// What one stream line means for the run.
pub(crate) enum Event {
    Ignore,
    /// A canonical UUID reported by the CLI's `thread.started` control frame.
    Thread(String),
    Progress,
    /// A native, read-only Codex command has started inside the granted folder.
    NativeCommandStarted { id: String, command: String },
    NativeCommandUpdated { id: String, finished: bool, exit_code: Option<i64> },
    /// A piece of the model's text, as it is written.
    Text(String),
    /// The run's final answer.
    Done(NativeAnswer),
    /// The run must stop now (the CLI is killed by the caller) with this error.
    Fail(AssistantError),
}

/// The state of one run's stream. Pure: no process, no clock.
pub(crate) struct Stream {
    max_turns: u32,
    requested: String,
    /// The `aether` tool calls that came by, by item id (the start and the end of a call are one turn).
    calls: HashSet<String>,
    /// What was shown of each message, by item id.
    shown: HashMap<String, String>,
    /// Something was shown already: the next message starts a new paragraph.
    emitted: bool,
    /// The last completed message.
    answer: Option<String>,
    /// Optional explicitly turn-scoped metrics. The observed exec stream
    /// has only thread totals; never treat a last model call as a whole turn.
    turn_usage: Option<crate::assistant::usage::Usage>,
    /// Substantive message emitted immediately before presentation-only calls (`offer_options`, `propose_tasks`).
    preserved_text: String,
    /// Whether a non-presentation tool ran since the last completed message.
    non_presentation_after_msg: bool,
    /// An error item came by (Codex reports warnings this way, too).
    errored: bool,
    /// Code Mode exec frames may surround typed MCP calls; they never authorize a tool themselves.
    open_code_frames: HashSet<String>,
    code_frame_ids: HashSet<String>,
    wrapped_mcp: bool,
    /// A chat-only Codex native shell is accepted only with a host-granted exact folder.
    console_folder: Option<PathBuf>,
    native_commands: HashSet<String>,
    native_start_seen: bool,
    native_command_count: u64,
    /// What came by, by type (tests report it; no text is kept).
    #[cfg(test)]
    pub(crate) seen: Vec<String>,
}

impl Stream {
    pub(crate) fn new(max_turns: u32, requested: &str) -> Self {
        Self {
            max_turns, requested: requested.to_owned(), calls: HashSet::new(), shown: HashMap::new(), emitted: false,
            answer: None, turn_usage: None, preserved_text: String::new(), non_presentation_after_msg: false, errored: false,
            open_code_frames: HashSet::new(), code_frame_ids: HashSet::new(), wrapped_mcp: false,
            console_folder: None, native_commands: HashSet::new(), native_start_seen: false, native_command_count: 0,
            #[cfg(test)]
            seen: Vec::new(),
        }
    }

    /// One line of the CLI's stdout. Lines that are not JSON are ignored; any event this code does not know is tool use.
    pub(crate) fn feed(&mut self, raw: &[u8]) -> Event {
        let mut raw = raw;
        while let [rest @ .., b'\n' | b'\r'] = raw { raw = rest; }
        if raw.len() > MAX_LINE { return Event::Fail(provider("Codex envió una línea demasiado larga")); }
        let Ok(value) = serde_json::from_slice::<Value>(raw) else { return Event::Ignore };
        #[cfg(test)]
        {
            let mut shape = value["type"].as_str().unwrap_or("?").to_owned();
            if let Some(kind) = value["item"]["type"].as_str() { shape = format!("{shape}/{kind}"); }
            if value["item"]["type"] == "mcp_tool_call" { shape = format!("{shape}/{}", value["item"]["server"].as_str().unwrap_or("?")); }
            self.seen.push(shape);
        }
        match value["type"].as_str() {
            Some("thread.started") => value["thread_id"].as_str().and_then(strict_uuid).map_or(Event::Ignore, Event::Thread),
            Some("turn.started") => Event::Ignore,
            // A reconnect or stream notice: it carries no tool. A turn that then fails says so itself.
            Some("error") => Event::Ignore,
            Some("turn.completed") => {
                if !self.open_code_frames.is_empty() || !self.native_commands.is_empty() || (!self.code_frame_ids.is_empty() && !self.wrapped_mcp) {
                    return Event::Fail(tool_use());
                }
                self.turn_usage = parse_usage(&value["turn_usage"]);
                self.completed(&value["usage"])
            }
            Some("turn.failed") if crate::assistant::overflow::is_error(&value["error"]) => Event::Fail(crate::assistant::overflow::error()),
            Some("turn.failed") => Event::Fail(provider_error(value["error"]["message"].as_str().unwrap_or(""))),
            Some(kind @ ("item.started" | "item.updated" | "item.completed")) => self.item(kind, &value["item"]),
            _ => Event::Fail(tool_use()),
        }
    }

    fn item(&mut self, phase: &str, item: &Value) -> Event {
        match item["type"].as_str() {
            Some("reasoning") if item["text"].as_str().is_some_and(|s| !s.is_empty()) => Event::Progress,
            Some("reasoning") => Event::Ignore,
            Some("error") => { self.errored = true; Event::Ignore }
            Some("agent_message") => self.message(phase == "item.completed", item),
            Some("mcp_tool_call") => {
                let wrapped = !self.open_code_frames.is_empty();
                let id = item["id"].as_str().unwrap_or_default();
                if self.code_frame_ids.contains(id) || (wrapped && id.trim().is_empty()) {
                    return Event::Fail(tool_use());
                }
                let result = self.call(item);
                if wrapped && matches!(result, Event::Progress | Event::Ignore) { self.wrapped_mcp = true; }
                result
            }
            Some("command_execution") => self.command_execution(phase, item),
            Some("tool_call") if item["tool"] == "exec" => self.code_frame(phase, item),
            _ => Event::Fail(tool_use()),
        }
    }

    /// Codex exec keeps its native shell behind `--sandbox read-only`. The host grant only scopes
    /// that shell to the selected chat folder; it never enables writes or broadens the sandbox.
    fn command_execution(&mut self, phase: &str, item: &Value) -> Event {
        let Some(folder) = self.console_folder.as_deref() else { return Event::Fail(tool_use()) };
        if phase == "item.started" { self.native_start_seen = true; }
        let Some(id) = item["id"].as_str().filter(|id| !id.trim().is_empty() && id.len() <= 256) else {
            return Event::Fail(tool_use());
        };
        match phase {
            "item.started" => {
                if self.native_commands.len() >= 16 || self.native_commands.contains(id) { return Event::Fail(tool_use()); }
                if self.native_command_count >= u64::from(self.max_turns) * CALLS_PER_TURN {
                    return Event::Fail(AssistantError::new("max_turns", "Codex llegó al límite de pasos de la consulta"));
                }
                self.native_command_count += 1;
                self.native_commands.insert(id.to_owned());
                if !item["command"].as_str().is_some_and(|command| !command.trim().is_empty() && command.len() <= 32 * 1024)
                    // Current exec JSON omits cwd. Both the process and -C are
                    // bound to the grant; reject any reported alternative.
                    || item.get("cwd").is_some_and(|v| !v.as_str().is_some_and(|cwd| !cwd.is_empty() && same_local_folder(cwd, folder)))
                {
                    return Event::Fail(tool_use());
                }
                Event::NativeCommandStarted { id: id.to_owned(), command: item["command"].as_str().unwrap_or_default().to_owned() }
            }
            "item.updated" | "item.completed" => {
                if !self.native_commands.contains(id) { return Event::Fail(tool_use()); }
                if item.get("cwd").is_some_and(|v| !v.as_str().is_some_and(|cwd| !cwd.is_empty() && same_local_folder(cwd, folder))) { return Event::Fail(tool_use()); }
                if item["command"].as_str().is_some_and(|command| command.is_empty() || command.len() > 32 * 1024) { return Event::Fail(tool_use()); }
                if phase == "item.completed" { self.native_commands.remove(id); }
                Event::NativeCommandUpdated {
                    id: id.to_owned(),
                    finished: phase == "item.completed",
                    exit_code: item["exit_code"].as_i64(),
                }
            }
            _ => Event::Fail(tool_use()),
        }
    }

    fn take_native_start(&mut self) -> bool { std::mem::take(&mut self.native_start_seen) }

    /// Codex can emit a discovery pair first. Accept only payload-free framing, not
    /// an execution request; a turn with frames must still show a typed bridge call.
    fn code_frame(&mut self, phase: &str, item: &Value) -> Event {
        const MAX_OPEN: usize = 16;
        const MAX_FRAMES: usize = 64;
        let Some(id) = item["id"].as_str().filter(|id| !id.trim().is_empty() && id.len() <= 256) else {
            return Event::Fail(tool_use());
        };
        // type, tool and id were checked above. Any fourth field is unexpected.
        if item.as_object().is_none_or(|o| o.len() != 3) || self.calls.contains(id) {
            return Event::Fail(tool_use());
        }
        match phase {
            "item.started" if self.open_code_frames.len() < MAX_OPEN && self.code_frame_ids.len() < MAX_FRAMES
                && self.code_frame_ids.insert(id.to_owned()) => {
                self.open_code_frames.insert(id.to_owned());
                Event::Ignore
            }
            "item.completed" if self.open_code_frames.remove(id) => Event::Ignore,
            _ => Event::Fail(tool_use()),
        }
    }

    /// Text is shown once: what a message has more than what was shown of it. A text that does not extend what was shown is not shown.
    fn message(&mut self, completed: bool, item: &Value) -> Event {
        let text = item["text"].as_str().unwrap_or("");
        if completed {
            self.answer = Some(text.to_owned());
            self.non_presentation_after_msg = false;
        }
        let before = self.shown.entry(item["id"].as_str().unwrap_or("").to_owned()).or_default();
        let new = match text.strip_prefix(before.as_str()) { Some(new) if !new.is_empty() => new.to_owned(), _ => return Event::Ignore };
        let separator = if before.is_empty() && self.emitted { "\n\n" } else { "" };
        *before = text.to_owned();
        self.emitted = true;
        Event::Text(format!("{separator}{new}"))
    }

    /// A call is allowed only to the `aether` server, and counts against the budget of `max_turns` x `CALLS_PER_TURN`.
    fn call(&mut self, item: &Value) -> Event {
        let (Some(SERVER_NAME), Some(id)) = (item["server"].as_str(), item["id"].as_str()) else { return Event::Fail(tool_use()) };
        let fresh = self.calls.insert(id.to_owned());
        if self.calls.len() as u64 > u64::from(self.max_turns) * CALLS_PER_TURN {
            return Event::Fail(AssistantError::new("max_turns", "Codex llegó al límite de pasos de la consulta"));
        }
        let tool = item["tool"].as_str().unwrap_or("");
        if crate::aether::native_turn::is_presentation_tool(tool) {
            if !self.non_presentation_after_msg {
                if let Some(prev) = self.answer.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    self.preserved_text = prev.to_owned();
                }
            }
        } else {
            self.non_presentation_after_msg = true;
            self.preserved_text.clear();
        }
        if fresh { Event::Progress } else { Event::Ignore }
    }

    fn completed(&self, usage: &Value) -> Event {
        let raw = self.answer.as_deref().unwrap_or("").trim();
        let text = crate::aether::native_turn::merge_presentation_answer(&self.preserved_text, raw);
        // A warning is not a failed turn; an error with no answer is still the error, never an empty reply.
        if text.is_empty() {
            return Event::Fail(if self.errored { provider("Codex informó un error") } else { AssistantError::new("invalid_response", "Codex terminó sin dar una respuesta") });
        }
        Event::Done(NativeAnswer { text, model: self.requested.clone(), usage: parse_usage(usage) })
    }
}

/// Text that can sit inside a TOML literal string (no escapes) and cross the `codex.cmd` shim and `cmd.exe` unchanged.
pub(crate) fn plain(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(|c| c.is_control() || "'\"%^&|<>!`".contains(c))
}

/// The command and arguments of the bridge from `mcp_bridge::mcp_config`: exactly the `aether` server with those two keys, every
/// string plain. Anything else cannot be proven to be the bridge, and nothing is built from it.
fn bridge(config: &Value) -> Option<(&str, Vec<&str>)> {
    let servers = config.get("mcpServers")?.as_object()?;
    let server = servers.get(SERVER_NAME)?.as_object()?;
    if servers.len() != 1 || server.len() != 2 { return None; }
    let command = server.get("command")?.as_str().filter(|c| plain(c))?;
    let args = server.get("args")?.as_array()?.iter().map(|a| a.as_str().filter(|a| plain(a))).collect::<Option<Vec<_>>>()?;
    Some((command, args))
}

/// Codex's persisted identity is an RFC UUID in its canonical 36-character form, never a thread name.
fn strict_uuid(id: &str) -> Option<String> {
    if id.len() != 36 { return None; }
    let parsed = uuid::Uuid::parse_str(id).ok()?;
    let canonical = parsed.hyphenated().to_string();
    (canonical == id).then_some(canonical)
}

/// Runs Codex for native turns: prefers a warm persistent `codex app-server --stdio` worker when
/// pooled and a per-turn `ToolHost` is attached, with transparent pre-dispatch fallback to `codex exec`.
pub(crate) struct CodexNativeRunner {
    program: PathBuf,
    prefix: Vec<OsString>,
    workspace: PathBuf,
    model: String,
    effort: Option<String>,
    counters: Arc<Counters>,
    pooled: bool,
    codex_home_source: Option<PathBuf>,
    attached_host: Mutex<Option<Arc<dyn ToolHost + Send + Sync>>>,
    listed: Mutex<Option<Arc<AtomicBool>>>,
    /// What the last run's stream showed, by type (the live test reports it).
    #[cfg(test)]
    pub(crate) trace: Mutex<Vec<String>>,
}

impl CodexNativeRunner {
    pub(crate) fn new(program: PathBuf, prefix: Vec<OsString>, workspace: PathBuf, model: String, effort: Option<String>) -> Self {
        Self {
            program, prefix, workspace, model, effort, counters: Arc::default(),
            pooled: false,
            codex_home_source: None,
            attached_host: Mutex::new(None),
            listed: Mutex::new(None),
            #[cfg(test)]
            trace: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn with_warm_pool(mut self, pooled: bool) -> Self {
        self.pooled = pooled;
        self
    }

    pub(crate) fn with_codex_home_source(mut self, dir: PathBuf) -> Self {
        self.codex_home_source = Some(dir);
        self
    }

    pub(crate) fn with_counters(mut self, counters: Arc<Counters>) -> Self {
        self.counters = counters;
        self
    }

    #[cfg(test)]
    fn with(program: &str, prefix: &[&Path], workspace: &Path, model: &str) -> Self {
        Self::new(program.into(), prefix.iter().map(|p| p.as_os_str().to_owned()).collect(), workspace.to_path_buf(), model.into(), None)
    }

    /// `command_with_images` for a turn without images.
    #[cfg(test)]
    fn command(&self, model: &str, effort: Option<&str>, mcp: &Value, wall_clock: Duration) -> Result<Command, AssistantError> {
        self.command_with_images(model, effort, mcp, wall_clock, &[], &self.workspace, None, true, false)
    }

    /// The whole command line of one run, the prompt aside (it is on stdin). The isolation flags are the envelope provider's, in
    /// its order; the bridge follows. `effort` and `model` were validated by the caller. Each attached image is one
    /// `--image=<file>` (`codex exec --help`: `-i, --image <FILE>...`), in the `=` form so no value is ever read as the next one.
    fn command_with_images(&self, model: &str, effort: Option<&str>, mcp: &Value, wall_clock: Duration, images: &[PathBuf], workspace: &Path, resume: Option<&str>, ephemeral: bool, console: bool) -> Result<Command, AssistantError> {
        let (exe, args) = bridge(mcp).ok_or_else(|| provider("Radar no pudo preparar las herramientas de AETHER para Codex"))?;
        let list = args.iter().map(|a| format!("'{a}'")).collect::<Vec<_>>().join(",");
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.prefix).args(["exec", "--sandbox", "read-only"]);
        if ephemeral { cmd.arg("--ephemeral"); }
        cmd.args(["--ignore-user-config", "--ignore-rules", "--skip-git-repo-check", "--no-read-memories", "--no-subagents", "--reasoning-summary", "none", "-C"])
            .arg(workspace)
            .arg("--json");
        for feature in DISABLED_FEATURES {
            let flag = if console && feature == "shell_tool" { "--enable" } else { "--disable" };
            cmd.args([flag, feature]);
        }
        for feature in EXTRA_DISABLED_FEATURES {
            cmd.args(["--disable", feature]);
        }
        if console {
            // Keep --ignore-user-config and --sandbox read-only. With no
            // Windows backend, exec rejects even a read for lack of an approver.
            #[cfg(windows)]
            cmd.args(["-c", "windows.sandbox=unelevated"]);
            cmd.args(["-c", "project_doc_max_bytes=0"]);
        }
        // Cross-thread memory is not the thread's automatic compaction. Leave
        // the model-specific compaction thresholds to Codex.
        cmd.args(["-c", "features.memories=false", "-c", "web_search=disabled"]);
        cmd.arg("-c").arg(format!("mcp_servers.{SERVER_NAME}.command='{exe}'"));
        cmd.arg("-c").arg(format!("mcp_servers.{SERVER_NAME}.args=[{list}]"));
        cmd.arg("-c").arg(format!("mcp_servers.{SERVER_NAME}.startup_timeout_sec={STARTUP_TIMEOUT_SECS}"));
        cmd.arg("-c").arg(format!("mcp_servers.{SERVER_NAME}.tool_timeout_sec={}", wall_clock.as_secs().max(1)));
        // AETHER's own confirmations happen inside `dispatch_call`; Codex has nobody to ask in `exec`. Only this server.
        cmd.arg("-c").arg(format!("mcp_servers.{SERVER_NAME}.default_tools_approval_mode=approve"));
        // A bare word is not TOML, so Codex keeps it as the literal string (`codex exec --help`): no quote is needed.
        if let Some(effort) = effort { cmd.arg("-c").arg(format!("model_reasoning_effort={effort}")); }
        if model != DEFAULT_MODEL { cmd.args(["-m", model]); }
        for image in images {
            let mut arg = OsString::from("--image=");
            arg.push(image);
            cmd.arg(arg);
        }
        if let Some(id) = resume { cmd.arg("resume").arg(id); }
        cmd.arg("-").current_dir(workspace);
        for var in SCRUBBED_ENV { cmd.env_remove(var); }
        Ok(cmd)
    }

    /// Reads the CLI's stdout until the answer, a failure, cancellation, or an idle timeout.
    fn drive(child: &PersistentChild, stream: &mut Stream, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync), session: Option<&NativeSession>, clock: &mut Clock) -> Result<NativeAnswer, AssistantError> {
        let mut command_traces: Vec<(String, crate::aether::activity::Trace)> = Vec::new();
        loop {
            if cancel.load(Ordering::SeqCst) { return Err(AssistantError::new("cancelled", "cancelado")); }
            let left = req.idle.remaining();
            if left.is_zero() { return Err(AssistantError::new("timeout", "Codex no terminó a tiempo")); }
            match child.recv_line(left.min(POLL)) {
                Ok(line) => {
                    let event = stream.feed(&line);
                    if stream.take_native_start() {
                        if let Some(access) = session.and_then(|session| session.console.as_ref()) { access.mark_used(); }
                    }
                    match event {
                        Event::Ignore => {}
                        Event::Thread(id) => if let Some(session) = session.filter(|session| session.console.is_none() || session.console_resumable) {
                            session.observe(&id);
                            if session.resume.as_deref() == Some(id.as_str()) { clock.acknowledged(); }
                        },
                        Event::Progress => { req.idle.pulse(); }
                        Event::NativeCommandStarted { id, command } => {
                            req.idle.pulse();
                            if let Some(access) = session.and_then(|session| session.console.as_ref()) {
                                if let Some(mut trace) = access.command_activity("Codex · shell", &command) {
                                    trace.running("PC");
                                    command_traces.push((id, trace));
                                }
                            }
                        }
                        Event::NativeCommandUpdated { id, finished, exit_code } => {
                            req.idle.pulse();
                            if finished {
                                if let Some(index) = command_traces.iter().position(|(active, _)| active == &id) {
                                    let (_, trace) = command_traces.remove(index);
                                    let (outcome, detail) = match exit_code {
                                        Some(0) => (crate::aether::activity::Outcome::Succeeded, "PC · salida 0".to_owned()),
                                        Some(code) => (crate::aether::activity::Outcome::Failed, format!("PC · salida {code}")),
                                        None => (crate::aether::activity::Outcome::Unknown, "Resultado no observado".to_owned()),
                                    };
                                    trace.finish(outcome, &detail);
                                }
                            }
                        }
                        Event::Text(text) => { req.idle.pulse(); clock.text(&text); on_text(&text); }
                        Event::Done(answer) => return Ok(answer),
                        Event::Fail(error) => return Err(error),
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(provider("Codex terminó sin completar el turno")),
            }
        }
    }
}

impl NativeRunner for CodexNativeRunner {
    fn watch_listing(&self, listed: &Arc<AtomicBool>) {
        *self.listed.lock().unwrap_or_else(|e| e.into_inner()) = Some(listed.clone());
    }

    fn attach_host(&self, host: Arc<dyn ToolHost + Send + Sync>) {
        *self.attached_host.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
    }

    fn run_native(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        self.run_with_session(req, cancel, on_text, None, &mut Clock::start(false))
    }

    fn run_chat(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync), session: &NativeSession) -> Result<NativeAnswer, AssistantError> {
        let can_resume = session.console.is_none() || session.console_resumable;
        let mut clock = Clock::start(session.resume.is_some() && can_resume);
        let result = self.run_with_session(req, cancel, on_text, Some(session), &mut clock);
        let mut timing = clock.finish(result.is_err());
        if session.observed().is_none() { timing.resume_us = None; }
        *session.timing.lock().unwrap() = Some(timing);
        result
    }
}

impl CodexNativeRunner {
    fn run_with_session(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync), session: Option<&NativeSession>, clock: &mut Clock) -> Result<NativeAnswer, AssistantError> {
        if cancel.load(Ordering::SeqCst) { return Err(AssistantError::new("cancelled", "cancelado")); }
        let console = session.and_then(|session| session.console.as_ref());
        let console_resumable = session.is_some_and(|session| session.console_resumable);
        let can_resume = console.is_none() || console_resumable;
        let workspace = console.map_or(self.workspace.as_path(), |access| access.folder());
        // A non-resumable console grant is scoped strictly to one ephemeral turn; a console_resumable
        // session whose ChatBinding hashed the folder and console rules may resume its own thread.
        let resume = if !can_resume { None } else { match session.and_then(|session| session.resume.as_deref()) {
            Some(id) => Some(strict_uuid(id).ok_or_else(|| provider("No se pudo reanudar la sesión guardada de Codex"))?),
            None => None,
        }};
        let model = req.model.unwrap_or(&self.model);
        if !valid_model(model) { return Err(provider("El modelo pedido para Codex no es válido")); }
        // The effort stays only while the model accepts it: an unvalidated token never reaches the command line.
        let effort = req.effort.or(self.effort.as_deref()).and_then(|e| crate::assistant::models::find_effort("openai", model, e));
        // Codex has no system-prompt flag the envelope uses: the rules lead Turn 1 on stdin.
        // A resumed thread already carries `req.system` from Turn 1 (and `chat_binding` invalidates
        // the cursor whenever rules change), so omit `req.system` on resume to avoid duplicating
        // ~46 KB per turn and busting the KV prefix cache.
        let input = if resume.is_some() || req.system.is_empty() {
            req.prompt.to_owned()
        } else {
            format!("{}\n\n{}", req.system, req.prompt)
        };
        if input.len() > MAX_INPUT { return Err(AssistantError::new("oversize", "El contexto supera el límite de entrada")); }
        std::fs::create_dir_all(&self.workspace).map_err(|_| provider("Radar no pudo preparar su carpeta del asistente para Codex"))?;
        // The turn's images as files in the workspace. Dropped after the child, like Claude's config.
        let images = crate::assistant_claude_native::TempFile::of_images(&self.workspace, req.images)
            .map_err(|_| provider("Radar no pudo preparar las imágenes para Codex"))?;
        let paths: Vec<PathBuf> = images.iter().map(|file| file.path().to_path_buf()).collect();

        if self.pooled && can_resume {
            let host = self.attached_host.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some(turn_host) = host {
                let listed = self.listed.lock().unwrap_or_else(|e| e.into_inner()).clone();
                match app_server::run_pooled(
                    app_server::RunConfig {
                        program: &self.program,
                        prefix: &self.prefix,
                        workspace: &self.workspace,
                        model,
                        effort,
                        input: &input,
                        images: &paths,
                        codex_home_source: self.codex_home_source.as_deref(),
                        counters: &self.counters,
                        turn_host,
                        listed: listed.as_ref(),
                        #[cfg(test)]
                        trace: &self.trace,
                    },
                    req,
                    cancel,
                    on_text,
                    session,
                    clock,
                ) {
                    app_server::AppServerOutcome::Done(answer) => return Ok(answer),
                    app_server::AppServerOutcome::Error(err) => return Err(err),
                    app_server::AppServerOutcome::FallbackToExec => {}
                }
            }
        }

        let command = self.command_with_images(model, effort, &req.mcp_config, req.idle.limit(), &paths, workspace, resume.as_deref(), session.is_none() || !can_resume, console.is_some())?;
        let previous = session.and_then(|s| self.counters.take(resume.as_deref()?, s.meter_scope, model));
        let mut child = PersistentChild::spawn(command).map_err(|failure| match failure {
            Failure::Unsupported => AssistantError::new("unsupported", "El asistente necesita compatibilidad con objetos de trabajo de Windows, que no está disponible aquí"),
            _ => provider("No se pudo iniciar Codex"),
        })?;
        // `codex exec -` reads its prompt to the end: stdin is closed after it. Dropping the child kills it and what it started.
        child.write_line(input.as_bytes()).map_err(|_| provider("Codex terminó con un error"))?;
        child.close_stdin();
        clock.sent();
        let mut stream = Stream::new(req.max_turns, model);
        stream.console_folder = console.map(|access| access.folder().to_path_buf());
        let result = Self::drive(&child, &mut stream, req, cancel, on_text, session, clock);
        #[cfg(test)]
        { *self.trace.lock().unwrap_or_else(|e| e.into_inner()) = std::mem::take(&mut stream.seen); }
        drop(child);
        let mut answer = result?;
        // The driver returns on the first terminal event. Keep the raw book
        // independent of the usage row, including when only a subset is known.
        let mut totals = answer.usage.map(metering::checked);
        if let Some(session) = session {
            if let (Some(id), Some(snapshot)) = (session.observed(), totals) {
                self.counters.remember(id, session.meter_scope, model, snapshot);
            } else if resume.is_some() {
                totals = None;
            }
        }
        let inferred = if resume.is_none() { totals } else {
            totals.zip(previous).map(|(now, old)| metering::difference(now, old))
        };
        answer.usage = metering::prefer_turn(stream.turn_usage, inferred);
        Ok(answer)
    }
}

#[cfg(test)]
mod tests;
