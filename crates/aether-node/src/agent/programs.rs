//! The agents a policy can allow: how each one is described, started without a screen, contained and judged.
//! The node chooses all flags. The task and typed launch choices come from the same approved specification.

mod session;
#[cfg(test)]
mod tests;

pub(super) use session::session;

use super::{overflow, quota, AgentPolicy, STDERR_TAIL_BYTES};
use aether_run::agent::{swarm_prompt, AgentSpec, LaunchMode, PROFILE_ANTIGRAVITY, PROFILE_CLAUDE, PROFILE_CODEX, PROFILE_GENTLE_SHELL, PROFILE_OPENCODE};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

pub(super) const BWRAP: &str = "/usr/bin/bwrap";
const MAX_LINE: u64 = overflow::CAPACITY;
pub(super) const CAPTURE_ERROR_TEXT: &str = "No se pudo conservar un registro final del agente; no se puede confirmar su respuesta.";
const CAPTURE_ERROR: &[u8] = b"{\"type\":\"aether.capture_error\",\"reason\":\"provider_record_unretainable\"}\n";

/// Claude must confine its own commands or refuse to start: writes stay in the checkout and commands have no network.
const CLAUDE_SETTINGS: &str = r#"{"sandbox":{"enabled":true,"failIfUnavailable":true,"autoAllowBashIfSandboxed":true,"allowUnsandboxedCommands":false}}"#;

/// Login and cache folders retained inside containment; the rest of the account stays read-only.
const WRITABLE_HOME: [&str; 7] = [".gemini", ".gentle-shell", ".pi", ".claude", ".codex", ".cache", ".local/share/gentle-shell"];
const OPENCODE_HOME: [&str; 2] = [".local/share/opencode", ".local/state/opencode"];

/// One agent of the policy.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentProgram {
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<PathBuf>,
    /// Exact version text approved by the operator. Without it the installed version is reported, and each start must
    /// name the version that is installed at that moment: these programs update themselves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub model: String,
    /// An operator-chosen display label only; it is not a session id.
    pub session_alias: String,
}

impl AgentProgram {
    pub(super) fn validate(&self, profile: &str) -> Result<(), String> {
        if aether_run::agent::profile_name(profile).is_none() { return Err("unknown agent in the policy".into()); }
        if !super::label(&self.session_alias) { return Err("sessionAlias must be an operator label, not a session path or id".into()); }
        if self.version.as_ref().is_some_and(|v| v.is_empty() || !super::safe_text(v, 128)) { return Err("version must be exact nonempty version text".into()); }
        if !self.path.is_absolute() { return Err("agent path must be absolute".into()); }
        if self.home.as_ref().is_some_and(|p| !p.is_absolute() || profile == PROFILE_ANTIGRAVITY) { return Err("agent home is not supported or not absolute".into()); }
        if self.model.is_empty() || self.model.starts_with('-') || !super::safe_text(&self.model, 128) { return Err("model must be explicit".into()); }
        if profile == PROFILE_OPENCODE && !opencode_model(&self.model) { return Err("OpenCode model must be an explicit provider/model id".into()); }
        Ok(())
    }
}

fn opencode_model(model: &str) -> bool {
    let Some((provider, name)) = model.split_once('/') else { return false };
    let valid_part = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    valid_part(provider) && valid_part(name)
}

impl AgentPolicy {
    fn names_codex(&self) -> bool {
        !self.session_alias.is_empty() || !self.codex_version.is_empty() || !self.model.is_empty()
            || !self.codex_path.as_os_str().is_empty() || self.codex_home.is_some()
    }

    pub(super) fn validate_programs(&self) -> Result<(), String> {
        if self.names_codex() {
            if self.agents.contains_key(PROFILE_CODEX) { return Err("codex is described twice in the policy".into()); }
            if self.codex_version.is_empty() { return Err("codex_version must be exact nonempty version text".into()); }
        } else if self.agents.is_empty() {
            return Err("agent policy must allow at least one agent".into());
        }
        self.programs().try_for_each(|(profile, program)| program.validate(profile))
    }

    /// The first policy format describes only Codex, in fields of its own.
    pub(super) fn program(&self, profile: &str) -> Option<AgentProgram> {
        if profile == PROFILE_CODEX && self.names_codex() {
            return Some(AgentProgram {
                path: self.codex_path.clone(), home: self.codex_home.clone(), version: Some(self.codex_version.clone()),
                model: self.model.clone(), session_alias: self.session_alias.clone(),
            });
        }
        self.agents.get(profile).cloned()
    }

    pub(super) fn programs(&self) -> impl Iterator<Item = (&'static str, AgentProgram)> + '_ {
        aether_run::agent::profiles().filter_map(|profile| Some((profile, self.program(profile)?)))
    }
}

/// The version of the installed program, or `None` when it does not answer or is not the approved one.
pub(super) fn installed_version(profile: &str, program: &AgentProgram) -> Option<String> {
    let gentle = profile == PROFILE_GENTLE_SHELL;
    let args: &[&str] = if gentle { &["--version", "--json"] } else { &["--version"] };
    let (seconds, bytes) = if gentle { (20, 1024) } else { (5, 130) };
    let output = crate::control::run(&program.path, args,
        &[("PATH", &search_path(profile)), ("HOME", &super::home())], Duration::from_secs(seconds), bytes).ok()?;
    if !output.status.success() { return None; }
    let version = if gentle { gentle_version(&output.stdout)? } else { version_line(&output.stdout)? };
    program.version.as_ref().map_or(true, |approved| *approved == version).then_some(version)
}

#[cfg(test)]
pub(super) fn version_matches(bytes: &[u8], expected: &str) -> bool { version_line(bytes).as_deref() == Some(expected) }

pub(super) fn version_line(bytes: &[u8]) -> Option<String> {
    let line = bytes.strip_suffix(b"\r\n").or_else(|| bytes.strip_suffix(b"\n")).unwrap_or(bytes);
    std::str::from_utf8(line).ok().filter(|v| !v.is_empty() && super::safe_text(v, 128)).map(str::to_owned)
}

/// Gentle Shell reports its folder too; only its version and the one of Pi, which runs the model, are kept.
pub(super) fn gentle_version(bytes: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    if value["schema"] != "gentle-shell.version/v1" { return None; }
    version_line(format!("gentle-shell {} pi {}", value["gentleShell"].as_str()?, value["pi"].as_str()?).as_bytes())
}

pub(super) fn search_path(profile: &str) -> String {
    // Gentle Shell looks for the programs of its providers, which each account installs for itself.
    if matches!(profile, PROFILE_GENTLE_SHELL | PROFILE_OPENCODE) { format!("/usr/bin:/bin:{}/.local/bin", super::home()) } else { "/usr/bin:/bin".into() }
}

fn arguments(
    spec: &AgentSpec,
    program: &AgentProgram,
    resume: Option<&str>,
    sessions: &str,
) -> Result<Vec<String>, String> {
    spec.validate()?;
    let profile = spec.profile.as_str();
    if resume.is_some_and(|id| !session::valid(profile, id)) { return Err("invalid agent session".into()); }
    let model = spec.model.as_deref().unwrap_or(&program.model);
    // Claude's mode occupies --effort. Its independent reasoning level is scoped to this child in build().
    let effort = match spec.mode {
        Some(LaunchMode::Ultracode) => Some(LaunchMode::Ultracode.as_str()),
        _ => spec.effort.as_deref(),
    };
    let args: Vec<String> = match (profile, resume) {
        (PROFILE_CODEX, Some(id)) => {
            let mut out = vec!["resume", id, "--sandbox", "workspace-write", "--ask-for-approval", "on-request", "--model", model]
                .into_iter().map(str::to_owned).collect::<Vec<_>>();
            if let Some(effort) = effort { out.extend(["-c".into(), format!("model_reasoning_effort={effort}")]); }
            out
        }
        (PROFILE_CLAUDE, Some(id)) => {
            let mut out = vec!["--resume", id, "--permission-mode", "acceptEdits", "--strict-mcp-config",
                "--settings", CLAUDE_SETTINGS, "--model", model].into_iter().map(str::to_owned).collect::<Vec<_>>();
            if let Some(effort) = effort { out.extend(["--effort".into(), effort.to_owned()]); }
            out
        }
        (PROFILE_ANTIGRAVITY, Some(id)) => vec!["--conversation", id, "--mode", "accept-edits", "--sandbox", "--model", model]
            .into_iter().map(str::to_owned).collect(),
        (PROFILE_OPENCODE, Some(id)) => vec!["--session".into(), id.to_owned()],
        (PROFILE_CODEX, None) => {
            let mut out = vec!["exec", "--json", "--sandbox", "workspace-write", "--model", model]
                .into_iter().map(str::to_owned).collect::<Vec<_>>();
            if let Some(effort) = effort { out.extend(["-c".into(), format!("model_reasoning_effort={effort}")]); }
            out.push("-".into());
            out
        }
        (PROFILE_CLAUDE, None) => {
            let mut out = vec!["--print", "--verbose", "--input-format", "text", "--output-format", "stream-json",
                "--permission-mode", "acceptEdits", "--permission-prompts", "none", "--strict-mcp-config",
                "--settings", CLAUDE_SETTINGS, "--model", model].into_iter().map(str::to_owned).collect::<Vec<_>>();
            if let Some(effort) = effort { out.extend(["--effort".into(), effort.to_owned()]); }
            out
        }
        (PROFILE_ANTIGRAVITY, None) => {
            let mut out = vec!["--input-format", "stream-json", "--output-format", "stream-json",
                "--mode", "accept-edits", "--sandbox", "--no-server"];
            // Only an explicitly approved swarm gets a slash command. input() fixes the first token of that message.
            if spec.mode != Some(LaunchMode::Swarm) { out.push("--disable-slash-commands"); }
            out.extend(["--model", model]);
            out.into_iter().map(str::to_owned).collect()
        }
        // The Linux OpenCode CLI accepts stdin directly. The v2 assistant's --standalone is not a run flag here.
        (PROFILE_OPENCODE, None) => vec!["run", "--model", model, "--format", "json"].into_iter().map(str::to_owned).collect(),
        (PROFILE_GENTLE_SHELL, _) => {
            let mut out: Vec<String> = match &program.home {
                Some(home) => vec!["--home".into(), home.to_str().ok_or("agent home is not text")?.to_owned()],
                None => vec!["--isolated".into()],
            };
            out.push("--".into());
            if resume.is_none() { out.extend(["--print".into(), "--mode".into(), "json".into()]); }
            out.extend(["--session-dir".into(), sessions.to_owned()]);
            if let Some(id) = resume { out.extend(["--session".into(), id.to_owned()]); }
            out.extend(["--no-mcp".into(), "--model".into(), model.to_owned()]);
            if let Some(effort) = effort { out.extend(["--thinking".into(), effort.to_owned()]); }
            out
        }
        _ => return Err("unknown agent".into()),
    };
    Ok(args)
}

const BUILD_GUIDANCE: &str = "Aether: ya estás en la nube, dentro de la máquina virtual y del checkout de este encargo. Es obligatorio: compila y ejecuta las pruebas pertinentes aquí para completar el trabajo; no preguntes dónde compilar ni esperes otra elección de destino. Al cerrar, informa los comandos que realmente ejecutaste y sus resultados, o el bloqueo concreto; no presentes como hecho el trabajo que no ejecutaste. Respeta las restricciones explícitas, la política del proyecto y las aprobaciones que sigan aplicando. No inicies otros trabajos por tu cuenta.";

/// Non-interactive guidance for automated Cloud Delivery repair rounds (`AgentSpec::repair == true`).
const REPAIR_GUIDANCE: &str = "Aether: esta es una ronda automática de reparación no interactiva. Aplica únicamente el arreglo mínimo y exacto en los archivos del checkout para resolver el fallo descrito y termina sin hacer preguntas ni esperar respuesta del usuario. No lances compilaciones ni otros trabajos por tu cuenta: Aether volverá a compilar y verificar automáticamente al cerrar este turno.";

/// Said before a whole brief: on the PC the agent opens it as a file, and here it is all in its input.
const HANDOFF_LEAD: &str = "Este es tu encargo completo, preparado por AETHER. Léelo entero antes de empezar: no hay ningún otro archivo de encargo que abrir en esta máquina.";

/// Keep the approved task intact and include the fixed policy guidance for each CLI. A whole brief says everything its
/// short name says, so it takes its place.
pub(super) fn input(spec: &AgentSpec) -> Vec<u8> {
    let guidance = if spec.repair { REPAIR_GUIDANCE } else { BUILD_GUIDANCE };
    let text = match &spec.handoff {
        Some(handoff) => format!("{HANDOFF_LEAD}\n\n{handoff}\n\n{guidance}"),
        None => format!("{}\n\n{guidance}", spec.summary),
    };
    if spec.profile != PROFILE_ANTIGRAVITY { return text.into_bytes(); }
    let text = if spec.mode == Some(LaunchMode::Swarm) { swarm_prompt(&text) } else { text };
    let mut line = json!({"event":"user","message":{"role":"user","content":text}}).to_string().into_bytes();
    line.push(b'\n');
    line
}

const UNSAFE_MOUNT: &str = "unsafe agent mount";

/// Missing optional folders are fine; a link (including a dangling one) is never a missing folder.
fn directory(path: &Path) -> Result<bool, String> {
    if !path.is_absolute() || path.to_str().is_none() { return Err(UNSAFE_MOUNT.into()); }
    let mut current = PathBuf::from("/");
    for component in path.components().skip(1) {
        let std::path::Component::Normal(part) = component else { return Err(UNSAFE_MOUNT.into()) };
        current.push(part);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.is_dir() => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            _ => return Err(UNSAFE_MOUNT.into()),
        }
    }
    Ok(true)
}

/// Only at the final launch fence: bwrap cannot create missing mounts under read-only HOME.
/// Never provision an operator's custom login path or widen an existing directory's mode.
pub(super) fn prepare_home(home: &Path, profile: &str, program: &AgentProgram, tty: bool) -> Result<(), String> {
    inspect_home(home, profile, program, tty)?;
    walk_home(home, profile, program, tty, true)
}

pub(super) fn inspect_home(home: &Path, profile: &str, program: &AgentProgram, tty: bool) -> Result<(), String> {
    walk_home(home, profile, program, tty, false)
}

/// Provision private (`0700`) login/cache folders required before starting an interactive auth login.
/// Never creates an operator's custom `program.home` or widens existing directory permissions.
pub(super) fn prepare_auth_home(home: &Path, profile: &str, program: &AgentProgram) -> Result<(), String> {
    if program.home.is_some() { return Ok(()); }
    let required: &[&str] = match profile {
        PROFILE_ANTIGRAVITY => &[".gemini", ".cache"],
        PROFILE_CODEX => &[".codex", ".cache"],
        PROFILE_CLAUDE => &[".claude", ".cache"],
        PROFILE_GENTLE_SHELL => &[".cache", ".pi", ".gentle-shell", ".local/share/gentle-shell", ".claude", ".gemini"],
        PROFILE_OPENCODE => &[".local/share/opencode", ".local/state/opencode", ".cache"],
        _ => return Ok(()),
    };
    walk_home_dirs(home, profile, required, false)?;
    walk_home_dirs(home, profile, required, true)
}

// Inspect every existing prefix before creating anything. Repeat the
// checks during creation, including on directories another launch won.
fn walk_home(home: &Path, profile: &str, program: &AgentProgram, tty: bool, create: bool) -> Result<(), String> {
    if program.home.is_some() { return Ok(()); }
    let required: &[&str] = match profile {
        PROFILE_ANTIGRAVITY => &[".gemini", ".cache"],
        PROFILE_GENTLE_SHELL => &[".cache", ".pi", ".gentle-shell", ".local/share/gentle-shell"],
        PROFILE_OPENCODE => &OPENCODE_HOME,
        PROFILE_CODEX if tty => &[".cache"],
        _ => return Ok(()),
    };
    walk_home_dirs(home, profile, required, create)
}

fn walk_home_dirs(home: &Path, profile: &str, required: &[&str], create: bool) -> Result<(), String> {
    if home == Path::new("/") || !directory(home)? { return Err(UNSAFE_MOUNT.into()); }
    let mut root = std::fs::File::open("/").map_err(|_| UNSAFE_MOUNT)?;
    for part in home.iter().skip(1) {
        root = open_folder(&root, part, false).map_err(|_| UNSAFE_MOUNT)?;
    }
    check_owner(&root)?;
    for name in required {
        if !WRITABLE_HOME.contains(name) && !(profile == PROFILE_OPENCODE && OPENCODE_HOME.contains(name)) {
            return Err(UNSAFE_MOUNT.into());
        }
        let mut parent = root.try_clone().map_err(|_| UNSAFE_MOUNT)?;
        for part in Path::new(name).iter() {
            parent = match open_folder(&parent, part, create) {
                Ok(child) => child,
                Err(e) if !create && e.kind() == std::io::ErrorKind::NotFound => break,
                Err(_) => return Err(UNSAFE_MOUNT.into()),
            };
            check_owner(&parent)?;
        }
    }
    Ok(())
}

fn check_owner(dir: &std::fs::File) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let meta = dir.metadata().map_err(|_| UNSAFE_MOUNT)?;
    if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o022 != 0 { return Err(UNSAFE_MOUNT.into()); }
    Ok(())
}

/// Anchor every operation to the previously opened parent, including on EEXIST.
fn open_folder(parent: &std::fs::File, part: &std::ffi::OsStr, create: bool) -> std::io::Result<std::fs::File> {
    use std::os::{fd::{AsRawFd, FromRawFd}, unix::ffi::OsStrExt};
    let name = std::ffi::CString::new(part.as_bytes())?;
    let fd = parent.as_raw_fd();
    let flags = libc::O_PATH | libc::O_CLOEXEC | libc::O_DIRECTORY | libc::O_NOFOLLOW;
    // SAFETY: parent and name live across both calls. Only a newly opened
    // descriptor is transferred to File, once, on success.
    unsafe {
        if create && libc::mkdirat(fd, name.as_ptr(), 0o700) != 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() != std::io::ErrorKind::AlreadyExists { return Err(error); }
        }
        let child = libc::openat(fd, name.as_ptr(), flags);
        if child < 0 { return Err(std::io::Error::last_os_error()); }
        Ok(std::fs::File::from_raw_fd(child))
    }
}

/// Hide the host's processes as well as its files: a host /proc/PID/root could reopen a masked path.
fn contained(profile: &str, home: &Path, state: &Path, checkout: &Path, runtime: &Path, login: Option<&Path>, sessions: Option<&Path>,
    tty: bool, exists: &dyn Fn(&Path) -> Result<bool, String>) -> Result<Vec<String>, String> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    if home == Path::new("/") || !exists(home)? || !exists(state)? || !exists(checkout)? || !checkout.starts_with(state) {
        return Err(UNSAFE_MOUNT.into());
    }
    let hidden = [state.to_path_buf(), home.join(".config/aether-node-agent"), home.join(".ssh"), runtime.to_path_buf()];
    let mut args: Vec<String> = ["--die-with-parent", "--unshare-pid", "--ro-bind", "/", "/", "--proc", "/proc",
        "--dev", "/dev", "--bind", "/tmp", "/tmp"].map(str::to_owned).to_vec();
    if !tty { args.push("--new-session".into()); }
    let mut folders = WRITABLE_HOME.map(|name| home.join(name)).to_vec();
    if profile == PROFILE_OPENCODE {
        folders.extend(OPENCODE_HOME.map(|name| home.join(name)));
    }
    if let Some(login) = login {
        use std::os::unix::fs::MetadataExt;
        // A custom login must not reintroduce the host procfs or grant writes to a shared tree.
        if !exists(login)? || home.starts_with(login) || ["/proc", "/dev", "/sys"].iter().any(|p| login.starts_with(p)) {
            return Err(UNSAFE_MOUNT.into());
        }
        let meta = std::fs::symlink_metadata(login).map_err(|_| UNSAFE_MOUNT)?;
        if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o022 != 0 {
            return Err(UNSAFE_MOUNT.into());
        }
        if !folders.iter().any(|p| login.starts_with(p)) { folders.push(login.into()); }
    }
    for folder in folders {
        if !exists(&folder)? { continue; }
        if hidden.iter().any(|p| folder.starts_with(p) || p.starts_with(&folder)) { return Err(UNSAFE_MOUNT.into()); }
        args.extend(["--bind".into(), text(&folder), text(&folder)]);
    }
    for path in hidden {
        if exists(&path)? { args.extend(["--tmpfs".into(), text(&path)]); }
    }
    for path in sessions.into_iter().chain([checkout]) {
        if !exists(path)? { return Err(UNSAFE_MOUNT.into()); }
        args.extend(["--bind".into(), text(path), text(path)]);
    }
    args.extend(["--chdir".into(), text(checkout), "--".into()]);
    Ok(args)
}

/// Containment for auth status probes and guided login sessions: identical root/home/tmpfs
/// boundaries as `contained()`, without a project checkout. `/run/user/<uid>` (and all node
/// sockets) remain masked by `--tmpfs` so contained CLIs can never reach control sockets.
pub(super) fn contained_for_auth(
    profile: &str,
    home: &Path,
    state: &Path,
    runtime: &Path,
    login: Option<&Path>,
    tty: bool,
) -> Result<Vec<String>, String> {
    if !std::fs::symlink_metadata(BWRAP).is_ok_and(|meta| meta.is_file()) {
        return Err("bubblewrap is required to contain this agent".into());
    }
    if !directory(Path::new("/tmp"))? {
        return Err(UNSAFE_MOUNT.into());
    }
    contained_for_auth_with(profile, home, state, runtime, login, tty, &directory)
}

fn contained_for_auth_with(
    profile: &str,
    home: &Path,
    state: &Path,
    runtime: &Path,
    login: Option<&Path>,
    tty: bool,
    exists: &dyn Fn(&Path) -> Result<bool, String>,
) -> Result<Vec<String>, String> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    if home == Path::new("/") || !exists(home)? || !exists(state)? {
        return Err(UNSAFE_MOUNT.into());
    }
    let hidden = [state.to_path_buf(), home.join(".config/aether-node-agent"), home.join(".ssh"), runtime.to_path_buf()];
    let mut args: Vec<String> = ["--die-with-parent", "--unshare-pid", "--ro-bind", "/", "/", "--proc", "/proc",
        "--dev", "/dev", "--bind", "/tmp", "/tmp"].map(str::to_owned).to_vec();
    if !tty { args.push("--new-session".into()); }
    let mut folders = WRITABLE_HOME.map(|name| home.join(name)).to_vec();
    if profile == PROFILE_OPENCODE {
        folders.extend(OPENCODE_HOME.map(|name| home.join(name)));
    }
    if let Some(login) = login {
        use std::os::unix::fs::MetadataExt;
        if !exists(login)? || home.starts_with(login) || ["/proc", "/dev", "/sys"].iter().any(|p| login.starts_with(p)) {
            return Err(UNSAFE_MOUNT.into());
        }
        let meta = std::fs::symlink_metadata(login).map_err(|_| UNSAFE_MOUNT)?;
        if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o022 != 0 {
            return Err(UNSAFE_MOUNT.into());
        }
        if !folders.iter().any(|p| login.starts_with(p)) { folders.push(login.into()); }
    }
    for folder in folders {
        if !exists(&folder)? { continue; }
        if hidden.iter().any(|p| folder.starts_with(p) || p.starts_with(&folder)) { return Err(UNSAFE_MOUNT.into()); }
        args.extend(["--bind".into(), text(&folder), text(&folder)]);
    }
    for path in hidden {
        if exists(&path)? { args.extend(["--tmpfs".into(), text(&path)]); }
    }
    args.extend(["--chdir".into(), text(home), "--".into()]);
    Ok(args)
}

/// Environment passed to auth status probes and guided logins. Mirrors `build()` exactly so
/// auth checks observe the same headless environment as mission runs (no D-Bus or API keys).
pub(super) fn auth_env(profile: &str, program: &AgentProgram, home: &str, tty: bool) -> Vec<(String, String)> {
    let mut env = vec![
        ("PATH".into(), search_path(profile)),
        ("HOME".into(), home.to_owned()),
        ("LANG".into(), "C.UTF-8".into()),
    ];
    if tty {
        env.push(("TERM".into(), "xterm-256color".into()));
    }
    match (profile, &program.home) {
        (PROFILE_CODEX, Some(folder)) => {
            env.push(("CODEX_HOME".into(), folder.to_string_lossy().into_owned()));
        }
        (PROFILE_CLAUDE, Some(folder)) => {
            env.push(("CLAUDE_CONFIG_DIR".into(), folder.to_string_lossy().into_owned()));
        }
        (PROFILE_GENTLE_SHELL, Some(folder)) => {
            env.push(("GENTLE_SHELL_HOME".into(), folder.to_string_lossy().into_owned()));
            env.push(("PI_CODING_AGENT_DIR".into(), folder.join("agent").to_string_lossy().into_owned()));
        }
        (PROFILE_GENTLE_SHELL, None) => {
            env.push(("GENTLE_SHELL_HOME".into(), format!("{home}/.gentle-shell")));
            env.push(("PI_CODING_AGENT_DIR".into(), format!("{home}/.gentle-shell/agent")));
        }
        _ => {}
    }
    if profile == PROFILE_CLAUDE {
        env.push(("DISABLE_AUTOUPDATER".into(), "1".into()));
    }
    env
}

/// The process of one attempt, still without input or output. No shell, resumed session, key or variable of the client.
pub(super) fn command(
    spec: &AgentSpec,
    program: &AgentProgram,
    state: &Path,
    checkout: &Path,
) -> Result<Command, String> {
    build(spec, program, state, checkout, None)
}

pub(super) fn interactive(
    spec: &AgentSpec,
    program: &AgentProgram,
    state: &Path,
    checkout: &Path,
    id: &str,
) -> Result<Command, String> {
    if !session::valid(&spec.profile, id) { return Err("invalid agent session".into()); }
    build(spec, program, state, checkout, Some(id))
}

fn build(
    spec: &AgentSpec,
    program: &AgentProgram,
    state: &Path,
    checkout: &Path,
    resume: Option<&str>,
) -> Result<Command, String> {
    let profile = spec.profile.as_str();
    program.validate(profile)?;
    let home = super::home();
    let tty = resume.is_some();
    let mut sessions = None;
    let mut command = if tty || matches!(profile, PROFILE_ANTIGRAVITY | PROFILE_GENTLE_SHELL | PROFILE_OPENCODE) {
        if !std::fs::symlink_metadata(BWRAP).is_ok_and(|meta| meta.is_file()) {
            return Err("bubblewrap is required to contain this agent".into());
        }
        if !directory(checkout)? || !checkout.starts_with(state) || checkout == state || !directory(Path::new("/tmp"))? {
            return Err(UNSAFE_MOUNT.into());
        }
        if profile == PROFILE_GENTLE_SHELL {
            let path = checkout.with_file_name("sessions");
            if !tty { super::ensure_private_dir(&path)?; }
            if !crate::private_state::safe_directory_chain(&path, &path) { return Err(UNSAFE_MOUNT.into()); }
            sessions = Some(path);
        }
        let mut command = Command::new(BWRAP);
        command.args(contained(profile, Path::new(&home), state, checkout, Path::new(&super::runtime_dir()),
            program.home.as_deref(), sessions.as_deref(), tty, &directory)?).arg(&program.path);
        command
    } else { Command::new(&program.path) };
    let dir = sessions.as_deref().unwrap_or(Path::new("")).to_str().ok_or(UNSAFE_MOUNT)?;
    command.args(arguments(spec, program, resume, dir)?).current_dir(checkout).env_clear()
        .env("PATH", search_path(profile)).env("HOME", &home).env("LANG", "C.UTF-8");
    if tty { command.env("TERM", "xterm-256color"); }
    if profile == PROFILE_CODEX {
        // A CLI-owned file can fill independently of the captured output. Both exec
        // and resume get EFBIG rather than a fatal signal; neither limit changes.
        use std::os::unix::process::CommandExt;
        // SAFETY: change only the child, using async-signal-safe operations before exec.
        unsafe {
            command.pre_exec(|| {
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = libc::SIG_IGN;
                if libc::sigemptyset(&mut action.sa_mask) != 0
                    || libc::sigaction(libc::SIGXFSZ, &action, std::ptr::null_mut()) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    match (profile, &program.home) {
        (PROFILE_CODEX, Some(folder)) => { command.env("CODEX_HOME", folder); }
        (PROFILE_CLAUDE, Some(folder)) => { command.env("CLAUDE_CONFIG_DIR", folder); }
        _ => {}
    }
    if profile == PROFILE_CLAUDE {
        command.env("DISABLE_AUTOUPDATER", "1");
        if spec.mode == Some(LaunchMode::Ultracode) {
            if let Some(level) = spec.effort.as_deref().filter(|e| *e != LaunchMode::Ultracode.as_str()) {
                command.env("CLAUDE_CODE_EFFORT_LEVEL", level);
            }
        }
    }
    Ok(command)
}

/// Stream a live, append-only prefix (including the session id). After that fills, keep the newest whole
/// records in the reserved suffix. Guessing which events close a turn can strand an old "quota" or "success"
/// as the last line if a noisy provider fills even the reserve. Never stop draining the child's pipe at the cap.
pub(super) fn record(output: impl Read, mut log: impl Write, limit: u64, live: &std::fs::File) -> std::io::Result<()> {
    let reserve = overflow::CAPACITY.min(limit / 2);
    let mut room = limit - reserve;
    let (mut prefix, mut end) = (0, 0u64);
    let mut tail = VecDeque::<u8>::new();
    // The diagnostic takes the same bounded path and logical cursor as a provider record.
    let mut append = |bytes: &[u8]| -> std::io::Result<bool> {
        let size = bytes.len() as u64;
        if size <= room {
            log.write_all(bytes)?;
            room -= size;
            prefix += size;
            end = prefix;
            return Ok(true);
        }
        room = 0;
        if size > reserve { return Ok(false); }
        while tail.len() + bytes.len() > reserve as usize {
            let count = tail.iter().position(|b| *b == b'\n').map_or(tail.len(), |i| i + 1);
            tail.drain(..count);
        }
        tail.extend(bytes);
        end = end.checked_add(size).ok_or(std::io::ErrorKind::InvalidData)?;
        overflow::publish(live, prefix, end, tail.len(), bytes)?;
        Ok(true)
    };
    let mut reader = BufReader::new(output);
    let mut line = Vec::new();
    let mut unretainable = false;
    let mut answer_span: Option<u64> = None;
    'events: loop {
        line.clear();
        if (&mut reader).take(MAX_LINE).read_until(b'\n', &mut line)? == 0 { break; }
        if line.last() != Some(&b'\n') && line.len() as u64 == MAX_LINE {
            // Not an event anybody can read back: skip it whole.
            unretainable = true;
            while line.last() != Some(&b'\n') {
                line.clear();
                if (&mut reader).take(MAX_LINE).read_until(b'\n', &mut line)? == 0 { break 'events; }
            }
            continue;
        }
        // EOF can terminate a JSON record too. Never splice our diagnostic onto that record.
        if line.last() != Some(&b'\n') { line.push(b'\n'); }
        let event = serde_json::from_slice::<Value>(&line).ok();
        let kind = event.as_ref().and_then(|event| event["type"].as_str().or_else(|| event["event"].as_str()));
        if matches!(kind, Some("message_update" | "message_start" | "tool_execution_update" | "turn_end" | "agent_end")) { continue; }
        if !append(&line)? {
            unretainable = true;
            continue;
        }
        if resolves_unretained_record(event.as_ref()) {
            unretainable = false;
            answer_span = Some(0);
        } else if kind == Some("text") && event.as_ref().is_some_and(|v| v["part"]["type"] == "text") {
            // OpenCode joins all text through step_finish(stop), even across tool steps.
            // Count from the first fragment; a continuation cannot replace missing bytes.
            answer_span.get_or_insert(0);
        }
        // An otherwise valid reply can itself fill the entire final window. A trailing
        // turn.completed must not make the reader mistake an earlier answer for the last one.
        if let Some(span) = &mut answer_span {
            *span = span.saturating_add(line.len() as u64);
            if *span > reserve { unretainable = true; }
        }
    }
    if unretainable && !append(CAPTURE_ERROR)? { return Err(std::io::ErrorKind::InvalidData.into()); }
    let (a, b) = tail.as_slices();
    log.write_all(a)?;
    log.write_all(b)?;
    log.flush()?;
    // Keep only the cursor mapping once the same complete records are available in the main log.
    if !tail.is_empty() { live.set_len(overflow::HEADER)?; }
    Ok(())
}

/// A later provider answer or typed error supersedes an omitted tool/progress record. A plain
/// turn-completed marker does not: it cannot prove that the missing final response was retained.
fn resolves_unretained_record(event: Option<&Value>) -> bool {
    let Some(event) = event else { return false };
    let has_text = |value: &Value| value.as_str().is_some_and(|s| !s.trim().is_empty());
    if event["event"] == "result" { return true; }
    match event["type"].as_str() {
        Some("item.completed") => event["item"]["type"] == "agent_message" && has_text(&event["item"]["text"]),
        Some("turn.failed" | "error" | "result") => true,
        Some("message_end") => {
            let message = &event["message"];
            message["role"] == "assistant" && (message["stopReason"] == "error"
                || message["content"].as_array().is_some_and(|parts| parts.iter()
                    .any(|part| part["type"] == "text" && has_text(&part["text"]))))
        }
        _ => false,
    }
}

/// Drain continuously; keep only the suffix until the supervisor also has the child's termination status.
pub(super) fn capture_stderr(mut output: impl Read) -> std::io::Result<Vec<u8>> {
    let mut tail = Vec::with_capacity(STDERR_TAIL_BYTES);
    let mut chunk = [0u8; 8192];
    loop {
        let read = match output.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if read >= STDERR_TAIL_BYTES {
            tail.clear();
            tail.extend_from_slice(&chunk[read - STDERR_TAIL_BYTES..read]);
        } else {
            let excess = (tail.len() + read).saturating_sub(STDERR_TAIL_BYTES);
            if excess > 0 { tail.drain(..excess); }
            tail.extend_from_slice(&chunk[..read]);
        }
    }
    Ok(tail)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Verdict { Completed, Quota, Failed }

/// What the attempt achieved. Codex is judged by its exit code; the others may leave with zero after an error, so they
/// also have to say in their last event that the turn finished.
pub(super) fn verdict(profile: &str, code: Option<i32>, log: &Path) -> Verdict {
    if profile == PROFILE_CODEX && code != Some(0) {
        // Only a final typed quota error can pass this check; a capture diagnostic cannot.
        return if quota::is_quota_exit(code, log) { Verdict::Quota } else { Verdict::Failed };
    }
    let Ok(tail) = quota::final_tail(log) else { return Verdict::Failed };
    if profile == PROFILE_CODEX {
        return if final_capture_diagnostic(&tail).is_some() { Verdict::Failed } else { Verdict::Completed };
    }
    match (code, closing_event(profile, &tail)) {
        (Some(0), Closing::Done) => Verdict::Completed,
        (Some(1..=255), Closing::Quota) => Verdict::Quota,
        _ => Verdict::Failed,
    }
}

pub(super) fn capture_diagnostic(event: &Value) -> Option<&'static str> {
    (event["type"] == "aether.capture_error" && event["reason"] == "provider_record_unretainable")
        .then_some(CAPTURE_ERROR_TEXT)
}

pub(super) fn final_capture_diagnostic(tail: &[u8]) -> Option<&'static str> {
    // Only our fixed-size record can be the supervisor's marker. Avoid decoding a multi-MiB
    // provider reply twice just to check for it.
    tail.rsplit(|byte| *byte == b'\n').find(|line| !line.iter().all(u8::is_ascii_whitespace))
        .filter(|line| line.len() + 1 == CAPTURE_ERROR.len())
        .and_then(|line| serde_json::from_slice::<Value>(line).ok())
        .and_then(|event| capture_diagnostic(&event))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Closing { Done, Quota, Other }

fn closing_event(profile: &str, tail: &[u8]) -> Closing {
    let mut events = tail.split(|byte| *byte == b'\n').rev()
        .filter(|line| !line.iter().all(u8::is_ascii_whitespace))
        .map(|line| serde_json::from_slice::<Value>(line).unwrap_or(Value::Null));
    let Some(last) = events.next() else { return Closing::Other };
    match profile {
        PROFILE_CLAUDE if last["type"] == "result" => match last["is_error"].as_bool() {
            Some(false) if last["subtype"] == "success" => Closing::Done,
            Some(true) if last["api_error_status"] == 429 || quota_text(&last["result"]) => Closing::Quota,
            _ => Closing::Other,
        },
        PROFILE_ANTIGRAVITY if last["event"] == "result" => match last["result"]["status"].as_str() {
            Some("SUCCESS") => Closing::Done,
            Some("ERROR") if quota_text(&last["result"]["error"]) => Closing::Quota,
            _ => Closing::Other,
        },
        PROFILE_OPENCODE if last["type"] == "step_finish" && last["part"]["reason"] == "stop" => Closing::Done,
        PROFILE_OPENCODE if last["type"] == "error" && quota_text(&last["error"]["message"]) => Closing::Quota,
        PROFILE_GENTLE_SHELL if last["type"] == "agent_settled" && last["aborted"] == false => {
            let answer = events.find(|event| event["type"] == "message_end" && event["message"]["role"] == "assistant");
            match answer.as_ref().and_then(|event| event["message"]["stopReason"].as_str()) {
                None | Some("aborted") => Closing::Other,
                Some("error") if answer.as_ref().is_some_and(|event| quota_text(&event["message"]["errorMessage"])) => Closing::Quota,
                Some("error") => Closing::Other,
                Some(_) => Closing::Done,
            }
        }
        _ => Closing::Other,
    }
}

/// Only used on the error field of a closing event, never on what the agent or a tool wrote.
fn quota_text(value: &Value) -> bool {
    let text = value.as_str().unwrap_or("").to_ascii_lowercase().replace('\u{2019}', "'");
    ["hit your limit", "hit your usage limit", "hit your session limit", "hit your weekly limit", "usage limit",
        "rate limit", "rate_limit", "quota", "resource_exhausted", "insufficient_quota"].iter().any(|needle| text.contains(needle))
}
