//! A loopback-only preflight for the fixed full-suite recipe.
//!
//! The helper is deliberately not part of the JSON protocol. It can launch only
//! the repository's fixed full verification script, and only after proving that
//! it is in a different network namespace with no non-loopback interfaces.

use std::{
    env,
    fs,
    net::{Ipv4Addr, TcpListener, TcpStream},
    os::unix::{fs::MetadataExt, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

pub(crate) const HELPER: &str = "/usr/local/bin/aether-node";

/// Services inherit the host's umask, which is group-writable (`0002`) on Debian 13. The supervisor only writes
/// private state. Build steps use the umask of the hosted runners, so the same commit behaves alike in both places.
pub(crate) const SUPERVISOR_UMASK: &str = "--property=UMask=0077";
pub(crate) const STEP_UMASK: &str = "--property=UMask=0022";

fn admin_protected(uid: u32, mode: u32) -> bool {
    uid == 0 && mode & 0o022 == 0
}

/// The child guard must not be replaceable by the candidate or the build user.
/// Do not re-expose anything from the supervisor's home in the private unit.
pub(crate) fn trusted_installation() -> Result<(), String> {
    const INVALID: &str = "full verification requires a protected /usr/local/bin/aether-node";
    let path = Path::new(HELPER);
    for dir in path.ancestors().skip(1) {
        let meta = fs::symlink_metadata(dir).map_err(|_| INVALID)?;
        if !meta.is_dir() || !admin_protected(meta.uid(), meta.mode()) { return Err(INVALID.into()); }
    }
    let helper = fs::symlink_metadata(path).map_err(|_| INVALID)?;
    let current = fs::metadata("/proc/self/exe").map_err(|_| INVALID)?;
    if !helper.is_file() || !admin_protected(helper.uid(), helper.mode()) || helper.mode() & 0o111 == 0
        || (helper.dev(), helper.ino()) != (current.dev(), current.ino()) {
        return Err(INVALID.into());
    }
    Ok(())
}

/// User services can see every uid except their own as the overflow uid.
/// Never treat it as root. Ask the host user manager to stat just these fixed
/// paths (without following links), then require the *same* objects locally.
pub(crate) fn supervisor_installation() -> Result<(), String> {
    const INVALID: &str = "full verification cannot confirm the installed helper";
    let paths = [HELPER, "/usr/local/bin", "/usr/local", "/usr", "/"];
    let mut args = vec!["--user", "--quiet", "--wait", "--pipe", "--collect",
        "--property=RuntimeMaxSec=5s", "--property=NoNewPrivileges=yes", "--property=IPAddressDeny=any",
        "/usr/bin/stat", "--format=%u:%f:%d:%i", "--"];
    args.extend(paths);
    let output = crate::control::run(Path::new("/usr/bin/systemd-run"), &args,
        &[("PATH", "/usr/bin:/bin"), ("HOME", &crate::home_dir()), ("XDG_RUNTIME_DIR", &crate::runtime_dir())],
        Duration::from_secs(7), 512).map_err(|_| INVALID)?;
    if !output.status.success() { return Err(INVALID.into()); }
    let mut files = [(0, 0, 0); 5];
    for (entry, path) in files.iter_mut().zip(paths) {
        let meta = fs::symlink_metadata(path).map_err(|_| INVALID)?;
        *entry = (meta.mode(), meta.dev(), meta.ino());
    }
    let current = fs::metadata("/proc/self/exe").map_err(|_| INVALID)?;
    if files[0] != (current.mode(), current.dev(), current.ino())
        || !matches_host_installation(&files, &output.stdout) { return Err(INVALID.into()); }
    Ok(())
}

fn matches_host_installation(files: &[(u32, u64, u64); 5], report: &[u8]) -> bool {
    let mut expected = String::new();
    for (i, &(mode, dev, ino)) in files.iter().enumerate() {
        let kind = if i == 0 { libc::S_IFREG } else { libc::S_IFDIR };
        if mode & libc::S_IFMT != kind || mode & 0o022 != 0 || mode & 0o111 == 0 { return false; }
        // Exactly one record per object, UID 0 in the manager's namespace.
        expected.push_str(&format!("0:{mode:x}:{dev}:{ino}\n"));
    }
    report == expected.as_bytes()
}

/// Paths of the host that no private unit may reach.
///
/// `ProtectHome=tmpfs` already empties `/run/user`, so the runtime directory is missing by the time systemd
/// applies this list, and a plain entry fails the whole unit with `226/NAMESPACE` (seen on Debian 13, systemd 257).
/// The `-` tolerates only that absence: a directory that is still visible is hidden all the same.
pub(crate) fn hidden_paths(uid: u32) -> String {
    format!("-/run/user/{uid} /run/dbus/system_bus_socket /run/systemd/private")
}

const NODE: &str = "/usr/bin/node";
const SCRIPT: &str = "scripts/verify.mjs";
const FIXED_ENV: &[&str] = &[
    "PATH", "HOME", "EXPECTED_COMMIT", "INPUT_COMMIT", "RUN_ID", "ATTEMPT", "SPEC_SHA",
    "CONTROL_SHA", "PLATFORM_ID", "CARGO_HOME", "CARGO_NET_OFFLINE", "GIT_CONFIG_NOSYSTEM",
    "GIT_CONFIG_GLOBAL", "GIT_TERMINAL_PROMPT", "GIT_NO_REPLACE_OBJECTS", "NPM_CONFIG_USERCONFIG",
    "NPM_CONFIG_GLOBALCONFIG", "NPM_CONFIG_CACHE", "NPM_CONFIG_LOGS_DIR", "NPM_CONFIG_OFFLINE",
    "NPM_CONFIG_AUDIT", "NPM_CONFIG_FUND",
];

pub(crate) fn namespace_id() -> Result<String, String> {
    let link = fs::read_link("/proc/self/ns/net").map_err(|_| "network namespace is unavailable")?;
    let value = link.to_str().ok_or("network namespace identity is invalid")?;
    parse_namespace_id(value).ok_or_else(|| "network namespace identity is invalid".into())
}

fn parse_namespace_id(value: &str) -> Option<String> {
    let digits = value.strip_prefix("net:[")?.strip_suffix(']')?;
    if digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) { return None; }
    digits.parse::<u64>().ok().map(|_| value.to_owned())
}

fn interfaces() -> Result<Vec<String>, String> {
    let mut names = fs::read_dir("/sys/class/net")
        .map_err(|_| "network interface inventory is unavailable")?
        .map(|entry| entry.map_err(|_| "network interface inventory is unavailable")?
            .file_name().into_string().map_err(|_| "network interface name is invalid"))
        .collect::<Result<Vec<_>, _>>()?;
    names.sort();
    Ok(names)
}

fn usable_loopback() -> bool {
    let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)) else { return false };
    let Ok(address) = listener.local_addr() else { return false };
    if !address.ip().is_loopback() { return false; }
    let Ok(stream) = TcpStream::connect_timeout(&address, Duration::from_secs(1)) else { return false };
    if listener.set_nonblocking(true).is_err() { return false; }
    let Ok((accepted, _)) = listener.accept() else { return false };
    drop(accepted);
    drop(stream);
    true
}

fn validate_probe(expected: &str, current: &str, names: &[String], loopback: impl FnOnce() -> bool) -> Result<(), String> {
    if parse_namespace_id(expected).is_none() || parse_namespace_id(current).is_none() || expected == current {
        return Err("full verification did not enter a distinct private network namespace".into());
    }
    if names.len() != 1 || names[0] != "lo" {
        return Err("full verification network namespace exposes an unexpected interface".into());
    }
    if !loopback() {
        return Err("full verification loopback is unavailable".into());
    }
    Ok(())
}

pub(crate) fn is_loopback_full_step(recipe: &str, step: &str) -> bool {
    matches!(recipe, "full" | aether_run::deliver::RECIPE) && matches!(step, "full_loopback_probe" | "verify_full")
}

fn expected_supervisor_namespace(args: &[String]) -> Option<&str> {
    match args {
        [command, flag, namespace] if command == "__internal-full-verify" && flag == "--supervisor-netns"
            && parse_namespace_id(namespace).is_some() => Some(namespace),
        _ => None,
    }
}

fn probe_args(args: &[String]) -> Option<&str> {
    match args {
        [command, flag, namespace] if command == "__internal-loopback-probe" && flag == "--supervisor-netns"
            && parse_namespace_id(namespace).is_some() => Some(namespace),
        _ => None,
    }
}

fn private_loopback_ready(expected: &str) -> Result<(), String> {
    if unsafe { libc::geteuid() } == 0 { return Err("refusing network preflight as root".into()); }
    let current = namespace_id()?;
    let names = interfaces()?;
    validate_probe(expected, &current, &names, usable_loopback)
}

pub(crate) fn internal_loopback_probe(args: &[String]) -> i32 {
    let Some(expected) = probe_args(args) else { return 2; };
    match private_loopback_ready(expected) {
        Ok(()) => 0,
        Err(reason) => { eprintln!("aether-node: {reason}"); 2 }
    }
}

pub(crate) fn release_profile(recipe: &str, step: &str) -> Option<&'static str> {
    ((matches!(recipe, "release" | aether_run::deliver::RECIPE) && step == "verify_release")
        || (matches!(recipe, aether_run::windows_release::RECIPE | aether_run::deliver::RECIPE) && step == "verify_release_windows"))
        .then_some("AETHER_COMPUTE_CHECKS=1")
}

pub(crate) fn internal_full_verify(args: &[String]) -> i32 {
    let Some(expected) = expected_supervisor_namespace(args) else { return 2; };
    if let Err(reason) = private_loopback_ready(expected) {
        eprintln!("aether-node: {reason}");
        return 2;
    }

    let cwd = match env::current_dir() { Ok(path) => path, Err(_) => return 2 };
    let scripts_dir = cwd.join("scripts");
    let directory_meta = match fs::symlink_metadata(&scripts_dir) { Ok(meta) => meta, Err(_) => return 2 };
    if !directory_meta.is_dir() || directory_meta.file_type().is_symlink() { return 2; }
    let script = cwd.join(SCRIPT);
    let script_meta = match fs::symlink_metadata(&script) { Ok(meta) => meta, Err(_) => return 2 };
    if !script_meta.is_file() || script_meta.file_type().is_symlink() { return 2; }
    let node_meta = match fs::metadata(NODE) { Ok(meta) => meta, Err(_) => return 2 };
    if !node_meta.is_file() || node_meta.mode() & 0o111 == 0 { return 2; }

    // Replace the guard so cancellation and exit signals reach the fixed driver.
    let _ = full_driver(&cwd).exec();
    2
}

fn full_driver(cwd: &std::path::Path) -> Command {
    // Like the interactive supervisor, full runs tests that open real PTYs.
    // Keep the private network and mounts, and supply a separate devpts.
    let mut command = Command::new("/usr/bin/bwrap");
    command.args(["--die-with-parent", "--bind", "/", "/", "--dev", "/dev", "--", NODE, SCRIPT, "full"])
        .current_dir(cwd).stdin(Stdio::null()).env_clear();
    command.env("AETHER_COMPUTE_CHECKS", "1");
    for name in FIXED_ENV {
        if let Some(value) = env::var_os(name) { command.env(name, value); }
    }
    command
}

#[cfg(test)]
mod tests;
