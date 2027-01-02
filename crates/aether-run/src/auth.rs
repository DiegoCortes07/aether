//! Shared, provider-neutral authentication status and guided login wire contract.
//!
//! Pure cross-platform Rust: no OS-specific syscalls, no secret storage, no process execution.

use crate::agent::{
    PROFILE_ANTIGRAVITY, PROFILE_CLAUDE, PROFILE_CODEX, PROFILE_GENTLE_SHELL, PROFILE_OPENCODE,
};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

/// Node advertises this capability when it supports `agent_auth_status`.
pub const AUTH_STATUS_CAPABILITY: &str = "agent_auth_status";
/// Node advertises this capability when it supports `agent_auth_start`, `agent_auth_poll`,
/// `agent_auth_input`, and `agent_auth_cancel`.
pub const AUTH_LOGIN_CAPABILITY: &str = "agent_auth_login";
/// Node advertises this capability when failed `agent_answer` responses include additive
/// redacted `stderr`, `stderr_cut`, `signal`, and `error_kind` diagnostics.
pub const ANSWER_DIAGNOSTICS_CAPABILITY: &str = "agent_answer_diagnostics";

pub const DEFAULT_AUTH_TTL_SECS: u64 = 300;
pub const MIN_AUTH_TTL_SECS: u64 = 60;
pub const MAX_AUTH_TTL_SECS: u64 = 600;
pub const MAX_AUTH_INPUT_BYTES: usize = 2048;
pub const MAX_AUTH_URL_BYTES: usize = 2048;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthState {
    Ready,
    NeedsLogin,
    Expired,
    Unconfigured,
    MissingBinary,
    VersionMismatch,
    HeadlessEnvBlocked,
    ProbeTimeout,
    Error,
    Unknown,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthSessionState {
    Starting,
    AwaitingBrowser,
    AwaitingCode,
    Completing,
    Succeeded,
    Failed,
    Cancelled,
    TimedOut,
}

impl AuthSessionState {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Succeeded | Self::Failed | Self::Cancelled | Self::TimedOut
        )
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthPromptKind {
    Code,
    CallbackUrl,
    Choice,
    Enter,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AuthProviderStatus {
    pub profile: String,
    pub configured: bool,
    pub installed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_alias: Option<String>,
    pub contained: bool,
    pub state: AuthState,
    pub reason_code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub supports_guided_login: bool,
    pub checked_at_ms: u64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AuthStatusResponse {
    pub machine: String,
    pub checked_at_ms: u64,
    pub providers: Vec<AuthProviderStatus>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AuthPollResponse {
    pub session_id: String,
    pub profile: String,
    pub state: AuthSessionState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_kind: Option<AuthPromptKind>,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub next: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification: Option<AuthProviderStatus>,
}

/// 32 lowercase hexadecimal characters.
pub fn valid_session_id(id: &str) -> bool {
    crate::is_lower_hex(id, 32)
}

/// 1..=64 ASCII `[a-z0-9._-]`, starting with `[a-z0-9]`, without `..`.
pub fn valid_provider_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && !id.contains("..")
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
}

const CODEX_AUTH_HOSTS: &[&str] = &["auth.openai.com", "chatgpt.com", "platform.openai.com"];
const CLAUDE_AUTH_HOSTS: &[&str] = &["claude.ai", "console.anthropic.com", "platform.claude.com"];
const AGY_AUTH_HOSTS: &[&str] = &[
    "accounts.google.com",
    "antigravity.google",
    "oauth2.googleapis.com",
];
const GENTLE_SHELL_AUTH_HOSTS: &[&str] = &[
    "auth.openai.com",
    "chatgpt.com",
    "platform.openai.com",
    "claude.ai",
    "console.anthropic.com",
    "platform.claude.com",
    "accounts.google.com",
    "antigravity.google",
    "oauth2.googleapis.com",
    "openrouter.ai",
    "github.com",
    "api.deepseek.com",
    "platform.deepseek.com",
    "opencode.ai",
];
const OPENCODE_AUTH_HOSTS: &[&str] = &[
    "auth.openai.com",
    "chatgpt.com",
    "platform.openai.com",
    "claude.ai",
    "console.anthropic.com",
    "platform.claude.com",
    "accounts.google.com",
    "antigravity.google",
    "oauth2.googleapis.com",
    "opencode.ai",
    "auth.opencode.ai",
    "openrouter.ai",
    "github.com",
    "api.github.com",
];

fn allowed_hosts(profile: &str) -> Option<&'static [&'static str]> {
    match profile {
        PROFILE_CODEX => Some(CODEX_AUTH_HOSTS),
        PROFILE_CLAUDE => Some(CLAUDE_AUTH_HOSTS),
        PROFILE_ANTIGRAVITY => Some(AGY_AUTH_HOSTS),
        PROFILE_GENTLE_SHELL => Some(GENTLE_SHELL_AUTH_HOSTS),
        PROFILE_OPENCODE => Some(OPENCODE_AUTH_HOSTS),
        _ => None,
    }
}

fn valid_hostname(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 || host.starts_with('.') || host.ends_with('.') || host.contains("..") {
        return false;
    }
    if host.parse::<IpAddr>().is_ok() {
        return false;
    }
    if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") {
        return false;
    }
    let mut all_numeric = true;
    for label in host.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return false;
        }
        if !label.bytes().all(|b| b.is_ascii_digit()) {
            all_numeric = false;
        }
    }
    !all_numeric
}

/// Strict `https://` allowlisted-host validation for outbound OAuth/device sign-in URLs.
/// Rejects userinfo, explicit ports, IP literals, localhost, backslashes, non-ASCII/bidi/control
/// characters, and any host outside the profile's allowlist.
pub fn valid_auth_url(profile: &str, url: &str) -> bool {
    let Some(hosts) = allowed_hosts(profile) else {
        return false;
    };
    if url.is_empty() || url.len() > MAX_AUTH_URL_BYTES {
        return false;
    }
    if !url.bytes().all(|b| (0x21..=0x7e).contains(&b)) || url.contains('\\') {
        return false;
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty()
        || authority.contains('@')
        || authority.contains(':')
        || authority.contains('[')
        || authority.contains(']')
    {
        return false;
    }
    let host = authority.to_ascii_lowercase();
    if !valid_hostname(&host) {
        return false;
    }
    hosts.iter().any(|domain| {
        host == *domain
            || (host.len() > domain.len()
                && host.ends_with(domain)
                && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
    })
}

/// Shared 5-provider authentication failure classifier for closing provider errors and CLI stderr.
/// Deliberately excludes quota/rate-limit (429), ordinary 5xx server failures, and CLI argument errors.
pub fn classify_auth_error(primary: &str, stderr: Option<&str>) -> bool {
    matches_auth_text(primary) || stderr.is_some_and(matches_auth_text)
}

fn matches_auth_text(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase().replace('\u{2019}', "'");

    const PHRASES: &[&str] = &[
        "authentication failed or timed out",
        "authentication failed",
        "authentication_failed",
        "authentication required",
        "authentication error",
        "authentication_error",
        "auth failed",
        "auth_failed",
        "not logged in",
        "not signed in",
        "not authenticated",
        "please log in",
        "please login",
        "please sign in",
        "must log in",
        "must sign in",
        "login required",
        "sign in required",
        "sign-in required",
        "re-authenticate",
        "reauthenticate",
        "run /login",
        "claude auth login",
        "codex login",
        "agy login",
        "opencode auth login",
        "pi auth login",
        "session expired",
        "session has expired",
        "token expired",
        "token has expired",
        "token_expired",
        "expired token",
        "invalid_grant",
        "invalid_token",
        "invalid token",
        "failed to refresh token",
        "failed to obtain token",
        "oauth token",
        "oauth error",
        "oauth failed",
        "invalid credentials",
        "missing credentials",
        "no credentials",
        "credentials expired",
        "credential expired",
        "unauthenticated",
        "unauthorized",
        "invalid api key",
        "invalid_api_key",
        "provider.auth",
        "provider.go-access",
        "org.freedesktop.secrets",
        "cannot autolaunch d-bus",
        "failed to unlock keyring",
        "no keyring",
        "secret service unavailable",
    ];
    if PHRASES.iter().any(|needle| lower.contains(needle)) {
        return true;
    }

    const HTTP_STATUS_CUES: &[&str] = &[
        "api error: 401",
        "api error: 403",
        "http 401",
        "http 403",
        "http/1.1 401",
        "http/2 401",
        "http/1.1 403",
        "http/2 403",
        "status 401",
        "status: 401",
        "status code 401",
        "status_code: 401",
        "statuscode: 401",
        "status\":401",
        "status\": 401",
        "code\":401",
        "code\": 401",
        "error 401",
        "error: 401",
        "401 unauthorized",
        "status 403",
        "status: 403",
        "status code 403",
        "status_code: 403",
        "statuscode: 403",
        "status\":403",
        "status\": 403",
        "code\":403",
        "code\": 403",
        "403 forbidden",
    ];
    if HTTP_STATUS_CUES.iter().any(|needle| lower.contains(needle)) {
        return true;
    }

    lower
        .lines()
        .map(str::trim)
        .any(|line| matches!(line, "401" | "403"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_id_and_provider_id_validation_are_strict() {
        assert!(valid_session_id("0123456789abcdef0123456789abcdef"));
        assert!(!valid_session_id("0123456789ABCDEF0123456789abcdef"));
        assert!(!valid_session_id("0123456789abcdef"));
        assert!(!valid_session_id("0123456789abcdef0123456789abcdeg"));

        for ok in ["openai", "opencode-go", "claude_bridge", "a1.b-2"] {
            assert!(valid_provider_id(ok), "{ok}");
        }
        for bad in ["", "-bad", ".bad", "Upper", "a..b", "a/b", "a b", &"a".repeat(65)] {
            assert!(!valid_provider_id(bad), "{bad}");
        }
    }

    #[test]
    fn auth_url_allowlist_enforces_https_hosts_and_blocks_bypass_shapes() {
        assert!(valid_auth_url(
            PROFILE_CODEX,
            "https://auth.openai.com/codex/device"
        ));
        assert!(valid_auth_url(
            PROFILE_CODEX,
            "https://chatgpt.com/device?code=ABCD-1234"
        ));
        assert!(valid_auth_url(
            PROFILE_CLAUDE,
            "https://claude.ai/oauth/authorize?client_id=abc&state=xyz"
        ));
        assert!(valid_auth_url(
            PROFILE_ANTIGRAVITY,
            "https://accounts.google.com/o/oauth2/v2/auth?client_id=123&code_challenge=abc"
        ));
        assert!(valid_auth_url(
            PROFILE_ANTIGRAVITY,
            "https://sub.antigravity.google/login"
        ));
        assert!(valid_auth_url(
            PROFILE_OPENCODE,
            "https://auth.opencode.ai/login"
        ));
        assert!(valid_auth_url(
            PROFILE_GENTLE_SHELL,
            "https://openrouter.ai/auth"
        ));

        for (profile, bad) in [
            (PROFILE_CODEX, "http://auth.openai.com/device"),
            (PROFILE_CODEX, "https://evilchatgpt.com/device"),
            (PROFILE_CODEX, "https://auth.openai.com@evil.com/device"),
            (PROFILE_CODEX, "https://auth.openai.com:443/device"),
            (PROFILE_ANTIGRAVITY, "https://127.0.0.1/callback"),
            (PROFILE_ANTIGRAVITY, "https://localhost/callback"),
            (PROFILE_ANTIGRAVITY, "https://claude.ai/oauth"),
            (PROFILE_CLAUDE, "https://accounts.google.com/o/oauth2"),
            (PROFILE_CLAUDE, "https://claude.ai/oauth\nnext"),
            (PROFILE_CLAUDE, "https://claude.ai/oauth\u{202e}evil"),
            (PROFILE_OPENCODE, "https://evil.example.com/auth"),
            ("unknown", "https://auth.openai.com/device"),
        ] {
            assert!(!valid_auth_url(profile, bad), "{profile}: {bad}");
        }
        let too_long = format!("https://claude.ai/{}", "a".repeat(MAX_AUTH_URL_BYTES));
        assert!(!valid_auth_url(PROFILE_CLAUDE, &too_long));
    }

    #[test]
    fn auth_error_classifier_covers_all_five_providers_without_false_positives() {
        for positive in [
            "authentication failed or timed out",
            "API Error: authentication failed or timed out while connecting",
            "API Error: 401",
            "Error: 401 Unauthorized",
            "HTTP 403 Forbidden",
            "Not logged in. Please run `codex login`.",
            "Session expired, run /login to sign in again.",
            "OAuth error: invalid_grant (token has expired)",
            "provider.auth: missing credentials",
            "org.freedesktop.secrets: failed to unlock keyring",
            "Please run claude auth login",
            "Failed to refresh token for antigravity",
        ] {
            assert!(classify_auth_error(positive, None), "{positive}");
            assert!(classify_auth_error("process exited with status 1", Some(positive)), "stderr: {positive}");
        }

        for negative in [
            "",
            "Usage limit reached",
            "RESOURCE_EXHAUSTED",
            "429 Too Many Requests",
            "API Error: 500 internal server error",
            "Error: unexpected argument '--json'",
            "provider rejected the request\ndetails",
            "cargo test failed at line 401",
            "connection reset by peer",
        ] {
            assert!(!classify_auth_error(negative, None), "{negative}");
        }
    }

    #[test]
    fn wire_types_roundtrip_and_reject_unknown_fields() {
        assert!(!AuthSessionState::Starting.is_terminal());
        assert!(!AuthSessionState::AwaitingBrowser.is_terminal());
        assert!(!AuthSessionState::AwaitingCode.is_terminal());
        assert!(!AuthSessionState::Completing.is_terminal());
        assert!(AuthSessionState::Succeeded.is_terminal());
        assert!(AuthSessionState::Failed.is_terminal());
        assert!(AuthSessionState::Cancelled.is_terminal());
        assert!(AuthSessionState::TimedOut.is_terminal());

        let provider = AuthProviderStatus {
            profile: PROFILE_ANTIGRAVITY.into(),
            configured: true,
            installed: true,
            version: Some("agy 1.0.0".into()),
            model: Some("gemini-4-neon-high".into()),
            session_alias: Some("work".into()),
            contained: true,
            state: AuthState::Ready,
            reason_code: "verified_live".into(),
            detail: None,
            supports_guided_login: true,
            checked_at_ms: 12345,
        };
        let status = AuthStatusResponse {
            machine: "nube-2".into(),
            checked_at_ms: 12345,
            providers: vec![provider.clone()],
        };
        let encoded = serde_json::to_value(&status).unwrap();
        assert!(encoded["providers"][0].get("detail").is_none());
        assert_eq!(
            serde_json::from_value::<AuthStatusResponse>(encoded.clone()).unwrap(),
            status
        );
        let mut with_extra = encoded;
        with_extra["extra"] = serde_json::json!(true);
        assert!(serde_json::from_value::<AuthStatusResponse>(with_extra).is_err());

        let poll = AuthPollResponse {
            session_id: "0123456789abcdef0123456789abcdef".into(),
            profile: PROFILE_CLAUDE.into(),
            state: AuthSessionState::AwaitingCode,
            url: Some("https://claude.ai/oauth".into()),
            user_code: None,
            prompt: Some("Paste code:".into()),
            prompt_kind: Some(AuthPromptKind::Code),
            output: "Open URL".into(),
            next: 8,
            exit_code: None,
            detail: None,
            verification: Some(provider),
        };
        let poll_val = serde_json::to_value(&poll).unwrap();
        assert!(poll_val.get("user_code").is_none());
        assert!(poll_val.get("exit_code").is_none());
        assert_eq!(
            serde_json::from_value::<AuthPollResponse>(poll_val.clone()).unwrap(),
            poll
        );
        let mut bad_poll = poll_val;
        bad_poll["raw_secret"] = serde_json::json!("nope");
        assert!(serde_json::from_value::<AuthPollResponse>(bad_poll).is_err());
    }
}
