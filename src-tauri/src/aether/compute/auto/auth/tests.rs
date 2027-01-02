use super::*;
use super::super::tests::{lab, VM};
use crate::aether::compute::{machines::Role, vm::gcloud::inventory::Rented};
use aether_run::agent::{PROFILE_ANTIGRAVITY, PROFILE_CLAUDE, PROFILE_CODEX};

fn sample_provider(profile: &str, state: AuthState, reason: &str, detail: Option<&str>) -> AuthProviderStatus {
    AuthProviderStatus {
        profile: profile.into(),
        configured: state != AuthState::Unconfigured,
        installed: state != AuthState::MissingBinary && state != AuthState::Unconfigured,
        version: (state != AuthState::Unconfigured).then(|| format!("{profile} 1.0.0")),
        model: (state != AuthState::Unconfigured).then(|| "default-model".into()),
        session_alias: Some("vm".into()),
        contained: matches!(profile, PROFILE_ANTIGRAVITY | PROFILE_GENTLE_SHELL | PROFILE_OPENCODE),
        state,
        reason_code: reason.into(),
        detail: detail.map(str::to_owned),
        supports_guided_login: !matches!(state, AuthState::Unconfigured | AuthState::MissingBinary),
        checked_at_ms: 1_000,
    }
}

fn enable_auth_caps(cloud: &super::super::tests::Cloud) {
    let mut caps = cloud.caps.borrow_mut();
    caps.push(AUTH_STATUS_CAPABILITY);
    caps.push(AUTH_LOGIN_CAPABILITY);
}

#[test]
fn auth_secret_redacts_debug_and_wipes_bytes() {
    let mut secret = AuthSecret::from_str_trimmed("  4/0AfJohXm1234567890_secret  ");
    assert!(!secret.is_empty());
    assert_eq!(secret.as_str(), "4/0AfJohXm1234567890_secret");
    assert_eq!(format!("{secret:?}"), "AuthSecret([redacted])");
    secret.wipe();
    assert!(secret.is_empty());
    assert_eq!(secret.as_str(), "");

    let owned = AuthSecret::new("code#state".into());
    assert_eq!(owned.as_str(), "code#state");
    drop(owned);
}

#[test]
fn active_auth_sessions_tracks_lifecycle_and_awaiting_input() {
    let sessions = ActiveAuthSessions::default();
    let conv = Some("chat-1".to_owned());
    let sid = "0123456789abcdef0123456789abcdef".to_owned();

    assert!(sessions.get(&conv).is_none());
    assert!(sessions.awaiting_input(&conv).is_none());

    sessions.register(
        conv.clone(),
        ActiveAuthSnapshot {
            machine: "nube".into(),
            profile: PROFILE_ANTIGRAVITY,
            session_id: sid.clone(),
            state: AuthSessionState::Starting,
            prompt_kind: None,
            prompt: None,
        },
    );
    assert!(sessions.get(&conv).is_some());
    assert!(sessions.awaiting_input(&conv).is_none());

    // Mismatched session id must not clobber the active session.
    sessions.update(
        &conv,
        "ffffffffffffffffffffffffffffffff",
        AuthSessionState::AwaitingCode,
        Some(AuthPromptKind::Code),
        Some("wrong".into()),
    );
    assert_eq!(sessions.get(&conv).unwrap().state, AuthSessionState::Starting);

    sessions.update(
        &conv,
        &sid,
        AuthSessionState::AwaitingCode,
        Some(AuthPromptKind::Code),
        Some("Paste code:".into()),
    );
    let waiting = sessions.awaiting_input(&conv).unwrap();
    assert_eq!(waiting.prompt_kind, Some(AuthPromptKind::Code));
    assert_eq!(waiting.prompt.as_deref(), Some("Paste code:"));

    // Clear with non-matching session id keeps entry; matching id removes it.
    assert!(sessions.clear(&conv, Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")).is_none());
    assert!(sessions.clear(&conv, Some(&sid)).is_some());
    assert!(sessions.get(&conv).is_none());

    sessions.register(
        conv.clone(),
        ActiveAuthSnapshot {
            machine: "nube".into(),
            profile: PROFILE_CLAUDE,
            session_id: sid,
            state: AuthSessionState::AwaitingCode,
            prompt_kind: Some(AuthPromptKind::Code),
            prompt: None,
        },
    );
    assert!(sessions.forget(&conv).is_some());
    assert!(sessions.get(&conv).is_none());
}

#[test]
fn chat_intercept_distinguishes_codes_callbacks_choices_cancels_and_questions() {
    for cancel in ["cancelar", "CANCEL", "Salir", "abortar", "cancelar login"] {
        assert_eq!(
            classify_chat_intercept(cancel, Some(AuthPromptKind::Code)),
            InterceptKind::Cancel,
            "{cancel}"
        );
    }

    for code in [
        "4/0AfJohXm1234567890_abc-XYZ",
        "abc123def456#state789xyz",
        "http://localhost:8085/oauth2callback?state=abc&code=4/0Axyz",
        "https://console.anthropic.com/oauth/code/callback?code=xyz#state",
        "WDJB-MJHT",
        "123456",
        "AbCdEfGh1234",
    ] {
        assert_eq!(
            classify_chat_intercept(code, Some(AuthPromptKind::Code)),
            InterceptKind::Code,
            "{code}"
        );
    }

    assert_eq!(classify_chat_intercept("2", Some(AuthPromptKind::Choice)), InterceptKind::Code);
    assert_eq!(classify_chat_intercept("", Some(AuthPromptKind::Enter)), InterceptKind::Code);
    assert_eq!(classify_chat_intercept("continuar", Some(AuthPromptKind::Enter)), InterceptKind::Code);
    assert_eq!(classify_chat_intercept("", Some(AuthPromptKind::Code)), InterceptKind::PassThrough);

    for passthrough in [
        "/codigo",
        "/nube",
        "hola",
        "ayuda",
        "espera",
        "¿dónde encuentro el código?",
        "me dio error 403 al abrir el enlace",
        "primera línea\nsegunda línea",
    ] {
        assert_eq!(
            classify_chat_intercept(passthrough, Some(AuthPromptKind::Code)),
            InterceptKind::PassThrough,
            "{passthrough}"
        );
    }
}

#[test]
fn check_providers_reports_all_five_caches_in_sqlite_and_formats_guidance() {
    let (cloud, mut db) = lab(VM);
    enable_auth_caps(&cloud);
    *cloud.auth_providers.borrow_mut() = vec![
        sample_provider(PROFILE_CODEX, AuthState::Ready, "logged_in", None),
        sample_provider(PROFILE_CLAUDE, AuthState::Ready, "logged_in", None),
        sample_provider(
            PROFILE_ANTIGRAVITY,
            AuthState::Expired,
            "token_expired",
            Some("token expired: ya29.a0AfH6SMC_1234567890abcdef123456"),
        ),
        sample_provider(
            PROFILE_GENTLE_SHELL,
            AuthState::Ready,
            "provider_key_present_unverified_live",
            None,
        ),
        sample_provider(PROFILE_OPENCODE, AuthState::Unconfigured, "not_in_policy", None),
    ];

    let reports = cloud
        .with(|io| check_providers(&mut db, None, None, io))
        .unwrap();
    assert_eq!(reports.len(), 1);
    let r = &reports[0];
    assert!(r.reachable && r.supported && r.error.is_none());
    assert_eq!(r.providers.len(), 5);
    assert!(
        !r.providers[2].detail.as_deref().unwrap().contains("ya29.a0AfH6SMC"),
        "stored detail must redact Google OAuth tokens: {:?}",
        r.providers[2].detail
    );

    let text = format_status_report(&reports);
    for needle in [
        "VM «nube»",
        "Codex: listo",
        "Claude: listo",
        "Antigravity: sesión caducada",
        "clave presente (sin verificación en vivo)",
        "OpenCode: no configurado en la política",
        "auth_login",
    ] {
        assert!(text.contains(needle), "missing {needle} in:\n{text}");
    }
    assert!(!text.contains("ya29.a0AfH6SMC"));

    // Cached summary and launch warning work from SQLite alone (no SSH).
    let summary = cached_summary_line(&db, "nube").unwrap();
    assert!(summary.contains("Antigravity caducada") && summary.contains("Codex listo"), "{summary}");
    let warn = cached_profile_warning(&db, "antigravity").unwrap();
    assert!(warn.contains("Antigravity") && warn.contains("nube") && warn.contains("auth_login"), "{warn}");
    assert!(cached_profile_warning(&db, "codex").is_none());
}

#[test]
fn check_providers_handles_legacy_node_unreachable_vm_readonly_store_and_gce_name() {
    // 1. Legacy node missing AUTH_STATUS_CAPABILITY: never sends agent_auth_status.
    let (cloud, mut db) = lab(VM);
    let reports = cloud.with(|io| check_providers(&mut db, None, None, io)).unwrap();
    assert_eq!(reports.len(), 1);
    assert!(reports[0].reachable && !reports[0].supported);
    let msg = format_status_report(&reports);
    assert!(msg.contains("cloud_machine(action=\"prepare\""), "{msg}");
    assert!(!cloud.seen.borrow().iter().any(|s| s.starts_with("agent_auth_status")));

    // 2. Unreachable VM: clear offline guidance.
    cloud.silent.borrow_mut().push("nube.invalid");
    let offline = cloud.with(|io| check_providers(&mut db, None, None, io)).unwrap();
    assert!(!offline[0].reachable);
    let offline_text = format_status_report(&offline);
    assert!(offline_text.contains("no responde") && offline_text.contains("prepare"), "{offline_text}");
    cloud.silent.take();

    // 3. Read-only store + GCE VM name match ("aether-lab" -> "nube-2").
    let (cloud2, mut db2) = lab(&[("nube-2", "nube2.invalid", Role::Agent, &[("agy", "gemini")])]);
    enable_auth_caps(&cloud2);
    *cloud2.auth_providers.borrow_mut() = vec![sample_provider(
        PROFILE_ANTIGRAVITY,
        AuthState::NeedsLogin,
        "not_logged_in",
        None,
    )];
    let rented = Rented {
        project: "demo".into(),
        zone: "us-central1-a".into(),
        name: "aether-lab".into(),
        status: "RUNNING".into(),
        machine_type: "e2-standard-4".into(),
        cpus: Some(4),
        memory_mib: Some(16_384),
        disk_gb: Some(100),
        started_ms: Some(500),
        stopped_ms: None,
        ip: None,
    };
    db2.conn
        .execute(
            "INSERT INTO compute_machine_vitals(machine_id,rented_json) VALUES(?1,?2)",
            rusqlite::params!["nube-2", serde_json::to_string(&rented).unwrap()],
        )
        .unwrap();
    db2.read_only = true;

    let reports = cloud2
        .with(|io| check_providers(&mut db2, Some("aether-lab"), Some("antigravity"), io))
        .unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].machine, "nube-2");
    assert!(reports[0].reachable && reports[0].supported);
    assert_eq!(reports[0].providers[0].profile, PROFILE_ANTIGRAVITY);
    assert_eq!(*cloud2.seen.borrow(), ["hello nube-2", "agent_auth_status nube-2"]);
}

#[test]
fn prepare_login_validates_caps_ambiguity_and_opencode_spending_warning() {
    let (cloud, mut db) = lab(VM);
    // Legacy node refuses guided login cleanly without sending agent_auth_start.
    let err = cloud
        .with(|io| prepare_login(&mut db, None, "antigravity", None, io))
        .unwrap_err();
    assert!(err.contains("prepare"), "{err}");

    enable_auth_caps(&cloud);
    let plan = cloud
        .with(|io| prepare_login(&mut db, Some("nube"), "opencode", None, io))
        .unwrap();
    assert_eq!(plan.machine, "nube");
    assert_eq!(plan.profile, PROFILE_OPENCODE);
    assert_eq!(plan.provider.as_deref(), Some("openai"));
    assert!(plan.spending_warning);
    assert!(valid_session_id(&plan.session_id));
    assert_eq!(plan.target_lock(), "nube-auth:nube");
    assert!(plan.details().contains("OAuth"));
    assert!(plan.parts().iter().any(|p| p.label == "Política de gasto"));
    assert!(plan.consequences().iter().any(|c| c.contains("sin gasto directo")));

    // Invalid provider id is rejected before SSH.
    cloud.seen.take();
    assert!(cloud
        .with(|io| prepare_login(&mut db, Some("nube"), "opencode", Some("../bad"), io))
        .is_err());
    assert!(cloud.seen.borrow().is_empty());

    // Ambiguous multiple active accounts require explicit machine filter.
    let (multi, mut mdb) = lab(&[
        ("nube-1", "a.invalid", Role::Agent, &[("agy", "gemini")]),
        ("nube-2", "b.invalid", Role::Agent, &[("agy", "gemini")]),
    ]);
    enable_auth_caps(&multi);
    let err = multi
        .with(|io| prepare_login(&mut mdb, None, "agy", None, io))
        .unwrap_err();
    assert!(err.contains("nube-1") && err.contains("nube-2"), "{err}");
}

#[test]
fn start_poll_input_cancel_enforce_url_allowlist_persist_verification_and_strip_history_queries() {
    let (cloud, mut db) = lab(VM);
    enable_auth_caps(&cloud);
    let plan = cloud
        .with(|io| prepare_login(&mut db, Some("nube"), "agy", None, io))
        .unwrap();

    // 1. Start returns a valid Google OAuth URL -> preserved on screen, stripped in safe history.
    let oauth_url = "https://accounts.google.com/o/oauth2/v2/auth?client_id=123&state=secret_state&code_challenge=xyz";
    cloud.auth_polls.borrow_mut().push_back(AuthPollResponse {
        session_id: plan.session_id.clone(),
        profile: PROFILE_ANTIGRAVITY.into(),
        state: AuthSessionState::AwaitingCode,
        url: Some(oauth_url.into()),
        user_code: Some("WDJB-MJHT".into()),
        prompt: Some("Paste the authorization code:".into()),
        prompt_kind: Some(AuthPromptKind::Code),
        output: "Opening auth...".into(),
        next: 15,
        exit_code: None,
        detail: None,
        verification: None,
    });
    let started = cloud.with(|io| start_session(&db, &plan, io)).unwrap();
    assert_eq!(started.url.as_deref(), Some(oauth_url));
    let (screen, history) = format_poll_guidance("nube", &started).unwrap();
    assert!(screen.contains(oauth_url), "clickable URL must stay intact on screen: {screen}");
    assert!(screen.contains("WDJB-MJHT"), "{screen}");
    assert!(
        !history.contains("secret_state") && !history.contains("code_challenge") && !history.contains("WDJB-MJHT"),
        "history must never store OAuth query params or user_code: {history}"
    );
    assert!(history.contains("https://accounts.google.com/o/oauth2/v2/auth"), "{history}");

    // 2. Spoofed / non-allowlisted URL on poll is stripped by PC-side defense-in-depth validation.
    cloud.auth_polls.borrow_mut().push_back(AuthPollResponse {
        session_id: plan.session_id.clone(),
        profile: PROFILE_ANTIGRAVITY.into(),
        state: AuthSessionState::AwaitingBrowser,
        url: Some("https://evil.example.com/phish?state=1".into()),
        user_code: None,
        prompt: None,
        prompt_kind: None,
        output: String::new(),
        next: 20,
        exit_code: None,
        detail: None,
        verification: None,
    });
    let polled_bad = cloud
        .with(|io| poll_session(&db, "nube", &plan.session_id, 15, io))
        .unwrap();
    assert_eq!(polled_bad.url, None);
    assert!(format_poll_guidance("nube", &polled_bad).is_none());

    // 3. send_input rejects multiline input and delivers valid single-line secret.
    assert!(cloud
        .with(|io| send_input(&db, "nube", &plan.session_id, AuthSecret::new("line1\nline2".into()), io))
        .is_err());
    let next_state = cloud
        .with(|io| send_input(&db, "nube", &plan.session_id, AuthSecret::from_str_trimmed(" 4/0Axyz1234567890 "), io))
        .unwrap();
    assert_eq!(next_state, AuthSessionState::Completing);
    assert_eq!(*cloud.auth_inputs.borrow(), ["4/0Axyz1234567890"]);

    // 4. Terminal poll with verification persists Ready status to SQLite and strips URL/code.
    let verified = sample_provider(PROFILE_ANTIGRAVITY, AuthState::Ready, "verified_live", None);
    cloud.auth_polls.borrow_mut().push_back(AuthPollResponse {
        session_id: plan.session_id.clone(),
        profile: PROFILE_ANTIGRAVITY.into(),
        state: AuthSessionState::Succeeded,
        url: Some(oauth_url.into()),
        user_code: Some("WDJB-MJHT".into()),
        prompt: None,
        prompt_kind: None,
        output: String::new(),
        next: 30,
        exit_code: Some(0),
        detail: None,
        verification: Some(verified),
    });
    let done = cloud
        .with(|io| poll_session(&db, "nube", &plan.session_id, 20, io))
        .unwrap();
    assert_eq!(done.state, AuthSessionState::Succeeded);
    assert!(done.url.is_none() && done.user_code.is_none());
    let cached = machines::auth_status(&db.conn, "nube").unwrap();
    assert_eq!(cached.len(), 1);
    assert_eq!(cached[0].state, AuthState::Ready);
    let (done_screen, done_hist) = format_poll_guidance("nube", &done).unwrap();
    assert_eq!(done_screen, done_hist);
    assert!(done_screen.contains("Sesión verificada") && done_screen.contains("Antigravity"), "{done_screen}");

    // 5. Cancel session is idempotent.
    cloud
        .with(|io| cancel_session(&db, "nube", &plan.session_id, io))
        .unwrap();
    assert!(cloud.seen.borrow().iter().any(|s| s == "agent_auth_cancel nube"));
}

#[test]
fn format_status_report_gives_installer_guidance_for_missing_or_unconfigured_providers() {
    let report = MachineAuthReport {
        machine: "nube-2".into(),
        user: "agent".into(),
        reachable: true,
        supported: true,
        error: None,
        providers: vec![
            sample_provider(PROFILE_CLAUDE, AuthState::Ready, "logged_in", None),
            sample_provider(PROFILE_OPENCODE, AuthState::MissingBinary, "binary_missing", None),
            sample_provider(PROFILE_CODEX, AuthState::Unconfigured, "not_in_policy", None),
        ],
    };
    let text = format_status_report(&[report]);
    assert!(text.contains("OpenCode: CLI no instalada") && text.contains("auth_login` no instala binarios"), "{text}");
    assert!(text.contains("Codex: no configurado en la política") && text.contains("aether-vm.sh"), "{text}");
    assert!(text.contains("cloud_machine(action=\"prepare\")"), "{text}");
}
