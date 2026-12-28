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
