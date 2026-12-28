use aether_node::{Approval, ApprovalBinding, Backend, Config, Effects, Limits, Node, Permit,
    Request, Response, Run, Recipe, RecipeKind, RecipeSource, RetryBudget, Step, CancelMode};
use std::{cell::Cell, fs, io::Cursor, path::Path, path::PathBuf, sync::atomic::{AtomicUsize, Ordering}};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct FakeBackend { starts: Cell<u32>, active: Cell<bool> }
impl Backend for FakeBackend {
    fn systemd_persistent(&self) -> bool { true }
    fn validate_source(&self, _repo: &Path, _commit: &str) -> Result<(), String> { Ok(()) }
    fn materialize(&self, _repo: &Path, _commit: &str, _checkout: &Path) -> Result<(), String> { Ok(()) }
    fn unit_state(&self, _unit: &str) -> Result<aether_node::UnitState, String> { Ok(if self.active.get() { aether_node::UnitState::Active } else { aether_node::UnitState::Inactive }) }
    fn start(&self, _unit: &str, _seconds: u64, _exe: &Path, _run: &str, _attempt: u32, _workdir: &Path) -> Result<(), String> {
        self.starts.set(self.starts.get() + 1); self.active.set(true); Ok(())
    }
    fn cancel(&self, _unit: &str, _grace_s: u32) -> Result<(), String> { Ok(()) }
}

fn temp_dir(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("aether-node-{label}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn setup() -> (Node<FakeBackend>, PathBuf, Run) {
    let root = temp_dir("protocol-test");
    let source = root.join("bare.git"); fs::create_dir(&source).unwrap();
    let project = "a".repeat(64);
    let run_id = "0123456789abcdef0123456789abcdef".to_owned();
    let limits = Limits { time_secs: 600, idle_secs: None, log_mb: 16, recheck_secs: None };
    let recipe = Recipe { recipe: 1, name: "full".into(), title: "full".into(), kind: RecipeKind::Task,
        source: Some(RecipeSource::Project), steps: vec![Step { run: vec!["node".into(), "scripts/verify.mjs".into(), "full".into()], cwd: ".".into(), name: None, tests: true }],
        limits: limits.clone(), retry: RetryBudget::default(), effects: Effects::None, recheck: None, outputs: vec![] };
    let permit = Permit { version: 1, run: run_id.clone(), limits: limits.clone(), retries: RetryBudget::default(), effects: Effects::None, deadline_ms: u64::MAX };
    let run = Run::new(run_id, project.clone(), "b".repeat(40), "machine-1", "owner-1", recipe, permit).unwrap();
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let frozen = serde_json::to_string(&run).unwrap();
    let approval = Approval::bind(frozen.as_bytes(), ApprovalBinding { project: project.clone(), source_sha: run.source_sha.clone(),
        destination: run.destination.clone(), recipe_sha, limits }, u64::MAX).unwrap();
    let config = Config { version: 1, machine: "machine-1".into(), projects: [
        (project, aether_node::ProjectPolicy { source_bare: source, full: true, release: true })].into_iter().collect() };
    let node = Node::new(config, root.join("state"), FakeBackend { starts: Cell::new(0), active: Cell::new(false) }).unwrap();
    (node, root, run)
}

fn start(run: &Run, approval: Approval) -> Request {
    let spec = serde_json::to_string(run).unwrap();
    Request::Start { v: 1, rid: 1, run: run.id.clone(), attempt: 1, epoch: 1,
        spec_sha: aether_run::sha256(spec.as_bytes()), spec, approval }
}

#[test]
fn probe_reports_build_capabilities_and_machine_identity() {
    let (node, root, _) = setup();
    let value = node.handle(Request::Probe { v: 1, rid: 9 }).to_value();
    let result = &value["result"];
    assert_eq!(result["role"], "build");
    assert_eq!(result["machine"], "machine-1");
    assert_eq!(result["systemd_persistent"], true);
    assert!(result["memory_mib"].as_u64().is_some());
    assert!(result["tools"].as_array().is_some());
    drop(node); let _ = fs::remove_dir_all(root);
}

#[test]
fn start_is_idempotent_and_mismatched_digest_conflicts() {
    let (node, root, run) = setup();
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding { project: run.project.clone(),
        source_sha: run.source_sha.clone(), destination: run.destination.clone(), recipe_sha, limits: run.permit.limits.clone() }, u64::MAX).unwrap();
    let request = start(&run, approval);
    assert!(matches!(node.handle(request.clone()), Response::Accepted { .. }));
    assert!(matches!(node.handle(request), Response::Accepted { .. }));
    let mut changed = run.clone(); changed.recipe.title = "different frozen recipe".into();
    let changed_spec = serde_json::to_string(&changed).unwrap();
    let changed_approval = Approval::bind(changed_spec.as_bytes(), ApprovalBinding { project: changed.project.clone(), source_sha: changed.source_sha.clone(),
        destination: changed.destination.clone(), recipe_sha: aether_run::sha256(&serde_json::to_vec(&changed.recipe).unwrap()),
        limits: changed.permit.limits.clone() }, u64::MAX).unwrap();
    let changed_request = Request::Start { v: 1, rid: 4, run: changed.id, attempt: 1, epoch: 1,
        spec_sha: aether_run::sha256(changed_spec.as_bytes()), spec: changed_spec, approval: changed_approval };
    assert!(matches!(node.handle(changed_request), Response::Conflict { .. }));
    assert_eq!(node.backend().starts.get(), 1);
    drop(node); let _ = fs::remove_dir_all(root);
}

#[test]
fn interrupted_preparation_is_not_assumed_to_be_absent() {
    let (node, root, run) = setup();
    let run_dir = root.join("state/runs").join(&run.id);
    fs::create_dir_all(&run_dir).unwrap();
    #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; fs::set_permissions(&run_dir, fs::Permissions::from_mode(0o700)).unwrap(); }
    fs::create_dir(run_dir.join(".1.pending")).unwrap();
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding { project: run.project.clone(),
        source_sha: run.source_sha.clone(), destination: run.destination.clone(), recipe_sha, limits: run.permit.limits.clone() }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Conflict { .. }));
    assert_eq!(node.backend().starts.get(), 0);
    drop(node); let _ = fs::remove_dir_all(root);
}
#[test]
fn stdio_rejects_unknown_keys_multiple_requests_and_oversized_input() {
    let (node, root, _) = setup();
    for input in [
        br#"{"op":"hello","v":1,"rid":7,"extra":true}"#.to_vec(),
        b"{\"op\":\"hello\",\"v\":1,\"rid\":7}\n{\"op\":\"probe\",\"v\":1,\"rid\":8}".to_vec(),
        vec![b' '; aether_node::MAX_REQUEST_BYTES + 1],
    ] {
        let mut output = Vec::new();
        aether_node::serve_stdio(&node, Cursor::new(input), &mut output).unwrap();
        assert_eq!(output.iter().filter(|byte| **byte == b'\n').count(), 1);
        assert!(serde_json::from_slice::<serde_json::Value>(&output).unwrap()["ok"] == false);
    }
    drop(node); let _ = fs::remove_dir_all(root);
}

#[test]
fn expired_approval_and_unknown_or_unsafe_policy_fail_closed() {
    let (node, root, run) = setup();
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding { project: run.project.clone(),
        source_sha: run.source_sha.clone(), destination: run.destination.clone(), recipe_sha, limits: run.permit.limits.clone() }, 1).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Denied { .. }));
    assert!(Config::parse(r#"{"version":1,"machine":"m","projects":{"abc":{"sourceBare":"/tmp/x","full":true,"release":false,"extra":true}}}"#).is_err());
    assert!(Config::parse(r#"{"version":1,"machine":"m","projects":{"ABC":{"sourceBare":"/tmp/x","full":true,"release":false}}}"#).is_err());
    assert_eq!(node.backend().starts.get(), 0);
    drop(node); let _ = fs::remove_dir_all(root);
}

#[test]
fn restart_with_unresolved_launch_marker_never_starts_the_attempt_twice() {
    let (node, root, run) = setup();
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding { project: run.project.clone(),
        source_sha: run.source_sha.clone(), destination: run.destination.clone(), recipe_sha, limits: run.permit.limits.clone() }, u64::MAX).unwrap();
    let request = start(&run, approval);
    assert!(matches!(node.handle(request.clone()), Response::Accepted { .. }));
    assert_eq!(node.backend().starts.get(), 1);
    drop(node);
    let source = root.join("bare.git");
    let config = Config { version: 1, machine: "machine-1".into(), projects: [
        (run.project.clone(), aether_node::ProjectPolicy { source_bare: source, full: true, release: true })].into_iter().collect() };
    let restarted = Node::new(config, root.join("state"), FakeBackend { starts: Cell::new(0), active: Cell::new(false) }).unwrap();
    assert!(matches!(restarted.handle(request), Response::Status { state, .. } if state == "uncertain"));
    assert_eq!(restarted.backend().starts.get(), 0);
    drop(restarted); let _ = fs::remove_dir_all(root);
}

#[test]
fn cancel_before_start_leaves_tombstone_and_stale_epoch_is_denied() {
    let (node, root, run) = setup();
    let response = node.handle(Request::Cancel { v: 1, rid: 2, run: run.id.clone(), attempt: 1, epoch: 1, mode: CancelMode::Stop, grace_s: 1 });
    assert!(matches!(response, Response::Cancelled { .. }));
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding { project: run.project.clone(),
        source_sha: run.source_sha.clone(), destination: run.destination.clone(), recipe_sha, limits: run.permit.limits.clone() }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Refused { .. }));
    let stale = node.handle(Request::Status { v: 1, rid: 3, run: run.id, attempt: 1, epoch: 0 });
    assert!(matches!(stale, Response::Denied { .. }));
    assert_eq!(node.backend().starts.get(), 0);
    drop(node); let _ = fs::remove_dir_all(root);
}
