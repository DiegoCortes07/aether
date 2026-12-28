use super::{registered_worktree, sha, Owner};
use crate::terminal::protocol::ExpectedOwner;
use std::path::Path;

#[test]
fn commit_identity_accepts_only_canonical_lowercase_object_ids() {
    assert!(sha(&"a".repeat(40)));
    assert!(sha(&"9".repeat(64)));
    assert!(!sha(&"A".repeat(40)));
    assert!(!sha(&"a".repeat(39)));
    assert!(!sha(&format!("{}g", "a".repeat(39))));
}

#[test]
fn worktree_registration_requires_the_exact_path_and_branch_once() {
    let path = crate::aether::workspace::real_path(&std::env::temp_dir()).unwrap();
    let record = format!("worktree {}\nHEAD {}\nbranch refs/heads/mission\n", path.display(), "a".repeat(40));
    assert!(registered_worktree(&record, &path, "mission"));
    assert!(registered_worktree(&record.replace('\n', "\r\n"), &path, "mission"));
    assert!(!registered_worktree(&record, &path, "other"));
    let duplicate = format!("{record}\n{record}").replace('\n', "\r\n");
    assert!(!registered_worktree(&duplicate, &path, "mission"));
    assert!(!registered_worktree(&format!("{record}\n{record}"), &path, "mission"));
}

#[test]
fn owner_equality_covers_every_live_binding_field() {
    let base = Owner {
        mission_id: "m-1".into(),
        created_ms: 10,
        worktree: Path::new("/worktree").to_path_buf(),
        branch: "mission".into(),
        commit: "a".repeat(40),
        terminal_id: "pty-1".into(),
        program: "codex".into(),
        started_ms: 20,
        live: ExpectedOwner { session_id: "host:pty-1".into(), run_id: Some("pty-1".into()) },
    };
    let mut changed = base.clone();
    changed.started_ms += 1;
    assert_ne!(base, changed);
    changed = base.clone();
    changed.live.run_id = Some("pty-2".into());
    assert_ne!(base, changed);
}

#[test]
fn exact_native_launch_can_acquire_a_link_but_cannot_move_or_change_owners_silently() {
    use super::{validate_live, MissionStage, SessionInfo};
    let cwd = crate::aether::workspace::real_path(&std::env::temp_dir()).unwrap();
    let stage = MissionStage {
        id: "mission-a".into(), created_ms: 10, hosted: "one".into(), program: "codex".into(),
        host_started_ms: Some(12), phase: crate::aether::mission_card::Phase::Working, observed_ms: 14,
    };
    let mut live = SessionInfo {
        id: stage.hosted.clone(), program: stage.program.clone(), title: String::new(),
        cwd: cwd.to_string_lossy().into_owned(), linked_session_id: Some("linked-agent".into()),
        started_ms: 12, alive: true, exit_code: None, idle_ms: None, agents: Vec::new(),
    };
    let bound = validate_live(&stage, &live, &cwd).unwrap();
    assert_eq!(bound.session_id, "linked-agent");
    assert!(bound.run_id.is_none());
    live.started_ms = 13;
    assert!(validate_live(&stage, &live, &cwd).is_err());
    live.started_ms = 12;
    live.id = "other".into();
    assert!(validate_live(&stage, &live, &cwd).is_err());
    live.id = stage.hosted.clone();
    live.linked_session_id = None;
    assert!(validate_live(&stage, &live, &cwd).is_err());
    live.agents.push(crate::terminal::protocol::native_launch_run(&live.id, &live.program, &live.cwd, 12).unwrap());
    assert_ne!(validate_live(&stage, &live, &cwd).unwrap(), bound);
}
