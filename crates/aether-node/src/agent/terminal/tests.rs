use super::*;
use crate::agent::tests::{Fixture, RUN};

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
