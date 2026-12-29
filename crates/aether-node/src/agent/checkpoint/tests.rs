use super::*;
use super::super::{now_ms, AgentPolicy, ProjectPolicy, VERSION};
use crate::UnitState;
use aether_run::agent::AgentSpec;
use std::{collections::BTreeMap, fs, os::unix::fs::PermissionsExt, path::PathBuf};

const RUN: &str = "0123456789abcdef0123456789abcdef";
const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

struct Fixture { node: AgentNode, digest: String }

fn policy() -> AgentPolicy {
    AgentPolicy {
        version: VERSION, machine: "codex-lab".into(), session_alias: "operator-session".into(),
        codex_version: "codex 0.1.2".into(), codex_path: PathBuf::from("/usr/local/bin/codex"), codex_home: Some(PathBuf::from("/home/agent/.codex")),
        model: "gpt-6-sol".into(), agents: BTreeMap::new(), terminal: false, network: true, spending: false,
        projects: BTreeMap::from([("a".repeat(64), ProjectPolicy { source_bare: PathBuf::from("/tmp/not-used.git"), allow_import: false })]),
    }
}

impl Fixture {
    fn waiting(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("aether-checkpoint-{name}-{}-{}", std::process::id(), now_ms()));
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        crate::ensure_private_dir(&root.join("runs")).unwrap();
        crate::ensure_private_dir(&root.join("cancelled")).unwrap();
        let node = AgentNode::fixture(policy(), root);
        let spec = AgentSpec::new(RUN, SHA, &"b".repeat(40), "codex-lab", "codex", "bounded checkpoint", now_ms() + 60_000).unwrap();
        let wire = serde_json::to_string(&spec).unwrap();
        let digest = aether_run::sha256(wire.as_bytes());
        let approval = spec.approval(wire.as_bytes(), now_ms() + 50_000).unwrap();
        let status = node.publish(&spec, &wire, &approval).unwrap();
        let dir = node.run_dir(RUN, 1);
        let mut waiting = status;
        waiting.state = "running".into();
        write_status(&dir, &waiting).unwrap();
        waiting.state = "waiting".into();
        waiting.reason = Some("quota".into());
        waiting.exit_code = Some(7);
        write_status(&dir, &waiting).unwrap();
        Self { node, digest }
    }
}

impl Drop for Fixture { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.node.root); } }

#[test]
fn suspend_requires_exact_waiting_exit_and_known_inactive_unit() {
    let f = Fixture::waiting("inactive");
    let active = suspend_with_probe(&f.node, RUN, 1, 1, &f.digest, 7, |_| Ok(UnitState::Active));
    assert!(active.is_err());
    let unknown = suspend_with_probe(&f.node, RUN, 1, 1, &f.digest, 7, |_| Err("unknown".into()));
    assert!(unknown.is_err());
    let mismatched_exit = suspend_with_probe(&f.node, RUN, 1, 1, &f.digest, 8, |_| Ok(UnitState::Inactive));
    assert!(mismatched_exit.is_err());
    assert!(!f.node.run_dir(RUN, 1).join("checkpoint").exists());
    assert_eq!(crate::read_json::<StatusRecord>(&f.node.run_dir(RUN, 1).join("status.json")).unwrap().state, "waiting");
}

#[test]
fn waiting_quota_and_ordinary_failure_are_not_checkpoint_offers() {
    let f = Fixture::waiting("waiting-not-exportable");
    assert!(offer(&f.node, RUN, 1, 1, &f.digest).is_err());
    assert!(chunk(&f.node, RUN, 1, 1, &f.digest, &"b".repeat(64), 0).is_err());
    assert!(result::offer(&f.node, RUN, 1, 1, &f.digest).is_err());
    assert!(!f.node.run_dir(RUN, 1).join("checkpoint").exists());
}

#[test]
fn already_suspended_replays_without_calling_systemd_or_resealing() {
    let f = Fixture::waiting("replay");
    let dir = f.node.run_dir(RUN, 1);
    let mut status = crate::read_json::<StatusRecord>(&dir.join("status.json")).unwrap();
    status.state = "suspended".into();
    status.reason = Some("quota_checkpoint".into());
    write_status(&dir, &status).unwrap();
    let (_, spec) = f.node.checked(RUN, Some(&f.digest), false).unwrap();
    let sealed = dir.join("checkpoint");
    crate::ensure_private_dir(&sealed).unwrap();
    let bundle = aether_run::bundle::Bundle {
        version: 1, run: RUN.into(), attempt: 1, epoch: 1, spec_sha: f.digest.clone(),
        project: spec.run.project.clone(), base: spec.run.source_sha.clone(), commit: spec.run.source_sha.clone(),
        files: 0, bytes: 0, sha256: aether_run::sha256(&[]),
    };
    result::write_new(&sealed.join("pack.bin"), &[]).unwrap();
    result::write_bundle(&sealed.join("bundle.json"), &bundle).unwrap();
    let response = suspend_with_probe(&f.node, RUN, 1, 1, &f.digest, 7, |_| panic!("terminal replay must not probe"));
    assert!(response.is_ok());
    assert!(!dir.join("checkpoint.pending").exists());
}
