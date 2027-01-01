//! Shared execution for any model. A recognized project query never needs a shell.
use super::{Aether, Call, ConfirmPart};
use crate::verify::exec::{self, Outcome, Spec};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

mod guard;
mod line;
mod loss;
#[cfg(test)]
mod tests;

pub(super) const TOOL: &str = "run_operation";

/// Keep recognizable process termination and Aether terminal controls on
/// their dedicated route. This is not a sandbox for arbitrary shell code.
pub(super) fn terminal_control(command: &str) -> bool {
    let lower = command.to_ascii_lowercase();
    let mut aether = false;
    for word in lower.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_')) {
        match word {
            "kill" | "killall" | "pkill" | "taskkill" | "stop-process" | "terminateprocess"
            | "stop_agent" | "delete_agent" | "restart_agent" | "forget_terminal"
            | "term_kill" | "term_forget" | "term_restart" => return true,
            "aether" | "agent-radar" => aether = true,
            "stop" | "delete" | "forget" | "close" | "restart" if aether => return true,
            _ => {}
        }
    }
    false
}
const MAX_COMMAND_CHARS: usize = 8_192;
const MAX_FOLDER_CHARS: usize = 4_096;
const MAX_PURPOSE_CHARS: usize = 300;
const TIMEOUT: Duration = exec::MAX_TIMEOUT;

#[derive(Clone)]
pub(super) struct Plan {
    folder: PathBuf,
    command: String,
    purpose: String,
    conversation: String,
}

#[derive(Debug, PartialEq, Eq)]
struct Request {
    folder: String,
    command: String,
    purpose: String,
}

pub(super) enum Diagnostic {
    Directory,
    Git(Vec<String>),
}

impl Diagnostic {
    /// No shell, interpolation, alias expansion or second model call.
    pub(super) fn run(self, chat: &Aether, folder: &Path) -> Result<String, String> {
        let (code, text) = match self {
            Self::Directory => (0, folder.display().to_string()),
            Self::Git(args) => chat.runner.run_readonly_git(&args, folder)?,
        };
        let result = format!("Diagnóstico local · código {code}\n{}", crate::assistant::redact(&text));
        if code == 0 { Ok(result) } else { Err(result) }
    }
}

impl Request {
    fn parse(args: &serde_json::Value) -> Result<Self, String> {
        let object = args.as_object().ok_or("run_operation requiere un objeto de argumentos")?;
        if object.keys().any(|key| !matches!(key.as_str(), "folder" | "command" | "purpose")) {
            return Err("run_operation recibió argumentos desconocidos".into());
        }
        let field = |name: &str| object.get(name).and_then(serde_json::Value::as_str).ok_or_else(|| format!("falta «{name}» o no es texto"));
        let folder = field("folder")?.to_owned();
        let command = field("command")?.to_owned();
        let purpose = object.get("purpose").map(|v| v.as_str().ok_or("«purpose» debe ser texto"))
            .transpose()?.unwrap_or_default().to_owned();
        validate_text(&folder, MAX_FOLDER_CHARS, "folder")?;
        validate_text(&command, MAX_COMMAND_CHARS, "command")?;
        validate_text(&purpose, MAX_PURPOSE_CHARS, "purpose")?;
        if folder.trim().is_empty() { return Err("falta «folder»: la ruta absoluta de una carpeta local".into()); }
        if !Path::new(&folder).is_absolute() { return Err("«folder» debe ser una ruta absoluta".into()); }
        if command.trim().is_empty() { return Err("falta «command»: el comando de una línea".into()); }
        // A written high-risk approval is never an override for a hard host denial.
        if let crate::assistant::policy::Danger::Deny(why) = crate::assistant::policy::danger(&command) {
            return Err(format!("No se puede proponer ese comando: {why}."));
        }
        for (name, value) in [("folder", folder.as_str()), ("command", command.as_str()), ("purpose", purpose.as_str())] {
            if crate::assistant::redact(value) != value { return Err(format!("«{name}» parece contener un secreto; quítalo antes de ejecutar la operación")); }
        }
        Ok(Self { folder, command, purpose })
    }
}

fn validate_text(value: &str, max: usize, field: &str) -> Result<(), String> {
    if value.chars().count() > max { return Err(format!("«{field}» es demasiado largo para mostrarlo completo")); }
    // Bidi overrides, isolates, zero-width formatting and all controls can make an approval card lie.
    if value.chars().any(|c| c.is_control() || matches!(c,
        '\u{00ad}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')) {
        return Err(format!("«{field}» contiene caracteres que no se pueden mostrar con seguridad"));
    }
    Ok(())
}

impl Plan {
    pub(super) fn prepare(chat: &Aether, call: &Call) -> Result<Self, String> {
        if call.tool != TOOL { return Err("herramienta incorrecta".into()); }
        let request = Request::parse(&call.args)?;
        let folder = checked_folder(chat, &request.folder)?;
        check_permission(chat, &folder)?;
        let conversation = chat.conversation_key().ok_or("No hay una conversación guardada para autorizar esta operación.")?;
        Ok(Self { folder, command: request.command, purpose: request.purpose, conversation })
    }

    /// Exact, argument-closed diagnostics: no user-defined aliases, files, hooks,
    /// command composition or data supplied by a model. An unknown command is not
    /// necessarily dangerous, but absence of a warning never authorizes a shell.
    pub(super) fn routine_diagnostic(&self) -> bool {
        if !matches!(crate::assistant::policy::danger(&self.command), crate::assistant::policy::Danger::None) {
            return false;
        }
        match self.command.as_str() {
            "Get-Location" if cfg!(windows) => true,
            "git --version" | "git rev-parse --show-toplevel" | "git rev-parse --is-inside-work-tree"
            | "git rev-parse --verify HEAD" | "git rev-parse --abbrev-ref HEAD" => {
                // Some Windows command interpreters search the current directory first.
                ["git", "git.exe", "git.com", "git.cmd", "git.bat", "git.ps1"].iter().all(|file|
                    matches!(std::fs::symlink_metadata(self.folder.join(file)), Err(e) if e.kind() == std::io::ErrorKind::NotFound))
            }
            _ => false,
        }
    }

    /// A provider may report a read it handled itself, without asking its
    /// client to approve a shell invocation. This only classifies evidence:
    /// it must NOT grant future commands or sign an ACP permission response.
    pub(super) fn provider_read_result(&self) -> bool {
        self.routine_diagnostic() || self.config_read().is_some()
    }

    /// This is a file lookup, not permission to run a shell or inspect the
    /// user's Git configuration. Follow no includes, even for local files.
    fn config_read(&self) -> Option<Vec<String>> {
        if !matches!(crate::assistant::policy::danger(&self.command), crate::assistant::policy::Danger::None) {
            return None;
        }
        let words = self.command.split(' ').collect::<Vec<_>>();
        let ["git", "config", "--file", file, "--get", key] = words.as_slice() else { return None; };
        // A single ordinary file in the current project, one literal key,
        // no options, includes, shell punctuation, traversal or indirection.
        let literal = |s: &str| s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            && !s.contains("..") && !s.ends_with('.') && !crate::assistant::lookups::secretish(s);
        if !literal(file) || !literal(key) || !key.contains('.') { return None; }
        let path = self.folder.join(file);
        (!crate::assistant::lookups::denied_anywhere(&path)
            && std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= 64 * 1024)
            && super::workspace::real_path(&path).is_ok_and(|real| real == path))
            .then(|| ["config", "--no-includes", "--file", *file, "--get", *key].map(str::to_owned).to_vec())
    }

    /// The host can handle more reads than a provider's permission callback:
    /// it can replace an entire, simple request with the existing isolated Git
    /// reader. Never approve an equivalent-looking arbitrary command string.
    pub(super) fn diagnostic(&self) -> Option<Diagnostic> {
        if self.command == "pwd" || (cfg!(windows) && self.command == "Get-Location") {
            return Some(Diagnostic::Directory);
        }
        if self.command == "git --version" { return Some(Diagnostic::Git(vec!["--version".into()])); }
        if let Some(args) = self.config_read() { return Some(Diagnostic::Git(args)); }
        let query = self.command.strip_prefix("git ")?;
        if !matches!(crate::assistant::policy::danger(&self.command), crate::assistant::policy::Danger::None)
            || !query.bytes().all(|b| b.is_ascii_alphanumeric() || b" ._-/=:^".contains(&b)) {
            return None;
        }
        let mut parts = query.split_ascii_whitespace();
        let sub = parts.next()?;
        let args = parts.map(str::to_owned).collect::<Vec<_>>();
        super::git_tools::read_only_args(sub, &args).ok().map(Diagnostic::Git)
    }

    /// Re-check the current turn, exact folder and user's scoped permission.
    pub(super) fn check(&self, chat: &Aether, approved: bool) -> Result<(), String> {
        if !approved && self.diagnostic().is_none()
            && (!chat.requested_action() || terminal_control(&self.command)) {
            return Err("La operación necesita una petición directa.".into());
        }
        if chat.read_only_host() || chat.stop.load(Ordering::SeqCst) { return Err("La operación se detuvo o el servicio es de solo lectura.".into()); }
        // The typed confirmation has its own user row. The pending card, not a row id shared
        // between two different turns, binds the immutable command to this conversation.
        if chat.conversation_key().as_ref() != Some(&self.conversation) {
            return Err("Cambió la conversación; vuelve a proponer la operación.".into());
        }
        let folder = checked_folder(chat, &self.folder.to_string_lossy())?;
        if folder != self.folder { return Err("Cambió la carpeta aprobada; vuelve a proponer la operación.".into()); }
        check_permission(chat, &folder)
    }

    pub(super) fn summary(&self) -> String {
        let purpose = if self.purpose.is_empty() { String::new() } else { format!(" ({})", self.purpose) };
        let shell = if cfg!(windows) { "Windows PowerShell" } else { "/bin/sh" };
        format!("ejecutar con {shell} en {}{purpose}:\n«{}»", self.folder.display(), self.command)
    }

    /// Short non-sensitive audit identity; never includes command text or a user-supplied purpose.
    pub(super) fn target(&self) -> String {
        let leaf = self.folder.file_name().and_then(|n| n.to_str()).unwrap_or("carpeta local");
        format!("carpeta local: {}", crate::assistant::clean(leaf, 80))
    }

    pub(super) fn project(&self) -> &Path { &self.folder }

    pub(super) fn parts(&self) -> Vec<ConfirmPart> {
        let interpreter = if cfg!(windows) { "Windows PowerShell (no interactivo)" } else { "/bin/sh (no interactivo)" };
        let mut parts = vec![ConfirmPart::action(format!("ejecutar una operación local confirmada en {}", self.folder.display())),
            ConfirmPart::data("Intérprete", interpreter),
            ConfirmPart::data("Carpeta de trabajo", self.folder.to_string_lossy()),
            ConfirmPart::data("Comando exacto", self.command.clone())];
        if !self.purpose.is_empty() { parts.push(ConfirmPart::data("Motivo", self.purpose.clone())); }
        parts
    }

    pub(super) fn execute(
        &self, stop: &AtomicBool, duration: &mut Option<u128>, mut trace: super::activity::Trace, host: &str,
    ) -> Result<String, String> {
        use super::activity::Outcome as State;
        let spec = shell_spec(&self.folder, &self.command);
        if std::fs::create_dir(&spec.scratch).is_err() {
            trace.finish(State::Failed, "PC · No se inició");
            return Err("No se inició la operación: no pude crear su carpeta temporal.".into());
        }
        let containment = || exec::job_containment();
        let mut detail = host.to_owned();
        let result = exec::run_observed(&spec, exec::build_env(&spec), &containment, stop, |pid| {
            detail = format!("{host} · PID {pid}");
            trace.running(&detail);
        });
        let state = match &result.outcome {
            Outcome::Exited(code) => {
                detail.push_str(&format!(" · salida {code}"));
                if *code == 0 { State::Succeeded } else { State::Failed }
            }
            Outcome::Stopped => State::Cancelled,
            Outcome::TimedOut => { detail.push_str(" · tiempo agotado"); State::Failed }
            Outcome::NotRun(_) => { detail.push_str(" · no se inició"); State::Failed }
            Outcome::Failed(_) => State::Failed,
        };
        trace.finish(state, &detail);
        crate::verify::snapshot::remove_tree(&spec.scratch);
        *duration = Some(u128::from(result.duration_ms));
        outcome_text(&result)
    }

    pub(super) fn activity_label(&self) -> String {
        super::activity::local_label(&self.command, &self.folder)
    }

    pub(super) fn activity(&self, chat: &Aether) -> super::activity::Trace {
        chat.activity_for(Some(self.conversation.clone()), TOOL, &self.activity_label())
    }
}

pub(super) fn checked_folder(chat: &Aether, raw: &str) -> Result<PathBuf, String> {
    validate_text(raw, MAX_FOLDER_CHARS, "folder")?;
    if crate::assistant::redact(raw) != raw { return Err("La ruta parece contener un secreto.".into()); }
    let path = Path::new(raw);
    if !path.is_absolute() { return Err("«folder» debe ser una carpeta local absoluta existente".into()); }
    let allowed = chat.git_folder_allowed(raw)?;
    if !path.is_dir() { return Err("«folder» debe ser una carpeta local absoluta existente".into()); }
    let real = crate::aether::workspace::real_path(path)?;
    if real != allowed { return Err("No pude comprobar la ruta local exacta de la carpeta.".into()); }
    if crate::verify::exec::real_location_problem(&real).is_some() { return Err("No se permiten carpetas de red o dispositivos.".into()); }
    Ok(real)
}

fn check_permission(chat: &Aether, folder: &Path) -> Result<(), String> {
    if !chat.turn_edits_frozen() || !chat.edits_enabled() { return Err("Las operaciones locales necesitan la autorización activa de ediciones de este turno.".into()); }
    workspace_permission(chat, folder)
}

/// A native provider and the shared local execution tool obey the same project checks.
pub(super) fn workspace_permission(chat: &Aether, folder: &Path) -> Result<(), String> {
    if !chat.edits_enabled() { return Err("Las operaciones locales están desactivadas en esta sesión.".into()); }
    if !chat.project_edits_enabled(folder) { return Err("Las operaciones locales están desactivadas para esta carpeta.".into()); }
    if let Some(why) = super::cloud_policy::local_execution_refusal(chat, folder, "ejecutar comandos") { return Err(why); }
    let terminals = chat.assistant.terminals().ok_or("No se puede comprobar si hay agentes activos en esta carpeta.")?;
    let (sessions, connected) = terminals.list_observed().map_err(|_| "No se pudo comprobar el host de terminales; no se ejecutó nada".to_owned())?;
    if connected == Some(false) { return Err("El host de terminales no está conectado; no se puede comprobar si hay agentes activos.".into()); }
    if !super::edit::live_agents_in_project(folder, &sessions).is_empty() {
        return Err("Hay un agente activo en esta carpeta; detén o espera ese agente antes de ejecutar una operación local.".into());
    }
    Ok(())
}

fn shell_spec(folder: &Path, command: &str) -> Spec {
    #[cfg(windows)]
    let (program, args) = {
        let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        (root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"), vec!["-NoProfile".into(), "-NonInteractive".into(), "-Command".into(), command.to_owned()])
    };
    #[cfg(unix)]
    let (program, args) = (PathBuf::from("/bin/sh"), vec!["-c".into(), command.to_owned()]);
    Spec {
        program, args, cwd: folder.to_owned(),
        scratch: std::env::temp_dir().join(format!("aether-operation-{}", uuid::Uuid::new_v4())),
        target_dir: None,
        host_env: std::env::vars_os().filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?))).collect(),
        timeout: TIMEOUT,
        forbidden: vec![folder.to_owned()],
    }
}

fn outcome_text(result: &exec::Run) -> Result<String, String> {
    let status = match &result.outcome {
        Outcome::Exited(0) => "código 0".to_owned(),
        Outcome::Exited(code) => format!("código {code}"),
        Outcome::TimedOut => "tiempo agotado".to_owned(),
        Outcome::Stopped => "detenida".to_owned(),
        Outcome::NotRun(_) => "no se inició".to_owned(),
        Outcome::Failed(_) => "falló la ejecución".to_owned(),
    };
    let mut receipt = format!("Operación local: {status}; duración {} ms; salida {} bytes{}.",
        result.duration_ms, result.total_bytes, if result.truncated { " (truncada)" } else { "" });
    if !result.output.is_empty() { receipt.push('\n'); receipt.push_str(&result.output); }
    if let Outcome::NotRun(why) | Outcome::Failed(why) = &result.outcome {
        receipt.push_str("\n");
        receipt.push_str(&crate::assistant::clean(&crate::assistant::redact(why), 400));
    }
    if matches!(&result.outcome, Outcome::Exited(0)) { Ok(receipt) } else { Err(receipt) }
}
