use aether_node::{Backend, CancelMode, Config, Node, Request, Response};
use aether_run::{Approval, ApprovalBinding, Effects, Limits, Permit, Recipe, RecipeKind,
    RecipeSource, RetryBudget, Run, Step};
use std::{cell::Cell, fs::{self, OpenOptions, Permissions}, io::Cursor, os::unix::{fs::PermissionsExt, io::AsRawFd}, path::Path, path::PathBuf, sync::atomic::{AtomicUsize, Ordering}};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct FakeBackend { starts: Cell<u32>, cancels: Cell<u32>, active: Cell<bool>, viable: Cell<bool>, environment_ready: Cell<bool>, capacity_ready: Cell<bool>, idle_timeout: Cell<bool>, deadline_timeout: Cell<bool>, boot: Cell<u8>, state_dir: PathBuf }
impl Backend for FakeBackend {
    fn boot_identity(&self) -> Result<String, String> { Ok(((b'a' + self.boot.get()) as char).to_string().repeat(32)) }
    fn systemd_persistent(&self) -> bool { self.viable.get() }
    fn validate_environment(&self, _project: &str) -> Result<(), String> { if self.environment_ready.get() { Ok(()) } else { Err("toolchain fingerprint is missing".into()) } }
    fn validate_target_space(&self, _path: &Path) -> Result<(), String> { if self.capacity_ready.get() { Ok(()) } else { Err("target volume has less than 40 GiB free".into()) } }
    fn validate_source(&self, _repo: &Path, _commit: &str) -> Result<(), String> { Ok(()) }
    fn materialize(&self, _repo: &Path, _commit: &str, _checkout: &Path) -> Result<(), String> { Ok(()) }
    fn unit_state(&self, _unit: &str) -> Result<aether_node::UnitState, String> { Ok(if self.active.get() { aether_node::UnitState::Active } else { aether_node::UnitState::Inactive }) }
    fn start(&self, _unit: &str, _seconds: u64, _exe: &Path, _run: &str, _attempt: u32, _workdir: &Path) -> Result<(), String> {
        assert!(lock_is_available(&self.state_dir), "start callback must not run while the serve lock is held");
        self.starts.set(self.starts.get() + 1); self.active.set(true); Ok(())
    }
    fn run_recipe(&self, run: &Run, attempt: u32, checkout: &Path, seconds: u64, _: fs::File)
        -> Result<aether_node::RecipeOutcome, String>
    {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(run.recipe.name, "full");
        assert_eq!(attempt, 1);
        assert!(seconds > 0 && seconds <= run.permit.limits.time_secs.min(run.recipe.limits.time_secs));
        assert!(lock_is_available(&self.state_dir));
        let state: serde_json::Value = serde_json::from_slice(
            &fs::read(checkout.parent().unwrap().join("state.json")).unwrap()).unwrap();
        assert_eq!(state["state"], "running");
        if self.idle_timeout.get() { return Ok(aether_node::RecipeOutcome::IdleTimedOut); }
        if self.deadline_timeout.get() { return Ok(aether_node::RecipeOutcome::PermitTimedOut); }
        Ok(aether_node::RecipeOutcome::Exited(std::process::ExitStatus::from_raw(0)))
    }
    fn cancel(&self, _unit: &str, _grace_s: u32) -> Result<(), String> {
        assert!(lock_is_available(&self.state_dir), "cancel callback must not run while the serve lock is held");
        self.cancels.set(self.cancels.get() + 1); self.active.set(false); Ok(())
    }
}

fn lock_is_available(state_dir: &Path) -> bool {
    let Ok(file) = OpenOptions::new().read(true).write(true).open(state_dir.join("serve.lock")) else { return false; };
    let acquired = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) == 0 };
    if acquired { let _ = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_UN) }; }
    acquired
}

fn temp_dir(label: &str) -> PathBuf {
    loop {
        let path = std::env::temp_dir().join(format!("aether-node-{label}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        match fs::create_dir(&path) {
            Ok(()) => { fs::set_permissions(&path, Permissions::from_mode(0o700)).unwrap(); return path; },
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("create isolated test dir: {error}"),
        }
    }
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
    let policy = aether_node::ProjectPolicy { source_bare: source, allow_import: false, full: true, release: true, release_windows: false };
    let config = Config { version: 1, machine: "machine-1".into(), projects: [
        (project, policy.clone()), ("c".repeat(64), policy)].into_iter().collect() };
    let state_dir = root.join("state");
    let node = Node::new(config, state_dir.clone(), FakeBackend { starts: Cell::new(0), cancels: Cell::new(0), active: Cell::new(false), viable: Cell::new(true), environment_ready: Cell::new(true), capacity_ready: Cell::new(true), idle_timeout: Cell::new(false), deadline_timeout: Cell::new(false), boot: Cell::new(1), state_dir }).unwrap();
    (node, root, run)
}

fn preflight_busy(node: &Node<FakeBackend>, run: &Run) -> bool {
    let spec = serde_json::to_string(run).unwrap();
    let response = node.handle(Request::Preflight {
        v: 1,
        rid: 91,
        run: run.id.clone(),
        attempt: 1,
        epoch: run.epoch,
        spec_sha: aether_run::sha256(spec.as_bytes()),
        spec,
    }).to_value();
    response["result"]["busy"].as_bool().unwrap()
}

fn node_with_projects(root: &Path, state_dir: &Path, projects: &[&str]) -> Node<FakeBackend> {
    let source = root.join("bare.git");
    let policy = aether_node::ProjectPolicy { source_bare: source, allow_import: false, full: true, release: true, release_windows: false };
    let config = Config {
        version: 1,
        machine: "machine-1".into(),
        projects: projects.iter().map(|project| ((*project).to_owned(), policy.clone())).collect(),
    };
    Node::new(config, state_dir.to_path_buf(), FakeBackend {
        starts: Cell::new(0),
        cancels: Cell::new(0),
        active: Cell::new(false),
        viable: Cell::new(true),
        environment_ready: Cell::new(true),
        capacity_ready: Cell::new(true),
        idle_timeout: Cell::new(false),
        deadline_timeout: Cell::new(false),
        boot: Cell::new(1),
        state_dir: state_dir.to_path_buf(),
    }).unwrap()
}

fn start(run: &Run, approval: Approval) -> Request {
    start_with_queue(run, approval, false)
}

fn start_with_queue(run: &Run, approval: Approval, queue: bool) -> Request {
    let spec = serde_json::to_string(run).unwrap();
    Request::Start { v: 1, rid: 1, run: run.id.clone(), attempt: 1, epoch: 1,
        spec_sha: aether_run::sha256(spec.as_bytes()), spec, approval, queue }
}

#[test]
fn sealed_terminal_receipt_releases_capacity_after_project_retirement_without_reauthorizing_it() {
    let (node, root, retired_run) = setup();
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&retired_run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&retired_run).unwrap().as_bytes(), ApprovalBinding {
        project: retired_run.project.clone(), source_sha: retired_run.source_sha.clone(),
        destination: retired_run.destination.clone(), recipe_sha, limits: retired_run.permit.limits.clone(),
    }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&retired_run, approval)), Response::Accepted { .. }));
    assert_eq!(node.exec_attempt(&retired_run.id, 1).unwrap(), 0);
    drop(node);

    let state_dir = root.join("state");
    let replacement = "c".repeat(64);
    let node = node_with_projects(&root, &state_dir, &[&replacement]);
    let mut next_run = retired_run.clone();
    next_run.id = "1123456789abcdef0123456789abcdef".into();
    next_run.project = replacement;
    next_run.permit.run = next_run.id.clone();
    assert!(!preflight_busy(&node, &next_run), "a valid terminal receipt is policy-independent capacity proof");

    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&next_run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&next_run).unwrap().as_bytes(), ApprovalBinding {
        project: next_run.project.clone(), source_sha: next_run.source_sha.clone(),
        destination: next_run.destination.clone(), recipe_sha, limits: next_run.permit.limits.clone(),
    }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&next_run, approval)), Response::Accepted { .. }));

    let mut retired = retired_run;
    retired.id = "3123456789abcdef0123456789abcdef".into();
    retired.permit.run = retired.id.clone();
    let spec = serde_json::to_string(&retired).unwrap();
    let revoked_approval = Approval::bind(spec.as_bytes(), ApprovalBinding {
        project: retired.project.clone(), source_sha: retired.source_sha.clone(),
        destination: retired.destination.clone(),
        recipe_sha: aether_run::sha256(&serde_json::to_vec(&retired.recipe).unwrap()),
        limits: retired.permit.limits.clone(),
    }, u64::MAX).unwrap();
    let denied = node.handle(start(&retired, revoked_approval));
    assert!(matches!(denied, Response::Denied { reason, .. } if reason == "project_not_allowed"));
    assert_eq!(node.backend().starts.get(), 1, "capacity proof cannot authorize a retired project");
    drop(node);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn retired_policy_attempts_without_valid_terminal_receipt_and_active_attempts_still_block() {
    let (node, root, run) = setup();
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding {
        project: run.project.clone(), source_sha: run.source_sha.clone(),
        destination: run.destination.clone(), recipe_sha, limits: run.permit.limits.clone(),
    }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Accepted { .. }));
    drop(node);

    let state_dir = root.join("state");
    let replacement = "c".repeat(64);
    let node = node_with_projects(&root, &state_dir, &[&replacement]);
    let mut next_run = run.clone();
    next_run.id = "2123456789abcdef0123456789abcdef".into();
    next_run.project = replacement;
    next_run.permit.run = next_run.id.clone();
    assert!(preflight_busy(&node, &next_run), "an active attempt without terminal proof remains blocking");
    drop(node);

    let receipt = root.join("state/runs").join(&run.id).join("1/receipt.json");
    fs::write(&receipt, r#"{"version":1,"run":"0123456789abcdef0123456789abcdef","attempt":1,"epoch":1,"outcome":"ok","exit_code":0,"at_ms":1,"spec_sha":"0000000000000000000000000000000000000000000000000000000000000000"}"#).unwrap();
    fs::set_permissions(&receipt, Permissions::from_mode(0o600)).unwrap();
    let node = node_with_projects(&root, &state_dir, &[&"c".repeat(64)]);
    assert!(preflight_busy(&node, &next_run), "receipt identity mismatch must remain blocking");
    let digest = aether_run::sha256(&serde_json::to_vec(&run).unwrap());
    for (outcome, exit_code) in [("ok", Some(1)), ("ok", None), ("failed", Some(0)), ("lost", Some(0))] {
        fs::write(&receipt, serde_json::to_vec(&serde_json::json!({
            "version":1, "run":run.id, "attempt":1, "epoch":1, "outcome":outcome,
            "exit_code":exit_code, "at_ms":1, "spec_sha":digest
        })).unwrap()).unwrap();
        assert!(preflight_busy(&node, &next_run), "inconsistent {outcome} / {exit_code:?} is not terminal proof");
    }
    drop(node);

    fs::remove_file(&receipt).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("state/runs").join(&run.id).join("1/spec.json"), &receipt).unwrap();
        let node = node_with_projects(&root, &state_dir, &[&"c".repeat(64)]);
        assert!(preflight_busy(&node, &next_run), "a symlink is not terminal proof");
        drop(node);
        fs::remove_file(&receipt).unwrap();
    }
    let node = node_with_projects(&root, &state_dir, &[&"c".repeat(64)]);
    assert!(preflight_busy(&node, &next_run), "missing terminal proof must remain blocking");
    drop(node);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn build_preflight_reports_readiness_without_reserving_or_running_an_attempt() {
    let (node, root, run) = setup();
    let spec = serde_json::to_string(&run).unwrap();
    let response = node.handle(Request::Preflight {
        v: 1,
        rid: 17,
        run: run.id.clone(),
        attempt: 1,
        epoch: run.epoch,
        spec_sha: aether_run::sha256(spec.as_bytes()),
        spec,
    }).to_value();

    assert_eq!(response["rid"], 17);
    assert_eq!(response["ok"], true);
    let result = &response["result"];
    assert_eq!(result.as_object().unwrap().len(), 16);
    assert_eq!(result["run"], run.id);
    assert_eq!(result["attempt"], 1);
    assert_eq!(result["epoch"], run.epoch);
    assert_eq!(result["spec_sha"], aether_run::sha256(serde_json::to_string(&run).unwrap().as_bytes()));
    assert_eq!(result["machine"], "machine-1");
    assert_eq!(result["project"], run.project);
    assert_eq!(result["commit"], run.source_sha);
    assert_eq!(result["recipe"], "full");
    assert_eq!(result["environment"], "ok");
    assert_eq!(result["systemd"], true);
    assert_eq!(result["space"], true);
    assert_eq!(result["source"], true, "the fake backend accepts the fixture source");
    assert_eq!(result["busy"], false);
    assert_eq!(result["active_builds"], 0);
    assert_eq!(result["queued_builds"], 0);
    assert_eq!(result["max_builds"], 2);

    node.backend().capacity_ready.set(false);
    node.backend().environment_ready.set(false);
    node.backend().viable.set(false);
    let spec = serde_json::to_string(&run).unwrap();
    let response = node.handle(Request::Preflight {
        v: 1, rid: 18, run: run.id.clone(), attempt: 1, epoch: run.epoch,
        spec_sha: aether_run::sha256(spec.as_bytes()), spec,
    }).to_value();
    assert_eq!(response["result"]["space"], false);
    assert_eq!(response["result"]["systemd"], false);
    assert_eq!(response["result"]["environment"], "cache_unavailable");
    assert_eq!(node.backend().starts.get(), 0);
    assert!(!root.join("state/runs").join(&run.id).exists());
    drop(node);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn build_preflight_rejects_invalid_spec_before_readiness_probes() {
    let (node, root, mut run) = setup();
    run.destination = "another-machine".into();
    let spec = serde_json::to_string(&run).unwrap();
    let response = node.handle(Request::Preflight {
        v: 1,
        rid: 18,
        run: run.id.clone(),
        attempt: 1,
        epoch: run.epoch,
        spec_sha: aether_run::sha256(spec.as_bytes()),
        spec,
    }).to_value();

    assert_eq!(response["ok"], false);
    assert_eq!(response["error"]["reason"], "invalid_run_state");
    run.destination = "machine-1".into();
    run.permit.deadline_ms = 1;
    let spec = serde_json::to_string(&run).unwrap();
    let expired = node.handle(Request::Preflight {
        v: 1, rid: 19, run: run.id.clone(), attempt: 1, epoch: run.epoch,
        spec_sha: aether_run::sha256(spec.as_bytes()), spec,
    }).to_value();
    assert_eq!(expired["error"]["reason"], "permit_expired");
    assert_eq!(node.backend().starts.get(), 0);
    assert!(!root.join("state/runs").join(&run.id).exists());
    drop(node);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn confirmed_idle_timeout_is_a_terminal_non_test_receipt_and_replays_exactly() {
    let (node, root, mut run) = setup();
    run.recipe.limits.idle_secs = Some(900);
    run.permit.limits.idle_secs = Some(900);
    run.recipe.limits.time_secs = 9_000;
    run.permit.limits.time_secs = 9_000;
    node.backend().idle_timeout.set(true);
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding {
        project: run.project.clone(), source_sha: run.source_sha.clone(), destination: run.destination.clone(),
        recipe_sha, limits: run.permit.limits.clone(),
    }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Accepted { .. }));

    assert_eq!(node.exec_attempt(&run.id, 1).unwrap(), 1);
    let first = node.handle(Request::Status { v: 1, rid: 2, run: run.id.clone(), attempt: 1, epoch: 1 }).to_value();
    let second = node.handle(Request::Status { v: 1, rid: 3, run: run.id.clone(), attempt: 1, epoch: 1 }).to_value();
    for reply in [&first, &second] {
        assert_eq!(reply["result"]["state"], "ended");
        assert_eq!(reply["result"]["outcome"], "timed_out");
        assert_eq!(reply["result"].get("exit_code"), Some(&serde_json::Value::Null));
    }
    let receipt: serde_json::Value = serde_json::from_slice(&fs::read(root.join("state/runs").join(&run.id).join("1/receipt.json")).unwrap()).unwrap();
    assert_eq!(receipt["outcome"], "timed_out");
    assert_eq!(receipt.get("exit_code"), Some(&serde_json::Value::Null));
    let mut forged = receipt;
    forged["exit_code"] = serde_json::json!(0);
    fs::write(root.join("state/runs").join(&run.id).join("1/receipt.json"), forged.to_string()).unwrap();
    assert!(matches!(node.handle(Request::Status { v: 1, rid: 4, run: run.id.clone(), attempt: 1, epoch: 1 }), Response::Conflict { .. }));
    drop(node); let _ = fs::remove_dir_all(root);
}

#[test]
fn confirmed_permit_timeout_is_terminal_without_a_success_exit_code() {
    let (node, root, run) = setup();
    node.backend().deadline_timeout.set(true);
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding {
        project: run.project.clone(), source_sha: run.source_sha.clone(), destination: run.destination.clone(),
        recipe_sha, limits: run.permit.limits.clone(),
    }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Accepted { .. }));
    assert_eq!(node.exec_attempt(&run.id, 1).unwrap(), 1);
    let reply = node.handle(Request::Status { v: 1, rid: 2, run: run.id.clone(), attempt: 1, epoch: 1 }).to_value();
    assert_eq!(reply["result"]["outcome"], "permit_elapsed");
    assert!(reply["result"]["exit_code"].is_null());
    drop(node);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn storage_inventory_requires_a_sealed_terminal_attempt_and_returns_only_typed_local_facts() {
    let (node, root, run) = setup();
    let spec = serde_json::to_string(&run).unwrap();
    let spec_sha = aether_run::sha256(spec.as_bytes());
    let approval = Approval::bind(spec.as_bytes(), ApprovalBinding {
        project: run.project.clone(), source_sha: run.source_sha.clone(), destination: run.destination.clone(),
        recipe_sha: aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap()), limits: run.permit.limits.clone(),
    }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Accepted { .. }));

    let premature = node.handle(Request::Storage {
        v: 1, rid: 31, run: run.id.clone(), attempt: 1, epoch: run.epoch, spec_sha: spec_sha.clone(),
    }).to_value();
    assert_eq!(premature["ok"], false);
    assert_eq!(premature["error"]["reason"], "attempt_not_terminal");

    assert_eq!(node.exec_attempt(&run.id, 1).unwrap(), 0);
    let reply = node.handle(Request::Storage {
        v: 1, rid: 32, run: run.id.clone(), attempt: 1, epoch: run.epoch, spec_sha: spec_sha.clone(),
    }).to_value();
    assert_eq!(reply["rid"], 32);
    assert_eq!(reply["ok"], true);
    let result = &reply["result"];
    assert_eq!(result["run"], run.id);
    assert_eq!(result["spec_sha"], spec_sha);
    assert_eq!(result["recipe"], "full");
    assert_eq!(result["disk_floor"], "met");
    assert_eq!(result["checkout"], "present");
    // exec_attempt creates the private output sink, even for the silent fake.
    assert_eq!(result["log_bytes"], 0);
    assert!(result["release_files"].is_null());
    assert!(result.get("path").is_none() && result.get("log").is_none());

    let wrong = node.handle(Request::Storage {
        v: 1, rid: 33, run: run.id.clone(), attempt: 1, epoch: run.epoch, spec_sha: "f".repeat(64),
    }).to_value();
    assert_eq!(wrong["ok"], false);
    assert_eq!(wrong["error"]["reason"], "attempt_identity_mismatch");

    let dir = root.join("state/runs").join(&run.id).join("1");
    fs::hard_link(dir.join("output.log"), dir.join("second")).unwrap();
    fs::rename(dir.join("checkout"), dir.join("original")).unwrap();
    std::os::unix::fs::symlink(dir.join("original"), dir.join("checkout")).unwrap();
    node.backend().capacity_ready.set(false);
    let unsafe_paths = node.handle(Request::Storage {
        v: 1, rid: 34, run: run.id.clone(), attempt: 1, epoch: run.epoch, spec_sha,
    }).to_value();
    assert_eq!(unsafe_paths["result"]["disk_floor"], "not_confirmed");
    assert_eq!(unsafe_paths["result"]["checkout"], "unknown");
    assert!(unsafe_paths["result"]["log_bytes"].is_null());
    assert_eq!(node.backend().starts.get(), 1);
    assert!(dir.join("original").is_dir());
    drop(node);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn the_end_of_a_log_is_read_only_after_the_attempt_and_with_its_whole_identity() {
    let (node, root, run) = setup();
    let spec = serde_json::to_string(&run).unwrap();
    let spec_sha = aether_run::sha256(spec.as_bytes());
    let approval = Approval::bind(spec.as_bytes(), ApprovalBinding {
        project: run.project.clone(), source_sha: run.source_sha.clone(), destination: run.destination.clone(),
        recipe_sha: aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap()), limits: run.permit.limits.clone(),
    }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Accepted { .. }));
    let log = |spec_sha: &str| node.handle(Request::Log {
        v: 1, rid: 41, run: run.id.clone(), attempt: 1, epoch: run.epoch, spec_sha: spec_sha.into(),
    }).to_value();
    assert_eq!(log(&spec_sha)["error"]["reason"], "attempt_not_terminal");

    assert_eq!(node.exec_attempt(&run.id, 1).unwrap(), 0);
    let path = root.join("state/runs").join(&run.id).join("1/output.log");
    fs::write(&path, "error[E0425]: \u{1b}ñ\r\n  Tests fallidos: a::b\n").unwrap();
    assert_eq!(log(&spec_sha), serde_json::json!({"rid":41,"ok":true,"result":{
        "run":run.id, "attempt":1, "epoch":run.epoch, "spec_sha":spec_sha,
        "text":"error[E0425]: ñ\n  Tests fallidos: a::b\n", "cut":false,
    }}));
    assert_eq!(log(&"f".repeat(64))["error"]["reason"], "attempt_identity_mismatch");

    fs::write(&path, format!("{}\nlast\n", "x".repeat(300 * 1024))).unwrap();
    let long = log(&spec_sha);
    assert_eq!((&long["result"]["text"], &long["result"]["cut"]), (&serde_json::json!("last\n"), &serde_json::json!(true)));
    fs::hard_link(&path, root.join("second")).unwrap();
    assert_eq!(log(&spec_sha)["error"]["reason"], "log_unavailable");
    drop(node);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn mismatched_idle_limits_are_refused_and_legacy_none_remains_valid() {
    let (node, root, mut run) = setup();
    run.recipe.limits.idle_secs = Some(900);
    run.recipe.limits.time_secs = 9_000;
    run.permit.limits.time_secs = 9_000;
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding {
        project: run.project.clone(), source_sha: run.source_sha.clone(), destination: run.destination.clone(),
        recipe_sha, limits: run.permit.limits.clone(),
    }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Denied { .. }));
    drop(node); let _ = fs::remove_dir_all(root);

    let (legacy, root, run) = setup();
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding {
        project: run.project.clone(), source_sha: run.source_sha.clone(), destination: run.destination.clone(),
        recipe_sha, limits: run.permit.limits.clone(),
    }, u64::MAX).unwrap();
    assert!(matches!(legacy.handle(start(&run, approval)), Response::Accepted { .. }));
    drop(legacy); let _ = fs::remove_dir_all(root);
}

#[test]
fn probe_reports_build_capabilities_and_machine_identity() {
    let (node, root, _) = setup();
    let before_hello = node.handle(Request::Probe { v: 1, rid: 7 }).to_value();
    assert_eq!(before_hello["error"]["reason"], "state_changed");
    let hello = node.handle(Request::Hello { v: 1, rid: 8 }).to_value();
    assert_eq!(hello["ok"], true);
    for op in ["storage", "log", "sources", "usage"] { assert!(hello["result"]["caps"].as_array().unwrap().iter().any(|cap| cap == op), "{op}"); }
    let usage = node.handle(serde_json::from_str(r#"{"op":"usage","v":1,"rid":10}"#).unwrap()).to_value();
    assert_eq!((&usage["rid"], &usage["ok"], &usage["result"]["machine"]), (&serde_json::json!(10), &serde_json::json!(true), &serde_json::json!("machine-1")));
    assert!(usage["result"]["memory_mib"].as_u64().is_some_and(|mib| mib > 0), "{usage}");
    assert!(serde_json::from_str::<Request>(r#"{"op":"usage","v":1,"rid":10,"path":"/"}"#).is_err());
    let value = node.handle(Request::Probe { v: 1, rid: 9 }).to_value();
    let result = &value["result"];
    for key in ["state_id", "boot_id"] {
        assert_eq!(result[key].as_str().unwrap().len(), 64);
        assert_eq!(result[key], hello["result"][key]);
    }
    assert!(result["now_ms"].as_u64().unwrap() > 0);
    let state = result["state_id"].as_str().unwrap();
    let expected = aether_run::sha256(format!("aether-node-boot-v1:{}:{state}", "b".repeat(32)).as_bytes());
    assert_eq!(result["boot_id"], expected);
    assert_eq!(result["role"], "build");
    assert_eq!(result["machine"], "machine-1");
    assert_eq!(result["systemd_persistent"], true);
    assert!(result["memory_mib"].as_u64().is_some());
    assert!(result["tools"].as_array().is_some());
    drop(node); let _ = fs::remove_dir_all(root);
}

#[test]
fn nonviable_worker_fails_closed_before_preparing_an_attempt() {
    let (node, root, run) = setup();
    node.backend().viable.set(false);
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding { project: run.project.clone(),
        source_sha: run.source_sha.clone(), destination: run.destination.clone(), recipe_sha, limits: run.permit.limits.clone() }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Denied { reason, .. } if reason == "worker_not_viable"));
    assert_eq!(node.backend().starts.get(), 0);
    assert!(!root.join("state/runs").join(&run.id).exists());
    drop(node); let _ = fs::remove_dir_all(root);
}

#[test]
fn missing_environment_fingerprint_is_reported_before_reservation_or_dispatch() {
    let (node, root, run) = setup();
    node.backend().environment_ready.set(false);
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding { project: run.project.clone(),
        source_sha: run.source_sha.clone(), destination: run.destination.clone(), recipe_sha, limits: run.permit.limits.clone() }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Denied { reason, .. } if reason.contains("toolchain fingerprint is missing")));
    assert_eq!(node.backend().starts.get(), 0);
    assert!(!root.join("state/runs").join(&run.id).exists());
    drop(node); let _ = fs::remove_dir_all(root);
}

#[test]
fn explicit_status_returns_only_bound_fixed_build_progress() {
    let (node, root, run) = setup();
    let spec = serde_json::to_string(&run).unwrap();
    let spec_sha = aether_run::sha256(spec.as_bytes());
    let approval = Approval::bind(spec.as_bytes(), ApprovalBinding { project: run.project.clone(), source_sha: run.source_sha.clone(),
        destination: run.destination.clone(), recipe_sha: aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap()),
        limits: run.permit.limits.clone() }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Accepted { .. }));
    let attempt = root.join("state/runs").join(&run.id).join("1");
    fs::write(attempt.join("state.json"), r#"{"version":1,"state":"running","desired":"run","at_ms":1}"#).unwrap();
    fs::write(attempt.join("output.log"), b"safe bytes").unwrap();
    fs::write(attempt.join("progress.json"), serde_json::json!({"version":1,"run":run.id,"attempt":1,
        "epoch":run.epoch,"spec_sha":spec_sha,"step":"cargo_fetch_2"}).to_string()).unwrap();
    for name in ["state.json","output.log","progress.json"] { fs::set_permissions(attempt.join(name),Permissions::from_mode(0o600)).unwrap(); }
    node.backend().active.set(true);
    let response = node.handle(Request::Status { v:1, rid:9, run:run.id.clone(), attempt:1, epoch:run.epoch }).to_value();
    assert_eq!(response["result"]["progress"]["step"], "cargo_fetch_2");
    assert_eq!(response["result"]["progress"]["log_bytes"], 10);
    assert_eq!(response["result"]["progress"]["capped"], false);
    drop(node); let _ = fs::remove_dir_all(root);
}

#[test]
fn malformed_or_fifo_progress_sidecars_do_not_block_explicit_status() {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let (node, root, run) = setup();
    let spec = serde_json::to_string(&run).unwrap();
    let approval = Approval::bind(spec.as_bytes(), ApprovalBinding { project: run.project.clone(), source_sha: run.source_sha.clone(),
        destination: run.destination.clone(), recipe_sha: aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap()),
        limits: run.permit.limits.clone() }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Accepted { .. }));
    let attempt = root.join("state/runs").join(&run.id).join("1");
    fs::write(attempt.join("state.json"), r#"{"version":1,"state":"running","desired":"run","at_ms":1}"#).unwrap();
    fs::write(attempt.join("output.log"), b"").unwrap();
    for name in ["state.json","output.log"] { fs::set_permissions(attempt.join(name),Permissions::from_mode(0o600)).unwrap(); }
    node.backend().active.set(true);
    let sidecar = attempt.join("progress.json");
    let path = CString::new(sidecar.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    let response = node.handle(Request::Status { v:1, rid:10, run:run.id.clone(), attempt:1, epoch:run.epoch }).to_value();
    assert!(response["result"].get("progress").is_none());
    fs::remove_file(&sidecar).unwrap();
    fs::write(&sidecar, b"not json").unwrap();
    fs::set_permissions(&sidecar,Permissions::from_mode(0o600)).unwrap();
    let response = node.handle(Request::Status { v:1, rid:11, run:run.id.clone(), attempt:1, epoch:run.epoch }).to_value();
    assert!(response["result"].get("progress").is_none());
    drop(node); let _ = fs::remove_dir_all(root);
}

#[test]
fn insufficient_target_space_is_denied_before_any_attempt_is_prepared() {
    let (node, root, run) = setup();
    node.backend().capacity_ready.set(false);
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding { project: run.project.clone(),
        source_sha: run.source_sha.clone(), destination: run.destination.clone(), recipe_sha, limits: run.permit.limits.clone() }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Denied { reason, .. } if reason == "target_volume_below_safe_free_space"));
    assert_eq!(node.backend().starts.get(), 0);
    assert!(!root.join("state/runs").join(&run.id).join("1").exists());
    assert!(!root.join("state/runs").join(&run.id).join(".1.pending").exists());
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
    let budget_path = root.join("state/runs").join(&run.id).join("1/budget.json");
    let original_budget = fs::read(&budget_path).expect("the accepted attempt seals its clock budget");
    assert!(matches!(node.handle(request), Response::Accepted { .. }));
    assert_eq!(fs::read(&budget_path).unwrap(), original_budget, "duplicate start never refreshes the deadline origin");
    let mut changed = run.clone(); changed.recipe.title = "different frozen recipe".into();
    let changed_spec = serde_json::to_string(&changed).unwrap();
    let changed_approval = Approval::bind(changed_spec.as_bytes(), ApprovalBinding { project: changed.project.clone(), source_sha: changed.source_sha.clone(),
        destination: changed.destination.clone(), recipe_sha: aether_run::sha256(&serde_json::to_vec(&changed.recipe).unwrap()),
        limits: changed.permit.limits.clone() }, u64::MAX).unwrap();
    let changed_request = Request::Start { v: 1, rid: 4, run: changed.id, attempt: 1, epoch: 1,
        spec_sha: aether_run::sha256(changed_spec.as_bytes()), spec: changed_spec, approval: changed_approval, queue: false };
    assert!(matches!(node.handle(changed_request), Response::Conflict { .. }));
    assert_eq!(node.backend().starts.get(), 1);
    drop(node); let _ = fs::remove_dir_all(root);
}

fn approved_start(run: &Run) -> Request {
    let approval = Approval::bind(&serde_json::to_vec(run).unwrap(), ApprovalBinding {
        project: run.project.clone(),
        source_sha: run.source_sha.clone(),
        destination: run.destination.clone(),
        recipe_sha: aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap()),
        limits: run.permit.limits.clone(),
    }, u64::MAX).unwrap();
    start(run, approval)
}

#[test]
fn shared_or_linked_serve_lock_never_reserves_an_attempt() {
    use std::os::unix::fs::symlink;
    let (node, root, run) = setup();
    let path = root.join("state/serve.lock");
    let other = root.join("other");
    fs::write(&other, b"preserve").unwrap();
    fs::set_permissions(&other, Permissions::from_mode(0o600)).unwrap();

    for kind in ["link", "alias", "public"] {
        match kind {
            "link" => symlink(&other, &path).unwrap(),
            "alias" => fs::hard_link(&other, &path).unwrap(),
            _ => {
                fs::write(&path, b"").unwrap();
                fs::set_permissions(&path, Permissions::from_mode(0o644)).unwrap();
            }
        }
        assert!(matches!(node.handle(approved_start(&run)), Response::Error { reason, .. }
            if reason == "state_busy"));
        assert_eq!(node.backend().starts.get(), 0);
        assert!(!root.join("state/runs").join(&run.id).exists());
        assert_eq!(fs::read(&other).unwrap(), b"preserve");
        fs::remove_file(&path).unwrap();
    }
    assert!(matches!(node.handle(approved_start(&run)), Response::Accepted { .. }));
    assert_eq!(node.backend().starts.get(), 1);
    drop(node);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn invalid_launch_and_preexisting_log_or_state_never_start_or_replace_a_file() {
    use std::os::unix::fs::symlink;
    for kind in ["other-unit", "linked-launch", "missing-receipt-target", "missing-state-target",
        "linked-log", "existing-log"] {
        let (node, root, run) = setup();
        assert!(matches!(node.handle(approved_start(&run)), Response::Accepted { .. }));
        let dir = root.join("state/runs").join(&run.id).join("1");
        let other = root.join("other");
        fs::write(&other, b"preserve").unwrap();
        let launch = dir.join("launch.json");
        match kind {
            "other-unit" => fs::write(&launch, br#"{"version":1,"unit":"other.service","atMs":1}"#).unwrap(),
            "linked-launch" => fs::hard_link(&launch, root.join("other-launch")).unwrap(),
            "missing-receipt-target" => symlink(root.join("absent"), dir.join("receipt.json")).unwrap(),
            "missing-state-target" => symlink(root.join("absent"), dir.join("state.json")).unwrap(),
            "linked-log" => symlink(&other, dir.join("output.log")).unwrap(),
            _ => fs::write(dir.join("output.log"), b"old log").unwrap(),
        }
        assert!(node.exec_attempt(&run.id, 1).is_err(), "{kind}");
        assert_eq!(fs::read(&other).unwrap(), b"preserve");
        if kind == "existing-log" { assert_eq!(fs::read(dir.join("output.log")).unwrap(), b"old log"); }
        for name in ["state.json", "receipt.json"] {
            assert!(!dir.join(name).exists(), "did not admit a worker for {kind}");
            if kind == "missing-state-target" && name == "state.json"
                || kind == "missing-receipt-target" && name == "receipt.json" {
                assert!(dir.join(name).is_symlink());
            }
        }
        drop(node);
        let _ = fs::remove_dir_all(root);
    }
}

#[test]
fn moving_a_sealed_attempt_behind_a_link_cannot_redirect_execution_or_status() {
    let (node, root, run) = setup();
    let request = approved_start(&run);
    assert!(matches!(node.handle(request.clone()), Response::Accepted { .. }));
    let dir = root.join("state/runs").join(&run.id).join("1");
    let moved = root.join("moved");
    fs::rename(&dir, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &dir).unwrap();
    assert!(node.exec_attempt(&run.id, 1).is_err());
    assert!(matches!(node.handle(request), Response::Conflict { .. }));
    let status = Request::Status { v: 1, rid: 2, run: run.id.clone(), attempt: 1, epoch: 1 };
    assert!(matches!(node.handle(status), Response::Conflict { .. }));
    assert_eq!(node.backend().starts.get(), 1);
    assert!(!moved.join("output.log").exists());
    assert!(!moved.join("state.json").exists());
    drop(node);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn duplicate_start_cannot_claim_an_end_if_the_terminal_proof_was_not_saved() {
    let (node, root, run) = setup();
    let request = approved_start(&run);
    assert!(matches!(node.handle(request.clone()), Response::Accepted { .. }));
    let dir = root.join("state/runs").join(&run.id).join("1");
    let state = dir.join("state.json");
    fs::write(&state, br#"{"version":1,"state":"running","desired":"run","at_ms":1}"#).unwrap();
    fs::set_permissions(&state, Permissions::from_mode(0o600)).unwrap();
    node.backend().active.set(false);
    fs::write(dir.join(".receipt.json.new"), b"partial").unwrap();
    let status = Request::Status { v: 1, rid: 2, run: run.id.clone(), attempt: 1, epoch: 1 };
    for operation in [request, status] {
        assert!(matches!(node.handle(operation), Response::Error { reason, .. }
            if reason == "terminal_receipt_write_failed"));
        assert!(!dir.join("receipt.json").exists());
        assert_eq!(fs::read(dir.join(".receipt.json.new")).unwrap(), b"partial");
    }
    assert_eq!(node.backend().starts.get(), 1);
    drop(node);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_second_link_to_the_exact_saved_spec_blocks_worker_admission() {
    let (node, root, run) = setup();
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding {
        project: run.project.clone(), source_sha: run.source_sha.clone(), destination: run.destination.clone(),
        recipe_sha, limits: run.permit.limits.clone(),
    }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Accepted { .. }));
    let attempt = root.join("state/runs").join(&run.id).join("1");
    fs::hard_link(attempt.join("spec.json"), root.join("other-spec.json")).unwrap();
    assert!(node.exec_attempt(&run.id, 1).is_err());
    assert!(!attempt.join("state.json").exists());
    assert!(!attempt.join("receipt.json").exists());
    assert_eq!(node.backend().starts.get(), 1);
    drop(node);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn build_attempt_with_missing_or_corrupt_budget_never_enters_running_state() {
    for corrupt in [false, true] {
        let (node, root, run) = setup();
        let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
        let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding {
            project: run.project.clone(), source_sha: run.source_sha.clone(), destination: run.destination.clone(),
            recipe_sha, limits: run.permit.limits.clone(),
        }, u64::MAX).unwrap();
        assert!(matches!(node.handle(start(&run, approval)), Response::Accepted { .. }));
        let attempt = root.join("state/runs").join(&run.id).join("1");
        let budget = attempt.join("budget.json");
        if corrupt { fs::write(&budget, b"not-json").unwrap(); } else { fs::remove_file(&budget).unwrap(); }
        assert!(node.exec_attempt(&run.id, 1).is_err());
        assert!(!attempt.join("state.json").exists(), "invalid budget fails before worker execution state is published");
        assert!(!attempt.join("receipt.json").exists(), "invalid budget cannot manufacture a completion receipt");
        drop(node);
        let _ = fs::remove_dir_all(root);
    }
}

#[test]
fn a_build_budget_from_another_boot_is_refused_before_running_state() {
    let (node, root, run) = setup();
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding {
        project: run.project.clone(), source_sha: run.source_sha.clone(), destination: run.destination.clone(),
        recipe_sha, limits: run.permit.limits.clone(),
    }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Accepted { .. }));
    node.backend().boot.set(2);
    let attempt = root.join("state/runs").join(&run.id).join("1");
    assert!(node.exec_attempt(&run.id, 1).is_err());
    assert!(!attempt.join("state.json").exists());
    drop(node);
    let _ = fs::remove_dir_all(root);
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
        (run.project.clone(), aether_node::ProjectPolicy { source_bare: source, allow_import: false, full: true, release: true, release_windows: false })].into_iter().collect() };
    let state_dir = root.join("state");
    let restarted = Node::new(config, state_dir.clone(), FakeBackend { starts: Cell::new(0), cancels: Cell::new(0), active: Cell::new(false), viable: Cell::new(true), environment_ready: Cell::new(true), capacity_ready: Cell::new(true), idle_timeout: Cell::new(false), deadline_timeout: Cell::new(false), boot: Cell::new(1), state_dir }).unwrap();
    assert!(matches!(restarted.handle(request), Response::Status { state, .. } if state == "uncertain"));
    assert_eq!(restarted.backend().starts.get(), 0);
    drop(restarted); let _ = fs::remove_dir_all(root);
}

#[test]
fn cancel_before_start_leaves_tombstone_and_stale_epoch_is_denied() {
    let (node, root, run) = setup();
    let response = node.handle(Request::Cancel { v: 1, rid: 2, run: run.id.clone(), attempt: 1, epoch: 1, mode: CancelMode::Stop, grace_s: 1 });
    assert!(matches!(response, Response::Cancelled { .. }));
    let stale_tombstone = node.handle(Request::Cancel { v: 1, rid: 4, run: run.id.clone(), attempt: 1, epoch: 2, mode: CancelMode::Stop, grace_s: 1 });
    assert!(matches!(stale_tombstone, Response::Denied { .. }));
    assert!(matches!(node.handle(Request::Status { v: 1, rid: 5, run: run.id.clone(), attempt: 1, epoch: 1 }),
        Response::Status { epoch: Some(1), spec_sha: None, outcome: Some(outcome), .. } if outcome == "refused"));
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding { project: run.project.clone(),
        source_sha: run.source_sha.clone(), destination: run.destination.clone(), recipe_sha, limits: run.permit.limits.clone() }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Refused { .. }));
    let stale = node.handle(Request::Status { v: 1, rid: 3, run: run.id, attempt: 1, epoch: 0 });
    assert!(matches!(stale, Response::Denied { .. }));
    assert_eq!(node.backend().starts.get(), 0);
    drop(node); let _ = fs::remove_dir_all(root);
}

#[test]
fn status_proves_persisted_owner_epoch_and_digest() {
    let (node, root, run) = setup();
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding { project: run.project.clone(),
        source_sha: run.source_sha.clone(), destination: run.destination.clone(), recipe_sha, limits: run.permit.limits.clone() }, u64::MAX).unwrap();
    let request = start(&run, approval);
    let spec_sha = match &request { Request::Start { spec_sha, .. } => spec_sha.clone(), _ => unreachable!() };
    assert!(matches!(node.handle(request), Response::Accepted { .. }));
    let status = node.handle(Request::Status { v: 1, rid: 8, run: run.id.clone(), attempt: 1, epoch: 1 });
    assert!(matches!(status, Response::Status { epoch: Some(1), spec_sha: Some(ref digest), .. } if digest == &spec_sha));
    let stale_cancel = node.handle(Request::Cancel { v: 1, rid: 9, run: run.id, attempt: 1, epoch: 2, mode: CancelMode::Stop, grace_s: 1 });
    assert!(matches!(stale_cancel, Response::Denied { .. }));
    drop(node); let _ = fs::remove_dir_all(root);
}

#[test]
fn cancellation_records_stop_before_unlocked_systemd_call() {
    let (node, root, run) = setup();
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding { project: run.project.clone(),
        source_sha: run.source_sha.clone(), destination: run.destination.clone(), recipe_sha, limits: run.permit.limits.clone() }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Accepted { .. }));
    assert!(matches!(node.handle(Request::Cancel { v: 1, rid: 12, run: run.id.clone(), attempt: 1, epoch: 1, mode: CancelMode::Stop, grace_s: 2 }),
        Response::Cancelled { state, .. } if state == "stopping"));
    assert_eq!(node.backend().cancels.get(), 1);
    let status = node.handle(Request::Status { v: 1, rid: 13, run: run.id, attempt: 1, epoch: 1 });
    assert!(matches!(status, Response::Status { state, outcome: Some(outcome), .. } if state == "ended" && outcome == "refused"));
    drop(node); let _ = fs::remove_dir_all(root);
}

#[test]
fn terminal_receipt_must_match_the_persisted_owner() {
    let (node, root, run) = setup();
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding { project: run.project.clone(),
        source_sha: run.source_sha.clone(), destination: run.destination.clone(), recipe_sha, limits: run.permit.limits.clone() }, u64::MAX).unwrap();
    let request = start(&run, approval);
    let spec_sha = match &request { Request::Start { spec_sha, .. } => spec_sha.clone(), _ => unreachable!() };
    assert!(matches!(node.handle(request), Response::Accepted { .. }));
    let attempt = root.join("state/runs").join(&run.id).join("1");
    fs::write(attempt.join("receipt.json"), serde_json::to_vec(&serde_json::json!({"version":1,"run":run.id.clone(),"attempt":1,"epoch":1,
        "outcome":"ok","exit_code":0,"at_ms":1,"spec_sha":spec_sha})).unwrap()).unwrap();
    fs::set_permissions(attempt.join("receipt.json"),Permissions::from_mode(0o600)).unwrap();
    assert!(matches!(node.handle(Request::Status { v: 1, rid: 10, run: run.id.clone(), attempt: 1, epoch: 1 }),
        Response::Status { epoch: Some(1), spec_sha: Some(_), outcome: Some(outcome), exit_code: Some(0), active_secs: None, .. } if outcome == "ok"));
    fs::write(attempt.join("receipt.json"), br#"{"version":1,"run":"0123456789abcdef0123456789abcdef","attempt":1,"epoch":2,"outcome":"ok","exit_code":0,"at_ms":1,"spec_sha":"ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}"#).unwrap();
    assert!(matches!(node.handle(Request::Status { v: 1, rid: 11, run: run.id, attempt: 1, epoch: 1 }),
        Response::Conflict { reason, .. } if reason == "receipt_identity_mismatch"));
    drop(node); let _ = fs::remove_dir_all(root);
}

#[test]
fn two_concurrent_builds_share_node_capacity_and_third_legacy_request_is_refused() {
    let (node, root, run) = setup();
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&run).unwrap().as_bytes(), ApprovalBinding { project: run.project.clone(),
        source_sha: run.source_sha.clone(), destination: run.destination.clone(), recipe_sha, limits: run.permit.limits.clone() }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Accepted { .. }));
    let mut second = run.clone();
    second.id = "fedcba9876543210fedcba9876543210".into();
    second.project = "c".repeat(64);
    second.permit.run = second.id.clone();
    let recipe_sha = aether_run::sha256(&serde_json::to_vec(&second.recipe).unwrap());
    let approval = Approval::bind(serde_json::to_string(&second).unwrap().as_bytes(), ApprovalBinding { project: second.project.clone(),
        source_sha: second.source_sha.clone(), destination: second.destination.clone(), recipe_sha, limits: second.permit.limits.clone() }, u64::MAX).unwrap();
    let source = root.join("bare.git");
    let state_dir = root.join("state");
    let policy = aether_node::ProjectPolicy { source_bare: source, allow_import: false, full: true, release: true, release_windows: false };
    let config = Config { version: 1, machine: "machine-1".into(), projects: [
        ("a".repeat(64), policy.clone()), ("c".repeat(64), policy)].into_iter().collect() };
    let other_process = Node::new(config, state_dir.clone(), FakeBackend { starts: Cell::new(0), cancels: Cell::new(0), active: Cell::new(false), viable: Cell::new(true), environment_ready: Cell::new(true), capacity_ready: Cell::new(true), idle_timeout: Cell::new(false), deadline_timeout: Cell::new(false), boot: Cell::new(1), state_dir }).unwrap();
    // Second build across another project fills slot 2/2.
    assert!(matches!(other_process.handle(start(&second, approval)), Response::Accepted { .. }));
    assert_eq!(node.backend().starts.get(), 1);
    assert_eq!(other_process.backend().starts.get(), 1);

    // Third legacy request (queue=false) is refused with worker_busy while 2/2 are active.
    let mut third = run.clone();
    third.id = "11111111111111111111111111111111".into();
    third.permit.run = third.id.clone();
    assert!(matches!(other_process.handle(approved_start(&third)), Response::Refused { reason, .. } if reason == "worker_busy"));
    assert_eq!(other_process.backend().starts.get(), 1);
    drop(other_process);
    drop(node); let _ = fs::remove_dir_all(root);
}

#[test]
fn fifo_build_queue_caps_at_two_active_promotes_on_finish_cancel_and_reconcile_and_handles_reboots() {
    use std::cell::RefCell;
    use std::collections::BTreeSet;

    struct QueueBackend {
        started: RefCell<Vec<String>>,
        active: RefCell<BTreeSet<String>>,
        capacity_ready: Cell<bool>,
        boot: Cell<u8>,
        state_dir: PathBuf,
    }
    impl Backend for QueueBackend {
        fn boot_identity(&self) -> Result<String, String> { Ok(((b'a' + self.boot.get()) as char).to_string().repeat(32)) }
        fn systemd_persistent(&self) -> bool { true }
        fn validate_target_space(&self, _: &Path) -> Result<(), String> {
            if self.capacity_ready.get() { Ok(()) } else { Err("below 40 GiB".into()) }
        }
        fn validate_source(&self, _: &Path, _: &str) -> Result<(), String> { Ok(()) }
        fn materialize(&self, _: &Path, _: &str, _: &Path) -> Result<(), String> { Ok(()) }
        fn unit_state(&self, unit: &str) -> Result<aether_node::UnitState, String> {
            Ok(if self.active.borrow().contains(unit) { aether_node::UnitState::Active } else { aether_node::UnitState::Inactive })
        }
        fn start(&self, unit: &str, _: u64, _: &Path, run: &str, _: u32, _: &Path) -> Result<(), String> {
            assert!(lock_is_available(&self.state_dir), "backend start must not hold serve.lock");
            self.started.borrow_mut().push(run.to_owned());
            self.active.borrow_mut().insert(unit.to_owned());
            assert!(self.active.borrow().len() <= 2, "never exceed 2 active builds");
            Ok(())
        }
        fn cancel(&self, unit: &str, _: u32) -> Result<(), String> {
            assert!(lock_is_available(&self.state_dir));
            self.active.borrow_mut().remove(unit);
            Ok(())
        }
        fn run_recipe(&self, run: &Run, attempt: u32, _: &Path, _: u64, _: fs::File) -> Result<aether_node::RecipeOutcome, String> {
            use std::os::unix::process::ExitStatusExt;
            let unit = format!("aether-node-{}-{attempt}.service", run.id);
            self.active.borrow_mut().remove(&unit);
            Ok(aether_node::RecipeOutcome::Exited(std::process::ExitStatus::from_raw(0)))
        }
    }

    let root = temp_dir("fifo-queue");
    let source = root.join("bare.git"); fs::create_dir(&source).unwrap();
    let project_a = "a".repeat(64);
    let project_b = "c".repeat(64);
    let policy = aether_node::ProjectPolicy { source_bare: source, allow_import: false, full: true, release: true, release_windows: false };
    let config = Config { version: 1, machine: "machine-1".into(), projects: [(project_a.clone(), policy.clone()), (project_b.clone(), policy)].into_iter().collect() };
    let state_dir = root.join("state");
    let node = Node::new(config, state_dir.clone(), QueueBackend {
        started: RefCell::new(Vec::new()),
        active: RefCell::new(BTreeSet::new()),
        capacity_ready: Cell::new(true),
        boot: Cell::new(1),
        state_dir,
    }).unwrap();

    let make_run = |id: &str, project: &str| {
        let limits = Limits { time_secs: 600, idle_secs: None, log_mb: 16, recheck_secs: None };
        let recipe = Recipe { recipe: 1, name: "full".into(), title: "full".into(), kind: RecipeKind::Task,
            source: Some(RecipeSource::Project), steps: vec![Step { run: vec!["node".into(), "scripts/verify.mjs".into(), "full".into()], cwd: ".".into(), name: None, tests: true }],
            limits: limits.clone(), retry: RetryBudget::default(), effects: Effects::None, recheck: None, outputs: vec![] };
        let permit = Permit { version: 1, run: id.into(), limits, retries: RetryBudget::default(), effects: Effects::None, deadline_ms: u64::MAX };
        Run::new(id, project, "b".repeat(40), "machine-1", "owner-1", recipe, permit).unwrap()
    };
    let queued_start = |run: &Run| {
        let spec = serde_json::to_string(run).unwrap();
        let approval = Approval::bind(spec.as_bytes(), ApprovalBinding {
            project: run.project.clone(), source_sha: run.source_sha.clone(), destination: run.destination.clone(),
            recipe_sha: aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap()), limits: run.permit.limits.clone(),
        }, u64::MAX).unwrap();
        start_with_queue(run, approval, true)
    };

    let r1 = make_run(&"1".repeat(32), &project_a);
    let r2 = make_run(&"2".repeat(32), &project_b);
    let r3 = make_run(&"3".repeat(32), &project_a);
    let r4 = make_run(&"4".repeat(32), &project_b);
    let r5 = make_run(&"5".repeat(32), &project_a);

    assert!(matches!(node.handle(queued_start(&r1)), Response::Accepted { .. }));
    assert!(matches!(node.handle(queued_start(&r2)), Response::Accepted { .. }));
    assert!(matches!(node.handle(queued_start(&r3)), Response::Queued { queue_position: 1, active_builds: 2, max_builds: 2, duplicate: false, .. }));
    // Idempotent duplicate start while queued returns duplicate=true with same position.
    assert!(matches!(node.handle(queued_start(&r3)), Response::Queued { queue_position: 1, duplicate: true, .. }));
    assert!(matches!(node.handle(queued_start(&r4)), Response::Queued { queue_position: 2, active_builds: 2, max_builds: 2, .. }));
    assert!(matches!(node.handle(queued_start(&r5)), Response::Queued { queue_position: 3, active_builds: 2, max_builds: 2, .. }));

    // Cancel queued r4: r5 shifts from position 3 to position 2 without launching r4.
    assert!(matches!(node.handle(Request::Cancel { v: 1, rid: 50, run: r4.id.clone(), attempt: 1, epoch: 1, mode: CancelMode::Stop, grace_s: 5 }),
        Response::Cancelled { state, .. } if state == "ended"));
    assert!(matches!(node.handle(Request::Status { v: 1, rid: 51, run: r5.id.clone(), attempt: 1, epoch: 1 }),
        Response::QueuedStatus { queue_position: 2, active_builds: 2, max_builds: 2, .. }));

    // Simulate r3's initial 15m approval expiring while queued: binding stays valid so promotion still succeeds.
    let r3_approval_path = root.join("state/runs").join(&r3.id).join("1/approval.json");
    let mut r3_approval: Approval = serde_json::from_slice(&fs::read(&r3_approval_path).unwrap()).unwrap();
    r3_approval.expires_ms = 1;
    fs::write(&r3_approval_path, serde_json::to_vec(&r3_approval).unwrap()).unwrap();

    // Finishing r1 via exec_attempt promotes FIFO head r3 automatically with its own execution-budget.json.
    assert_eq!(node.exec_attempt(&r1.id, 1).unwrap(), 0);
    assert_eq!(*node.backend().started.borrow(), vec![r1.id.clone(), r2.id.clone(), r3.id.clone()]);
    assert!(root.join("state/runs").join(&r3.id).join("1/execution-budget.json").is_file());
    assert!(matches!(node.handle(Request::Status { v: 1, rid: 52, run: r5.id.clone(), attempt: 1, epoch: 1 }),
        Response::QueuedStatus { queue_position: 1, active_builds: 2, max_builds: 2, .. }));

    // Promoted r3 executes even though initial approval.expires_ms elapsed while queued.
    // While disk space is temporarily below 40 GiB and r2 is still active, r5 stays at queue head.
    node.backend().capacity_ready.set(false);
    assert_eq!(node.exec_attempt(&r3.id, 1).unwrap(), 0);
    assert_eq!(node.backend().started.borrow().len(), 3, "low disk holds r5 at head while r2 is active");
    assert!(matches!(node.handle(Request::Status { v: 1, rid: 53, run: r5.id.clone(), attempt: 1, epoch: 1 }),
        Response::QueuedStatus { queue_position: 1, active_builds: 1, max_builds: 2, .. }));

    // Disk recovers and r2 dies unexpectedly (Inactive): reconcile_and_promote marks r2 lost and launches r5.
    node.backend().capacity_ready.set(true);
    let r2_dir = root.join("state/runs").join(&r2.id).join("1");
    fs::write(r2_dir.join("state.json"), br#"{"version":1,"state":"running","desired":"run","at_ms":1}"#).unwrap();
    fs::set_permissions(r2_dir.join("state.json"), Permissions::from_mode(0o600)).unwrap();
    node.backend().active.borrow_mut().remove(&format!("aether-node-{}-1.service", r2.id));
    node.reconcile_and_promote().unwrap();
    assert_eq!(*node.backend().started.borrow(), vec![r1.id.clone(), r2.id.clone(), r3.id.clone(), r5.id.clone()]);
    assert!(matches!(node.handle(Request::Status { v: 1, rid: 54, run: r2.id.clone(), attempt: 1, epoch: 1 }),
        Response::Status { state, outcome: Some(outcome), .. } if state == "ended" && outcome == "lost"));

    // Enqueue r6 and simulate a reboot (boot_id changes): reconcile marks r6 lost and never starts it.
    let r6 = make_run(&"6".repeat(32), &project_a);
    let r7 = make_run(&"7".repeat(32), &project_b);
    assert!(matches!(node.handle(queued_start(&r7)), Response::Accepted { .. }));
    assert!(matches!(node.handle(queued_start(&r6)), Response::Queued { queue_position: 1, active_builds: 2, max_builds: 2, .. }));
    assert_eq!(node.exec_attempt(&r5.id, 1).unwrap(), 0);
    // r6 was promoted onto r5's slot; now enqueue r8 and reboot before promoting r8.
    let r8 = make_run(&"8".repeat(32), &project_a);
    assert!(matches!(node.handle(queued_start(&r8)), Response::Queued { queue_position: 1, active_builds: 2, max_builds: 2, .. }));
    // Finish r7 first while disk holds r8, then reboot and restore disk.
    node.backend().capacity_ready.set(false);
    assert_eq!(node.exec_attempt(&r7.id, 1).unwrap(), 0);
    node.backend().boot.set(2);
    node.backend().capacity_ready.set(true);
    node.reconcile_and_promote().unwrap();
    assert!(matches!(node.handle(Request::Status { v: 1, rid: 55, run: r8.id.clone(), attempt: 1, epoch: 1 }),
        Response::Status { state, outcome: Some(outcome), .. } if state == "ended" && outcome == "lost"));

    drop(node);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn worker_creates_running_state_once_and_replaces_it_on_completion() {
    let (node, root, run) = setup();
    let spec = serde_json::to_vec(&run).unwrap();
    let approval = Approval::bind(&spec, ApprovalBinding {
        project: run.project.clone(), source_sha: run.source_sha.clone(), destination: run.destination.clone(),
        recipe_sha: aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap()),
        limits: run.permit.limits.clone(),
    }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Accepted { .. }));
    assert_eq!(node.exec_attempt(&run.id, 1).unwrap(), 0);
    assert!(node.exec_attempt(&run.id, 1).is_err());
    let state: serde_json::Value = serde_json::from_slice(
        &fs::read(root.join("state/runs").join(&run.id).join("1/state.json")).unwrap()).unwrap();
    assert_eq!(state["state"], "ended");
    let result = node.handle(Request::Status { v: 1, rid: 2, run: run.id, attempt: 1, epoch: 1 }).to_value();
    assert_eq!(result["result"]["outcome"], "ok");
    assert!(matches!(result["result"]["active_secs"].as_u64(), Some(1..=600)));
    assert_eq!(result["result"]["spec_sha"], aether_run::sha256(&spec));
    drop(node);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn receive_is_bound_to_a_completed_release_and_resumes_at_the_requested_byte() {
    use aether_node::checkout::{collect_release_outputs,RELEASE_OUTPUTS};
    use serde_json::{json, Value};
    let (node,root,mut run) = setup();
    run.recipe.name = "release".into();
    run.recipe.steps[0].run[2] = "release".into();
    run.recipe.steps[0].tests = false;
    let bytes = serde_json::to_vec(&run).unwrap();
    let digest = aether_run::sha256(&bytes);
    let approval = Approval::bind(&bytes, ApprovalBinding {
        project:run.project.clone(), source_sha:run.source_sha.clone(), destination:run.destination.clone(),
        recipe_sha:aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap()), limits:run.permit.limits.clone(),
    },u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run,approval)),Response::Accepted { .. }));
    let attempt = root.join("state/runs").join(&run.id).join("1");
    let send = |file:&str, offset:u64, epoch:u64| {
        let mut reply = Vec::new();
        let request = json!({"op":"recv","rid":99,"v":1,"run":run.id,"attempt":1,"epoch":epoch,
            "spec_sha":digest,"file":file,"offset":offset});
        aether_node::serve_stdio(&node,request.to_string().as_bytes(),&mut reply).unwrap();
        serde_json::from_slice::<Value>(&reply).unwrap()
    };
    assert_eq!(send("aether-tui",0,1)["ok"],false);
    let tree = attempt.join("checkout");
    for name in RELEASE_OUTPUTS {
        let folder = if name == "aether-worktrees" { "crates/aether-worktrees" } else { "src-tauri" };
        let release = tree.join(folder).join("target/release");
        fs::create_dir_all(&release).unwrap();
        fs::write(release.join(name),b"abcde").unwrap();
    }
    collect_release_outputs(&tree,&attempt.join("evidence")).unwrap();
    fs::write(attempt.join("receipt.json"),serde_json::to_vec(&json!({
        "version":1,"run":run.id,"attempt":1,"epoch":1,"spec_sha":digest,"outcome":"ok","exit_code":0,"at_ms":90
    })).unwrap()).unwrap();
    fs::set_permissions(attempt.join("receipt.json"),Permissions::from_mode(0o600)).unwrap();
    let got = send("aether-tui",2,1);
    assert_eq!(got["rid"],99);
    assert_eq!(got["result"]["data_b64"],"Y2Rl");
    assert_eq!(got["result"]["chunk_sha256"],aether_run::sha256(b"cde"));
    assert_eq!(got["result"]["sha256"],aether_run::sha256(b"abcde"));
    for (name,offset,epoch) in [("../spec.json",0,1),("aether-tui",6,1),("aether-tui",0,2)] {
        assert_eq!(send(name,offset,epoch)["ok"],false);
    }
    let file = attempt.join("evidence/aether-tui");
    fs::hard_link(&file, root.join("other-output")).unwrap();
    assert_eq!(send("aether-tui", 0, 1)["ok"], false);
    fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(root.join("other-output"), &file).unwrap();
    assert_eq!(send("aether-tui", 0, 1)["ok"], false);
    fs::remove_file(&file).unwrap();
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let fifo = CString::new(file.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    assert_eq!(send("aether-tui", 0, 1)["ok"], false);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn legacy_policy_never_accepts_a_pack_or_creates_staging() {
    let legacy: aether_node::ProjectPolicy = serde_json::from_str(
        r#"{"sourceBare":"/srv/source.git","full":true,"release":true}"#,
    ).unwrap();
    assert!(!legacy.allow_import);
    assert!(serde_json::to_value(&legacy).unwrap().get("allowImport").is_none(),
        "adding a disabled option must not change existing policy hashes");
    let (node, root, run) = setup();
    let request: Request = serde_json::from_value(serde_json::json!({
        "op":"put", "v":1, "rid":42,
        "upload":{"machine":"machine-1","role":"build","project":run.project,"commit":run.source_sha,
            "run":run.id,"sha256":"f".repeat(64),"bytes":12,"offset":0,"expires_ms":1,
            "data":"", "chunk_sha256":aether_run::sha256(&[])}
    })).unwrap();
    assert_eq!(node.handle(request), Response::Denied { rid:42, reason:"import_not_allowed".into() });
    assert!(!root.join("state/incoming").exists());
    assert_eq!(node.backend().starts.get(), 0);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn deliver_recipe_serves_all_ten_linux_and_windows_binaries_and_reports_capability() {
    use aether_node::checkout::collect_deliver_outputs;
    use serde_json::{json, Value};

    struct DualBackend { state_dir: PathBuf, mingw: Cell<bool> }
    impl Backend for DualBackend {
        fn boot_identity(&self) -> Result<String, String> { Ok("b".repeat(32)) }
        fn systemd_persistent(&self) -> bool { true }
        fn has_mingw(&self) -> bool { self.mingw.get() }
        fn validate_source(&self, _: &Path, _: &str) -> Result<(), String> { Ok(()) }
        fn materialize(&self, _: &Path, _: &str, _: &Path) -> Result<(), String> { Ok(()) }
        fn unit_state(&self, _: &str) -> Result<aether_node::UnitState, String> { Ok(aether_node::UnitState::Inactive) }
        fn start(&self, _: &str, _: u64, _: &Path, _: &str, _: u32, _: &Path) -> Result<(), String> {
            assert!(lock_is_available(&self.state_dir));
            Ok(())
        }
        fn cancel(&self, _: &str, _: u32) -> Result<(), String> { Ok(()) }
    }

    let root = temp_dir("deliver-protocol");
    let source = root.join("bare.git"); fs::create_dir(&source).unwrap();
    let project = "a".repeat(64);
    let run_id = "0123456789abcdef0123456789abcdef".to_owned();
    let limits = Limits { time_secs: 600, idle_secs: None, log_mb: 16, recheck_secs: None };
    let recipe = Recipe {
        recipe: 1, name: aether_run::deliver::RECIPE.into(), title: "deliver".into(), kind: RecipeKind::Task,
        source: Some(RecipeSource::Project),
        steps: vec![Step { run: vec!["node".into(), "scripts/verify.mjs".into(), aether_run::deliver::RECIPE.into()], cwd: ".".into(), name: None, tests: false }],
        limits: limits.clone(), retry: RetryBudget::default(), effects: Effects::None, recheck: None, outputs: vec![],
    };
    let permit = Permit { version: 1, run: run_id.clone(), limits: limits.clone(), retries: RetryBudget::default(), effects: Effects::None, deadline_ms: u64::MAX };
    let run = Run::new(run_id, project.clone(), "b".repeat(40), "machine-1", "owner-1", recipe, permit).unwrap();
    let policy = aether_node::ProjectPolicy { source_bare: source, allow_import: false, full: true, release: true, release_windows: true };
    let config = Config { version: 1, machine: "machine-1".into(), projects: [(project, policy)].into_iter().collect() };
    let state_dir = root.join("state");
    let node = Node::new(config, state_dir.clone(), DualBackend { state_dir, mingw: Cell::new(false) }).unwrap();

    let hello_no_mingw = node.handle(Request::Hello { v: 1, rid: 1 }).to_value();
    assert!(!hello_no_mingw["result"]["caps"].as_array().unwrap().iter().any(|c| c == aether_run::deliver::CAPABILITY));
    node.backend().mingw.set(true);
    let hello_mingw = node.handle(Request::Hello { v: 1, rid: 2 }).to_value();
    assert!(hello_mingw["result"]["caps"].as_array().unwrap().iter().any(|c| c == aether_run::deliver::CAPABILITY));

    let spec_bytes = serde_json::to_vec(&run).unwrap();
    let digest = aether_run::sha256(&spec_bytes);
    let approval = Approval::bind(&spec_bytes, ApprovalBinding {
        project: run.project.clone(), source_sha: run.source_sha.clone(), destination: run.destination.clone(),
        recipe_sha: aether_run::sha256(&serde_json::to_vec(&run.recipe).unwrap()), limits: run.permit.limits.clone(),
    }, u64::MAX).unwrap();
    assert!(matches!(node.handle(start(&run, approval)), Response::Accepted { .. }));

    let attempt = root.join("state/runs").join(&run.id).join("1");
    let tree = attempt.join("checkout");
    let mut pe = vec![0u8; 1024];
    pe[..2].copy_from_slice(b"MZ");
    pe[60] = 64;
    pe[64..70].copy_from_slice(b"PE\0\0\x64\x86");
    pe[70] = 1;
    pe[84] = 240;
    pe[86] = 2;
    pe[88..90].copy_from_slice(&0x20bu16.to_le_bytes());
    pe[104..108].copy_from_slice(&4096u32.to_le_bytes());
    let section = 88 + 240;
    pe[section + 12..section + 16].copy_from_slice(&4096u32.to_le_bytes());
    pe[section + 16..section + 20].copy_from_slice(&512u32.to_le_bytes());
    pe[section + 20..section + 24].copy_from_slice(&512u32.to_le_bytes());
    pe[section + 39] = 0x20;
    for name in aether_run::deliver::ALL_FILES {
        let is_win = aether_run::deliver::is_windows_file(name);
        let folder = if name.starts_with("aether-worktrees") { "crates/aether-worktrees" } else { "src-tauri" };
        let sub = if is_win { "target/x86_64-pc-windows-gnu/release" } else { "target/release" };
        let dir = tree.join(folder).join(sub);
        fs::create_dir_all(&dir).unwrap();
        if is_win { fs::write(dir.join(name), &pe).unwrap(); } else { fs::write(dir.join(name), b"\x7fELF-ok").unwrap(); }
    }
    collect_deliver_outputs(&tree, &attempt.join("evidence")).unwrap();
    fs::write(attempt.join("receipt.json"), serde_json::to_vec(&json!({
        "version":1,"run":run.id,"attempt":1,"epoch":1,"spec_sha":digest,"outcome":"ok","exit_code":0,"at_ms":90
    })).unwrap()).unwrap();
    fs::set_permissions(attempt.join("receipt.json"), Permissions::from_mode(0o600)).unwrap();

    let storage = node.handle(Request::Storage { v: 1, rid: 3, run: run.id.clone(), attempt: 1, epoch: 1, spec_sha: digest.clone() }).to_value();
    assert_eq!(storage["ok"], true);
    assert_eq!(storage["result"]["release_files"]["state"], "observed");
    assert_eq!(storage["result"]["release_files"]["files"].as_object().unwrap().len(), 10);

    for name in aether_run::deliver::ALL_FILES {
        let mut reply = Vec::new();
        let req = json!({"op":"recv","rid":4,"v":1,"run":run.id,"attempt":1,"epoch":1,"spec_sha":digest,"file":name,"offset":0});
        aether_node::serve_stdio(&node, req.to_string().as_bytes(), &mut reply).unwrap();
        let parsed: Value = serde_json::from_slice(&reply).unwrap();
        assert_eq!(parsed["ok"], true, "{name}");
        assert_eq!(parsed["result"]["file"], name);
    }
    fs::remove_dir_all(root).unwrap();
}
