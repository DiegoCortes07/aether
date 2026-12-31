//! Claude Code provider for the project assistant (T4; S12).
//!
//! The installed `claude` CLI answers one turn with the user's own session. "Answer only" is enforced by the CLI's own
//! flags, each one printed by `claude --help` (2.1.323), and then checked on the way out: the turn is accepted only when
//! its output proves one turn with no tool use, otherwise the answer is discarded (fail closed). See docs/aether-providers.md.
//! `--no-session-persistence` keeps each turn independent of any prior prompt or model selection.
//!
//! `--bare` is deliberately NOT used: its help says OAuth and keychain are never read under it, which would stop the
//! user's own login from working. `--safe-mode` (all customizations off, auth untouched) and `--restricted` replace it.
use crate::aether::images::{anthropic_blocks, ImageInput};
use crate::assistant::usage::Usage;
use crate::assistant::{provider_workspace, valid_model, AssistantError, Limits, Provider, ProviderReply};
use crate::opencode_process;
use serde_json::Value;
use std::{ffi::OsString, path::PathBuf, process::Command, sync::{atomic::AtomicBool, Arc}};

pub const DEFAULT_MODEL: &str = "claude-sonnet-5-5";
pub const TOOL_USE: &str = "Claude Code intentó usar herramientas; respuesta descartada.";

mod web_search;

/// Every flag but `--model`, in order. Sources are the `claude --help` lines quoted in docs/aether-providers.md.
const ARGS: [&str; 15] = [
    "-p", "--output-format", "json",
    "--tools", "",
    "--restricted", "--safe-mode", "--strict-mcp-config", "--disable-slash-commands", "--no-session-persistence", "--no-chrome",
    "--permission-mode", "dontAsk", "--permission-prompts", "none",
];

/// `ARGS` for a message that carries images: only the stream-json input takes image blocks, and it asks for the stream-json
/// output. Every guard flag stays.
const IMAGE_ARGS: [&str; 18] = [
    "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
    "--tools", "",
    "--restricted", "--safe-mode", "--strict-mcp-config", "--disable-slash-commands", "--no-session-persistence", "--no-chrome",
    "--permission-mode", "dontAsk", "--permission-prompts", "none",
];

/// Keep direct-API keys in the parent and preserve the CLI's login, billing, endpoint and model.
pub(crate) const SCRUBBED_ENV: [&str; 13] = [
    "ANTHROPIC_API_KEY", "OPENAI_API_KEY", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_BASE_URL", "ANTHROPIC_MODEL", "ANTHROPIC_CUSTOM_HEADERS",
    "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY", "ANTHROPIC_BEDROCK_BASE_URL", "ANTHROPIC_VERTEX_BASE_URL",
    "CLAUDE_CODE_OAUTH_TOKEN", "CLAUDE_CODE_SIMPLE",
];

pub struct ClaudeProvider {
    program: PathBuf,
    prefix: Vec<OsString>,
    workspace: PathBuf,
    model: String,
    /// The reasoning effort asked for (`/effort`); `None` passes none, so the command line is the one before efforts existed.
    effort: Option<String>,
}

impl ClaudeProvider {
    /// The installed CLI (the one the `/provider` modal probes), Radar's own empty workspace and the default model.
    pub fn detect() -> Self { Self::detect_with(&crate::assistant::availability::Host::current()) }

    /// `detect` over an explicit host (the live tests pass the real environment; unit tests' `Host::current()` is empty).
    pub(crate) fn detect_with(host: &crate::assistant::availability::Host) -> Self {
        let program = crate::assistant::availability::locate("claude", host).unwrap_or_else(|| PathBuf::from("claude"));
        Self { program, prefix: vec![], workspace: provider_workspace("claude"), model: DEFAULT_MODEL.into(), effort: None }
    }

    /// The runner of native turns (odd/tasks/aether-mcp-native.md T6): the same CLI, folder, model and effort, talking to the MCP bridge.
    pub(crate) fn native_runner(&self) -> crate::assistant_claude_native::ClaudeNativeRunner {
        crate::assistant_claude_native::ClaudeNativeRunner::new(self.program.clone(), self.prefix.clone(), self.workspace.clone(), self.model.clone(), self.effort.clone())
            .with_warm_pool(true)
    }

    /// Non-blocking standby pre-warm for the persistent Claude Code native worker (zero API calls; no-op in tests).
    #[allow(dead_code)]
    pub(crate) fn prewarm_native_worker(&self, bridge_exe: PathBuf, system: String) {
        crate::assistant_claude_native::prewarm_claude_worker(bridge_exe, self.model.clone(), self.effort.clone(), system);
    }

    #[cfg(test)]
    fn with(program: &str, prefix: &[&std::path::Path], workspace: &std::path::Path, model: &str) -> Self {
        Self { program: program.into(), prefix: prefix.iter().map(|p| p.as_os_str().to_owned()).collect(), workspace: workspace.to_path_buf(), model: model.into(), effort: None }
    }
}

/// AETHER's stable prompt prefix (`aether::stable_prompt_prefix`: marker and rules), kept as a file in Radar's own
/// workspace for `--system-prompt-file`, and the rest of `prompt`. `None` (the whole prompt goes through stdin, as
/// before) for any other prompt, or when the file cannot be written. The file is named by its content, so a new build
/// with other rules writes another one instead of racing on the same name.
fn system_rules<'p>(prompt: &'p str, workspace: &std::path::Path) -> Option<(PathBuf, &'p str)> {
    use std::collections::HashMap;
    use std::hash::{Hash, Hasher};
    use std::sync::{Mutex, OnceLock};

    static CACHE: OnceLock<Mutex<HashMap<PathBuf, (u64, usize)>>> = OnceLock::new();
    const MAX_CACHE_ENTRIES: usize = 64;

    let rules = crate::aether::stable_prompt_prefix();
    let rest = prompt.strip_prefix(rules)?;
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    rules.hash(&mut hash);
    let digest = hash.finish();
    let file = workspace.join(format!("aether-rules-{digest:016x}.txt"));
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if cache.lock().unwrap_or_else(|e| e.into_inner()).get(&file) == Some(&(digest, rules.len()))
        && std::fs::metadata(&file).ok().is_some_and(|m| m.is_file() && m.len() == rules.len() as u64)
    {
        return Some((file, rest));
    }
    if std::fs::read(&file).ok().as_deref() != Some(rules.as_bytes()) {
        let tmp = workspace.join(format!(".aether-rules-{}.tmp", uuid::Uuid::new_v4()));
        std::fs::write(&tmp, rules).ok()?;
        if std::fs::rename(&tmp, &file).is_err() {
            let _ = std::fs::remove_file(&tmp);
            // Another process wrote it first: fine when its bytes are the rules.
            if std::fs::read(&file).ok().as_deref() != Some(rules.as_bytes()) { return None; }
        }
    }
    let mut entries = cache.lock().unwrap_or_else(|e| e.into_inner());
    if entries.len() >= MAX_CACHE_ENTRIES && !entries.contains_key(&file) {
        entries.clear();
    }
    entries.insert(file.clone(), (digest, rules.len()));
    Some((file, rest))
}

/// `429` as a whole token: a path or an id that merely contains it (`req_0429abc`, `4290`) is not a rate limit.
fn has_status_429(text: &str) -> bool {
    text.match_indices("429").any(|(at, _)| {
        let (before, after) = (text[..at].bytes().next_back(), text[at + 3..].bytes().next());
        !before.is_some_and(|b| b.is_ascii_alphanumeric()) && !after.is_some_and(|b| b.is_ascii_alphanumeric())
    })
}

/// Short, fixed wording: provider diagnostics can carry private text and are never passed through.
pub(crate) fn provider_error(raw: &str) -> AssistantError {
    if crate::assistant::overflow::is_message(raw) { return crate::assistant::overflow::error(); }
    let r = raw.to_ascii_lowercase();
    let msg = if has_status_429(&r) || ["usage limit", "rate limit", "quota", "overloaded", "too many"].iter().any(|k| r.contains(k)) {
        "Claude Code informó un límite de uso o de frecuencia; inténtalo de nuevo más tarde"
    } else if ["/login", "not logged in", "logged in", "log in", "login", "sign in", "invalid api key", "unauthorized", "authentication", "oauth"].iter().any(|k| r.contains(k)) {
        "Claude Code no tiene la sesión iniciada"
    } else {
        "Claude Code informó un error"
    };
    AssistantError::new("provider", msg)
}

fn tool_use() -> AssistantError { AssistantError::new("tool_use", TOOL_USE) }

/// Checks the whole output of one run (`--output-format json`: one result object, or the array of the run's messages).
/// Pure, so every failure shape is unit-tested. Accepts only a result that PROVES one turn: `num_turns` must be present and 1,
/// no permission was denied and no message carries a tool call or a tool result. The answer is never read before that.
pub fn parse_output(bytes: &[u8], requested: &str) -> Result<ProviderReply, AssistantError> {
    let unsupported = || AssistantError::new("unsupported", "Claude Code no devolvió un resultado que se pueda verificar, así que no se aceptó la respuesta");
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else { return Err(unsupported()) };
    let items: Vec<&Value> = match &value { Value::Array(a) => a.iter().collect(), other => vec![other] };
    let used_tool = |m: &Value| m["message"]["content"].as_array().is_some_and(|c| c.iter().any(|b| matches!(b["type"].as_str(), Some("tool_use" | "tool_result" | "server_tool_use"))));
    if items.iter().any(|m| used_tool(m)) { return Err(tool_use()); }
    let Some(result) = items.iter().rev().find(|m| m["type"].as_str() == Some("result")) else { return Err(unsupported()) };
    let text = result["result"].as_str().unwrap_or("");
    // An error comes first: a run that failed before any turn (not logged in) has `num_turns: 0` and is not tool use.
    if result["is_error"].as_bool() != Some(false) || result["subtype"].as_str() != Some("success") {
        if crate::assistant::overflow::is_error(&result["error"]) { return Err(crate::assistant::overflow::error()); }
        return Err(provider_error(text));
    }
    // Any denial, of any shape, means a tool was asked for.
    if !matches!(&result["permission_denials"], Value::Null) && result["permission_denials"].as_array().is_none_or(|d| !d.is_empty()) { return Err(tool_use()); }
    match result["num_turns"].as_u64() {
        Some(1) => {}
        Some(_) => return Err(tool_use()),
        None => return Err(unsupported()),
    }
    let response = text.trim().to_owned();
    if response.is_empty() { return Err(AssistantError::new("invalid_response", "Claude Code terminó sin dar una respuesta")); }
    // The usage can list auxiliary models (and serde_json orders keys alphabetically): only a single entry names the model unambiguously;
    // otherwise the model the turn was asked to use is reported.
    let model = match result["modelUsage"].as_object() {
        Some(m) if m.len() == 1 => m.keys().next().cloned().unwrap_or_else(|| requested.to_owned()),
        _ => requested.to_owned(),
    };
    Ok(ProviderReply { response, model, usage: parse_usage(&result["usage"]) })
}

/// The messages of a stream-json run as the one document `parse_output` checks; a line that is not JSON makes it unusable.
fn lines_as_array(bytes: &[u8]) -> Vec<u8> {
    let lines: Vec<&[u8]> = bytes.split(|b| *b == b'\n').map(<[u8]>::trim_ascii).filter(|line| !line.is_empty()).collect();
    [b"[", lines.join(&b","[..]).as_slice(), b"]"].concat()
}

pub(crate) fn parse_usage(value: &Value) -> Option<Usage> {
    let fields = value.as_object()?;
    let count = |key| fields.get(key).and_then(Value::as_u64);
    let cache_read = count("cache_read_input_tokens");
    let cache_write = count("cache_creation_input_tokens");
    // Anthropic's input_tokens excludes both cache reads and cache writes.
    let cache_miss = count("input_tokens").and_then(|uncached| uncached.checked_add(cache_write?));
    let input = cache_miss.and_then(|miss| miss.checked_add(cache_read?));
    Some(Usage { input, output: count("output_tokens"), cache_read, cache_write, cache_miss, elapsed_ms: None })
}

impl Provider for ClaudeProvider {
    fn name(&self) -> &'static str { "claude" }
    fn model(&self) -> String { self.model.clone() }

    fn native_search(&self) -> Option<crate::web_research::NativeSearch> {
        Some(web_search::capability(self))
    }

    fn with_model(&self, model: &str) -> Option<Arc<dyn Provider>> {
        if !valid_model(model) { return None; }
        // The effort stays only while the new model accepts it: an unvalidated token never reaches the command line.
        let effort = self.effort.as_deref().and_then(|e| crate::assistant::models::find_effort("claude", model, e)).map(str::to_owned);
        Some(Arc::new(Self { program: self.program.clone(), prefix: self.prefix.clone(), workspace: self.workspace.clone(), model: model.to_owned(), effort }))
    }

    fn effort(&self) -> Option<String> { self.effort.clone() }

    /// `None` when `effort` is not one of this model's (the table's spelling is what is kept and passed).
    fn with_effort(&self, effort: &str) -> Option<Arc<dyn Provider>> {
        let effort = crate::assistant::models::find_effort("claude", &self.model, effort)?;
        Some(Arc::new(Self { program: self.program.clone(), prefix: self.prefix.clone(), workspace: self.workspace.clone(), model: self.model.clone(), effort: Some(effort.to_owned()) }))
    }

    /// Passive (T2): the CLI is found and a session file exists. Nothing is spawned or written.
    fn readiness(&self) -> Result<(), String> {
        match crate::assistant::availability::claude(&crate::assistant::availability::Host::current()) {
            crate::assistant::availability::Availability::Ready => Ok(()),
            crate::assistant::availability::Availability::Missing(why) => Err(why.to_owned()),
        }
    }

    fn run(&self, prompt: &str, stop: &AtomicBool, limits: &Limits) -> Result<ProviderReply, AssistantError> {
        self.run_with(prompt, &[], stop, limits)
    }

    fn takes_images(&self) -> bool { true }

    fn run_streaming_with_images(&self, prompt: &str, images: &[ImageInput], stop: &AtomicBool, limits: &Limits, _: &mut dyn FnMut(&str)) -> Result<ProviderReply, AssistantError> {
        self.run_with(prompt, images, stop, limits)
    }
}

impl ClaudeProvider {
    fn run_with(&self, prompt: &str, images: &[ImageInput], stop: &AtomicBool, limits: &Limits) -> Result<ProviderReply, AssistantError> {
        if prompt.len() > limits.input_bytes { return Err(AssistantError::new("oversize", "El contexto supera el límite de entrada configurado")); }
        std::fs::create_dir_all(&self.workspace).map_err(|_| AssistantError::new("provider", "Radar no pudo preparar su carpeta del asistente para Claude Code"))?;
        let mut cmd = Command::new(&self.program);
        let flags: &[&str] = if images.is_empty() { &ARGS } else { &IMAGE_ARGS };
        cmd.args(&self.prefix).args(flags).args(["--model", &self.model]);
        if let Some(effort) = &self.effort { cmd.args(["--effort", effort]); }
        // AETHER's rules are the same bytes on every step of every turn: as the session's system prompt they are cached
        // by the API between calls, where inside the (always different) message they were read again on each step.
        let input = match system_rules(prompt, &self.workspace) {
            Some((file, rest)) => { cmd.arg("--system-prompt-file").arg(file); rest }
            None => prompt,
        };
        if input.len() > opencode_process::MAX_INPUT { return Err(crate::assistant::process_failure("Claude Code", opencode_process::Failure::Oversize)); }
        let message;
        let input = if images.is_empty() { input } else {
            message = format!("{}\n", serde_json::json!({"type": "user", "message": {"role": "user", "content": anthropic_blocks(input, images)}}));
            &message
        };
        cmd.current_dir(&self.workspace);
        isolate_chat(&mut cmd);
        match opencode_process::run_with_message(cmd, input.as_bytes(), stop, limits.timeout, limits.output_bytes) {
            Ok(out) => parse_output(&if images.is_empty() { out.bytes } else { lines_as_array(&out.bytes) }, &self.model).map_err(|e| {
                // A failing exit with no usable output still needs a plain explanation.
                if !out.success && e.code == "unsupported" { AssistantError::new("provider", "Claude Code terminó con un error") } else { e }
            }),
            Err(failure) => Err(crate::assistant::process_failure("Claude Code", failure)),
        }
    }
}

/// Project auto-memory is shared across unrelated chats. This child-only setting
/// leaves session-local context compaction and the user's own CLI settings alone.
pub(crate) fn isolate_chat(cmd: &mut Command) {
    for var in SCRUBBED_ENV { cmd.env_remove(var); }
    cmd.env("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1");
}

#[cfg(test)]
pub(crate) mod tests;
