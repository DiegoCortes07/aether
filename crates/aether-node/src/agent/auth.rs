//! Real 5-provider authentication readiness verification and bounded guided login sessions.
//!
//! Security boundaries:
//! - Strictly allowlisted per-profile probe and login commands only (zero shell, zero caller argv).
//! - Contained profiles (`agy`, `opencode`, `gentle-shell`) run both auth probes and guided logins
//!   inside `programs::contained_for_auth` with identical headless env parity to mission runs.
//! - Outbound diagnostics and logs pass through `redact::redact_plain`; inbound user codes never
//!   touch disk or logs and travel over a `0600` `SO_PEERCRED` `SOCK_SEQPACKET` socket.

mod pty_session;
#[cfg(test)]
mod tests;

use super::{
    ensure_private_dir, failure, home, manager_command, now_ms, programs, runtime_dir, sha256,
    unit_args, AgentNode, AgentProgram, VERSION,
};
use crate::{
    control::{self, Failure, OutputWithStderr},
    private_state::{private_regular, read_private, safe_directory_chain, same_file_state},
    read_json, redact, replace_json_atomic, sync_dir, write_json_atomic, UnitState,
};
use aether_run::{
    agent::{
        profile_name, profiles, PROFILE_ANTIGRAVITY, PROFILE_CLAUDE, PROFILE_CODEX,
        PROFILE_GENTLE_SHELL, PROFILE_OPENCODE,
    },
    auth::{
        classify_auth_error, valid_auth_url, valid_provider_id, valid_session_id, AuthPollResponse,
        AuthPromptKind, AuthProviderStatus, AuthSessionState, AuthState, AuthStatusResponse,
        DEFAULT_AUTH_TTL_SECS, MAX_AUTH_INPUT_BYTES, MAX_AUTH_TTL_SECS, MIN_AUTH_TTL_SECS,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

const MAX_PROBE_OUT: usize = 16 * 1024;
const MAX_PROBE_ERR: usize = 16 * 1024;
const MAX_DETAIL_CHARS: usize = 512;
const MAX_POLL_CHUNK: usize = 64 * 1024;
const MAX_PI_AUTH_JSON: usize = 256 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SessionSpec {
    version: u8,
    session_id: String,
    profile: String,
    #[serde(default)]
    provider: Option<String>,
    ttl_s: u64,
    created_ms: u64,
    expires_ms: u64,
    policy_sha: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SessionRecord {
    version: u8,
    session_id: String,
    profile: String,
    state: AuthSessionState,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    user_code: Option<String>,
    #[serde(default)]
    prompt: Option<String>,
    #[serde(default)]
    prompt_kind: Option<AuthPromptKind>,
    #[serde(default)]
    exit_code: Option<i32>,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    verification: Option<AuthProviderStatus>,
    created_ms: u64,
    expires_ms: u64,
    updated_ms: u64,
}

impl SessionRecord {
    fn wipe_ephemeral(&mut self) {
        self.url = None;
        self.user_code = None;
        self.prompt = None;
        self.prompt_kind = None;
    }

    fn to_poll_response(&self, output: String, next: u64) -> AuthPollResponse {
        let (url, user_code, prompt, prompt_kind) = if self.state.is_terminal() {
            (None, None, None, None)
        } else {
            let safe_url = self
                .url
                .as_ref()
                .filter(|u| valid_auth_url(&self.profile, u))
                .cloned();
            (
                safe_url,
                self.user_code.clone(),
                self.prompt.clone(),
                self.prompt_kind,
            )
        };
        AuthPollResponse {
            session_id: self.session_id.clone(),
            profile: self.profile.clone(),
            state: self.state,
            url,
            user_code,
            prompt,
            prompt_kind,
            output,
            next,
            exit_code: self.exit_code,
            detail: self.detail.clone(),
            verification: self.verification.clone(),
        }
    }
}

pub(super) fn unit(session_id: &str) -> String {
    format!("aether-auth-{session_id}.service")
}

fn socket_path(session_id: &str) -> PathBuf {
    PathBuf::from(format!(
        "/run/user/{}/aether-auth-{session_id}.sock",
        unsafe { libc::geteuid() }
    ))
}

fn uses_bwrap(profile: &str) -> bool {
    matches!(
        profile,
        PROFILE_ANTIGRAVITY | PROFILE_OPENCODE | PROFILE_GENTLE_SHELL
    )
}

fn auth_root(node: &AgentNode) -> Result<PathBuf, (&'static str, &'static str)> {
    let dir = node.root.join("auth");
    ensure_private_dir(&dir).map_err(|_| ("error", "auth_state_unavailable"))?;
    Ok(dir)
}

fn auth_lock(node: &AgentNode) -> Result<File, (&'static str, &'static str)> {
    let dir = auth_root(node)?;
    crate::worker_lock(&dir.join("auth.lock")).map_err(|_| ("error", "state_busy"))
}

fn policy_sha(node: &AgentNode) -> Result<String, (&'static str, &'static str)> {
    serde_json::to_vec(&node.policy)
        .map(|v| sha256(&v))
        .map_err(|_| ("error", "policy_unavailable"))
}

// -----------------------------------------------------------------------------
// RPC: agent_auth_status
// -----------------------------------------------------------------------------

pub(super) fn status(node: &AgentNode, rid: u64, profile_filter: Option<&str>) -> Value {
    let target_profiles: Vec<&'static str> = match profile_filter {
        Some(requested) => match profiles().find(|p| *p == requested) {
            Some(canonical) => vec![canonical],
            None => return failure(rid, "denied", "unknown_agent_profile"),
        },
        None => profiles().collect(),
    };
    let checked_at_ms = now_ms();
    let home_path = PathBuf::from(home());
    let runtime_path = PathBuf::from(runtime_dir());

    let providers: Vec<AuthProviderStatus> = thread::scope(|scope| {
        let handles: Vec<_> = target_profiles
            .into_iter()
            .map(|profile| {
                let home_ref = &home_path;
                let runtime_ref = &runtime_path;
                scope.spawn(move || probe_one_in(node, profile, home_ref, runtime_ref, uses_bwrap(profile)))
            })
            .collect();
        handles
            .into_iter()
            .filter_map(|handle| handle.join().ok())
            .collect()
    });

    let response = AuthStatusResponse {
        machine: node.policy.machine.clone(),
        checked_at_ms,
        providers,
    };
    json!({"rid": rid, "ok": true, "result": response})
}

pub(super) fn probe_one(node: &AgentNode, profile: &str) -> AuthProviderStatus {
    probe_one_in(
        node,
        profile,
        Path::new(&home()),
        Path::new(&runtime_dir()),
        uses_bwrap(profile),
    )
}

fn probe_one_in(
    node: &AgentNode,
    profile: &str,
    home_dir: &Path,
    runtime: &Path,
    contain: bool,
) -> AuthProviderStatus {
    let checked_at_ms = now_ms();
    let contained = uses_bwrap(profile);
    let Some(program) = node.policy.program(profile) else {
        return AuthProviderStatus {
            profile: profile.to_owned(),
            configured: false,
            installed: false,
            version: None,
            model: None,
            session_alias: None,
            contained,
            state: AuthState::Unconfigured,
            reason_code: "not_configured_in_policy".into(),
            detail: None,
            supports_guided_login: false,
            checked_at_ms,
        };
    };

    let base = |installed: bool,
                version: Option<String>,
                state: AuthState,
                reason_code: &str,
                detail: Option<String>,
                supports_guided_login: bool| AuthProviderStatus {
        profile: profile.to_owned(),
        configured: true,
        installed,
        version,
        model: Some(program.model.clone()),
        session_alias: Some(program.session_alias.clone()),
        contained,
        state,
        reason_code: reason_code.into(),
        detail: detail.and_then(clean_detail),
        supports_guided_login,
        checked_at_ms,
    };

    if !program.path.is_file() {
        return base(
            false,
            None,
            AuthState::MissingBinary,
            "binary_missing",
            Some("Configured agent executable was not found".into()),
            false,
        );
    }

    let version = match probe_version(profile, &program, home_dir) {
        VersionProbe::Ok(v) => v,
        VersionProbe::Mismatch(observed) => {
            return base(
                true,
                Some(observed),
                AuthState::VersionMismatch,
                "version_mismatch",
                Some("Installed CLI version does not match policy pin".into()),
                false,
            );
        }
        VersionProbe::TimedOut => {
            return base(
                true,
                None,
                AuthState::ProbeTimeout,
                "version_probe_timeout",
                Some("CLI timed out while reporting its version".into()),
                false,
            );
        }
        VersionProbe::Failed(detail) => {
            return base(
                false,
                None,
                AuthState::Error,
                "version_probe_failed",
                detail,
                false,
            );
        }
    };

    if contain && !fs::symlink_metadata(programs::BWRAP).is_ok_and(|m| m.is_file()) {
        return base(
            true,
            Some(version),
            AuthState::HeadlessEnvBlocked,
            "bwrap_unavailable",
            Some("bubblewrap (/usr/bin/bwrap) is required to run this agent".into()),
            false,
        );
    }

    let env_owned = programs::auth_env(profile, &program, &home_dir.to_string_lossy(), false);
    let (state, reason_code, detail, supports_login) = match profile {
        PROFILE_CODEX => probe_codex(&program.path, &env_owned),
        PROFILE_CLAUDE => probe_claude(&program.path, &env_owned),
        PROFILE_ANTIGRAVITY => probe_agy(
            &program.path,
            node,
            home_dir,
            runtime,
            &program,
            &env_owned,
            contain,
        ),
        PROFILE_OPENCODE => probe_opencode(
            &program.path,
            &program.model,
            node,
            home_dir,
            runtime,
            &program,
            &env_owned,
            contain,
        ),
        PROFILE_GENTLE_SHELL => probe_gentle_shell(
            node,
            &program,
            home_dir,
            runtime,
            &env_owned,
            contain,
        ),
        _ => (
            AuthState::Unknown,
            "unknown_profile",
            None,
            false,
        ),
    };

    base(
        true,
        Some(version),
        state,
        reason_code,
        detail,
        supports_login,
    )
}

enum VersionProbe {
    Ok(String),
    Mismatch(String),
    TimedOut,
    Failed(Option<String>),
}

fn probe_version(profile: &str, program: &AgentProgram, home_dir: &Path) -> VersionProbe {
    let gentle = profile == PROFILE_GENTLE_SHELL;
    let args: &[&str] = if gentle {
        &["--version", "--json"]
    } else {
        &["--version"]
    };
    let timeout = Duration::from_secs(if gentle { 20 } else { 5 });
    let path_env = if matches!(profile, PROFILE_GENTLE_SHELL | PROFILE_OPENCODE) {
        format!("/usr/bin:/bin:{}/.local/bin", home_dir.display())
    } else {
        "/usr/bin:/bin".into()
    };
    let home_str = home_dir.to_string_lossy().into_owned();
    let env = [("PATH", path_env.as_str()), ("HOME", home_str.as_str())];
    let output = match control::run_capturing(&program.path, args, &env, timeout, 4096, 4096) {
        Ok(out) => out,
        Err(Failure::TimedOut) => return VersionProbe::TimedOut,
        Err(_) => return VersionProbe::Failed(Some("CLI failed to launch for version check".into())),
    };
    if !output.status.success() {
        return VersionProbe::Failed(summarize_output(&output));
    }
    let parsed = if gentle {
        programs::gentle_version(&output.stdout)
    } else {
        programs::version_line(&output.stdout)
    };
    let Some(observed) = parsed else {
        return VersionProbe::Failed(Some("CLI returned an unexpected version format".into()));
    };
    if program
        .version
        .as_ref()
        .is_some_and(|approved| *approved != observed)
    {
        return VersionProbe::Mismatch(observed);
    }
    VersionProbe::Ok(observed)
}

fn run_probe_cmd(
    profile: &str,
    program_path: &Path,
    args: &[&str],
    env_owned: &[(String, String)],
    node: &AgentNode,
    home_dir: &Path,
    runtime: &Path,
    login: Option<&Path>,
    contain: bool,
    timeout: Duration,
) -> Result<OutputWithStderr, ProbeRunError> {
    let env_refs: Vec<(&str, &str)> = env_owned
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    if contain {
        let mut bwrap_args = programs::contained_for_auth(
            profile,
            home_dir,
            &node.root,
            runtime,
            login,
            false,
        )
        .map_err(|e| ProbeRunError::Containment(e))?;
        bwrap_args.push(program_path.to_string_lossy().into_owned());
        bwrap_args.extend(args.iter().map(|s| (*s).to_owned()));
        let arg_refs: Vec<&str> = bwrap_args.iter().map(String::as_str).collect();
        control::run_capturing(
            Path::new(programs::BWRAP),
            &arg_refs,
            &env_refs,
            timeout,
            MAX_PROBE_OUT,
            MAX_PROBE_ERR,
        )
        .map_err(ProbeRunError::Control)
    } else {
        control::run_capturing(
            program_path,
            args,
            &env_refs,
            timeout,
            MAX_PROBE_OUT,
            MAX_PROBE_ERR,
        )
        .map_err(ProbeRunError::Control)
    }
}

enum ProbeRunError {
    Containment(String),
    Control(Failure),
}

fn is_headless_blocked(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    [
        "org.freedesktop.secrets",
        "cannot autolaunch d-bus",
        "failed to unlock keyring",
        "no keyring",
        "secret service",
        "read-only file system",
        "erofs",
        "keyring",
    ]
    .iter()
    .any(|n| low.contains(n))
}

fn is_expired_text(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    [
        "expired",
        "invalid_grant",
        "token_expired",
        "re-authenticate",
        "reauthenticate",
    ]
    .iter()
    .any(|n| low.contains(n))
}

fn is_unknown_flag(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    [
        "unknown option",
        "unknown flag",
        "unknown command",
        "unexpected argument",
        "unrecognized option",
        "unrecognized flag",
    ]
    .iter()
    .any(|n| low.contains(n))
}

fn probe_codex(
    bin: &Path,
    env_owned: &[(String, String)],
) -> (AuthState, &'static str, Option<String>, bool) {
    let env_refs: Vec<(&str, &str)> = env_owned
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let out = match control::run_capturing(
        bin,
        &["login", "status"],
        &env_refs,
        Duration::from_secs(10),
        MAX_PROBE_OUT,
        MAX_PROBE_ERR,
    ) {
        Ok(out) => out,
        Err(Failure::TimedOut) => {
            return (
                AuthState::ProbeTimeout,
                "probe_timeout",
                Some("codex login status timed out".into()),
                true,
            )
        }
        Err(_) => {
            return (
                AuthState::Error,
                "probe_launch_failed",
                Some("codex login status could not be executed".into()),
                true,
            )
        }
    };
    let combined = combined_redacted(&out);
    let low = combined.to_ascii_lowercase();
    let detail = first_lines(&combined, 3);
    if is_headless_blocked(&combined) {
        return (AuthState::HeadlessEnvBlocked, "headless_keyring_blocked", detail, true);
    }
    if is_expired_text(&combined) {
        return (AuthState::Expired, "session_expired", detail, true);
    }
    if out.status.success() && !low.contains("not logged in") && !low.contains("logged out") {
        return (AuthState::Ready, "logged_in", detail, true);
    }
    (AuthState::NeedsLogin, "not_logged_in", detail, true)
}

fn probe_claude(
    bin: &Path,
    env_owned: &[(String, String)],
) -> (AuthState, &'static str, Option<String>, bool) {
    let env_refs: Vec<(&str, &str)> = env_owned
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let first = control::run_capturing(
        bin,
        &["auth", "status", "--text"],
        &env_refs,
        Duration::from_secs(10),
        MAX_PROBE_OUT,
        MAX_PROBE_ERR,
    );
    let out = match first {
        Ok(out) if !out.status.success() && is_unknown_flag(&combined_redacted(&out)) => {
            match control::run_capturing(
                bin,
                &["auth", "status"],
                &env_refs,
                Duration::from_secs(10),
                MAX_PROBE_OUT,
                MAX_PROBE_ERR,
            ) {
                Ok(fallback) => fallback,
                Err(Failure::TimedOut) => {
                    return (
                        AuthState::ProbeTimeout,
                        "probe_timeout",
                        Some("claude auth status timed out".into()),
                        true,
                    )
                }
                Err(_) => {
                    return (
                        AuthState::Error,
                        "probe_launch_failed",
                        Some("claude auth status failed".into()),
                        true,
                    )
                }
            }
        }
        Ok(out) => out,
        Err(Failure::TimedOut) => {
            return (
                AuthState::ProbeTimeout,
                "probe_timeout",
                Some("claude auth status timed out".into()),
                true,
            )
        }
        Err(_) => {
            return (
                AuthState::Error,
                "probe_launch_failed",
                Some("claude auth status failed".into()),
                true,
            )
        }
    };
    let combined = combined_redacted(&out);
    let low = combined.to_ascii_lowercase();
    let detail = first_lines(&combined, 4);
    if is_headless_blocked(&combined) {
        return (AuthState::HeadlessEnvBlocked, "headless_env_blocked", detail, true);
    }
    if is_expired_text(&combined) {
        return (AuthState::Expired, "session_expired", detail, true);
    }
    let explicitly_logged_out = low.contains("not logged in")
        || low.contains("logged out")
        || low.contains("logged in: false")
        || low.contains("\"loggedin\": false")
        || low.contains("\"loggedin\":false")
        || low.contains("\"logged_in\": false")
        || low.contains("\"logged_in\":false")
        || low.contains("no active session");
    if explicitly_logged_out {
        return (AuthState::NeedsLogin, "not_logged_in", detail, true);
    }
    if out.status.success() {
        return (AuthState::Ready, "logged_in", detail, true);
    }
    if classify_auth_error(&combined, None) {
        return (AuthState::NeedsLogin, "not_logged_in", detail, true);
    }
    (AuthState::Error, "probe_failed", detail, true)
}

#[allow(clippy::too_many_arguments)]
fn probe_agy(
    bin: &Path,
    node: &AgentNode,
    home_dir: &Path,
    runtime: &Path,
    program: &AgentProgram,
    env_owned: &[(String, String)],
    contain: bool,
) -> (AuthState, &'static str, Option<String>, bool) {
    let status_out = match run_probe_cmd(
        PROFILE_ANTIGRAVITY,
        bin,
        &["login", "--status"],
        env_owned,
        node,
        home_dir,
        runtime,
        program.home.as_deref(),
        contain,
        Duration::from_secs(15),
    ) {
        Ok(out) => out,
        Err(ProbeRunError::Containment(msg)) => {
            return (
                AuthState::HeadlessEnvBlocked,
                "containment_unavailable",
                Some(msg),
                false,
            )
        }
        Err(ProbeRunError::Control(Failure::TimedOut)) => {
            return (
                AuthState::ProbeTimeout,
                "login_status_timeout",
                Some("agy login --status timed out inside mission sandbox".into()),
                true,
            )
        }
        Err(ProbeRunError::Control(_)) => {
            return (
                AuthState::Error,
                "probe_launch_failed",
                Some("agy login --status failed to launch".into()),
                true,
            )
        }
    };
    let status_text = combined_redacted(&status_out);
    let status_low = status_text.to_ascii_lowercase();
    let status_detail = first_lines(&status_text, 4);
    if is_headless_blocked(&status_text) {
        return (
            AuthState::HeadlessEnvBlocked,
            "headless_env_blocked",
            status_detail,
            true,
        );
    }
    if is_expired_text(&status_text) {
        return (AuthState::Expired, "session_expired", status_detail, true);
    }
    let not_logged = !status_out.status.success()
        || status_low.contains("not logged in")
        || status_low.contains("not signed in")
        || status_low.contains("unauthenticated")
        || status_low.contains("no active");
    if not_logged {
        return (AuthState::NeedsLogin, "not_logged_in", status_detail, true);
    }

    // Step 2: live 0-prompt-token check inside the exact same headless containment.
    let live_out = match run_probe_cmd(
        PROFILE_ANTIGRAVITY,
        bin,
        &["usage", "--json"],
        env_owned,
        node,
        home_dir,
        runtime,
        program.home.as_deref(),
        contain,
        Duration::from_secs(15),
    ) {
        Ok(out) => out,
        Err(ProbeRunError::Containment(msg)) => {
            return (
                AuthState::HeadlessEnvBlocked,
                "containment_unavailable",
                Some(msg),
                false,
            )
        }
        Err(ProbeRunError::Control(Failure::TimedOut)) => {
            return (
                AuthState::ProbeTimeout,
                "live_usage_timeout",
                Some("agy usage --json timed out inside mission sandbox".into()),
                true,
            )
        }
        Err(ProbeRunError::Control(_)) => {
            return (AuthState::Ready, "status_only", status_detail, true)
        }
    };
    let live_text = combined_redacted(&live_out);
    let live_detail = first_lines(&live_text, 4);
    if let Ok(val) = serde_json::from_slice::<Value>(&live_out.stdout) {
        if val["status"] == "SUCCESS" || val["result"]["status"] == "SUCCESS" {
            return (AuthState::Ready, "verified_live", status_detail, true);
        }
        let err_msg = val["error"]
            .as_str()
            .or_else(|| val["result"]["error"].as_str())
            .unwrap_or("");
        if !err_msg.is_empty() {
            let clean_err = redact::redact_plain(err_msg);
            if is_headless_blocked(&clean_err) || is_headless_blocked(&live_text) {
                return (
                    AuthState::HeadlessEnvBlocked,
                    "headless_env_blocked",
                    Some(clean_err),
                    true,
                );
            }
            if is_expired_text(&clean_err) || classify_auth_error(&clean_err, Some(&live_text)) {
                return (
                    AuthState::Expired,
                    "live_auth_failed",
                    Some(clean_err),
                    true,
                );
            }
        }
    }
    if !live_out.status.success() && is_unknown_flag(&live_text) {
        return (AuthState::Ready, "status_only", status_detail, true);
    }
    if is_headless_blocked(&live_text) {
        return (
            AuthState::HeadlessEnvBlocked,
            "headless_env_blocked",
            live_detail,
            true,
        );
    }
    if !live_out.status.success() {
        if is_expired_text(&live_text) || classify_auth_error(&live_text, None) {
            return (AuthState::Expired, "live_auth_failed", live_detail, true);
        }
        return (AuthState::Error, "live_probe_failed", live_detail, true);
    }
    (AuthState::Ready, "verified_live", status_detail, true)
}

#[allow(clippy::too_many_arguments)]
fn probe_opencode(
    bin: &Path,
    model: &str,
    node: &AgentNode,
    home_dir: &Path,
    runtime: &Path,
    program: &AgentProgram,
    env_owned: &[(String, String)],
    contain: bool,
) -> (AuthState, &'static str, Option<String>, bool) {
    let Some((provider, _)) = model.split_once('/') else {
        return (
            AuthState::Error,
            "invalid_model_format",
            Some("OpenCode policy model must be provider/model".into()),
            false,
        );
    };
    let out = match run_probe_cmd(
        PROFILE_OPENCODE,
        bin,
        &["auth", "list"],
        env_owned,
        node,
        home_dir,
        runtime,
        program.home.as_deref(),
        contain,
        Duration::from_secs(15),
    ) {
        Ok(out) => out,
        Err(ProbeRunError::Containment(msg)) => {
            return (
                AuthState::HeadlessEnvBlocked,
                "containment_unavailable",
                Some(msg),
                false,
            )
        }
        Err(ProbeRunError::Control(Failure::TimedOut)) => {
            return (
                AuthState::ProbeTimeout,
                "probe_timeout",
                Some("opencode auth list timed out".into()),
                true,
            )
        }
        Err(ProbeRunError::Control(_)) => {
            return (
                AuthState::Error,
                "probe_launch_failed",
                Some("opencode auth list failed to launch".into()),
                true,
            )
        }
    };
    let combined = combined_redacted(&out);
    let detail = first_lines(&combined, 4);
    if is_headless_blocked(&combined) {
        return (AuthState::HeadlessEnvBlocked, "headless_env_blocked", detail, true);
    }
    if !out.status.success() {
        if classify_auth_error(&combined, None) {
            return (AuthState::NeedsLogin, "not_logged_in", detail, true);
        }
        return (AuthState::Error, "auth_list_failed", detail, true);
    }
    let stdout_plain = crate::plain::plain(&String::from_utf8_lossy(&out.stdout));
    if contains_whole_token_ci(&stdout_plain, provider) {
        return (AuthState::Ready, "provider_listed", detail, true);
    }
    (
        AuthState::NeedsLogin,
        "provider_not_listed",
        Some(format!(
            "Provider '{provider}' not listed by opencode auth list"
        )),
        true,
    )
}

fn probe_gentle_shell(
    node: &AgentNode,
    program: &AgentProgram,
    home_dir: &Path,
    runtime: &Path,
    env_owned: &[(String, String)],
    contain: bool,
) -> (AuthState, &'static str, Option<String>, bool) {
    let Some((provider, _)) = program.model.split_once('/') else {
        return (
            AuthState::Error,
            "invalid_model_format",
            Some("Gentle Shell policy model must be provider/model".into()),
            false,
        );
    };
    match provider {
        "claude-bridge" => {
            let Some(claude_bin) = resolve_bridge_binary(node, PROFILE_CLAUDE, "claude", home_dir) else {
                return (
                    AuthState::MissingBinary,
                    "bridge_binary_missing",
                    Some("claude binary not found for gentle-shell claude-bridge model".into()),
                    false,
                );
            };
            let claude_env = node
                .policy
                .program(PROFILE_CLAUDE)
                .map(|p| programs::auth_env(PROFILE_CLAUDE, &p, &home_dir.to_string_lossy(), false))
                .unwrap_or_else(|| env_owned.to_vec());
            let (state, reason, detail, login) = probe_claude(&claude_bin, &claude_env);
            let mapped = match state {
                AuthState::Ready => "claude_bridge_logged_in",
                AuthState::NeedsLogin => "claude_bridge_needs_login",
                AuthState::Expired => "claude_bridge_expired",
                _ => reason,
            };
            (state, mapped, detail, login)
        }
        "antigravity" | "antigravity-bridge" => {
            let Some(agy_bin) = resolve_bridge_binary(node, PROFILE_ANTIGRAVITY, "agy", home_dir) else {
                return (
                    AuthState::MissingBinary,
                    "bridge_binary_missing",
                    Some("agy binary not found for gentle-shell antigravity model".into()),
                    false,
                );
            };
            let agy_prog = node
                .policy
                .program(PROFILE_ANTIGRAVITY)
                .unwrap_or_else(|| AgentProgram {
                    path: agy_bin.clone(),
                    home: None,
                    version: None,
                    model: program.model.clone(),
                    session_alias: program.session_alias.clone(),
                });
            let agy_env = programs::auth_env(
                PROFILE_ANTIGRAVITY,
                &agy_prog,
                &home_dir.to_string_lossy(),
                false,
            );
            probe_agy(&agy_bin, node, home_dir, runtime, &agy_prog, &agy_env, contain)
        }
        pi_provider => {
            let auth_json = pi_auth_json_path(home_dir, program.home.as_deref());
            let has_pi = sibling_pi(&program.path).is_some();
            match pi_provider_key_present(&auth_json, pi_provider) {
                Ok(true) => (
                    AuthState::Ready,
                    "provider_key_present_unverified_live",
                    Some(format!(
                        "Provider '{pi_provider}' entry present in Pi auth.json (not live-verified; Pi has no status CLI)"
                    )),
                    has_pi,
                ),
                Ok(false) => (
                    AuthState::NeedsLogin,
                    "provider_not_configured",
                    Some(format!("Provider '{pi_provider}' not found in Pi auth.json")),
                    has_pi,
                ),
                Err(_) => (
                    AuthState::NeedsLogin,
                    "provider_not_configured",
                    Some(format!("Pi auth.json not present for provider '{pi_provider}'")),
                    has_pi,
                ),
            }
        }
    }
}

fn pi_auth_json_path(home_dir: &Path, custom_home: Option<&Path>) -> PathBuf {
    match custom_home {
        Some(dir) => dir.join("agent/auth.json"),
        None => home_dir.join(".gentle-shell/agent/auth.json"),
    }
}

/// Checks ONLY whether the top-level JSON object contains `provider` as a key.
/// Never reads, returns, or logs any credential value.
fn pi_provider_key_present(path: &Path, provider: &str) -> Result<bool, ()> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .map_err(|_| ())?;
    let meta = file.metadata().map_err(|_| ())?;
    if !meta.is_file()
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.mode() & 0o022 != 0
        || meta.len() > MAX_PI_AUTH_JSON as u64
    {
        return Err(());
    }
    let mut raw = Vec::with_capacity(meta.len() as usize);
    let read_res = (&file)
        .take(MAX_PI_AUTH_JSON as u64 + 1)
        .read_to_end(&mut raw);
    let mut bytes = pty_session::ZeroBuf::from_vec(raw);
    read_res.map_err(|_| ())?;
    if bytes.as_slice().len() > MAX_PI_AUTH_JSON {
        return Err(());
    }
    let found = serde_json::from_slice::<Value>(bytes.as_slice())
        .ok()
        .and_then(|val| {
            val.as_object()
                .map(|obj| obj.keys().any(|k| k.eq_ignore_ascii_case(provider)))
        });
    bytes.wipe();
    found.ok_or(())
}

fn resolve_bridge_binary(
    node: &AgentNode,
    profile: &str,
    bin_name: &str,
    home_dir: &Path,
) -> Option<PathBuf> {
    if let Some(prog) = node.policy.program(profile) {
        if prog.path.is_file() {
            return Some(prog.path);
        }
    }
    for dir in [
        home_dir.join(".local/bin"),
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/usr/bin"),
        PathBuf::from("/bin"),
    ] {
        let candidate = dir.join(bin_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn sibling_pi(gentle_bin: &Path) -> Option<PathBuf> {
    let candidate = gentle_bin.parent()?.join("pi");
    candidate.is_file().then_some(candidate)
}

fn contains_whole_token_ci(text: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let is_token_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    text.split(|c: char| !is_token_char(c))
        .any(|tok| tok.eq_ignore_ascii_case(needle))
}

fn combined_redacted(out: &OutputWithStderr) -> String {
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let merged = match (stdout.trim().is_empty(), stderr.trim().is_empty()) {
        (true, true) => String::new(),
        (false, true) => stdout.into_owned(),
        (true, false) => stderr.into_owned(),
        (false, false) => format!("{stdout}\n{stderr}"),
    };
    redact::redact_plain(&merged)
}

fn summarize_output(out: &OutputWithStderr) -> Option<String> {
    first_lines(&combined_redacted(out), 3)
}

fn first_lines(text: &str, max_lines: usize) -> Option<String> {
    let kept: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(max_lines)
        .collect();
    if kept.is_empty() {
        return None;
    }
    clean_detail(kept.join("\n"))
}

fn clean_detail(text: String) -> Option<String> {
    let cleaned = redact::redact_plain(&text);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(MAX_DETAIL_CHARS).collect())
}

// -----------------------------------------------------------------------------
// RPC: agent_auth_start, agent_auth_poll, agent_auth_input, agent_auth_cancel
// -----------------------------------------------------------------------------

pub(super) fn start(
    node: &AgentNode,
    rid: u64,
    profile: &str,
    session_id: &str,
    provider: Option<&str>,
    ttl_s: Option<u64>,
) -> Value {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(_) => return failure(rid, "error", "node_executable_unavailable"),
    };
    match start_with_runner(
        node,
        profile,
        session_id,
        provider,
        ttl_s,
        super::agent_systemd_persistent,
        crate::systemd_state,
        |unit_name, seconds, sid| {
            let args = unit_args(unit_name, seconds, &exe, "agent-auth-login", &[sid])?;
            super::run_unit(args)
        },
    ) {
        Ok(poll) => json!({"rid": rid, "ok": true, "result": poll}),
        Err((code, reason)) => failure(rid, code, reason),
    }
}

#[allow(clippy::too_many_arguments)]
fn start_with_runner(
    node: &AgentNode,
    profile: &str,
    session_id: &str,
    provider: Option<&str>,
    ttl_s: Option<u64>,
    systemd_ok: impl FnOnce() -> bool,
    mut check_unit: impl FnMut(&str) -> Result<UnitState, String>,
    launch: impl FnOnce(&str, u64, &str) -> Result<(), String>,
) -> Result<AuthPollResponse, (&'static str, &'static str)> {
    if !valid_session_id(session_id) {
        return Err(("denied", "invalid_session_id"));
    }
    if profile_name(profile).is_none() {
        return Err(("denied", "unknown_agent_profile"));
    }
    let Some(program) = node.policy.program(profile) else {
        return Err(("denied", "agent_not_configured"));
    };
    if let Some(p) = provider {
        if !valid_provider_id(p) {
            return Err(("denied", "invalid_provider_id"));
        }
    }
    let ttl = ttl_s.unwrap_or(DEFAULT_AUTH_TTL_SECS);
    if !(MIN_AUTH_TTL_SECS..=MAX_AUTH_TTL_SECS).contains(&ttl) {
        return Err(("denied", "invalid_auth_ttl"));
    }
    if !systemd_ok() {
        return Err(("denied", "agent_unavailable"));
    }
    // Validate that a fixed login command exists for this profile/provider before reserving state.
    let home_dir = PathBuf::from(home());
    let runtime = PathBuf::from(runtime_dir());
    validate_login_target(node, profile, &program, provider, &home_dir, &runtime)?;

    let root = auth_root(node)?;
    let session_dir = root.join(session_id);

    // Check replay and collect any other potentially active sessions under lock, then probe
    // systemd outside the lock.
    let active_candidates: Vec<String> = {
        let _guard = auth_lock(node)?;
        if session_dir.try_exists().unwrap_or(true) {
            let (spec, record) = load_session(&root, session_id)?;
            if spec.profile != profile || spec.provider.as_deref() != provider {
                return Err(("conflict", "auth_session_identity_mismatch"));
            }
            let (output, next) = read_output_slice(&session_dir, 0)?;
            return Ok(record.to_poll_response(output, next));
        }
        list_non_terminal_sessions(&root)?
    };

    for other_id in active_candidates {
        match check_unit(&unit(&other_id)) {
            Ok(UnitState::Active) => return Err(("refused", "auth_session_busy")),
            Ok(UnitState::Inactive) => {
                let _guard = auth_lock(node)?;
                let _ = reconcile_inactive_locked(&root, &other_id);
            }
            Err(_) => return Err(("refused", "auth_session_busy")),
        }
    }

    let created_ms = now_ms();
    let expires_ms = created_ms.saturating_add(ttl.saturating_mul(1000));
    let spec = SessionSpec {
        version: VERSION,
        session_id: session_id.to_owned(),
        profile: profile.to_owned(),
        provider: provider.map(str::to_owned),
        ttl_s: ttl,
        created_ms,
        expires_ms,
        policy_sha: policy_sha(node)?,
    };
    let record = SessionRecord {
        version: VERSION,
        session_id: session_id.to_owned(),
        profile: profile.to_owned(),
        state: AuthSessionState::Starting,
        url: None,
        user_code: None,
        prompt: None,
        prompt_kind: None,
        exit_code: None,
        detail: None,
        verification: None,
        created_ms,
        expires_ms,
        updated_ms: created_ms,
    };

    {
        let _guard = auth_lock(node)?;
        if session_dir.try_exists().unwrap_or(true) {
            let (existing_spec, existing_record) = load_session(&root, session_id)?;
            if existing_spec.profile != profile || existing_spec.provider.as_deref() != provider {
                return Err(("conflict", "auth_session_identity_mismatch"));
            }
            let (output, next) = read_output_slice(&session_dir, 0)?;
            return Ok(existing_record.to_poll_response(output, next));
        }
        if !list_non_terminal_sessions(&root)?.is_empty() {
            return Err(("refused", "auth_session_busy"));
        }
        ensure_private_dir(&session_dir).map_err(|_| ("error", "auth_state_unavailable"))?;
        write_json_atomic(&session_dir, "spec.json", &spec)
            .map_err(|_| ("error", "auth_state_unavailable"))?;
        write_json_atomic(&session_dir, "state.json", &record)
            .map_err(|_| ("error", "auth_state_unavailable"))?;
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(session_dir.join("output.log"))
            .map_err(|_| ("error", "auth_state_unavailable"))?;
        let _ = sync_dir(&session_dir);
        let _ = sync_dir(&root);
    }

    let unit_name = unit(session_id);
    if launch(&unit_name, ttl.saturating_add(30), session_id).is_err() {
        if let Ok(_guard) = auth_lock(node) {
            if let Ok((_, mut saved)) = load_session(&root, session_id) {
                if !saved.state.is_terminal() {
                    saved.state = AuthSessionState::Failed;
                    saved.wipe_ephemeral();
                    saved.detail = Some("Failed to start auth login systemd unit".into());
                    saved.updated_ms = now_ms();
                    let _ = replace_json_atomic(&session_dir, "state.json", &saved);
                }
            }
        }
        return Err(("error", "auth_launch_failed"));
    }

    Ok(record.to_poll_response(String::new(), 0))
}

pub(super) fn poll(node: &AgentNode, rid: u64, session_id: &str, after: u64) -> Value {
    match poll_with_probe(node, session_id, after, crate::systemd_state) {
        Ok(resp) => json!({"rid": rid, "ok": true, "result": resp}),
        Err((code, reason)) => failure(rid, code, reason),
    }
}

fn poll_with_probe(
    node: &AgentNode,
    session_id: &str,
    after: u64,
    check_unit: impl FnOnce(&str) -> Result<UnitState, String>,
) -> Result<AuthPollResponse, (&'static str, &'static str)> {
    if !valid_session_id(session_id) {
        return Err(("denied", "invalid_session_id"));
    }
    let root = auth_root(node)?;
    let session_dir = root.join(session_id);
    let mut record = {
        let _guard = auth_lock(node)?;
        load_session(&root, session_id)?.1
    };

    if !record.state.is_terminal() {
        if let Ok(UnitState::Inactive) = check_unit(&unit(session_id)) {
            let _guard = auth_lock(node)?;
            record = reconcile_inactive_locked(&root, session_id)?;
        }
    }

    let (output, next) = read_output_slice(&session_dir, after)?;
    Ok(record.to_poll_response(output, next))
}

pub(super) fn input(node: &AgentNode, rid: u64, session_id: &str, raw_input: String) -> Value {
    let mut secret = pty_session::ZeroBuf::from_vec(raw_input.into_bytes());
    let sock = socket_path(session_id);
    let result = send_input_to_socket(node, session_id, &mut secret, &sock);
    secret.wipe();
    match result {
        Ok(reply) => json!({"rid": rid, "ok": true, "result": reply}),
        Err((code, reason)) => failure(rid, code, reason),
    }
}

fn send_input_to_socket(
    node: &AgentNode,
    session_id: &str,
    secret: &mut pty_session::ZeroBuf,
    sock: &Path,
) -> Result<Value, (&'static str, &'static str)> {
    if !valid_session_id(session_id) {
        return Err(("denied", "invalid_session_id"));
    }
    let bytes = secret.as_slice();
    if bytes.len() > MAX_AUTH_INPUT_BYTES || bytes.iter().any(|b| matches!(b, 0 | b'\r' | b'\n')) {
        return Err(("denied", "invalid_auth_input"));
    }
    let root = auth_root(node)?;
    let session_dir = root.join(session_id);
    {
        let _guard = auth_lock(node)?;
        let (_, record) = load_session(&root, session_id)?;
        if record.state.is_terminal() {
            return Err(("denied", "auth_session_not_active"));
        }
        if bytes.is_empty() && record.prompt_kind != Some(AuthPromptKind::Enter) {
            return Err(("denied", "invalid_auth_input"));
        }
    }

    let send_result = pty_session::send_input(sock, secret.as_slice());
    secret.wipe();
    send_result.map_err(|reason| ("denied", reason))?;

    {
        let _guard = auth_lock(node)?;
        let (_, mut record) = load_session(&root, session_id)?;
        if !record.state.is_terminal() {
            record.state = AuthSessionState::Completing;
            record.prompt = None;
            record.prompt_kind = None;
            record.updated_ms = now_ms();
            let _ = replace_json_atomic(&session_dir, "state.json", &record);
        }
    }
    Ok(json!({
        "session_id": session_id,
        "accepted": true,
        "state": "completing"
    }))
}

pub(super) fn cancel(node: &AgentNode, rid: u64, session_id: &str) -> Value {
    let sock = socket_path(session_id);
    match cancel_with_stopper(
        node,
        session_id,
        &sock,
        |unit_name| {
            let _ = manager_command("/usr/bin/systemctl", &["--user", "stop", unit_name], 10);
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline {
                if matches!(crate::systemd_state(unit_name), Ok(UnitState::Inactive)) {
                    return true;
                }
                thread::sleep(Duration::from_millis(100));
            }
            matches!(crate::systemd_state(unit_name), Ok(UnitState::Inactive))
        },
    ) {
        Ok(reply) => json!({"rid": rid, "ok": true, "result": reply}),
        Err((code, reason)) => failure(rid, code, reason),
    }
}

fn cancel_with_stopper(
    node: &AgentNode,
    session_id: &str,
    sock: &Path,
    stop_unit: impl FnOnce(&str) -> bool,
) -> Result<Value, (&'static str, &'static str)> {
    if !valid_session_id(session_id) {
        return Err(("denied", "invalid_session_id"));
    }
    let root = auth_root(node)?;
    let session_dir = root.join(session_id);
    let was_terminal = {
        let _guard = auth_lock(node)?;
        let (_, mut record) = load_session(&root, session_id)?;
        let terminal = record.state.is_terminal();
        if !terminal {
            record.state = AuthSessionState::Cancelled;
            record.wipe_ephemeral();
            record.detail = Some("Login session cancelled by user".into());
            record.updated_ms = now_ms();
            replace_json_atomic(&session_dir, "state.json", &record)
                .map_err(|_| ("error", "auth_state_unavailable"))?;
        } else if record.url.is_some() || record.user_code.is_some() {
            record.wipe_ephemeral();
            record.updated_ms = now_ms();
            let _ = replace_json_atomic(&session_dir, "state.json", &record);
        }
        terminal
    };
    if !was_terminal {
        let _ = stop_unit(&unit(session_id));
    }
    let _ = fs::remove_file(sock);
    Ok(json!({
        "session_id": session_id,
        "state": "cancelled"
    }))
}

// -----------------------------------------------------------------------------
// Systemd Worker: aether-node agent-auth-login <session_id>
// -----------------------------------------------------------------------------

pub(super) fn worker(session_id: &str) -> Result<i32, String> {
    if !valid_session_id(session_id) {
        return Err("invalid auth session id".into());
    }
    let (policy, root_dir) = super::load()?;
    let node = AgentNode::new(policy, root_dir)?;
    let root = auth_root(&node).map_err(|(_, r)| r.to_owned())?;
    let session_dir = root.join(session_id);

    let (spec, initial_state) = {
        let _guard = auth_lock(&node).map_err(|(_, r)| r.to_owned())?;
        load_session(&root, session_id).map_err(|(_, r)| r.to_owned())?
    };
    if initial_state.state != AuthSessionState::Starting {
        return Err("auth session already started or ended".into());
    }
    if spec.policy_sha != policy_sha(&node).map_err(|(_, r)| r.to_owned())? {
        mark_worker_failed(&node, &root, session_id, None, "Agent policy changed before login started");
        return Err("policy changed".into());
    }
    let now = now_ms();
    if now >= spec.expires_ms {
        mark_worker_timed_out(&node, &root, session_id);
        return Ok(1);
    }
    let remaining_secs = ((spec.expires_ms - now) / 1000).max(1);
    let Some(program) = node.policy.program(&spec.profile) else {
        mark_worker_failed(&node, &root, session_id, None, "Agent no longer configured in policy");
        return Err("agent not configured".into());
    };
    let home_dir = PathBuf::from(home());
    let runtime = PathBuf::from(runtime_dir());
    if let Err(err) = programs::prepare_auth_home(&home_dir, &spec.profile, &program) {
        mark_worker_failed(&node, &root, session_id, None, &err);
        return Err(err);
    }
    let command = match build_login_command(
        &node,
        &spec.profile,
        &program,
        spec.provider.as_deref(),
        &home_dir,
        &runtime,
        uses_bwrap(&spec.profile),
    ) {
        Ok(cmd) => cmd,
        Err((_, msg)) => {
            mark_worker_failed(&node, &root, session_id, None, msg);
            return Err(msg.into());
        }
    };

    let sock = socket_path(session_id);
    let log_path = session_dir.join("output.log");
    let outcome = pty_session::run(
        command,
        &sock,
        &log_path,
        &spec.profile,
        Duration::from_secs(remaining_secs),
        |update| {
            if let Ok(_guard) = auth_lock(&node) {
                if let Ok((_, mut saved)) = load_session(&root, session_id) {
                    if !saved.state.is_terminal() {
                        saved.state = update.state;
                        saved.url = update.url.clone();
                        saved.user_code = update.user_code.clone();
                        saved.prompt = update.prompt.clone();
                        saved.prompt_kind = update.prompt_kind;
                        saved.updated_ms = now_ms();
                        let _ = replace_json_atomic(&session_dir, "state.json", &saved);
                    }
                }
            }
        },
    );

    match outcome {
        Ok(pty_session::SessionOutcome::TimedOut) => {
            mark_worker_timed_out(&node, &root, session_id);
            Ok(1)
        }
        Ok(pty_session::SessionOutcome::Exited(Some(0))) => {
            // Check whether user cancelled before running post-exit verification.
            let cancelled = auth_lock(&node)
                .ok()
                .and_then(|_g| load_session(&root, session_id).ok())
                .is_some_and(|(_, rec)| rec.state == AuthSessionState::Cancelled);
            if cancelled {
                return Ok(0);
            }
            let verification = probe_one(&node, &spec.profile);
            if let Ok(_guard) = auth_lock(&node) {
                if let Ok((_, mut saved)) = load_session(&root, session_id) {
                    if saved.state != AuthSessionState::Cancelled {
                        saved.wipe_ephemeral();
                        saved.exit_code = Some(0);
                        saved.updated_ms = now_ms();
                        if verification.state == AuthState::Ready {
                            saved.state = AuthSessionState::Succeeded;
                            saved.detail = verification.detail.clone();
                        } else {
                            saved.state = AuthSessionState::Failed;
                            saved.detail = Some(format!(
                                "Login command exited 0 but verification reported {:?} ({})",
                                verification.state, verification.reason_code
                            ));
                        }
                        saved.verification = Some(verification);
                        let _ = replace_json_atomic(&session_dir, "state.json", &saved);
                    }
                }
            }
            Ok(0)
        }
        Ok(pty_session::SessionOutcome::Exited(code)) => {
            let tail = last_log_detail(&log_path)
                .unwrap_or_else(|| match code {
                    Some(c) => format!("Login command exited with code {c}"),
                    None => "Login command terminated by signal".into(),
                });
            mark_worker_failed(&node, &root, session_id, code, &tail);
            Ok(code.unwrap_or(1))
        }
        Err(err) => {
            mark_worker_failed(&node, &root, session_id, None, &err);
            Err(err)
        }
    }
}

fn mark_worker_failed(
    node: &AgentNode,
    root: &Path,
    session_id: &str,
    exit_code: Option<i32>,
    detail: &str,
) {
    if let Ok(_guard) = auth_lock(node) {
        if let Ok((_, mut saved)) = load_session(root, session_id) {
            if !saved.state.is_terminal() {
                saved.state = AuthSessionState::Failed;
                saved.wipe_ephemeral();
                saved.exit_code = exit_code;
                saved.detail = clean_detail(detail.to_owned());
                saved.updated_ms = now_ms();
                let _ = replace_json_atomic(&root.join(session_id), "state.json", &saved);
            }
        }
    }
}

fn mark_worker_timed_out(node: &AgentNode, root: &Path, session_id: &str) {
    if let Ok(_guard) = auth_lock(node) {
        if let Ok((_, mut saved)) = load_session(root, session_id) {
            if !saved.state.is_terminal() {
                saved.state = AuthSessionState::TimedOut;
                saved.wipe_ephemeral();
                saved.detail = Some("Login session timed out".into());
                saved.updated_ms = now_ms();
                let _ = replace_json_atomic(&root.join(session_id), "state.json", &saved);
            }
        }
    }
}

// -----------------------------------------------------------------------------
// Allowlisted Login Command Builder (Zero Shell, Zero Caller Argv)
// -----------------------------------------------------------------------------

fn validate_login_target(
    node: &AgentNode,
    profile: &str,
    program: &AgentProgram,
    provider: Option<&str>,
    home_dir: &Path,
    runtime: &Path,
) -> Result<(), (&'static str, &'static str)> {
    build_login_command(node, profile, program, provider, home_dir, runtime, false).map(|_| ())
}

fn build_login_command(
    node: &AgentNode,
    profile: &str,
    program: &AgentProgram,
    provider_override: Option<&str>,
    home_dir: &Path,
    runtime: &Path,
    contain: bool,
) -> Result<Command, (&'static str, &'static str)> {
    if !program.path.is_file() {
        return Err(("denied", "agent_binary_missing"));
    }
    let home_str = home_dir.to_string_lossy().into_owned();
    let (target_profile, target_bin, target_args, target_prog, needs_bwrap): (
        &str,
        PathBuf,
        Vec<String>,
        AgentProgram,
        bool,
    ) = match profile {
        PROFILE_CODEX => (
            PROFILE_CODEX,
            program.path.clone(),
            vec!["login".into(), "--device-auth".into()],
            program.clone(),
            false,
        ),
        PROFILE_CLAUDE => (
            PROFILE_CLAUDE,
            program.path.clone(),
            vec!["auth".into(), "login".into()],
            program.clone(),
            false,
        ),
        PROFILE_ANTIGRAVITY => (
            PROFILE_ANTIGRAVITY,
            program.path.clone(),
            vec!["login".into(), "--no-browser".into()],
            program.clone(),
            contain,
        ),
        PROFILE_OPENCODE => {
            let prov = match provider_override {
                Some(p) => p,
                None => program
                    .model
                    .split_once('/')
                    .map(|(p, _)| p)
                    .ok_or(("denied", "invalid_model_format"))?,
            };
            if !valid_provider_id(prov) {
                return Err(("denied", "invalid_provider_id"));
            }
            (
                PROFILE_OPENCODE,
                program.path.clone(),
                vec!["auth".into(), "login".into(), prov.to_owned()],
                program.clone(),
                contain,
            )
        }
        PROFILE_GENTLE_SHELL => {
            let prov = match provider_override {
                Some(p) => p,
                None => program
                    .model
                    .split_once('/')
                    .map(|(p, _)| p)
                    .ok_or(("denied", "invalid_model_format"))?,
            };
            if !valid_provider_id(prov) {
                return Err(("denied", "invalid_provider_id"));
            }
            match prov {
                "claude-bridge" => {
                    let bin = resolve_bridge_binary(node, PROFILE_CLAUDE, "claude", home_dir)
                        .ok_or(("denied", "bridge_binary_missing"))?;
                    let prog = node
                        .policy
                        .program(PROFILE_CLAUDE)
                        .unwrap_or_else(|| AgentProgram {
                            path: bin.clone(),
                            home: None,
                            version: None,
                            model: program.model.clone(),
                            session_alias: program.session_alias.clone(),
                        });
                    (
                        PROFILE_CLAUDE,
                        bin,
                        vec!["auth".into(), "login".into()],
                        prog,
                        false,
                    )
                }
                "antigravity" | "antigravity-bridge" => {
                    let bin = resolve_bridge_binary(node, PROFILE_ANTIGRAVITY, "agy", home_dir)
                        .ok_or(("denied", "bridge_binary_missing"))?;
                    let prog = node
                        .policy
                        .program(PROFILE_ANTIGRAVITY)
                        .unwrap_or_else(|| AgentProgram {
                            path: bin.clone(),
                            home: None,
                            version: None,
                            model: program.model.clone(),
                            session_alias: program.session_alias.clone(),
                        });
                    (
                        PROFILE_ANTIGRAVITY,
                        bin,
                        vec!["login".into(), "--no-browser".into()],
                        prog,
                        contain,
                    )
                }
                pi_provider => {
                    let pi_bin = sibling_pi(&program.path)
                        .ok_or(("denied", "pi_binary_missing"))?;
                    (
                        PROFILE_GENTLE_SHELL,
                        pi_bin,
                        vec![
                            "auth".into(),
                            "login".into(),
                            pi_provider.to_owned(),
                            "--no-browser".into(),
                        ],
                        program.clone(),
                        contain,
                    )
                }
            }
        }
        _ => return Err(("denied", "unknown_agent_profile")),
    };

    let mut command = if needs_bwrap {
        let bwrap_args = programs::contained_for_auth(
            target_profile,
            home_dir,
            &node.root,
            runtime,
            target_prog.home.as_deref(),
            true,
        )
        .map_err(|_| ("denied", "containment_unavailable"))?;
        let mut cmd = Command::new(programs::BWRAP);
        cmd.args(bwrap_args).arg(&target_bin);
        cmd
    } else {
        Command::new(&target_bin)
    };
    command
        .args(&target_args)
        .current_dir(home_dir)
        .env_clear();
    for (k, v) in programs::auth_env(target_profile, &target_prog, &home_str, true) {
        command.env(k, v);
    }
    Ok(command)
}

// -----------------------------------------------------------------------------
// State & Output Helpers
// -----------------------------------------------------------------------------

fn load_session(
    root: &Path,
    session_id: &str,
) -> Result<(SessionSpec, SessionRecord), (&'static str, &'static str)> {
    let dir = root.join(session_id);
    if !safe_directory_chain(root, &dir) {
        return Err(("denied", "auth_session_not_found"));
    }
    let spec: SessionSpec =
        read_json(&dir.join("spec.json")).map_err(|_| ("denied", "auth_session_not_found"))?;
    let record: SessionRecord =
        read_json(&dir.join("state.json")).map_err(|_| ("denied", "auth_session_not_found"))?;
    if spec.version != VERSION
        || record.version != VERSION
        || spec.session_id != session_id
        || record.session_id != session_id
        || spec.profile != record.profile
    {
        return Err(("conflict", "auth_session_identity_mismatch"));
    }
    Ok((spec, record))
}

fn list_non_terminal_sessions(root: &Path) -> Result<Vec<String>, (&'static str, &'static str)> {
    let mut active = Vec::new();
    let entries = fs::read_dir(root).map_err(|_| ("error", "auth_state_unavailable"))?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !valid_session_id(name) {
            continue;
        }
        if let Ok((_, record)) = load_session(root, name) {
            if !record.state.is_terminal() {
                active.push(name.to_owned());
            }
        }
    }
    Ok(active)
}

fn reconcile_inactive_locked(
    root: &Path,
    session_id: &str,
) -> Result<SessionRecord, (&'static str, &'static str)> {
    let (_, mut record) = load_session(root, session_id)?;
    if !record.state.is_terminal() {
        let now = now_ms();
        record.state = if now >= record.expires_ms {
            AuthSessionState::TimedOut
        } else {
            AuthSessionState::Failed
        };
        record.wipe_ephemeral();
        record.detail = Some(if record.state == AuthSessionState::TimedOut {
            "Login session timed out".into()
        } else {
            "Auth worker stopped before completing login".into()
        });
        record.updated_ms = now;
        replace_json_atomic(&root.join(session_id), "state.json", &record)
            .map_err(|_| ("error", "auth_state_unavailable"))?;
        let _ = fs::remove_file(socket_path(session_id));
    }
    Ok(record)
}

fn read_output_slice(
    session_dir: &Path,
    after: u64,
) -> Result<(String, u64), (&'static str, &'static str)> {
    let path = session_dir.join("output.log");
    let mut file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(&path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return if after == 0 {
                Ok((String::new(), 0))
            } else {
                Err(("denied", "invalid_auth_offset"))
            };
        }
        Err(_) => return Err(("error", "auth_log_unavailable")),
    };
    let before = file
        .metadata()
        .map_err(|_| ("error", "auth_log_unavailable"))?;
    if !private_regular(&before) {
        return Err(("error", "auth_log_unavailable"));
    }
    if after > before.len() {
        return Err(("denied", "invalid_auth_offset"));
    }
    let want = (before.len() - after).min(MAX_POLL_CHUNK as u64) as usize;
    if want == 0 {
        return Ok((String::new(), after));
    }
    file.seek(SeekFrom::Start(after))
        .map_err(|_| ("error", "auth_log_unavailable"))?;
    let mut bytes = vec![0u8; want];
    file.read_exact(&mut bytes)
        .map_err(|_| ("error", "auth_log_unavailable"))?;
    let after_meta = file
        .metadata()
        .map_err(|_| ("error", "auth_log_unavailable"))?;
    let current = fs::symlink_metadata(&path).map_err(|_| ("error", "auth_log_unavailable"))?;
    if !same_file_state(&before, &after_meta) || !same_file_state(&before, &current) {
        return Err(("error", "auth_log_changed"));
    }
    // Trim up to 3 trailing bytes if chunk split a multi-byte UTF-8 character so `next` stays aligned.
    let valid_len = match std::str::from_utf8(&bytes) {
        Ok(_) => bytes.len(),
        Err(e) if e.error_len().is_none() => e.valid_up_to(),
        Err(_) => bytes.len(),
    };
    let text = String::from_utf8_lossy(&bytes[..valid_len]).into_owned();
    Ok((text, after + valid_len as u64))
}

fn last_log_detail(log_path: &Path) -> Option<String> {
    let bytes = read_private(log_path, 256 * 1024).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let last_lines: Vec<&str> = text
        .lines()
        .rev()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(3)
        .collect();
    if last_lines.is_empty() {
        return None;
    }
    let ordered: Vec<&str> = last_lines.into_iter().rev().collect();
    clean_detail(ordered.join("\n"))
}
