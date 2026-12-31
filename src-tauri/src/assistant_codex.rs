//! Codex CLI provider ("openai") for the project assistant (T4; S12; Diego's decision 1: enable it read-only, accepting the risk).
//!
//! The installed `codex` CLI answers one turn with the user's own session. The invocation is the strictest `codex exec --help` /
//! `codex features list` (0.167.0) allow: a read-only sandbox, no user config or rules, no session files, and every tool feature
//! the CLI lists turned off. Then the event stream is checked: the turn is accepted only when it holds messages and reasoning and
//! nothing else, otherwise the answer is discarded (fail closed). Residual risk, documented in docs/aether-providers.md: Codex has
//! no flag that removes its read tools, so a read may already have happened by the time Radar discards the answer.
//! `--ephemeral` keeps each turn independent of any prior prompt or model selection.
use crate::aether::images::ImageInput;
use crate::assistant_claude_native::TempFile;
use crate::assistant::usage::Usage;
use crate::assistant::{provider_workspace, valid_model, AssistantError, Limits, Provider, ProviderReply};
use crate::opencode_process;
use serde_json::Value;
use std::{ffi::OsString, path::PathBuf, process::Command, sync::{atomic::AtomicBool, Arc}};

mod web_search;

pub const DEFAULT_MODEL: &str = "default";
pub const TOOL_USE: &str = "Codex intentó usar herramientas; respuesta descartada.";

/// Each is a feature of `codex features list` (0.167.0) that gives the model a tool or a way out of the turn; `--disable <f>` is
/// `-c features.<f>=false` (`codex exec --help`). The shell itself is among them: the sandbox below is the second line, not the first.
pub const DISABLED_FEATURES: [&str; 15] = [
    "shell_tool", "unified_exec", "apps", "browser_use", "browser_use_external", "browser_use_full_cdp_access", "computer_use",
    "image_generation", "in_app_browser", "multi_agent", "hooks", "plugins", "view_image", "skill_search", "tool_suggest",
    // Web search is controlled separately by the top-level web_search option, not deprecated feature flags.
];

/// Additional Codex 0.180.0 startup/tool bloat features disabled on native turns (`codex app-server` and `codex exec` fallback)
/// without altering `DISABLED_FEATURES` (which is pinned by `assistant_codex` unit tests).
pub(crate) const EXTRA_DISABLED_FEATURES: &[&str] = &[
    "daemon_auto_start",
    "daemon_updates",
    "shell_snapshot",
    "sleep_tool",
    "goals",
    "defer_goal_tools",
    "external_agent_memory_import",
    "statsig_gates",
    "model_catalog_in_context",
    "model_catalog_lookup",
    "pets",
    "pets_creation",
    "in_app_chat",
    "in_app_dictation",
    "in_app_local_automation",
    "in_app_updates",
    "in_app_voice",
    "skill_mcp_dependency_install",
    "multi_agent_v2",
];

/// Variables that would switch the credential, the billing or the endpoint of the user's own login (`CODEX_HOME` is kept: it is where that login lives).
pub(crate) const SCRUBBED_ENV: [&str; 7] = ["OPENAI_API_KEY", "ANTHROPIC_API_KEY", "CODEX_API_KEY", "OPENAI_BASE_URL", "OPENAI_API_BASE", "OPENAI_ORG_ID", "OPENAI_PROJECT_ID"];

pub struct OpenAiProvider {
    program: PathBuf,
    prefix: Vec<OsString>,
    workspace: PathBuf,
    model: String,
    /// The reasoning effort asked for (`/effort`); `None` passes none, so the command line is the one before efforts existed.
    effort: Option<String>,
    /// Resolved `CODEX_HOME` (`$CODEX_HOME` or `$HOME/.codex`) from the host passed to `detect_with`,
    /// propagated into `CodexNativeRunner` so staged `app-server` homes locate `auth.json` even under `#[cfg(test)]`.
    codex_home: Option<PathBuf>,
}

impl OpenAiProvider {
    /// The installed CLI (the one the `/provider` modal probes), Radar's own empty workspace and Codex's own default model.
    pub fn detect() -> Self { Self::detect_with(&crate::assistant::availability::Host::current()) }

    /// `detect` over an explicit host (the live tests pass the real environment; unit tests' `Host::current()` is empty).
    pub(crate) fn detect_with(host: &crate::assistant::availability::Host) -> Self {
        let program = crate::assistant::availability::locate("codex", host)
            .map(resolve_native_codex)
            .unwrap_or_else(|| PathBuf::from("codex"));
        let codex_home = host.codex_home.clone().or_else(|| host.home.as_ref().map(|h| h.join(".codex")));
        Self { program, prefix: vec![], workspace: provider_workspace("codex"), model: DEFAULT_MODEL.into(), effort: None, codex_home }
    }

    /// The runner of native turns (odd/tasks/aether-mcp-native.md T7): the same CLI, folder, model and effort, talking to the MCP bridge.
    pub(crate) fn native_runner(&self) -> crate::assistant_codex_native::CodexNativeRunner {
        let mut runner = crate::assistant_codex_native::CodexNativeRunner::new(self.program.clone(), self.prefix.clone(), self.workspace.clone(), self.model.clone(), self.effort.clone())
            .with_warm_pool(true);
        if let Some(home) = &self.codex_home {
            runner = runner.with_codex_home_source(home.clone());
        }
        runner
    }

    #[cfg(test)]
    fn with(program: &str, prefix: &[&std::path::Path], workspace: &std::path::Path, model: &str) -> Self {
        Self { program: program.into(), prefix: prefix.iter().map(|p| p.as_os_str().to_owned()).collect(), workspace: workspace.to_path_buf(), model: model.into(), effort: None, codex_home: None }
    }
}

/// Resolves the native `codex` binary directly when `located` is an npm `.cmd`/`.ps1` wrapper on Windows
/// (bypassing `cmd.exe -> node.exe -> codex.exe`), falling back safely to `located` if no native binary is found.
pub(crate) fn resolve_native_codex(located: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        if located.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) && located.is_file() {
            return located;
        }
        let Some(dir) = located.parent() else { return located; };
        let (pkg, triple) = if cfg!(target_arch = "aarch64") {
            ("codex-win32-arm64", "aarch64-pc-windows-msvc")
        } else {
            ("codex-win32-x64", "x86_64-pc-windows-msvc")
        };
        let candidates = [
            dir.join("codex.exe"),
            dir.join("node_modules").join("@openai").join("codex").join("node_modules").join("@openai").join(pkg).join("vendor").join(triple).join("bin").join("codex.exe"),
            dir.join("node_modules").join("@openai").join(pkg).join("vendor").join(triple).join("bin").join("codex.exe"),
            dir.join("node_modules").join("@openai").join("codex").join("vendor").join(triple).join("bin").join("codex.exe"),
        ];
        if let Some(native) = candidates.into_iter().find(|p| p.is_file()) {
            return native;
        }
    }
    located
}

/// `code` as a whole token: a path or an id that merely contains it (`req_0429abc`, `4290`, `7f401c`) is no HTTP status.
fn has_status(text: &str, code: &str) -> bool {
    text.match_indices(code).any(|(at, _)| {
        let (before, after) = (text[..at].bytes().next_back(), text[at + code.len()..].bytes().next());
        !before.is_some_and(|b| b.is_ascii_alphanumeric()) && !after.is_some_and(|b| b.is_ascii_alphanumeric())
    })
}

/// Short, fixed wording: provider diagnostics can carry private text and are never passed through.
pub(crate) fn provider_error(raw: &str) -> AssistantError {
    if crate::assistant::overflow::is_message(raw) { return crate::assistant::overflow::error(); }
    let r = raw.to_ascii_lowercase();
    let msg = if has_status(&r, "429") || ["quota", "rate limit", "usage limit", "too many", "exceeded"].iter().any(|k| r.contains(k)) {
        "Codex informó un límite de cuota o de frecuencia; inténtalo de nuevo más tarde"
    } else if has_status(&r, "401") || ["not logged in", "log in", "login", "sign in", "unauthorized", "authentication"].iter().any(|k| r.contains(k)) {
        "Codex no tiene la sesión iniciada"
    } else {
        "Codex informó un error"
    };
    AssistantError::new("provider", msg)
}

/// Checks the whole `--json` event stream of one run. Pure, so every failure shape is unit-tested. Default-deny at both levels.
/// Allowed top-level events: `thread.started`, `turn.started`, `turn.completed`, `turn.failed`, `error` (a reconnect/stream notice, no
/// tool) and `item.started|updated|completed`, whose item must be an `agent_message`, `reasoning` or an `error` item. Any other event
/// type (e.g. `exec_command_begin`), an item event without an item, a null item or an item type this code does not know is tool use,
/// and the answer is discarded even if the turn completed.
pub fn parse_stream(bytes: &[u8], model: &str) -> Result<ProviderReply, AssistantError> {
    let mut answer: Option<String> = None;
    let mut usage = None;
    let (mut completed, mut failed, mut errored, mut any) = (false, None, false, false);
    for line in String::from_utf8_lossy(bytes).lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        any = true;
        match v["type"].as_str() {
            Some("thread.started" | "turn.started" | "error") => {}
            Some("turn.completed") => {
                completed = true;
                if let Some(reported) = parse_usage(&v["usage"]) { usage = Some(reported); }
            }
            Some("turn.failed") => failed = Some(if crate::assistant::overflow::is_error(&v["error"]) {
                crate::assistant::overflow::error()
            } else { provider_error(v["error"]["message"].as_str().unwrap_or("")) }),
            Some(kind @ ("item.started" | "item.updated" | "item.completed")) => {
                let item = &v["item"];
                match item["type"].as_str() {
                    Some("reasoning") => {}
                    Some("agent_message") => {
                        if kind == "item.completed" { answer = item["text"].as_str().map(str::to_owned); }
                    }
                    Some("error") => errored = true,
                    _ => return Err(AssistantError::new("tool_use", TOOL_USE)),
                }
            }
            _ => return Err(AssistantError::new("tool_use", TOOL_USE)),
        }
    }
    if !any { return Err(AssistantError::new("unsupported", "Codex no devolvió eventos que se puedan verificar, así que no se aceptó la respuesta")); }
    if let Some(error) = failed {
        if answer.is_some() && error.code == "context_overflow" { return Err(provider_error("")); }
        return Err(error);
    }
    if !completed { return Err(AssistantError::new("provider", if errored { "Codex informó un error" } else { "Codex terminó sin completar el turno" })); }
    let response = answer.unwrap_or_default().trim().to_owned();
    // Codex reports warnings (the user's global instructions over `project_doc_max_bytes`, say) as an `error` item before the turn. A turn
    // that completed with an answer is not a failed turn; an error item with no answer is still the error, never an empty reply.
    if errored && response.is_empty() { return Err(AssistantError::new("provider", "Codex informó un error")); }
    if response.is_empty() { return Err(AssistantError::new("invalid_response", "Codex terminó sin dar una respuesta")); }
    Ok(ProviderReply { response, model: model.to_owned(), usage })
}

pub(crate) fn parse_usage(value: &Value) -> Option<Usage> {
    let fields = value.as_object()?;
    let count = |key| fields.get(key).and_then(Value::as_u64);
    // Codex's input_tokens already includes cached_input_tokens.
    Some(Usage {
        input: count("input_tokens"),
        output: count("output_tokens"),
        cache_read: count("cached_input_tokens"),
        ..Usage::default()
    }.with_derived_miss())
}

impl Provider for OpenAiProvider {
    fn native_search(&self) -> Option<crate::web_research::NativeSearch> { Some(web_search::capability(self)) }
    fn name(&self) -> &'static str { "openai" }
    fn model(&self) -> String { self.model.clone() }

    fn with_model(&self, model: &str) -> Option<Arc<dyn Provider>> {
        if !valid_model(model) { return None; }
        // The effort stays only while the new model accepts it: an unvalidated token never reaches the command line.
        let effort = self.effort.as_deref().and_then(|e| crate::assistant::models::find_effort("openai", model, e)).map(str::to_owned);
        Some(Arc::new(Self { program: self.program.clone(), prefix: self.prefix.clone(), workspace: self.workspace.clone(), model: model.to_owned(), effort, codex_home: self.codex_home.clone() }))
    }

    fn effort(&self) -> Option<String> { self.effort.clone() }

    /// `None` when `effort` is not one of this model's (the table's spelling is what is kept and passed).
    fn with_effort(&self, effort: &str) -> Option<Arc<dyn Provider>> {
        let effort = crate::assistant::models::find_effort("openai", &self.model, effort)?;
        Some(Arc::new(Self { program: self.program.clone(), prefix: self.prefix.clone(), workspace: self.workspace.clone(), model: self.model.clone(), effort: Some(effort.to_owned()), codex_home: self.codex_home.clone() }))
    }

    /// Passive (T2): the CLI is found and `auth.json` exists. Nothing is spawned or written.
    fn readiness(&self) -> Result<(), String> {
        match crate::assistant::availability::openai(&crate::assistant::availability::Host::current()) {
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

impl OpenAiProvider {
    /// The public web turn and the tool-free envelope share the same sandbox and disabled features.
    fn isolated_command(&self, live_search: bool) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.prefix)
            .args(["exec", "--sandbox", "read-only", "--ephemeral", "--ignore-user-config", "--ignore-rules", "--skip-git-repo-check", "-C"])
            .arg(&self.workspace)
            .arg("--json");
        for feature in DISABLED_FEATURES { cmd.args(["--disable", feature]); }
        let search = if live_search { "web_search=\"live\"" } else { "web_search=disabled" };
        cmd.args(["-c", "features.memories=false", "-c", search]);
        let effort = if live_search {
            crate::web_research::search_effort("openai", &self.model, self.effort.as_deref())
        } else {
            self.effort.clone()
        };
        // A TOML string, so the value keeps its double quotes inside the one argument. `effort` was validated against the model's table.
        if let Some(effort) = effort { cmd.arg("-c").arg(format!("model_reasoning_effort=\"{effort}\"")); }
        if self.model != DEFAULT_MODEL { cmd.args(["-m", &self.model]); }
        cmd.current_dir(&self.workspace);
        for var in SCRUBBED_ENV { cmd.env_remove(var); }
        cmd
    }

    fn run_with(&self, prompt: &str, images: &[ImageInput], stop: &AtomicBool, limits: &Limits) -> Result<ProviderReply, AssistantError> {
        if prompt.len() > limits.input_bytes { return Err(AssistantError::new("oversize", "El contexto supera el límite de entrada configurado")); }
        std::fs::create_dir_all(&self.workspace).map_err(|_| AssistantError::new("provider", "Radar no pudo preparar su carpeta del asistente para Codex"))?;
        let mut cmd = self.isolated_command(false);
        // As the native turn sends them: files of this run, written from the checked bytes and removed after it.
        let files = TempFile::of_images(&self.workspace, images).map_err(|_| AssistantError::new("provider", "Radar no pudo preparar las imágenes para Codex"))?;
        for file in &files {
            let mut arg = OsString::from("--image=");
            arg.push(file.path());
            cmd.arg(arg);
        }
        cmd.arg("-");
        match opencode_process::run_with_input(cmd, prompt.as_bytes(), stop, limits.timeout, limits.output_bytes) {
            Ok(out) => parse_stream(&out.bytes, &self.model).map_err(|e| {
                // A failing exit with no usable events still needs a plain explanation.
                if !out.success && e.code == "unsupported" { AssistantError::new("provider", "Codex terminó con un error") } else { e }
            }),
            Err(failure) => Err(crate::assistant::process_failure("Codex", failure)),
        }
    }
}

#[cfg(test)]
mod tests;
