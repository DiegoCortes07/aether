use super::*;
use crate::agent::{AgentNode, AgentPolicy, ProjectPolicy, now_ms};
use aether_run::agent::AgentSpec;
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

const RUN: &str = "0123456789abcdef0123456789abcdef";

struct Fixture { node: AgentNode, digest: String }
impl Fixture {
    fn new(state: &str) -> Self {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("aether-launch-{}-{nonce}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        crate::ensure_private_dir(&root.join("runs")).unwrap();
        crate::ensure_private_dir(&root.join("cancelled")).unwrap();
        let project = "a".repeat(64);
        let node = AgentNode::fixture(
            AgentPolicy {
                version: 1, machine: "codex-lab".into(), session_alias: "operator-session".into(),
                codex_version: "codex 1.2.3".into(), codex_path: PathBuf::from("/usr/local/bin/codex"),
                codex_home: None, model: "approved-model".into(), network: true, spending: false,
                projects: BTreeMap::from([(project.clone(), ProjectPolicy {
                    source_bare: PathBuf::from("/srv/repos/project.git"), allow_import: false,
                })]),
            },
            root,
        );
        let spec = AgentSpec::new(RUN, &project, &"b".repeat(40), "codex-lab", "codex", "Do a bounded task", now_ms() + 60_000).unwrap();
        let wire = serde_json::to_string(&spec).unwrap();
        let digest = crate::sha256(wire.as_bytes());
        let approval = spec.approval(wire.as_bytes(), now_ms() + 50_000).unwrap();
        let mut record = node.publish(&spec, &wire, &approval).unwrap();
        if state != "accepted" {
            record.state = state.into();
            if state == "ended" { record.reason = Some("cancelled".into()); }
            crate::agent::state::write_status(&node.run_dir(RUN, 1), &record).unwrap();
        }
        Self { node, digest }
    }
}
impl Drop for Fixture { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.node.root); } }

#[test]
fn proven_pre_spawn_failure_ends_running_attempt_once() {
    let fixture = Fixture::new("running");
    assert!(fail_before_spawn(&fixture.node, RUN, 1, 1, &fixture.digest).is_err());
    let (saved, _) = fixture.node.checked(RUN, Some(&fixture.digest), false).unwrap();
    assert_eq!(saved.state, "ended");
    assert_eq!(saved.reason.as_deref(), Some("agent_failed"));
    assert_eq!(saved.exit_code, None);
    assert!(fail_before_spawn(&fixture.node, RUN, 1, 1, &fixture.digest).is_err());
    let (replayed, _) = fixture.node.checked(RUN, Some(&fixture.digest), false).unwrap();
    assert_eq!(replayed.reason.as_deref(), Some("agent_failed"));
}

#[test]
fn pre_spawn_failure_never_overwrites_cancel_or_unvalidated_identity() {
    let cancelled = Fixture::new("ended");
    assert!(fail_before_spawn(&cancelled.node, RUN, 1, 1, &cancelled.digest).is_err());
    let (saved, _) = cancelled.node.checked(RUN, Some(&cancelled.digest), false).unwrap();
    assert_eq!(saved.reason.as_deref(), Some("cancelled"));

    let stopping = Fixture::new("stopping");
    assert!(fail_before_spawn(&stopping.node, RUN, 1, 1, &stopping.digest).is_err());
    let (saved, _) = stopping.node.checked(RUN, Some(&stopping.digest), false).unwrap();
    assert_eq!(saved.state, "stopping");

    assert!(fail_before_spawn(&stopping.node, RUN, 1, 1, &"0".repeat(64)).is_err());
    let (saved, _) = stopping.node.checked(RUN, Some(&stopping.digest), false).unwrap();
    assert_eq!(saved.state, "stopping");
}

#[test]
fn uncertain_post_spawn_outcome_keeps_running_receipt() {
    let fixture = Fixture::new("running");
    assert!(post_spawn_uncertain(&fixture.node, RUN, 1, 1, &fixture.digest).is_err());
    let (saved, _) = fixture.node.checked(RUN, Some(&fixture.digest), false).unwrap();
    assert_eq!(saved.state, "running");
    assert_eq!(saved.reason, None);
    assert_eq!(saved.exit_code, None);
}

#[test]
fn policy_revalidation_binds_executable_home_model_and_role_profile() {
    let fixture = Fixture::new("running");
    let approved = &fixture.node.policy;
    assert!(policy_matches(approved, approved));

    let mut changed = approved.clone();
    changed.codex_path = PathBuf::from("/different/codex");
    assert!(!policy_matches(approved, &changed));
    let mut changed = approved.clone();
    changed.codex_home = Some(PathBuf::from("/different/home"));
    assert!(!policy_matches(approved, &changed));
    let mut changed = approved.clone();
    changed.model = "different-model".into();
    assert!(!policy_matches(approved, &changed));
}
