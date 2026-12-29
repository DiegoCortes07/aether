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
    let mut f = Fixture::new(name);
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
fn terminal_refuses_expired_attempt_even_after_admission() {
    let (f, digest, mut status) = admitted("cutoff", true);
    status.state = "running".into();
    write_status(&f.0.run_dir(RUN, 1), &status).unwrap();
    assert_eq!(start(&f.0, RUN, &digest, 0).unwrap_err(), "attempt permit expired");
}
