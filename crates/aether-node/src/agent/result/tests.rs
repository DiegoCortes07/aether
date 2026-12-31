use super::*;
use super::super::{ensure_private_dir, now_ms, write_status, AgentPolicy, ProjectPolicy, VERSION};
use std::path::PathBuf;

#[test]
fn empty_result_is_explicit_and_replay_freezes_the_same_bundle() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.completed(false);
    let first = offer(&node, &run, 1, 1, &digest).expect("empty result");
    let replay = offer(&node, &run, 1, 1, &digest).expect("replay");
    assert_eq!(first, replay);
    assert_eq!(first.files, 0);
    assert_eq!(first.commit, first.base);
    assert_eq!(first.bytes, 0);
    assert_eq!(first.sha256, sha256(&[]));
    let chunk = chunk(&node, &run, 1, 1, &digest, &first.sha256, 0).unwrap();
    assert_eq!(chunk["data"], "");
    assert_eq!(chunk["complete"], true);
}

#[test]
fn confirmed_quota_exit_seals_once_releases_the_slot_and_never_becomes_a_success() {
    use super::super::checkpoint;
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.exited(true, Some(7));
    assert!(node.unresolved_exists());
    let status = checkpoint::suspend_with_probe(&node,&run,1,1,&digest,7,|unit| {
        assert_eq!(unit,format!("aether-agent-{run}-1.service"));
        Ok(crate::UnitState::Inactive)
    }).unwrap();
    assert_eq!(status.state,"suspended");
    assert_eq!(status.exit_code,Some(7));
    assert!(!node.unresolved_exists());
    let dir = node.run_dir(&run,1);
    assert!(!dir.join("result").exists() && !dir.join("checkpoint.pending").exists());
    let bundle = checkpoint::offer(&node,&run,1,1,&digest).unwrap();
    assert_eq!(bundle.files,1);
    assert!(offer(&node,&run,1,1,&digest).is_err());
    assert!(chunk(&node,&run,1,1,&digest,&bundle.sha256,0).is_err());
    let block = checkpoint::chunk(&node,&run,1,1,&digest,&bundle.sha256,0).unwrap();
    assert_eq!(block["sha256"],bundle.sha256);
    assert_eq!(block["next_offset"],bundle.bytes);
    fs::write(dir.join("checkout/README.md"),b"subsequent edits").unwrap();
    let replay = checkpoint::suspend(&node,&run,1,1,&digest,7).unwrap();
    assert_eq!(replay.reason.as_deref(),Some("quota_checkpoint"));
    assert_eq!(bundle,checkpoint::offer(&node,&run,1,1,&digest).unwrap());
    assert!(checkpoint::suspend(&node,&run,1,1,&digest,8).is_err());
}

#[test]
fn cancelled_during_inactivity_probe_cannot_publish_a_quota_receipt() {
    use super::super::checkpoint;
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.exited(true, Some(1));
    let result = checkpoint::suspend_with_probe(&node,&run,1,1,&digest,1,|_| {
        assert_eq!(node.cancel(4,&run,1,1,&digest)["result"]["state"],"ended");
        Ok(crate::UnitState::Inactive)
    });
    assert!(result.is_err());
    assert!(checkpoint::offer(&node,&run,1,1,&digest).is_err());
    assert_eq!(node.status(5,&run,1,1,&digest)["result"]["reason"],"quota_stopped_by_user");
}

#[test]
fn changed_workspace_is_packed_once_and_only_chunks_are_returned() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.completed(true);
    let checkout = node.run_dir(&run, 1).join("checkout");
    let bundle = offer(&node, &run, 1, 1, &digest).unwrap();
    assert_eq!(bundle.files, 1);
    assert_ne!(bundle.commit, bundle.base);
    assert_eq!(fs::read(checkout.join("README.md")).unwrap(), b"changed\n");
    let first = chunk(&node, &run, 1, 1, &digest, &bundle.sha256, 0).unwrap();
    let request = |op: &str| json!({"v":1,"op":op,"rid":91,"run":run,"attempt":1,"epoch":1,"spec_sha":digest});
    let dispatch = |q: Value| node.handle(serde_json::from_value(q).unwrap());
    assert_eq!(dispatch(request("agent_result")), json!({"ok":true,"rid":91,"result":bundle}));
    let mut receive = request("agent_recv");
    receive["offset"] = json!(0);
    receive["sha256"] = json!(bundle.sha256);
    assert_eq!(dispatch(receive), json!({"ok":true,"rid":91,"result":first}));
    assert_eq!(first["run"], run);
    assert_eq!(first["attempt"], 1);
    assert_eq!(first["epoch"], 1);
    assert_eq!(first["spec_sha"], digest);
    assert_eq!(first["sha256"], bundle.sha256);
    assert!(first["data"].as_str().unwrap().bytes().all(|byte| byte.is_ascii_alphanumeric() || b"+/=".contains(&byte)));
    assert_eq!(chunk(&node, &run, 1, 1, &digest, &bundle.sha256, 0).unwrap(), first);
}

#[test]
fn packed_result_is_offline_non_thin_and_has_exactly_the_approved_parent() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.completed(true);
    let bundle = offer(&node, &run, 1, 1, &digest).unwrap();
    let pack = fs::read(node.run_dir(&run, 1).join("result/pack.bin")).unwrap();
    let verify = fixture.root.join("verify.git");
    git(&fixture.root, &["init", "--bare", "--quiet", verify.to_str().unwrap()]);
    let mut command = std::process::Command::new("/usr/bin/git");
    command.arg("index-pack").arg("--stdin").current_dir(&verify).env_clear()
        .env("PATH", "/usr/bin:/bin").env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_NO_REPLACE_OBJECTS", "1")
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    let mut child = command.spawn().unwrap();
    child.stdin.take().unwrap().write_all(&pack).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let commit = String::from_utf8(git_out(&verify, &["cat-file", "-p", &bundle.commit])).unwrap();
    assert!(commit.lines().any(|line| line == format!("parent {}", bundle.base)));
    assert_eq!(commit.lines().filter(|line| line.starts_with("parent ")).count(), 1);
    assert_eq!(bundle.sha256, sha256(&pack));
}

#[test]
fn secret_named_files_and_hard_links_are_not_exportable() {
    assert!(!safe_result_path(".env.local", false));
    assert!(!safe_result_path(".env.local", true));
    assert!(!safe_result_path("auth.json", true));
    assert!(!safe_result_path("work/secrets/notes.txt", false));
    assert!(!safe_result_path("auth/token.json", false));
    assert!(safe_result_path("src/auth.rs", true));
    assert!(safe_result_path("src/token_store.rs", true));
    assert!(!safe_result_path("src/auth.rs", false));
    assert!(!safe_result_path("src/token_store.rs", false));
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.completed(true);
    let checkout = node.run_dir(&run, 1).join("checkout");
    fs::hard_link(checkout.join("README.md"), checkout.join("copy.md")).unwrap();
    assert!(offer(&node, &run, 1, 1, &digest).is_err());
}

#[test]
fn tracked_auth_and_token_source_files_export_while_untracked_credential_names_and_keys_fail() {
    let fixture = Fixture::new_with_extra_tracked(&[
        ("src/auth.rs", b"pub fn check() -> bool { true }\n"),
        ("src/token_store.rs", b"pub fn load() {}\n"),
    ]);
    let (node, run, digest) = fixture.completed(false);
    let checkout = node.run_dir(&run, 1).join("checkout");
    fs::write(checkout.join("src/auth.rs"), b"pub fn check() -> bool { false }\n").unwrap();
    fs::write(checkout.join("src/token_store.rs"), b"pub fn load() { let _ = 1; }\n").unwrap();
    let bundle = offer(&node, &run, 1, 1, &digest).unwrap();
    assert_eq!(bundle.files, 2);

    // Untracked file matching credential-name heuristic is still refused.
    let fixture2 = Fixture::new();
    let (node2, run2, digest2) = fixture2.completed(false);
    let checkout2 = node2.run_dir(&run2, 1).join("checkout");
    write_as_worker(&checkout2.join("token_dump.txt"), b"leak\n");
    assert!(offer(&node2, &run2, 1, 1, &digest2).is_err());

    // Private key content inside even a tracked source file is still refused by eligible_blob.
    let fixture3 = Fixture::new_with_extra_tracked(&[("src/auth.rs", b"pub fn check() {}\n")]);
    let (node3, run3, digest3) = fixture3.completed(false);
    let checkout3 = node3.run_dir(&run3, 1).join("checkout");
    let key_line = format!("-----BEGIN OPENSSH {} KEY-----\n", "PRIVATE");
    fs::write(checkout3.join("src/auth.rs"), key_line.as_bytes()).unwrap();
    assert!(offer(&node3, &run3, 1, 1, &digest3).is_err());
}

#[test]
fn merge_commit_source_checks_out_and_seals_a_clean_repair_bundle() {
    let fixture = Fixture::new_merge_commit();
    let merge_sha = String::from_utf8(git_out(&fixture.bare, &["rev-parse", "HEAD"])).unwrap().trim().to_owned();
    let merge_obj = String::from_utf8(git_out(&fixture.bare, &["cat-file", "-p", &merge_sha])).unwrap();
    assert_eq!(merge_obj.lines().filter(|line| line.starts_with("parent ")).count(), 2);

    let (node, run, digest) = fixture.completed(false);
    let checkout = node.run_dir(&run, 1).join("checkout");
    assert_eq!(fs::read(checkout.join("branch_a.txt")).unwrap(), b"from a\n");
    assert_eq!(fs::read(checkout.join("branch_b.txt")).unwrap(), b"from b\n");
    fs::write(checkout.join("branch_b.txt"), b"from b repaired\n").unwrap();

    let bundle = offer(&node, &run, 1, 1, &digest).unwrap();
    assert_eq!(bundle.base, merge_sha);
    assert_eq!(bundle.files, 1);
    assert_ne!(bundle.commit, bundle.base);

    let pack = fs::read(node.run_dir(&run, 1).join("result/pack.bin")).unwrap();
    let verify = fixture.root.join("verify-merge.git");
    git(&fixture.root, &["clone", "--quiet", "--bare", fixture.bare.to_str().unwrap(), verify.to_str().unwrap()]);
    let mut command = std::process::Command::new("/usr/bin/git");
    command.arg("index-pack").arg("--strict").arg("--stdin").current_dir(&verify).env_clear()
        .env("PATH", "/usr/bin:/bin").env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_NO_REPLACE_OBJECTS", "1")
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    let mut child = command.spawn().unwrap();
    child.stdin.take().unwrap().write_all(&pack).unwrap();
    assert!(child.wait_with_output().unwrap().status.success());

    let commit_obj = String::from_utf8(git_out(&verify, &["cat-file", "-p", &bundle.commit])).unwrap();
    assert_eq!(commit_obj.lines().filter(|line| line.starts_with("parent ")).collect::<Vec<_>>(),
        vec![format!("parent {merge_sha}")]);
    git(&verify, &["fsck", "--strict", "--connectivity-only", "--no-reflogs", "--no-dangling", &bundle.commit]);
}

#[test]
fn replacing_a_tracked_build_path_with_a_symlink_is_not_hidden_as_cache() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.completed(false);
    let checkout = node.run_dir(&run, 1).join("checkout");
    fs::remove_dir_all(checkout.join("target")).unwrap();
    std::os::unix::fs::symlink("elsewhere", checkout.join("target")).unwrap();
    assert!(offer(&node, &run, 1, 1, &digest).is_err());
}

#[test]
fn changed_or_unsafe_workspace_and_non_successful_attempt_are_refused() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.completed(true);
    let checkout = node.run_dir(&run, 1).join("checkout");
    std::os::unix::fs::symlink("/etc/passwd", checkout.join("leak")).unwrap();
    assert!(offer(&node, &run, 1, 1, &digest).is_err());
    assert!(offer(&node, &run, 1, 2, &digest).is_err());
    assert!(offer(&node, &run, 2, 1, &digest).is_err());
    assert!(offer(&node, &run, 1, 1, &"0".repeat(64)).is_err());
}

#[test]
fn chunk_rejects_wrong_identity_digest_and_offset() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.completed(true);
    let bundle = offer(&node, &run, 1, 1, &digest).unwrap();
    assert!(chunk(&node, &run, 1, 2, &digest, &bundle.sha256, 0).is_err());
    assert!(chunk(&node, &run, 1, 1, &"0".repeat(64), &bundle.sha256, 0).is_err());
    assert!(chunk(&node, &run, 1, 1, &digest, &"0".repeat(64), 0).is_err());
    assert!(chunk(&node, &run, 1, 1, &digest, &bundle.sha256, bundle.bytes + 1).is_err());
}

#[test]
fn additions_deletions_and_ignored_build_outputs_are_bounded_changes() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.completed(false);
    let checkout = node.run_dir(&run, 1).join("checkout");
    fs::remove_file(checkout.join("README.md")).unwrap();
    write_as_worker(&checkout.join("new.txt"), b"new\n");
    write_as_worker(&checkout.join("operator.local"), b"untracked and ignored\n");
    fs::remove_file(checkout.join("target/tracked.txt")).unwrap();
    fs::write(checkout.join("target/ignored.bin"), b"not part of result").unwrap();
    let bundle = offer(&node, &run, 1, 1, &digest).unwrap();
    assert_eq!(bundle.files, 3);
}

#[test]
fn partial_freeze_is_not_overwritten_and_failed_agent_is_not_exported() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.completed(true);
    fs::create_dir(node.run_dir(&run, 1).join("result.pending")).unwrap();
    assert!(offer(&node, &run, 1, 1, &digest).is_err());

    let other = Fixture::new();
    let (node, run, digest) = other.completed(true);
    let mut status = crate::read_json::<StatusRecord>(&node.run_dir(&run, 1).join("status.json")).unwrap();
    status.reason = Some("agent_failed".into());
    status.exit_code = Some(1);
    write_status(&node.run_dir(&run, 1), &status).unwrap();
    assert!(offer(&node, &run, 1, 1, &digest).is_err());
}

#[test]
fn corrupted_published_pack_fails_closed_on_offer_and_chunk_replay() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.completed(true);
    let bundle = offer(&node, &run, 1, 1, &digest).unwrap();
    let pack_path = node.run_dir(&run, 1).join("result/pack.bin");
    let mut pack = fs::read(&pack_path).unwrap();
    pack[0] ^= 1;
    fs::write(&pack_path, pack).unwrap();
    assert!(offer(&node, &run, 1, 1, &digest).is_err());
    assert!(chunk(&node, &run, 1, 1, &digest, &bundle.sha256, 0).is_err());
}

pub(in crate::agent) struct Fixture { root: PathBuf, bare: PathBuf }
static NEXT_FIXTURE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl Fixture {
    pub(in crate::agent) fn new() -> Self {
        Self::new_with_extra_tracked(&[])
    }

    fn new_with_extra_tracked(extra: &[(&str, &[u8])]) -> Self {
        let serial = NEXT_FIXTURE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("aether-agent-result-{}-{serial}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        let bare = root.join("source.git");
        let seed = root.join("seed");
        fs::create_dir(&seed).unwrap();
        fs::set_permissions(&seed, fs::Permissions::from_mode(0o700)).unwrap();
        git(&seed, &["init", "--quiet"]);
        fs::write(seed.join("README.md"), b"base\n").unwrap();
        fs::create_dir(seed.join("target")).unwrap();
        fs::write(seed.join("target/tracked.txt"), b"tracked source\n").unwrap();
        fs::write(seed.join(".gitignore"), b"operator.local\n").unwrap();
        let mut add = vec!["add", "README.md", "target/tracked.txt", ".gitignore"];
        for (rel, body) in extra {
            let full = seed.join(rel);
            if let Some(parent) = full.parent() { fs::create_dir_all(parent).unwrap(); }
            fs::write(&full, body).unwrap();
            add.push(rel);
        }
        git(&seed, &add);
        git(&seed, &["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "commit", "--quiet", "-m", "base"]);
        git(&root, &["clone", "--quiet", "--bare", seed.to_str().unwrap(), bare.to_str().unwrap()]);
        // Git follows the login umask, which is group-writable on Debian 13.
        fs::set_permissions(&bare, fs::Permissions::from_mode(0o700)).unwrap();
        Self { root, bare }
    }

    fn new_merge_commit() -> Self {
        let serial = NEXT_FIXTURE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("aether-agent-merge-{}-{serial}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        let bare = root.join("source.git");
        let seed = root.join("seed");
        fs::create_dir(&seed).unwrap();
        fs::set_permissions(&seed, fs::Permissions::from_mode(0o700)).unwrap();
        git(&seed, &["init", "--quiet", "--initial-branch=main"]);
        fs::write(seed.join("README.md"), b"base\n").unwrap();
        git(&seed, &["add", "README.md"]);
        git(&seed, &["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "commit", "--quiet", "-m", "base"]);
        git(&seed, &["checkout", "--quiet", "-b", "branch-a"]);
        fs::write(seed.join("branch_a.txt"), b"from a\n").unwrap();
        git(&seed, &["add", "branch_a.txt"]);
        git(&seed, &["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "commit", "--quiet", "-m", "a"]);
        git(&seed, &["checkout", "--quiet", "main"]);
        git(&seed, &["checkout", "--quiet", "-b", "branch-b"]);
        fs::write(seed.join("branch_b.txt"), b"from b\n").unwrap();
        git(&seed, &["add", "branch_b.txt"]);
        git(&seed, &["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "commit", "--quiet", "-m", "b"]);
        git(&seed, &["checkout", "--quiet", "branch-a"]);
        git(&seed, &["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "merge", "--quiet", "--no-ff", "--no-edit", "branch-b"]);
        git(&root, &["clone", "--quiet", "--bare", seed.to_str().unwrap(), bare.to_str().unwrap()]);
        fs::set_permissions(&bare, fs::Permissions::from_mode(0o700)).unwrap();
        Self { root, bare }
    }

    fn completed(&self, changed: bool) -> (AgentNode, String, String) {
        self.exited(changed, None)
    }

    /// A run still in use: `running` (visit 0), or a terminal visit of a run that had already passed.
    /// Unlike `exited`, it carries the permit clock the terminal authorization needs.
    pub(in crate::agent) fn live(&self, attended: bool) -> (AgentNode, String, String) {
        let (node, run, digest) = self.preparing(true);
        let dir = node.run_dir(&run, 1);
        write_as_worker(&dir.join("agent.log"), b"");
        if attended {
            let (mut status, _) = node.checked(&run, Some(&digest), false).unwrap();
            status.state = "attended".into();
            status.visit = 1;
            write_status(&dir, &status).unwrap();
        }
        (node, run, digest)
    }

    pub(in crate::agent) fn preparing(&self, terminal: bool) -> (AgentNode, String, String) {
        let (node, run, digest) = self.exited_with_policy(true, None, terminal);
        let dir = node.run_dir(&run, 1);
        let (mut status, spec) = node.checked(&run, Some(&digest), false).unwrap();
        let now = now_ms();
        let origin = serde_json::from_value(json!({"wall_ms": now - 2000, "boot_ms": crate::budget::boot_ms().unwrap()})).unwrap();
        let boot = (node.read_boot)().unwrap();
        crate::budget::Budget::issue(Some(origin), &spec.run, 1, &digest, &boot).unwrap().publish(&dir).unwrap();
        status.state = "running".into();
        status.reason = None;
        status.exit_code = None;
        write_status(&dir, &status).unwrap();
        (node, run, digest)
    }

    fn exited(&self, changed: bool, quota: Option<i32>) -> (AgentNode, String, String) {
        self.exited_with_policy(changed, quota, false)
    }

    fn exited_with_policy(&self, changed: bool, quota: Option<i32>, terminal: bool) -> (AgentNode, String, String) {
        let project = "a".repeat(64);
        let commit = String::from_utf8(git_out(&self.bare, &["rev-parse", "HEAD"])).unwrap().trim().to_owned();
        let mut policy = policy();
        policy.terminal = terminal;
        policy.projects.get_mut(&project).unwrap().source_bare = self.bare.clone();
        policy.projects.get_mut(&project).unwrap().allow_import = false;
        let node = AgentNode::fixture(policy, self.root.join("state"));
        ensure_private_dir(&node.root).unwrap();
        ensure_private_dir(&node.root.join("runs")).unwrap();
        ensure_private_dir(&node.root.join("cancelled")).unwrap();
        let spec = AgentSpec::new(RUN, &project, &commit, "codex-lab", "codex", "summarize change", now_ms() + 60_000).unwrap();
        let wire = serde_json::to_string(&spec).unwrap();
        let digest = sha256(wire.as_bytes());
        let approval = spec.approval(wire.as_bytes(), now_ms() + 50_000).unwrap();
        node.publish(&spec, &wire, &approval).unwrap();
        let checkout = node.run_dir(RUN, 1).join("checkout");
        ensure_private_dir(&checkout).unwrap();
        super::super::super::checkout::materialize(&self.bare, &commit, &checkout).unwrap();
        if changed { fs::write(checkout.join("README.md"), b"changed\n").unwrap(); }
        let mut status = super::super::super::read_json::<StatusRecord>(&node.run_dir(RUN, 1).join("status.json")).unwrap();
        status.state = "running".into();
        write_status(&node.run_dir(RUN, 1), &status).unwrap();
        status.state = if quota.is_some() { "waiting" } else { "ended" }.into();
        status.reason = Some(if quota.is_some() { "quota" } else { "completed" }.into());
        status.exit_code = Some(quota.unwrap_or(0));
        write_status(&node.run_dir(RUN, 1), &status).unwrap();
        (node, RUN.into(), digest)
    }
}

impl Drop for Fixture { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.root); } }

/// The worker unit runs with UMask=0077, whatever the host's login umask is.
fn write_as_worker(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

fn git(cwd: &Path, args: &[&str]) { assert!(git_out(cwd, args).len() < 128 * 1024); }
fn git_out(cwd: &Path, args: &[&str]) -> Vec<u8> {
    let output = std::process::Command::new("/usr/bin/git").args(args).current_dir(cwd)
        .env_clear().env("PATH", "/usr/bin:/bin").env("GIT_CONFIG_NOSYSTEM", "1")
        .output().expect("local git fixture");
    assert!(output.status.success(), "local git fixture failed");
    output.stdout
}

fn policy() -> AgentPolicy {
    AgentPolicy {
        version: VERSION, machine: "codex-lab".into(), session_alias: "operator-session".into(),
        codex_version: "codex 0.1.2".into(), codex_path: PathBuf::from("/usr/local/bin/codex"),
        codex_home: None, model: "gpt-6-sol".into(), agents: BTreeMap::new(), terminal: false, network: true, spending: false,
        projects: BTreeMap::from([("a".repeat(64), ProjectPolicy { source_bare: PathBuf::from("/srv/source.git"), allow_import: false })]),
    }
}

const RUN: &str = "0123456789abcdef0123456789abcdef";

#[test]
fn a_new_visit_does_not_change_a_sealed_result_or_mix_chunks() {
    let fixture = Fixture::new();
    let (node, run, digest) = fixture.completed(false);
    let dir = node.run_dir(&run, 1);
    let first = offer(&node, &run, 1, 1, &digest).unwrap();
    let (mut saved, _) = node.checked(&run, Some(&digest), false).unwrap();
    saved.visit = 1;
    write_status(&dir, &saved).unwrap();
    fs::write(dir.join("checkout/after.txt"), "new\n").unwrap();
    let next = offer_visit(&node, &run, 1, 1, &digest, Some(1)).unwrap();
    assert_eq!(next.files, 1);
    assert_ne!(first.sha256, next.sha256);
    assert!(offer_visit(&node, &run, 1, 1, &digest, Some(0)).is_err());
    assert!(chunk_visit(&node, &run, 1, 1, &digest, &first.sha256, 0, Some(1)).is_err());
    assert!(chunk_visit(&node, &run, 1, 1, &digest, &next.sha256, 0, Some(1)).is_ok());
    assert_eq!(fs::read(dir.join("result/pack.bin")).unwrap(), Vec::<u8>::new());
}
