use super::*;
use crate::agent::{AgentPolicy, ProjectPolicy};
use std::{
    collections::{BTreeMap, VecDeque},
    os::unix::fs::PermissionsExt,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
};

const SID_A: &str = "0123456789abcdef0123456789abcdef";
const SID_B: &str = "fedcba9876543210fedcba9876543210";

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "aether-auth-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        Self(dir)
    }

    fn mkdir(&self, rel: &str) -> PathBuf {
        let p = self.0.join(rel);
        fs::create_dir_all(&p).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
        p
    }

    fn script(&self, rel: &str, body: &str) -> PathBuf {
        let p = self.0.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
        p
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn node_with_agents(root: PathBuf, agents: BTreeMap<String, AgentProgram>) -> AgentNode {
    ensure_private_dir(&root).unwrap();
    ensure_private_dir(&root.join("runs")).unwrap();
    ensure_private_dir(&root.join("cancelled")).unwrap();
    ensure_private_dir(&root.join("auth")).unwrap();
    let policy = AgentPolicy {
        version: VERSION,
        machine: "nube-2".into(),
        session_alias: String::new(),
        codex_version: String::new(),
        codex_path: PathBuf::new(),
        codex_home: None,
        model: String::new(),
        agents,
        network: true,
        terminal: false,
        spending: false,
        projects: BTreeMap::from([(
            "a".repeat(64),
            ProjectPolicy {
                source_bare: PathBuf::from("/srv/repo.git"),
                allow_import: false,
            },
        )]),
    };
    AgentNode::fixture(policy, root)
}

fn prog(path: PathBuf, model: &str) -> AgentProgram {
    AgentProgram {
        path,
        home: None,
        version: None,
        model: model.into(),
        session_alias: "work".into(),
    }
}

#[test]
fn five_provider_probes_classify_ready_needs_login_expired_and_redact_secrets() {
    let s = Scratch::new("probes");
    let home_dir = s.mkdir("home");
    let runtime = s.mkdir("runtime");
    let root = s.mkdir("state");

    let codex_bin = s.script(
        "bin/codex",
        r#"
if [ "$1" = "--version" ]; then echo "codex-cli 0.50.0"; exit 0; fi
if [ "$1" = "login" ] && [ "$2" = "status" ]; then
    echo "Logged in using ChatGPT (token=sk-proj-AbCdEf0123456789AbCdEf0123456789)"
    exit 0
fi
exit 1
"#,
    );

    let claude_bin = s.script(
        "bin/claude",
        r#"
if [ "$1" = "--version" ]; then echo "2.1.400 (Claude Code)"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "status" ] && [ "$3" = "--text" ]; then
    echo "unknown option: --text" >&2
    exit 2
fi
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then
    echo "Session expired on 2027-01-01"
    exit 1
fi
exit 1
"#,
    );

    let agy_bin = s.script(
        "bin/agy",
        r#"
if [ "$1" = "--version" ]; then echo "agy 1.9.0"; exit 0; fi
if [ "$1" = "login" ] && [ "$2" = "--status" ]; then
    echo "Authenticated as operator"
    exit 0
fi
if [ "$1" = "usage" ] && [ "$2" = "--json" ]; then
    echo '{"status":"SUCCESS","plan":"ultra"}'
    exit 0
fi
exit 1
"#,
    );

    let opencode_bin = s.script(
        "bin/opencode",
        r#"
if [ "$1" = "--version" ]; then echo "1.2.3"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "list" ]; then
    echo "openai-codex (oauth)"
    echo "anthropic (oauth)"
    exit 0
fi
exit 1
"#,
    );

    let gentle_bin = s.script(
        "bin/gentle-shell",
        r#"
if [ "$1" = "--version" ] && [ "$2" = "--json" ]; then
    echo '{"schema":"gentle-shell.version/v1","gentleShell":"5.5.0","pi":"1.6.0"}'
    exit 0
fi
exit 1
"#,
    );
    let _pi_bin = s.script("bin/pi", "echo pi");

    // Seed Pi auth.json with key only; ensure value is never exposed in detail.
    let pi_agent_dir = s.mkdir("home/.gentle-shell/agent");
    let pi_auth = pi_agent_dir.join("auth.json");
    let secret_val = "sk-proj-NEVERLEAK0123456789ABCDEF";
    fs::write(&pi_auth, format!(r#"{{"deepseek":{{"apiKey":"{secret_val}"}}}}"#)).unwrap();
    fs::set_permissions(&pi_auth, fs::Permissions::from_mode(0o600)).unwrap();

    let node = node_with_agents(
        root,
        BTreeMap::from([
            (PROFILE_CODEX.into(), prog(codex_bin, "gpt-6")),
            (PROFILE_CLAUDE.into(), prog(claude_bin, "opus")),
            (PROFILE_ANTIGRAVITY.into(), prog(agy_bin, "gemini-4-neon-high")),
            (PROFILE_OPENCODE.into(), prog(opencode_bin, "openai/gpt-6")),
            (PROFILE_GENTLE_SHELL.into(), prog(gentle_bin, "deepseek/deepseek-v4")),
        ]),
    );

    // Codex: Ready and secret redacted from detail.
    let codex = probe_one_in(&node, PROFILE_CODEX, &home_dir, &runtime, false);
    assert_eq!(codex.state, AuthState::Ready);
    assert_eq!(codex.reason_code, "logged_in");
    let detail = codex.detail.unwrap();
    assert!(!detail.contains("sk-proj-"), "{detail}");
    assert!(detail.contains("[redacted]"), "{detail}");

    // Claude: falls back from --text to plain auth status and detects Expired.
    let claude = probe_one_in(&node, PROFILE_CLAUDE, &home_dir, &runtime, false);
    assert_eq!(claude.state, AuthState::Expired);
    assert_eq!(claude.reason_code, "session_expired");

    // AGY: both login --status and live usage --json succeed -> verified_live.
    let agy = probe_one_in(&node, PROFILE_ANTIGRAVITY, &home_dir, &runtime, false);
    assert_eq!(agy.state, AuthState::Ready);
    assert_eq!(agy.reason_code, "verified_live");
    assert!(agy.contained);

    // OpenCode: whole-token check must NOT confuse "openai-codex" with configured "openai".
    let opencode = probe_one_in(&node, PROFILE_OPENCODE, &home_dir, &runtime, false);
    assert_eq!(opencode.state, AuthState::NeedsLogin);
    assert_eq!(opencode.reason_code, "provider_not_listed");

    // Gentle Shell Pi-native: top-level key present, never exposes value.
    let gentle = probe_one_in(&node, PROFILE_GENTLE_SHELL, &home_dir, &runtime, false);
    assert_eq!(gentle.state, AuthState::Ready);
    assert_eq!(gentle.reason_code, "provider_key_present_unverified_live");
    assert!(gentle.supports_guided_login);
    assert!(!gentle.detail.unwrap_or_default().contains(secret_val));
}

#[test]
fn agy_live_usage_failure_distinguishes_expired_and_headless_env_blocked() {
    let s = Scratch::new("agy-live-fail");
    let home_dir = s.mkdir("home");
    let runtime = s.mkdir("runtime");
    let root = s.mkdir("state");

    let agy_expired = s.script(
        "bin/agy-expired",
        r#"
if [ "$1" = "--version" ]; then echo "agy 1.9.0"; exit 0; fi
if [ "$1" = "login" ] && [ "$2" = "--status" ]; then echo "Signed in"; exit 0; fi
if [ "$1" = "usage" ] && [ "$2" = "--json" ]; then
    echo '{"status":"ERROR","error":"authentication failed or timed out"}'
    exit 1
fi
exit 1
"#,
    );
    let agy_keyring = s.script(
        "bin/agy-keyring",
        r#"
if [ "$1" = "--version" ]; then echo "agy 1.9.0"; exit 0; fi
if [ "$1" = "login" ] && [ "$2" = "--status" ]; then
    echo "org.freedesktop.secrets: failed to unlock keyring" >&2
    exit 1
fi
exit 1
"#,
    );

    let node = node_with_agents(
        root.clone(),
        BTreeMap::from([(PROFILE_ANTIGRAVITY.into(), prog(agy_expired, "gemini-4-neon-high"))]),
    );
    let st = probe_one_in(&node, PROFILE_ANTIGRAVITY, &home_dir, &runtime, false);
    assert_eq!(st.state, AuthState::Expired);
    assert_eq!(st.reason_code, "live_auth_failed");

    let node2 = node_with_agents(
        root,
        BTreeMap::from([(PROFILE_ANTIGRAVITY.into(), prog(agy_keyring, "gemini-4-neon-high"))]),
    );
    let st2 = probe_one_in(&node2, PROFILE_ANTIGRAVITY, &home_dir, &runtime, false);
    assert_eq!(st2.state, AuthState::HeadlessEnvBlocked);
    assert_eq!(st2.reason_code, "headless_env_blocked");
}

#[test]
fn pty_session_parses_device_auth_and_rejects_untrusted_urls() {
    let s = Scratch::new("pty-device");
    let sock = s.0.join("auth.sock");
    let log_path = s.0.join("output.log");
    let script = s.script(
        "fake-codex",
        r#"
printf 'Ignoring untrusted https://evil.example.com/phish and https://auth.openai.com@evil.com/x\n'
printf 'Open https://auth.openai.com/codex/device in your browser\n'
printf 'Enter this one-time code: WDJB-MJHT\n'
sleep 1
printf 'Success!\n'
exit 0
"#,
    );
    let cmd = Command::new(script);
    let mut updates = Vec::new();
    let outcome = pty_session::run(
        cmd,
        &sock,
        &log_path,
        PROFILE_CODEX,
        Duration::from_secs(5),
        |u| updates.push(u.clone()),
    )
    .unwrap();
    assert_eq!(outcome, pty_session::SessionOutcome::Exited(Some(0)));
    assert!(
        updates.iter().any(|u| {
            u.state == AuthSessionState::AwaitingBrowser
                && u.url.as_deref() == Some("https://auth.openai.com/codex/device")
                && u.user_code.as_deref() == Some("WDJB-MJHT")
        }),
        "updates: {updates:?}"
    );
    assert!(updates
        .iter()
        .all(|u| u.url.as_deref() != Some("https://evil.example.com/phish")));
    assert!(!sock.exists(), "socket must be removed on exit");
}

#[test]
fn pty_session_accepts_code_via_socket_suppresses_echo_and_never_logs_secret() {
    let s = Scratch::new("pty-code");
    let sock = s.0.join("auth.sock");
    let log_path = s.0.join("output.log");
    let secret_code = "4/0AeanS0SuperSecretAuthCode999";
    let script = s.script(
        "fake-agy",
        r#"
printf 'Visit https://accounts.google.com/o/oauth2/v2/auth?client_id=abc&state=xyz\n'
printf 'Paste authorization code: '
IFS= read -r code
if [ "$code" = "4/0AeanS0SuperSecretAuthCode999" ]; then
    printf 'Authenticated successfully\n'
    exit 0
fi
printf 'Wrong code\n'
exit 1
"#,
    );
    let sock_client = sock.clone();
    let log_check = log_path.clone();
    let (ready_tx, ready_rx) = mpsc::channel();
    let server = thread::spawn(move || {
        let mut saw_awaiting_code = false;
        let outcome = pty_session::run(
            Command::new(script),
            &sock,
            &log_path,
            PROFILE_ANTIGRAVITY,
            Duration::from_secs(8),
            |u| {
                if u.state == AuthSessionState::AwaitingCode
                    && u.prompt_kind == Some(AuthPromptKind::Code)
                    && u.url
                        .as_deref()
                        .is_some_and(|url| url.starts_with("https://accounts.google.com/"))
                    && !saw_awaiting_code
                {
                    saw_awaiting_code = true;
                    let _ = ready_tx.send(());
                }
            },
        )
        .unwrap();
        (outcome, saw_awaiting_code)
    });

    ready_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("session should reach AwaitingCode");
    pty_session::send_input(&sock_client, secret_code.as_bytes()).unwrap();

    let (outcome, saw_awaiting_code) = server.join().unwrap();
    assert_eq!(outcome, pty_session::SessionOutcome::Exited(Some(0)));
    assert!(saw_awaiting_code);

    let logged = fs::read_to_string(&log_check).unwrap();
    assert!(
        !logged.contains(secret_code),
        "submitted auth code must never appear in output.log: {logged}"
    );
    assert!(logged.contains("Authenticated successfully"), "{logged}");
}

#[test]
fn extract_user_code_handles_multibyte_unicode_without_panicking() {
    let line = "• Código: WDJB-MJHT — │";
    let recent = VecDeque::from([line.to_owned()]);
    assert_eq!(
        pty_session::extract_user_code(line, &recent).as_deref(),
        Some("WDJB-MJHT")
    );

    let with_url = "│ Abre https://auth.openai.com/codex/device?state=ABCD-1234 — Código: WDJB-MJHT";
    let recent_url = VecDeque::from([with_url.to_owned()]);
    assert_eq!(
        pty_session::extract_user_code(with_url, &recent_url).as_deref(),
        Some("WDJB-MJHT")
    );
}

#[test]
fn pty_session_short_choice_does_not_corrupt_following_oauth_url() {
    let s = Scratch::new("pty-short-choice");
    let sock = s.0.join("auth.sock");
    let log_path = s.0.join("output.log");
    let expected_url = "https://accounts.google.com/o/oauth2/v2/auth?client_id=1112221&state=1a1b";
    let script = s.script(
        "fake-choice",
        r#"
printf 'Select login method:\n'
printf '1) Google OAuth\n'
printf 'Choose option: '
IFS= read -r choice
if [ "$choice" = "1" ]; then
    printf 'Open https://accounts.google.com/o/oauth2/v2/auth?client_id=1112221&state=1a1b\n'
    sleep 1
    exit 0
fi
exit 1
"#,
    );
    let sock_client = sock.clone();
    let (ready_tx, ready_rx) = mpsc::channel();
    let server = thread::spawn(move || {
        let mut notified = false;
        let mut seen_url: Option<String> = None;
        let outcome = pty_session::run(
            Command::new(script),
            &sock,
            &log_path,
            PROFILE_ANTIGRAVITY,
            Duration::from_secs(8),
            |u| {
                if u.state == AuthSessionState::AwaitingCode && !notified {
                    notified = true;
                    let _ = ready_tx.send(());
                }
                if let Some(url) = &u.url {
                    seen_url = Some(url.clone());
                }
            },
        )
        .unwrap();
        (outcome, seen_url)
    });

    ready_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("choice prompt should reach AwaitingCode");
    pty_session::send_input(&sock_client, b"1").unwrap();

    let (outcome, seen_url) = server.join().unwrap();
    assert_eq!(outcome, pty_session::SessionOutcome::Exited(Some(0)));
    assert_eq!(seen_url.as_deref(), Some(expected_url));
}

#[test]
fn pty_session_suppresses_char_by_char_ansi_wrapped_secret_echo() {
    let s = Scratch::new("pty-ansi-echo");
    let sock = s.0.join("auth.sock");
    let log_path = s.0.join("output.log");
    let secret_code = "4/0AeanS0AnsiEchoSecret777";
    let script = s.script(
        "fake-raw-echo",
        r#"
stty -echo
printf 'Paste authorization code: '
IFS= read -r code
i=1
len=${#code}
while [ "$i" -le "$len" ]; do
    ch=$(printf '%s' "$code" | cut -c "$i")
    printf '\033[36m%s\033[0m' "$ch"
    i=$((i + 1))
done
printf '\nAuthenticated ok\n'
exit 0
"#,
    );
    let sock_client = sock.clone();
    let log_check = log_path.clone();
    let (ready_tx, ready_rx) = mpsc::channel();
    let server = thread::spawn(move || {
        let mut notified = false;
        let outcome = pty_session::run(
            Command::new(script),
            &sock,
            &log_path,
            PROFILE_ANTIGRAVITY,
            Duration::from_secs(8),
            |u| {
                if u.state == AuthSessionState::AwaitingCode && !notified {
                    notified = true;
                    let _ = ready_tx.send(());
                }
            },
        )
        .unwrap();
        outcome
    });

    ready_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("raw-echo prompt should reach AwaitingCode");
    pty_session::send_input(&sock_client, secret_code.as_bytes()).unwrap();

    let outcome = server.join().unwrap();
    assert_eq!(outcome, pty_session::SessionOutcome::Exited(Some(0)));

    let logged = fs::read_to_string(&log_check).unwrap();
    assert!(
        !logged.contains(secret_code) && !logged.contains("AnsiEchoSecret777"),
        "char-by-char ANSI-wrapped secret echo leaked into output.log: {logged}"
    );
    assert!(logged.contains("Authenticated ok"), "{logged}");
}

#[test]
fn auth_session_enforces_single_concurrency_idempotent_replay_reconcile_and_cancel() {
    let s = Scratch::new("lifecycle");
    let root = s.mkdir("state");
    let bin = s.script("bin/codex", "echo codex 1.0");
    let node = node_with_agents(
        root.clone(),
        BTreeMap::from([(PROFILE_CODEX.into(), prog(bin, "gpt-6"))]),
    );

    // 1. Start session A.
    let first = start_with_runner(
        &node,
        PROFILE_CODEX,
        SID_A,
        None,
        Some(180),
        || true,
        |_| Ok(UnitState::Inactive),
        |unit_name, secs, sid| {
            assert_eq!(unit_name, unit(SID_A));
            assert_eq!(secs, 210);
            assert_eq!(sid, SID_A);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(first.state, AuthSessionState::Starting);

    // 2. Idempotent replay of session A returns existing poll response without relaunching.
    let replay = start_with_runner(
        &node,
        PROFILE_CODEX,
        SID_A,
        None,
        Some(180),
        || true,
        |_| Ok(UnitState::Active),
        |_, _, _| panic!("replay must not launch a second unit"),
    )
    .unwrap();
    assert_eq!(replay.session_id, SID_A);
    assert_eq!(replay.state, AuthSessionState::Starting);

    // 3. Concurrent session B is refused while session A is active.
    let busy = start_with_runner(
        &node,
        PROFILE_CODEX,
        SID_B,
        None,
        Some(180),
        || true,
        |_| Ok(UnitState::Active),
        |_, _, _| panic!("busy session must not launch"),
    );
    assert_eq!(busy, Err(("refused", "auth_session_busy")));

    // 4. Empty input rejected unless prompt_kind == Some(Enter).
    let sock = s.0.join("dummy.sock");
    let mut empty = pty_session::ZeroBuf::from_vec(Vec::new());
    assert_eq!(
        send_input_to_socket(&node, SID_A, &mut empty, &sock),
        Err(("denied", "invalid_auth_input"))
    );

    // 5. Seed URL/user_code, then cancel: wipes ephemeral URL/code, removes socket, idempotent.
    let auth_dir = root.join("auth");
    let mut rec = load_session(&auth_dir, SID_A).unwrap().1;
    rec.state = AuthSessionState::AwaitingBrowser;
    rec.url = Some("https://auth.openai.com/codex/device".into());
    rec.user_code = Some("WDJB-MJHT".into());
    replace_json_atomic(&auth_dir.join(SID_A), "state.json", &rec).unwrap();
    fs::write(&sock, b"").unwrap();

    let mut stopped = false;
    let cancelled = cancel_with_stopper(&node, SID_A, &sock, |_| {
        stopped = true;
        true
    })
    .unwrap();
    assert!(stopped);
    assert_eq!(cancelled["state"], "cancelled");
    assert!(!sock.exists());

    let after_cancel = poll_with_probe(&node, SID_A, 0, |_| Ok(UnitState::Inactive)).unwrap();
    assert_eq!(after_cancel.state, AuthSessionState::Cancelled);
    assert!(after_cancel.url.is_none());
    assert!(after_cancel.user_code.is_none());

    // Idempotent second cancel does not invoke stopper again.
    let again = cancel_with_stopper(&node, SID_A, &sock, |_| panic!("already terminal")).unwrap();
    assert_eq!(again["state"], "cancelled");

    // 6. Now session B starts cleanly, and poll reconciles unexpected unit death to Failed.
    let second = start_with_runner(
        &node,
        PROFILE_CODEX,
        SID_B,
        None,
        Some(120),
        || true,
        |_| Ok(UnitState::Inactive),
        |_, _, _| Ok(()),
    )
    .unwrap();
    assert_eq!(second.session_id, SID_B);

    let reconciled = poll_with_probe(&node, SID_B, 0, |_| Ok(UnitState::Inactive)).unwrap();
    assert_eq!(reconciled.state, AuthSessionState::Failed);
    assert!(reconciled.url.is_none());
}
