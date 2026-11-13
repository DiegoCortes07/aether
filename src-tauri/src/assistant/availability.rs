//! Passive availability of the providers (T2; S8, S9): is the CLI installed and is there a session on disk.
//!
//! Nothing here spawns a CLI, starts a login, writes a file or opens a secret: the probe only asks whether a
//! file exists (`is_file`, a stat). Where a provider keeps its session is a fixed fact of that CLI, so the
//! paths come from a `Host` the caller (or a test) supplies instead of from the process environment.
//!
//! - `agy`: the executable (PATH or `%LOCALAPPDATA%\agy\bin`). No passive session check exists for it, so
//!   presence of the CLI is all that is known.
//! - `claude`: the executable, then `$CLAUDE_CONFIG_DIR` or `~/.claude` `.credentials.json`.
//! - `openai` (Codex): the executable, then `$CODEX_HOME` or `~/.codex` `auth.json`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub(crate) const CLI_MISSING: &str = "CLI no encontrada.";
pub(crate) const NO_SESSION: &str = "Sin sesión.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Availability {
    Ready,
    /// A fixed sentence: `CLI_MISSING` or `NO_SESSION`.
    Missing(&'static str),
}

/// The places a probe looks at. Plain data: building it reads the environment, using it only stats files.
#[derive(Debug, Clone, Default)]
pub(crate) struct Host {
    pub path: Vec<PathBuf>,
    pub home: Option<PathBuf>,
    pub local_app_data: Option<PathBuf>,
    pub app_data: Option<PathBuf>,
    pub claude_config_dir: Option<OsString>,
    pub codex_home: Option<PathBuf>,
}

impl Host {
    pub fn from_lookup(var: &dyn Fn(&str) -> Option<OsString>) -> Self {
        let dir = |k: &str| var(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        Self {
            path: var("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default(),
            home: dir("USERPROFILE").or_else(|| dir("HOME")),
            local_app_data: dir("LOCALAPPDATA"),
            app_data: dir("APPDATA"),
            claude_config_dir: var("CLAUDE_CONFIG_DIR"),
            codex_home: dir("CODEX_HOME"),
        }
    }

    /// The process environment. Tests get an empty host (nothing installed) unless they install their own,
    /// so no test ever reads the real user profile.
    pub fn current() -> Self {
        #[cfg(test)]
        return tests_host::get();
        #[cfg(not(test))]
        Self::from_lookup(&|k| std::env::var_os(k))
    }
}

#[cfg(test)]
pub(crate) mod tests_host {
    use super::Host;
    use std::cell::RefCell;
    thread_local!(static HOST: RefCell<Option<Host>> = const { RefCell::new(None) });
    pub fn get() -> Host { HOST.with(|h| h.borrow().clone().unwrap_or_default()) }
    /// Makes `Host::current()` answer `host` on this thread.
    pub fn set(host: Host) { HOST.with(|h| *h.borrow_mut() = Some(host)); }
}

/// The executables each CLI's provider can actually run, per platform. One rule for the probe and for T4's providers:
/// - `agy`: exactly what `assistant_agy::find_agy` spawns (`agy.exe` on Windows, `agy` elsewhere); a `.cmd` shim does not count.
/// - `claude`: `claude.exe` (native installer) or `claude.cmd` (npm shim) on Windows, `claude` elsewhere.
/// - `codex`: `codex.cmd` (npm shim) or `codex.exe` on Windows, `codex` elsewhere.
/// An extensionless file is never counted on Windows: it cannot be started there.
pub(crate) fn executables(cli: &str) -> Vec<String> {
    if !cfg!(windows) { return vec![cli.to_owned()]; }
    match cli {
        "agy" => vec!["agy.exe".into()],
        "codex" => vec!["codex.cmd".into(), "codex.exe".into()],
        _ => vec![format!("{cli}.exe"), format!("{cli}.cmd")],
    }
}

fn find_in(cli: &str, host: &Host, extra: &[Option<PathBuf>]) -> Option<PathBuf> {
    let names = executables(cli);
    host.path.iter().cloned().chain(extra.iter().flatten().cloned()).find_map(|d| names.iter().map(|n| d.join(n)).find(|p| p.is_file()))
}

fn find(cli: &str, host: &Host, extra: &[Option<PathBuf>]) -> bool { find_in(cli, host, extra).is_some() }

/// Where the CLI of `cli` (`claude` or `codex`) lives, by the same search and executable names as the probe, so the provider
/// starts exactly the file the modal reported. Only stats files.
pub(crate) fn locate(cli: &str, host: &Host) -> Option<PathBuf> {
    match cli {
        "claude" => find_in("claude", host, &[host.home.as_ref().map(|h| h.join(".local").join("bin")), host.app_data.as_ref().map(|d| d.join("npm"))]),
        "codex" => find_in("codex", host, &[host.app_data.as_ref().map(|d| d.join("npm")), host.home.as_ref().map(|h| h.join(".local").join("bin"))]),
        _ => None,
    }
}

pub(crate) fn agy_cli(host: &Host) -> bool {
    find("agy", host, &[host.local_app_data.as_ref().map(|d| d.join("agy").join("bin"))])
}

pub(crate) fn claude_cli(host: &Host) -> bool { locate("claude", host).is_some() }

pub(crate) fn codex_cli(host: &Host) -> bool { locate("codex", host).is_some() }

/// Existence of the Claude credentials file; its content is never opened.
pub(crate) fn claude_session(host: &Host) -> bool {
    let configured = host.claude_config_dir.as_ref().is_some_and(|d| !d.is_empty());
    if host.home.is_none() && !configured { return false; }
    let home = host.home.clone().unwrap_or_default();
    crate::claude_oauth_usage::credentials_path(host.claude_config_dir.as_deref(), &home).is_file()
}

/// Existence of Codex's `auth.json`; its content is never opened.
pub(crate) fn codex_session(host: &Host) -> bool {
    let base = host.codex_home.clone().or_else(|| host.home.as_ref().map(|h| h.join(".codex")));
    base.is_some_and(|b: PathBuf| Path::is_file(&b.join("auth.json")))
}

pub(crate) fn agy(host: &Host) -> Availability {
    if agy_cli(host) { Availability::Ready } else { Availability::Missing(CLI_MISSING) }
}

pub(crate) fn claude(host: &Host) -> Availability {
    if !claude_cli(host) { Availability::Missing(CLI_MISSING) } else if claude_session(host) { Availability::Ready } else { Availability::Missing(NO_SESSION) }
}

pub(crate) fn openai(host: &Host) -> Availability {
    if !codex_cli(host) { Availability::Missing(CLI_MISSING) } else if codex_session(host) { Availability::Ready } else { Availability::Missing(NO_SESSION) }
}

#[cfg(test)]
pub(crate) mod tests;
