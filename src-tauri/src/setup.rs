//! Guided setup (`aether-tui --setup`, `/setup`): diagnosis, provider, keys and logins, roots, Claude Code integration, summary.
//!
//! UI-agnostic: every question goes through [`Prompter`] and every fact about the machine through [`Env`], so the flow is
//! scripted in tests and the console (or any other front end) only supplies the two. Nothing here stores a secret in a
//! file of Aether: keys go to the OS key store (the same one `/key` uses) or stay in the user's own environment.

use crate::assistant::availability::Host;
use crate::deepseek_balance::KeyStore;
use crate::persistence::Memory;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) mod auth;
pub(crate) mod claude;
pub(crate) mod diagnosis;
pub(crate) mod provider;
pub(crate) mod roots;
#[cfg(test)]
pub(crate) mod tests;

/// The user cancelled (Ctrl+C, end of input): nothing else is asked and nothing further is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Aborted;

pub(crate) type Ask<T> = Result<T, Aborted>;

/// What the flow needs from a front end.
pub(crate) trait Prompter {
    /// Prints text (may span lines).
    fn say(&mut self, text: &str);
    /// One of `options` (index); `default` is what an empty answer picks.
    fn choice(&mut self, question: &str, options: &[String], default: usize) -> Ask<usize>;
    /// Yes or no; `default` is what an empty answer picks.
    fn yes_no(&mut self, question: &str, default: bool) -> Ask<bool>;
    /// A visible line of text (a path).
    fn text(&mut self, question: &str) -> Ask<String>;
    /// A line typed without echo (a key).
    fn hidden(&mut self, question: &str) -> Ask<String>;
}

/// Every fact about the machine the flow reads or acts through. `system()` is the real one; tests build their own.
pub(crate) struct Env {
    /// Where the CLIs and their sessions are looked for (stats only).
    pub host: Host,
    /// The process environment, read only (presence of `DEEPSEEK_API_KEY`, `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`).
    pub var: Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
    /// Whether Engram answers on its loopback port.
    pub engram_up: Box<dyn Fn() -> bool>,
    /// The key store of an engine id (`deepseek`, `anthropic-api`, `openai-api`).
    pub keys: Box<dyn Fn(&str) -> Arc<dyn KeyStore>>,
    /// Runs an official login command with the terminal inherited; `Ok(true)` when it exited successfully.
    pub run_login: Box<dyn Fn(&Path, &[&str]) -> Result<bool, String>>,
    /// The user's profile folder (`%USERPROFILE%`).
    pub home: Option<PathBuf>,
    /// Claude Code's `settings.json`.
    pub claude_settings: Option<PathBuf>,
    /// `claude-statusline.mjs`, when there is a copy to point Claude Code at.
    pub statusline_script: Option<PathBuf>,
    /// The hooks template (`docs/claude-code-hooks.json`).
    pub hooks_template: String,
    pub now_ms: u64,
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Finished; `open_tui` is the user's answer to «¿Abrir AETHER ahora?».
    Done { open_tui: bool },
    Aborted,
}

/// What the hooks template says when the wrapper does not hand one over (`AETHER_HOOKS_TEMPLATE`).
const EMBEDDED_HOOKS: &str = include_str!("../../docs/claude-code-hooks.json");

const CANCELLED: &str = "Configuración cancelada. Lo que ya confirmaste quedó guardado; lo demás no se tocó.";

/// The status line script: `AETHER_STATUSLINE_SCRIPT` (set by the npm wrapper) when it names an existing absolute file, else the
/// copy of the source checkout (`<repo>/scripts/claude-statusline.mjs`), else none.
pub(crate) fn statusline_script(var: &dyn Fn(&str) -> Option<String>, repo: &Path) -> Option<PathBuf> {
    let wrapped = var("AETHER_STATUSLINE_SCRIPT").filter(|v| !v.trim().is_empty()).map(PathBuf::from);
    if let Some(path) = wrapped.filter(|p| p.is_absolute() && p.is_file()) { return Some(path); }
    Some(repo.join("scripts").join("claude-statusline.mjs")).filter(|p| p.is_file())
}

/// The hooks template: the file `AETHER_HOOKS_TEMPLATE` names when it reads as a JSON object with `hooks`, else the embedded copy.
pub(crate) fn hooks_template(var: &dyn Fn(&str) -> Option<String>) -> String {
    let wrapped = var("AETHER_HOOKS_TEMPLATE").filter(|v| !v.trim().is_empty()).and_then(|p| std::fs::read_to_string(p).ok());
    wrapped
        .filter(|text| serde_json::from_str::<serde_json::Value>(text).is_ok_and(|v| v.get("hooks").is_some_and(serde_json::Value::is_object)))
        .unwrap_or_else(|| EMBEDDED_HOOKS.to_owned())
}

/// A key store for an engine the setup has none for: reads nothing, saves nothing.
struct NoStore;

impl KeyStore for NoStore {
    fn get(&self) -> Result<Option<String>, String> { Ok(None) }
    fn set(&self, _: &str) -> Result<(), String> { Err("sin almacén de claves".into()) }
    fn clear(&self) -> Result<(), String> { Ok(()) }
}

impl Env {
    /// The real machine, or, under test, one with nothing on it: no test reads the real profile, environment or key store.
    pub(crate) fn system() -> Self {
        #[cfg(test)]
        return Self::sandbox();
        #[cfg(not(test))]
        Self::real()
    }

    #[cfg(test)]
    fn sandbox() -> Self {
        Self {
            host: Host::default(), var: Arc::new(|_| None), engram_up: Box::new(|| false), keys: Box::new(|_| Arc::new(NoStore)),
            run_login: Box::new(|_, _| Err("sin ejecución en pruebas".into())), home: None, claude_settings: None, statusline_script: None,
            hooks_template: EMBEDDED_HOOKS.to_owned(), now_ms: 0,
        }
    }

    #[cfg_attr(test, allow(dead_code))]
    fn real() -> Self {
        let var: Arc<dyn Fn(&str) -> Option<String> + Send + Sync> = Arc::new(|k| std::env::var(k).ok());
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).filter(|h| !h.is_empty()).map(PathBuf::from);
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().map(Path::to_path_buf).unwrap_or_default();
        Self {
            host: Host::current(),
            engram_up: Box::new(|| {
                crate::engram::Engram::new().with_timeout(std::time::Duration::from_millis(400)).capabilities() == crate::engram::Capability::Available
            }),
            keys: Box::new(|engine| match engine {
                "deepseek" => Arc::new(crate::deepseek_balance::OsKeyStore::deepseek()) as Arc<dyn KeyStore>,
                other => match crate::assistant::api::Engine::from_id(other) {
                    Some(api) => Arc::new(api.os_key_store()),
                    None => Arc::new(NoStore),
                },
            }),
            run_login: Box::new(|program, args| {
                std::process::Command::new(program).args(args).status().map(|s| s.success()).map_err(|e| format!("{:?}", e.kind()))
            }),
            claude_settings: claude::settings_path(var("CLAUDE_CONFIG_DIR").as_deref(), home.as_deref()),
            statusline_script: statusline_script(&*var, &repo),
            hooks_template: hooks_template(&*var),
            home,
            var,
            now_ms: crate::collector::now_ms(),
        }
    }
}

/// The six steps. A cancelled prompt ends the run; each step already saved what the user confirmed, atomically.
pub(crate) fn run(memory: &Memory, p: &mut dyn Prompter, env: &Env) -> Outcome {
    match flow(memory, p, env) {
        Ok(open_tui) => Outcome::Done { open_tui },
        Err(Aborted) => {
            p.say(CANCELLED);
            Outcome::Aborted
        }
    }
}

fn flow(memory: &Memory, p: &mut dyn Prompter, env: &Env) -> Ask<bool> {
    p.say("Asistente de configuración de AETHER. Ctrl+C lo cancela; nada se escribe sin tu confirmación.\n");
    p.say("Paso 1 de 6 — Diagnóstico del entorno (solo lectura)");
    p.say(&diagnosis::render(&diagnosis::diagnose(env)));
    p.say("\nPaso 2 de 6 — Proveedor principal de AETHER");
    let engine = provider::run(memory, p, env)?;
    p.say("\nPaso 3 de 6 — Clave o inicio de sesión");
    auth::run(memory, p, env, &engine)?;
    p.say("\nPaso 4 de 6 — Carpetas raíz de trabajo");
    roots::run(memory, p, env)?;
    p.say("\nPaso 5 de 6 — Integración opcional con Claude Code");
    claude::run(p, env)?;
    p.say("\nPaso 6 de 6 — Resumen");
    p.say(&summary(memory, env));
    p.yes_no("¿Abrir AETHER ahora?", true)
}

/// The active provider, the roots and which agents are ready.
pub(crate) fn summary(memory: &Memory, env: &Env) -> String {
    let engine = memory.engine_settings().engine;
    let model = memory.engine_models().get(&engine).map(|m| format!(" · modelo {m}")).unwrap_or_default();
    let effort = memory.engine_efforts().get(&engine).map(|e| format!(" · esfuerzo {e}")).unwrap_or_default();
    let state = provider::status(&engine, env).label();
    let mut roots = memory.aether_roots();
    if let Some(default) = roots::default_root(env).filter(|d| d.is_dir()) { roots.push(format!("{} (por defecto)", default.display())); }
    let ready: Vec<&str> = provider::ENGINES.iter().copied().filter(|e| *e != "auto" && provider::status(e, env) == provider::Status::Ready).collect();
    format!(
        "Proveedor activo: {engine}{model}{effort} ({state})\nRaíces de trabajo: {}\nAgentes listos: {}",
        if roots.is_empty() { "ninguna".to_owned() } else { roots.join(", ") },
        if ready.is_empty() { "ninguno".to_owned() } else { ready.join(", ") },
    )
}

/// What `/setup` shows inside the TUI: the diagnosis and the exact commands of every step.
pub(crate) fn guidance(env: &Env) -> String {
    let states: Vec<String> = provider::ENGINES.iter().map(|e| format!("{e}: {}", provider::status(e, env).label())).collect();
    format!(
        "{}\n\nProveedores: {}\n\n\
         1. Proveedor: /provider <motor>  (auto, claude, openai, deepseek, agy, anthropic-api, openai-api); luego /model y /effort.\n\
         2. Clave: /key deepseek, /key anthropic o /key openai (campo oculto, Administrador de credenciales); o la variable de entorno DEEPSEEK_API_KEY / ANTHROPIC_API_KEY / OPENAI_API_KEY.\n\
         3. Login: claude → ejecuta `claude` y usa /login; Codex → `codex login` en otra terminal.\n\
         4. Raíces: /roots, /roots add <ruta>, /roots remove <ruta>.\n\
         5. Claude Code (hooks y statusLine): lo hace el asistente con copia de seguridad.\n\n\
         El asistente interactivo completo se abre desde una terminal con `aether setup` (o `aether-tui --setup`).",
        diagnosis::render(&diagnosis::diagnose(env)),
        states.join(" · "),
    )
}
