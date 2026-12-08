//! Guided setup (`aether-tui --setup`, `/setup`): diagnosis, provider, keys and logins, Claude Code integration, summary.
//!
//! UI-agnostic: every question goes through [`Prompter`] and every fact about the machine through [`Env`], so the flow is
//! scripted in tests and the console (or any other front end) only supplies the two. Nothing here stores a secret in a
//! file of Aether: keys go to the OS key store (the same one `/key` uses) or stay in the user's own environment.

use crate::assistant::availability::Host;
use crate::assistant::registry;
use crate::deepseek_balance::KeyStore;
use crate::persistence::Memory;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) mod agy;
pub(crate) mod auth;
pub(crate) mod claude;
pub(crate) mod diagnosis;
pub(crate) mod provider;
pub(crate) mod ui;
#[cfg(test)]
pub(crate) mod tests;

/// The user cancelled (Ctrl+C, end of input): nothing else is asked and nothing further is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Aborted;

pub(crate) type Ask<T> = Result<T, Aborted>;

/// What a printed line means; the front end decides how it looks (the console colours it, a test reads the plain text).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    Plain,
    /// The name of the product in the welcome.
    Title,
    /// A step header.
    Step,
    /// Done (`✓`).
    Ok,
    /// Needs the user's attention (`!`, `○`).
    Warn,
    /// Information (`·`).
    Info,
    /// Quiet: hints, rules, things that are missing.
    Dim,
    /// Text to copy: a command, a block of JSON.
    Command,
}

/// What the flow needs from a front end.
pub(crate) trait Prompter {
    /// Prints text (may span lines).
    fn say(&mut self, text: &str);
    /// Prints one line that means `tone`; without styling it is just `say`.
    fn emit(&mut self, _tone: Tone, text: &str) { self.say(text); }
    /// One of `options` (index); `default` is what an empty answer picks.
    fn choice(&mut self, question: &str, options: &[String], default: usize) -> Ask<usize>;
    /// Yes or no; `default` is what an empty answer picks.
    fn yes_no(&mut self, question: &str, default: bool) -> Ask<bool>;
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
    /// The default working folder (`GitHub` inside the Documents folder), shown in the summary and never asked about.
    pub projects_root: Option<PathBuf>,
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
const COME_BACK: &str = "Cuando quieras, escribe `aether` en tu terminal para abrir la interfaz.";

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
            run_login: Box::new(|_, _| Err("sin ejecución en pruebas".into())), projects_root: None, claude_settings: None, statusline_script: None,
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
                    // `local` is keyless: it has no store, like `auto` and the CLIs.
                    Some(api) => match api.os_key_store() {
                        Some(store) => Arc::new(store),
                        None => Arc::new(NoStore),
                    },
                    None => Arc::new(NoStore),
                },
            }),
            run_login: Box::new(|program, args| {
                std::process::Command::new(program).args(args).status().map(|s| s.success()).map_err(|e| format!("{:?}", e.kind()))
            }),
            claude_settings: claude::settings_path(var("CLAUDE_CONFIG_DIR").as_deref(), home.as_deref()),
            statusline_script: statusline_script(&*var, &repo),
            hooks_template: hooks_template(&*var),
            projects_root: Some(PathBuf::from(crate::aether::default_root())),
            var,
            now_ms: crate::collector::now_ms(),
        }
    }
}

/// The five steps. A cancelled prompt ends the run; each step already saved what the user confirmed, atomically.
pub(crate) fn run(memory: &Memory, p: &mut dyn Prompter, env: &Env) -> Outcome {
    match flow(memory, p, env) {
        Ok(open_tui) => Outcome::Done { open_tui },
        Err(Aborted) => {
            p.say("");
            ui::warn(p, CANCELLED);
            Outcome::Aborted
        }
    }
}

fn flow(memory: &Memory, p: &mut dyn Prompter, env: &Env) -> Ask<bool> {
    ui::welcome(p);
    ui::step(p, 1, "Reviso qué herramientas tienes instaladas (solo lectura).");
    for (tone, line) in diagnosis::lines(&diagnosis::diagnose(env)) { p.emit(tone, &line); }
    ui::step(p, 2, "Elige qué motor responde a AETHER; podrás cambiarlo con /provider.");
    let engine = provider::run(memory, p, env)?;
    ui::step(p, 3, "Tu clave nunca se guarda en un archivo de AETHER.");
    auth::run(memory, p, env, &engine)?;
    ui::step(p, 4, "Opcional: conecta Claude Code con AETHER (con copia de seguridad).");
    claude::run(p, env)?;
    ui::step(p, 5, "Así queda tu configuración.");
    for (tone, line) in summary_lines(memory, env) { p.emit(tone, &line); }
    p.say("");
    let open = p.yes_no("¿Abrir AETHER ahora?", true)?;
    if !open { ui::info(p, COME_BACK); }
    Ok(open)
}

/// The closing card: the active provider, which agents are ready, the Claude Code integration and the projects folder.
pub(crate) fn summary_lines(memory: &Memory, env: &Env) -> Vec<(Tone, String)> {
    let engine = memory.engine_settings().engine;
    let model = memory.engine_models().get(&engine).map(|m| format!(" · modelo {m}")).unwrap_or_default();
    let effort = memory.engine_efforts().get(&engine).map(|e| format!(" · esfuerzo {e}")).unwrap_or_default();
    let status = provider::status(&engine, env);
    let ready: Vec<&str> = provider::ENGINES.iter().copied().filter(|e| *e != "auto" && provider::status(e, env) == provider::Status::Ready).collect();
    let row = |label: &str, value: String| (Tone::Plain, format!("  │ {label:<15} {value}"));
    let mut lines = vec![
        if status == provider::Status::Ready { (Tone::Ok, "  ╭─ ✓ Todo listo ──────────────".to_owned()) } else { (Tone::Warn, "  ╭─ ! Casi listo ──────────────".to_owned()) },
        row("Proveedor", format!("{engine}{model}{effort} · {}", status.label())),
        row("Agentes listos", if ready.is_empty() { "ninguno".to_owned() } else { ready.join(", ") }),
        row("Claude Code", claude::integration(env).label().to_owned()),
    ];
    if let Some(root) = &env.projects_root { lines.push(row("Proyectos", root.display().to_string())); }
    lines.push((Tone::Dim, "  ╰─────────────────────────────".to_owned()));
    lines
}

/// The summary as plain text.
#[cfg(test)]
pub(crate) fn summary(memory: &Memory, env: &Env) -> String {
    summary_lines(memory, env).into_iter().map(|(_, line)| line).collect::<Vec<_>>().join("\n")
}

/// What `/setup` shows inside the TUI: the diagnosis and the exact commands of every step, named like the console flow.
pub(crate) fn guidance(env: &Env) -> String {
    let states: Vec<String> = provider::ENGINES.iter().map(|e| format!("{e}: {}", provider::status(e, env).label())).collect();
    let engines = provider::ENGINES.join(", ");
    let key_vars = registry::ENGINES.iter().filter_map(|e| e.key_env).collect::<Vec<_>>().join(" / ");
    format!(
        "Paso 1 · Entorno\n{}\n\n\
         Paso 2 · Proveedor\n  · /provider <motor>  ({engines}); luego /model y /effort.\n  · {}\n\n\
         Paso 3 · Clave o inicio de sesión\n  · /key deepseek, /key anthropic o /key openai (campo oculto, {}), o la variable {key_vars}.\n  · claude: ejecuta `claude` y usa /login. Codex: `codex login` en otra terminal.\n\n\
         Paso 4 · Claude Code\n  · Hooks y statusLine, con copia de seguridad: lo hace el asistente.\n\n\
         Paso 5 · Resumen\n  · El asistente interactivo completo se abre desde una terminal con `aether setup` (o `aether-tui --setup`).",
        diagnosis::render(&diagnosis::diagnose(env)),
        states.join(" · "),
        auth::key_store_names(cfg!(windows)).short,
    )
}
