use super::*;
use crate::agent::tests::{Fixture, RUN};

#[test]
fn a_transient_final_page_failure_revalidates_then_recovers_without_replaying_cursor() {
    use std::cell::Cell;
    let (reads, checks) = (Cell::new(0), Cell::new(0));
    let page = read_failed_page(12, || { checks.set(checks.get() + 1); Ok(()) }, |cursor| {
        assert_eq!(cursor, 12);
        let attempt = reads.get() + 1;
        reads.set(attempt);
        if attempt == 1 { Err("changed".into()) }
        else { Ok(view::Page { steps: vec![], next: 19, more: false }) }
    }).unwrap().unwrap();
    assert_eq!((page.next, page.more), (19, false));
    assert_eq!((reads.get(), checks.get()), (2, 1));
}

#[test]
fn a_gap_warning_is_terminal_output_and_does_not_change_run_status() {
    let (f, digest, mut status) = admitted("gap-output", false);
    status.state = "running".into();
    write_status(&f.0.run_dir(RUN, 1), &status).unwrap();
    let mut viewer = Viewer::default();
    let mut screen = Vec::new();
    let frame = viewer.show(&status, false, &mut screen, |_| Some(view::Page {
        steps: vec![view::Step { kind: "prints", text: "Se perdió actividad anterior; mostrando lo conservado.".into() }],
        next: 7, more: false,
    })).unwrap();
    assert!(matches!(frame, Frame::Listen { changed: true }));
    assert_eq!(viewer.cursor, 7);
    let text = String::from_utf8(screen).unwrap();
    assert!(text.contains("salida │ Se perdió actividad anterior"), "{text}");
    assert_eq!(status.state, "running", "a gap is activity, not a verdict");
    assert!(eligible(&status));
    assert_eq!(digest.len(), 64);
    assert!(f.0.checked_watch(RUN, &digest, Some(status.visit)).is_ok());
}

#[test]
fn a_reopened_observer_prints_claude_history_before_a_large_recent_record_and_follows_without_replay() {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let (f, _, mut status) = admitted("reopen-claude-history", false);
    let dir = f.0.run_dir(RUN, 1);
    status.state = "running".into();
    write_status(&dir, &status).unwrap();
    let event = |text: &str| serde_json::json!({
        "type":"assistant","message":{"content":[{"type":"text","text":text}]}
    }).to_string() + "\n";
    let earlier = event("earlier Claude output");
    let large = event(&"x".repeat(3 * 1024 * 1024));
    let latest = event("latest Claude output");
    let mut log = std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600)
        .open(dir.join("agent.log")).unwrap();
    log.write_all(format!("{earlier}{large}{latest}").as_bytes()).unwrap();
    log.flush().unwrap();

    let mut viewer = Viewer::open(&dir, "claude");
    assert_eq!(viewer.cursor, 0);
    assert_eq!(Viewer::open(&dir, "codex").cursor, earlier.len() as u64);
    let read = |after: u64| {
        let bytes = std::fs::read(dir.join("agent.log")).unwrap();
        Some(view::page("claude", "/work", &bytes[after as usize..], after, &[], false))
    };
    let mut screen = Vec::new();
    let frame = viewer.show(&status, false, &mut screen, read).unwrap();
    assert!(matches!(frame, Frame::Listen { changed: true }));
    let text = std::str::from_utf8(&screen).unwrap();
    assert!(text.contains("earlier Claude output"), "{text}");
    assert!(text.contains("latest Claude output"), "{text}");
    assert_eq!(viewer.cursor, (earlier.len() + large.len() + latest.len()) as u64);

    let next = event("new live Claude output");
    log.write_all(next.as_bytes()).unwrap();
    log.flush().unwrap();
    screen.clear();
    let frame = viewer.show(&status, false, &mut screen, read).unwrap();
    assert!(matches!(frame, Frame::Listen { changed: true }));
    let text = String::from_utf8(screen).unwrap();
    assert!(text.contains("new live Claude output") && !text.contains("earlier Claude output"), "{text}");
}

#[test]
fn exhausted_or_unauthorized_page_retries_never_return_stale_data() {
    use std::cell::Cell;
    let (reads, checks) = (Cell::new(0), Cell::new(0));
    let page = read_failed_page(4, || { checks.set(checks.get() + 1); Ok(()) }, |_| {
        reads.set(reads.get() + 1);
        Err("unavailable".into())
    }).unwrap();
    assert!(page.is_none());
    assert_eq!((reads.get(), checks.get()), (PAGE_RETRIES + 1, PAGE_RETRIES));

    let (reads, checks) = (Cell::new(0), Cell::new(0));
    let error = read_failed_page(4, || {
        checks.set(checks.get() + 1);
        Err("authorization changed".into())
    }, |_| {
        reads.set(reads.get() + 1);
        Err("transient".into())
    }).err().unwrap();
    assert_eq!(error, "authorization changed");
    assert_eq!((reads.get(), checks.get()), (1, 1), "authorization is checked before each retry");
}

#[test]
fn a_missing_log_does_not_close_a_running_view_and_a_failed_final_miss_is_explicit() {
    let (f, digest, mut status) = admitted("missing-last-page", false);
    let dir = f.0.run_dir(RUN, 1);
    let mut viewer = Viewer::default();
    let mut screen = Vec::new();
    status.state = "running".into();
    write_status(&dir, &status).unwrap();
    let (_, _, frame) = viewer.refresh(&f.0, RUN, &digest, &mut screen).unwrap();
    assert!(matches!(frame, Frame::Listen { changed: false }));
    assert!(screen.is_empty());
    status.state = "ended".into();
    status.reason = Some("agent_failed".into());
    status.exit_code = Some(153);
    write_status(&dir, &status).unwrap();
    let (_, _, frame) = viewer.refresh(&f.0, RUN, &digest, &mut screen).unwrap();
    assert!(matches!(frame, Frame::Close));
    let text = String::from_utf8(screen).unwrap();
    assert!(text.contains("No se pudo leer la última actividad") && text.contains("código de salida: 153"), "{text}");
    assert!(viewer.observed.is_none());
}

#[test]
fn an_admitted_view_shows_the_observed_signal_and_the_provider_error_together() {
    use std::os::unix::fs::OpenOptionsExt;
    let (f, digest, mut status) = admitted("last-signal", false);
    let dir = f.0.run_dir(RUN, 1);
    let mut viewer = Viewer::default();
    let mut screen = Vec::new();
    status.state = "running".into();
    write_status(&dir, &status).unwrap();
    viewer.refresh(&f.0, RUN, &digest, &mut screen).unwrap();
    let write = |name: &str, bytes: &[u8]| {
        fs::OpenOptions::new().create_new(true).write(true).mode(0o600)
            .open(dir.join(name)).unwrap().write_all(bytes).unwrap();
    };
    write("agent.log", b"{\"type\":\"turn.failed\",\"error\":{\"message\":\"provider offline\"}}\n");
    write(SIGNAL, FILE_SIZE_SIGNAL);
    status.state = "ended".into();
    status.reason = Some("agent_failed".into());
    write_status(&dir, &status).unwrap();
    let (_, _, frame) = viewer.refresh(&f.0, RUN, &digest, &mut screen).unwrap();
    assert!(matches!(frame, Frame::Close));
    let text = String::from_utf8(screen).unwrap();
    assert!(text.contains("provider offline") && text.contains("SIGXFSZ"), "{text}");
    assert!(!text.contains("153"));
}

#[test]
fn takeover_accepts_only_a_complete_affirmative_line_with_or_without_the_accent() {
    assert!(confirms_takeover("sí\n".as_bytes()));
    assert!(confirms_takeover(b"si\n"));
    for line in ["", "\n", "si", "sí", "s", "no\n", " si\n", "si \n", "simular\n", "si\nsi\n", "si\norden"] {
        assert!(!confirms_takeover(line.as_bytes()), "{line:?}");
    }
}

fn admitted(name: &str, expired: bool) -> (Fixture, String, StatusRecord) {
    admit(Fixture::new(name), expired)
}

fn admit(mut f: Fixture, expired: bool) -> (Fixture, String, StatusRecord) {
    f.0.policy.terminal = true;
    let (_, request) = f.prepare();
    let Request::Start { spec, .. } = request else { panic!() };
    let mut spec = AgentSpec::parse(spec.as_bytes()).unwrap();
    let now = now_ms();
    if expired { spec.run.permit.deadline_ms = now - 1; }
    let wire = serde_json::to_string(&spec).unwrap();
    let digest = sha256(wire.as_bytes());
    let approval = spec.approval(wire.as_bytes(), now - 1000).unwrap();
    let origin = serde_json::from_value(serde_json::json!({
        "wall_ms": now - 2000, "boot_ms": crate::budget::boot_ms().unwrap()
    })).unwrap();
    let boot = (f.0.read_boot)().unwrap();
    let budget = Budget::issue(Some(origin), &spec.run, 1, &digest, &boot).unwrap();
    let status = f.0.publish_with_budget(&spec, 1, &wire, &approval, &budget).unwrap();
    (f, digest, status)
}

#[test]
fn an_open_view_prints_the_last_failed_page_without_offering_takeover_or_opening_a_new_view() {
    use std::os::unix::fs::OpenOptionsExt;
    // The proposal has expired; the execution permit and budget are still valid.
    let (f, digest, mut status) = admitted("last-page", false);
    let dir = f.0.run_dir(RUN, 1);
    let mut log = fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(dir.join("agent.log")).unwrap();
    let mut screen = Vec::new();
    let mut viewer = Viewer::default();
    status.state = "running".into();
    write_status(&dir, &status).unwrap();
    log.write_all(b"{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"working\"}}\n").unwrap();
    let (_, _, action) = viewer.refresh(&f.0, RUN, &digest, &mut screen).unwrap();
    assert!(matches!(action, Frame::Listen { .. }));

    log.write_all(b"{\"type\":\"turn.failed\",\"error\":{\"message\":\"last diagnostic\"}}\n").unwrap();
    status.state = "ended".into();
    status.reason = Some("agent_failed".into());
    status.exit_code = Some(153);
    write_status(&dir, &status).unwrap();
    let (_, _, action) = viewer.refresh(&f.0, RUN, &digest, &mut screen).unwrap();
    assert!(matches!(action, Frame::Close));
    let text = String::from_utf8(screen).unwrap();
    assert_eq!(text.matches("working").count(), 1, "{text}");
    assert!(text.contains("error │ last diagnostic") && text.contains("código de salida: 153"), "{text}");
    assert!(!text.contains("tomar el control") && !eligible(&status));

    assert!(Viewer::default().refresh(&f.0, RUN, &digest, &mut Vec::new()).is_err());
    assert!(f.0.checked_watch(RUN, &digest, Some(status.visit + 1)).is_err());
    assert!(start(&f.0, RUN, &digest, 0).is_err());
}

#[test]
fn terminal_outlives_proposal_but_cannot_launch_again() {
    let (f, digest, mut status) = admitted("proposal", false);
    let dir = f.0.run_dir(RUN, 1);
    let expired = "agent authorization expired or changed";
    assert_eq!(start(&f.0, RUN, &digest, 0).unwrap_err(), expired);
    for (state, reason, visit) in [
        ("running", None, 0), ("attended", None, 1), ("ended", Some("completed"), 1),
    ] {
        status.state = state.into();
        status.reason = reason.map(String::from);
        status.visit = visit;
        status.exit_code = reason.map(|_| 0);
        write_status(&dir, &status).unwrap();
        assert!(f.0.checked(RUN, Some(&digest), true).is_err());
        // Visit zero cannot start a unit. Reaching the visit check proves authorization passed.
        assert_eq!(start(&f.0, RUN, &digest, 0).unwrap_err(), "visit changed", "{state}");
    }
    status.reason = Some("agent_failed".into());
    status.exit_code = Some(1);
    write_status(&dir, &status).unwrap();
    assert_eq!(start(&f.0, RUN, &digest, 0).unwrap_err(), expired);
}

#[test]
fn unsafe_cache_refuses_takeover_without_reserving_a_visit() {
    use std::os::unix::fs::PermissionsExt;
    let mut f = Fixture::new("unsafe-cache");
    f.0.policy.codex_home = None;
    let (f, digest, mut status) = admit(f, false);
    let dir = f.0.run_dir(RUN, 1);
    status.state = "running".into();
    write_status(&dir, &status).unwrap();
    let home = f.0.root.join("home");
    let cache = home.join(".cache");
    fs::create_dir_all(&cache).unwrap();
    fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(&cache, fs::Permissions::from_mode(0o775)).unwrap();
    let result = reserve(&f.0, RUN, &digest, 1, &home);
    let (after, _) = f.0.checked_terminal(RUN, &digest).unwrap();
    assert_eq!((after.state.as_str(), after.visit), ("running", 0));
    assert_eq!(result.unwrap_err(), "unsafe agent mount");
    assert_eq!(fs::metadata(&cache).unwrap().permissions().mode() & 0o777, 0o775);
    fs::remove_dir(&cache).unwrap();
    reserve(&f.0, RUN, &digest, 1, &home).unwrap();
    let (after, _) = f.0.checked_terminal(RUN, &digest).unwrap();
    assert_eq!((after.state.as_str(), after.visit), ("attended", 1));
    assert!(!cache.exists(), "reservation must not create anything in HOME");
}

#[test]
fn terminal_refuses_expired_attempt_even_after_admission() {
    let (f, digest, mut status) = admitted("cutoff", true);
    status.state = "running".into();
    write_status(&f.0.run_dir(RUN, 1), &status).unwrap();
    assert_eq!(start(&f.0, RUN, &digest, 0).unwrap_err(), "attempt permit expired");
}

#[test]
fn finish_expired_records_permit_elapsed_for_matching_attended_visit_only() {
    let (f, digest, mut status) = admitted("finish-expired", true);
    let dir = f.0.run_dir(RUN, 1);
    status.state = "running".into();
    write_status(&dir, &status).unwrap();
    status.state = "attended".into();
    status.visit = 2;
    write_status(&dir, &status).unwrap();
    // Stale visit number never closes a newer visit.
    finish_expired(&f.0, RUN, &digest, 1).unwrap();
    assert_eq!(f.0.checked(RUN, Some(&digest), false).unwrap().0.state, "attended");
    finish_expired(&f.0, RUN, &digest, 2).unwrap();
    let (saved, _) = f.0.checked(RUN, Some(&digest), false).unwrap();
    assert_eq!((saved.state.as_str(), saved.reason.as_deref(), saved.exit_code), ("ended", Some("permit_elapsed"), None));
}
