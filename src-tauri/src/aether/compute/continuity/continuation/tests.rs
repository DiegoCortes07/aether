use super::*;
use crate::aether::compute::{continuity, machines::Role, remote};
use aether_run::agent::{AgentSpec, PROFILE_CODEX};

#[test]
fn malformed_continuation_is_never_an_ordinary_launch() {
    use crate::aether::workspace::SystemRunner;
    let (tmp, mut db, project) = remote::tests::fixture(Role::Agent);
    let repo = Checkout::new(&SystemRunner, &tmp.0);
    for id in ["x", "12345678", "0123456789abcdef0123456789abcdeF"] {
        assert!(!full_id(id));
    }
    // A malformed continuation is never an instruction to open an agent.
    let result = continuity::command(&mut db, &repo, &project, "continuar x bad -- resumen", ||4,
        &|_,_,_| panic!("no SSH"), ||Ok(()));
    assert!(result.is_err());
    assert!(db.list(Some(&project)).unwrap().is_empty());
}

#[test]
fn a_new_wire_and_probe_can_match_but_a_different_identity_grant_or_profile_cannot() {
    let (_tmp, db, project) = remote::tests::fixture(Role::Agent);
    let spec = AgentSpec::new(&"1".repeat(32), &project, &"a".repeat(40), "lab",
        PROFILE_CODEX, "Check the documentation", 20_000_000).unwrap();
    let make = || Target::bind(&db.conn, &spec.run, Role::Agent, "prior").unwrap();
    let mut current = make();
    current.wire_sha = "b".repeat(64);
    current.machine_revision += 1;
    check_destination(make(), &current).unwrap();
    let mut prior = make();
    prior.user = "other".into();
    assert!(check_destination(prior, &current).is_err());
    let mut prior = make();
    prior.grant_revision += 1;
    assert!(check_destination(prior, &current).is_err());
    let mut prior = make();
    prior.profile.as_mut().unwrap().session_alias = "other".into();
    assert!(check_destination(prior, &current).is_err());
}
