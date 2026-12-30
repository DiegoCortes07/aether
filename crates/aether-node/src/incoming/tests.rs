use super::*;
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Command, sync::atomic::{AtomicUsize, Ordering}};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!("aether-incoming-{label}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        Self(path)
    }
}
impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

/// A Git child forked by another test thread keeps a copy of this process's
/// lock until it execs. The node serves one request per process, so only the
/// tests can see that and only they retry the busy answer.
fn accept(root: &std::path::Path, mirror: &std::path::Path, machine: &str, role: &str, upload: &Upload, now_ms: u64)
    -> Result<serde_json::Value, String>
{
    for _ in 0..80 {
        match super::accept(root, mirror, machine, role, upload, now_ms) {
            Err(reason) if reason == "state lock busy" => std::thread::sleep(std::time::Duration::from_millis(25)),
            result => return result,
        }
    }
    Err("state lock busy".into())
}

fn git(dir: &std::path::Path, args: &[&str]) -> Vec<u8> {
    let out = Command::new("/usr/bin/git").args(args).current_dir(dir).env_clear()
        .env("PATH", "/usr/bin:/bin").env("HOME", "/nonexistent")
        .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0").output().unwrap();
    assert!(out.status.success(), "fixed local git fixture command failed");
    out.stdout
}

fn upload(data: &[u8], offset: u64, run: &str) -> Upload {
    Upload {
        machine: "node-test".into(), role: "build".into(), project: "a".repeat(64),
        commit: "b".repeat(40), base: None, run: run.into(), sha256: aether_run::sha256(data), bytes: data.len() as u64,
        expires_ms: 50_000, offset, data: encode64(data), chunk_sha256: aether_run::sha256(data),
    }
}

#[test]
fn upload_wire_shape_is_strict_and_rejects_unknown_fields() {
    let json = serde_json::to_value(upload(&[], 0, &"c".repeat(32))).unwrap();
    assert!(serde_json::from_value::<Upload>(json.clone()).is_ok());
    let mut extra = json;
    extra["unexpected"] = serde_json::json!(true);
    assert!(serde_json::from_value::<Upload>(extra).is_err());
}

#[test]
fn rejected_identity_and_bad_chunk_do_not_create_or_advance_staging() {
    let temp = Temp::new("invalid");
    let mut request = upload(&[], 0, &"c".repeat(32));
    assert!(accept(&temp.0, &temp.0.join("mirror.git"), "node-test", "build", &request, 10).is_err());
    request.bytes = 1;
    assert!(accept(&temp.0, &temp.0.join("mirror.git"), "node-test", "build", &request, 10).is_err());
    request.bytes = 12;
    request.expires_ms = 10;
    assert!(accept(&temp.0, &temp.0.join("mirror.git"), "node-test", "build", &request, 10).is_err());
    assert!(!temp.0.join("incoming").exists());
}

#[test]
fn empty_probe_is_idempotent_and_never_publishes_a_repository() {
    let temp = Temp::new("probe");
    let mut request = upload(&[], 0, &"c".repeat(32));
    request.bytes = 12;
    request.sha256 = "d".repeat(64);
    let result = accept(&temp.0, &temp.0.join("mirror.git"), "node-test", "build", &request, 10).unwrap();
    assert_eq!(result["next_offset"], 0);
    assert_eq!(result["complete"], false);
    assert!(!temp.0.join("imports").exists());
    request.base = Some("e".repeat(40));
    assert!(accept(&temp.0, &temp.0.join("mirror.git"), "node-test", "build", &request, 10).is_err());
}

#[test]
fn chunks_resume_at_durable_offset_and_bad_digest_never_advances_it() {
    let temp = Temp::new("resume");
    let bytes = vec![0x5au8; MAX_CHUNK + 23];
    let run = "c".repeat(32);
    let mut first = upload(&bytes, 0, &run);
    first.data = encode64(&bytes[..MAX_CHUNK]);
    first.chunk_sha256 = aether_run::sha256(&bytes[..MAX_CHUNK]);
    let first_ack = accept(&temp.0, &temp.0.join("mirror.git"), "node-test", "build", &first, 10).unwrap();
    assert_eq!(first_ack["next_offset"], MAX_CHUNK as u64);

    let mut probe = first.clone();
    probe.offset = MAX_CHUNK as u64;
    probe.data.clear();
    probe.chunk_sha256 = aether_run::sha256(&[]);
    let resumed = accept(&temp.0, &temp.0.join("mirror.git"), "node-test", "build", &probe, 10).unwrap();
    assert_eq!(resumed["next_offset"], MAX_CHUNK as u64);

    let mut bad = first.clone();
    bad.offset = MAX_CHUNK as u64;
    bad.data = encode64(&bytes[MAX_CHUNK..]);
    bad.chunk_sha256 = "0".repeat(64);
    assert!(accept(&temp.0, &temp.0.join("mirror.git"), "node-test", "build", &bad, 10).is_err());
    assert_eq!(accept(&temp.0, &temp.0.join("mirror.git"), "node-test", "build", &probe, 10).unwrap()["next_offset"], MAX_CHUNK as u64);
}

#[test]
fn expired_private_stage_is_retired_before_new_transfer_admission() {
    let temp = Temp::new("expiry");
    let mut bytes = b"PACK".to_vec();
    bytes.extend_from_slice(&[0; 16]);
    let mut old = upload(&bytes, 0, &"c".repeat(32));
    old.expires_ms = 50;
    old.data = encode64(&bytes[..4]);
    old.chunk_sha256 = aether_run::sha256(&bytes[..4]);
    assert_eq!(accept(&temp.0, &temp.0.join("mirror.git"), "node-test", "build", &old, 10).unwrap()["next_offset"], 4);
    let old_stage = temp.0.join("incoming").join(&old.project).join(&old.run);

    let mut new = upload(&bytes, 0, &"d".repeat(32));
    new.expires_ms = 50_000;
    new.data = encode64(&bytes[..4]);
    new.chunk_sha256 = aether_run::sha256(&bytes[..4]);
    assert_eq!(accept(&temp.0, &temp.0.join("mirror.git"), "node-test", "build", &new, 51).unwrap()["next_offset"], 4);
    assert!(!old_stage.exists());
}

#[test]
fn complete_pack_is_quarantined_and_resolves_without_changing_mirror() {
    let temp = Temp::new("complete");
    let source = temp.0.join("source");
    fs::create_dir(&source).unwrap();
    git(&source, &["init", "--quiet", "--initial-branch=main"]);
    fs::write(source.join("fixture.txt"), b"approved committed fixture\n").unwrap();
    git(&source, &["add", "--", "fixture.txt"]);
    let commit = {
        let out = Command::new("/usr/bin/git").args(["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "commit", "--quiet", "-m", "fixture"])
            .current_dir(&source).env_clear().env("PATH", "/usr/bin:/bin").env("HOME", "/nonexistent")
            .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
        assert!(out.status.success());
        String::from_utf8(git(&source, &["rev-parse", "HEAD"])).unwrap().trim().to_owned()
    };
    let pack = {
        let mut child = Command::new("/usr/bin/git").args(["pack-objects", "--stdout", "--revs", "--no-reuse-object", "--no-reuse-delta", "--threads=1", "--window=0", "--compression=9", "--quiet"])
            .current_dir(&source).env_clear().env("PATH", "/usr/bin:/bin").env("HOME", "/nonexistent")
            .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null").stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
        use std::io::Write;
        child.stdin.take().unwrap().write_all(format!("{commit}\n").as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        out.stdout
    };
    let mirror = temp.0.join("mirror.git");
    fs::create_dir(&mirror).unwrap();
    git(&mirror, &["init", "--bare", "--quiet"]);
    let mirror_refs = git(&mirror, &["for-each-ref", "--format=%(refname):%(objectname)"]);
    let run = "c".repeat(32);
    let mut request = upload(&pack, 0, &run);
    request.commit = commit.clone();
    let mut forged = request.clone();
    forged.run = "d".repeat(32);
    forged.sha256 = "0".repeat(64);
    assert!(accept(&temp.0, &mirror, "node-test", "build", &forged, 10).is_err());
    assert!(!temp.0.join("imports").exists());
    let result = accept(&temp.0, &mirror, "node-test", "build", &request, 10).unwrap();
    assert_eq!(result["complete"], true);
    let isolated = resolve(&temp.0, &request.project, &commit, &mirror).unwrap();
    assert_eq!(isolated, imported_path(&temp.0, &request.project, &commit));
    assert!(source_for(&temp.0, &mirror, &request.project, &commit, "other", "build", true).is_err());
    assert!(source_for(&temp.0, &mirror, &request.project, &commit, "node-test", "agent", true).is_err());
    assert_eq!(source_for(&temp.0, &mirror, &request.project, &commit, "node-test", "build", false).unwrap(), mirror);
    assert_eq!(source_for(&temp.0, &mirror, &request.project, &commit, "node-test", "build", true).unwrap(), isolated);
    let asked = [commit.clone(), "9".repeat(40)];
    assert_eq!(known(&temp.0, &mirror, &request.project, &asked, true).unwrap(),
        serde_json::json!({"project":request.project,"mirror":[],"sent":[commit]}));
    assert_eq!(known(&temp.0, &mirror, &request.project, &asked, false).unwrap()["sent"], serde_json::json!([]));
    assert!(git(&isolated, &["for-each-ref", "--format=%(refname):%(objectname)"]).is_empty(), "quarantine must not publish a branch ref");
    assert_eq!(git(&mirror, &["for-each-ref", "--format=%(refname):%(objectname)"]), mirror_refs);
}

#[test]
fn indexing_uses_only_verified_bytes_even_if_the_upload_name_is_replaced() {
    use std::io::Read;
    let temp = Temp::new("sealed");
    let name = temp.0.join(".aether-index-input");
    let mut file = index_input(&temp.0, b"PACK-approved").unwrap();
    assert!(!name.exists());
    fs::write(&name, b"replacement").unwrap();
    let mut observed = Vec::new();
    file.read_to_end(&mut observed).unwrap();
    assert_eq!(observed, b"PACK-approved");
    assert!(index_input(&temp.0, b"other").is_err());
    assert_eq!(fs::read(name).unwrap(), b"replacement");
}

#[test]
fn incremental_pack_uses_only_mirror_objects_and_requires_an_ancestor_base() {
    let temp = Temp::new("base");
    let source = temp.0.join("source");
    fs::create_dir(&source).unwrap();
    git(&source, &["init", "--quiet", "--initial-branch=main"]);
    fs::write(source.join("base.txt"), b"base\n").unwrap();
    git(&source, &["add", "--", "base.txt"]);
    let commit_named = |message: &str| {
        let out = Command::new("/usr/bin/git").args(["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "commit", "--quiet", "-m", message])
            .current_dir(&source).env_clear().env("PATH", "/usr/bin:/bin").env("HOME", "/nonexistent")
            .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
        assert!(out.status.success());
        String::from_utf8(git(&source, &["rev-parse", "HEAD"])).unwrap().trim().to_owned()
    };
    let base = commit_named("base");
    git(&source, &["switch", "--quiet", "-c", "foreign"]);
    fs::write(source.join("foreign.txt"), b"foreign\n").unwrap();
    git(&source, &["add", "--", "foreign.txt"]);
    let foreign = commit_named("foreign");
    git(&source, &["switch", "--quiet", "main"]);
    fs::write(source.join("head.txt"), b"head\n").unwrap();
    git(&source, &["add", "--", "head.txt"]);
    let head = commit_named("head");
    let make_pack = |input: String| {
        let mut child = Command::new("/usr/bin/git").args(["pack-objects", "--stdout", "--revs", "--no-reuse-object", "--no-reuse-delta", "--threads=1", "--window=0", "--compression=9", "--quiet"])
            .current_dir(&source).env_clear().env("PATH", "/usr/bin:/bin").env("HOME", "/nonexistent")
            .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null").stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
        use std::io::Write;
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        output.stdout
    };
    let base_pack = make_pack(format!("{base}\n{foreign}\n"));
    let incremental = make_pack(format!("{head}\n^{base}\n"));
    let mirror = temp.0.join("mirror.git");
    fs::create_dir(&mirror).unwrap();
    fs::set_permissions(&mirror, fs::Permissions::from_mode(0o700)).unwrap();
    git(&mirror, &["init", "--bare", "--quiet"]);
    let mut index = Command::new("/usr/bin/git").arg(format!("--git-dir={}", mirror.display())).args(["index-pack", "--strict", "--stdin", "--threads=1"])
        .env_clear().env("PATH", "/usr/bin:/bin").env("HOME", "/nonexistent").env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    use std::io::Write;
    index.stdin.take().unwrap().write_all(&base_pack).unwrap();
    assert!(index.wait().unwrap().success());
    let refs = git(&mirror, &["for-each-ref", "--format=%(refname):%(objectname)"]);

    let asked = [head.clone(), base.clone(), "9".repeat(40)];
    assert_eq!(known(&temp.0, &mirror, &"a".repeat(64), &asked, true).unwrap(),
        serde_json::json!({"project":"a".repeat(64),"mirror":[base],"sent":[]}));
    for bad in [vec![], vec![base.clone(); MAX_SOURCES + 1], vec!["--all".into()], vec!["HEAD".into()]] {
        assert!(known(&temp.0, &mirror, &"a".repeat(64), &bad, true).is_err());
    }

    let mut wrong = upload(&incremental, 0, &"f".repeat(32));
    wrong.commit = head.clone();
    wrong.base = Some(foreign.clone());
    assert!(accept(&temp.0, &mirror, "node-test", "build", &wrong, 10).is_err());

    let mut request = upload(&incremental, 0, &"e".repeat(32));
    request.commit = head.clone();
    request.base = Some(base.clone());
    let reply = accept(&temp.0, &mirror, "node-test", "build", &request, 10).unwrap();
    assert_eq!(reply["complete"], true);
    let isolated = resolve(&temp.0, &request.project, &head, &mirror).unwrap();
    assert_eq!(git(&isolated, &["cat-file", "-e", &format!("{base}^{{commit}}")]), Vec::<u8>::new());
    // Both base and foreign are in the same pack on the mirror. The new
    // import must not retain the other branch, even as an unreachable object.
    let objects = |dir: &Path| String::from_utf8(git(dir,
        &["cat-file", "--batch-all-objects", "--batch-check=%(objectname)"])).unwrap();
    assert!(objects(&mirror).lines().any(|id| id == foreign.as_str()));
    assert!(!objects(&isolated).lines().any(|id| id == foreign.as_str()));
    assert!(objects(&isolated).lines().any(|id| id == head.as_str()));
    assert!(git(&isolated, &["for-each-ref", "--format=%(refname):%(objectname)"]).is_empty());
    assert_eq!(git(&mirror, &["for-each-ref", "--format=%(refname):%(objectname)"]), refs);

    // The agent's own transfer may also carry unrelated objects. Its sealed
    // import keeps the wire digest for recovery but only the requested closure.
    let agent = Temp::new("agent-import");
    let mut request = upload(&base_pack, 0, &"9".repeat(32));
    request.role = "agent".into();
    request.commit = base.clone();
    let reply = accept(&agent.0, &mirror, "node-test", "agent", &request, 10).unwrap();
    assert_eq!(reply["complete"], true);
    assert_eq!(reply["sha256"], aether_run::sha256(&base_pack));
    let saved = source_for(&agent.0, &mirror, &request.project, &base, "node-test", "agent", true).unwrap();
    assert_ne!(saved, mirror);
    assert!(!objects(&saved).lines().any(|id| id == foreign.as_str()));
    assert!(objects(&saved).lines().any(|id| id == base.as_str()));
    assert!(!saved.join(".raw-objects").exists());
    assert!(!saved.join(".agent-objects").exists());
    assert!(git(&saved, &["for-each-ref", "--format=%(refname)"]).is_empty());
    assert!(super::super::checkout::inspect_object_files(&saved, crate::agent::MAX_LOG_BYTES).is_ok());
    request.data.clear();
    request.chunk_sha256 = aether_run::sha256(&[]);
    let probe = accept(&agent.0, &mirror, "node-test", "agent", &request, 11).unwrap();
    assert_eq!(probe, reply);
    assert!(objects(&mirror).lines().any(|id| id == foreign.as_str()));
    assert_eq!(git(&mirror, &["for-each-ref", "--format=%(refname):%(objectname)"]), refs);
}

#[test]
fn incremental_pack_can_base_on_a_prior_verified_import_for_the_same_role() {
    use std::io::Write;
    let temp = Temp::new("chained-import");
    let source = temp.0.join("source");
    fs::create_dir(&source).unwrap();
    git(&source, &["init", "--quiet", "--initial-branch=main"]);
    let commit_file = |file: &str, body: &[u8], msg: &str| {
        fs::write(source.join(file), body).unwrap();
        git(&source, &["add", "--", file]);
        let out = Command::new("/usr/bin/git")
            .args(["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "commit", "--quiet", "-m", msg])
            .current_dir(&source).env_clear().env("PATH", "/usr/bin:/bin").env("HOME", "/nonexistent")
            .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
        assert!(out.status.success());
        String::from_utf8(git(&source, &["rev-parse", "HEAD"])).unwrap().trim().to_owned()
    };
    let c1 = commit_file("app.rs", b"fn main() {}\n", "candidate");
    let c2 = commit_file("app.rs", b"fn main() { println!(\"fixed\"); }\n", "repair");
    let make_pack = |input: String| {
        let mut child = Command::new("/usr/bin/git")
            .args(["pack-objects", "--stdout", "--revs", "--no-reuse-object", "--no-reuse-delta", "--threads=1", "--window=0", "--compression=9", "--quiet"])
            .current_dir(&source).env_clear().env("PATH", "/usr/bin:/bin").env("HOME", "/nonexistent")
            .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null")
            .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        out.stdout
    };
    let full_c1 = make_pack(format!("{c1}\n"));
    let delta_c2 = make_pack(format!("{c2}\n^{c1}\n"));

    // Mirror is completely empty: repair delta must base on the prior verified import of c1.
    let mirror = temp.0.join("mirror.git");
    fs::create_dir(&mirror).unwrap();
    fs::set_permissions(&mirror, fs::Permissions::from_mode(0o700)).unwrap();
    git(&mirror, &["init", "--bare", "--quiet"]);

    let mut req1 = upload(&full_c1, 0, &"1".repeat(32));
    req1.commit = c1.clone();
    assert_eq!(accept(&temp.0, &mirror, "node-test", "build", &req1, 10).unwrap()["complete"], true);

    // Cross-role or cross-machine base lookup against c1's build import must be rejected.
    let mut wrong_role = upload(&delta_c2, 0, &"2".repeat(32));
    wrong_role.role = "agent".into();
    wrong_role.commit = c2.clone();
    wrong_role.base = Some(c1.clone());
    assert!(accept(&temp.0, &mirror, "node-test", "agent", &wrong_role, 10).is_err());

    let mut wrong_machine = upload(&delta_c2, 0, &"3".repeat(32));
    wrong_machine.machine = "other-node".into();
    wrong_machine.commit = c2.clone();
    wrong_machine.base = Some(c1.clone());
    assert!(accept(&temp.0, &mirror, "other-node", "build", &wrong_machine, 10).is_err());

    // Probe and incremental upload for the exact same machine/role/project succeed.
    let mut probe_c2 = upload(&delta_c2, 0, &"4".repeat(32));
    probe_c2.commit = c2.clone();
    probe_c2.base = Some(c1.clone());
    probe_c2.data.clear();
    probe_c2.chunk_sha256 = aether_run::sha256(&[]);
    assert_eq!(accept(&temp.0, &mirror, "node-test", "build", &probe_c2, 10).unwrap()["complete"], false);

    let mut req2 = upload(&delta_c2, 0, &"4".repeat(32));
    req2.commit = c2.clone();
    req2.base = Some(c1.clone());
    assert_eq!(accept(&temp.0, &mirror, "node-test", "build", &req2, 10).unwrap()["complete"], true);

    let isolated = source_for(&temp.0, &mirror, &req2.project, &c2, "node-test", "build", true).unwrap();
    assert_eq!(git(&isolated, &["cat-file", "-e", &format!("{c1}^{{commit}}")]), Vec::<u8>::new());
    assert_eq!(git(&isolated, &["cat-file", "-e", &format!("{c2}^{{commit}}")]), Vec::<u8>::new());
    assert!(git(&isolated, &["for-each-ref", "--format=%(refname)"]).is_empty());
    assert!(git(&mirror, &["rev-list", "--all"]).is_empty());
}

#[test]
fn more_than_two_concurrent_uploads_and_duplicate_commit_uploads_converge_safely() {
    use std::io::Write;
    let temp = Temp::new("concurrent-uploads");
    let source = temp.0.join("source");
    fs::create_dir(&source).unwrap();
    git(&source, &["init", "--quiet", "--initial-branch=main"]);
    fs::write(source.join("main.rs"), b"fn main() {}\n").unwrap();
    git(&source, &["add", "--", "main.rs"]);
    let out = Command::new("/usr/bin/git")
        .args(["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "commit", "--quiet", "-m", "init"])
        .current_dir(&source).env_clear().env("PATH", "/usr/bin:/bin").env("HOME", "/nonexistent")
        .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
    assert!(out.status.success());
    let commit = String::from_utf8(git(&source, &["rev-parse", "HEAD"])).unwrap().trim().to_owned();
    let pack = {
        let mut child = Command::new("/usr/bin/git")
            .args(["pack-objects", "--stdout", "--revs", "--no-reuse-object", "--no-reuse-delta", "--threads=1", "--window=0", "--compression=9", "--quiet"])
            .current_dir(&source).env_clear().env("PATH", "/usr/bin:/bin").env("HOME", "/nonexistent")
            .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null")
            .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(format!("{commit}\n").as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        out.stdout
    };
    let mirror = temp.0.join("mirror.git");
    fs::create_dir(&mirror).unwrap();
    fs::set_permissions(&mirror, fs::Permissions::from_mode(0o700)).unwrap();
    git(&mirror, &["init", "--bare", "--quiet"]);

    // Four concurrent partial uploads (exceeding legacy MAX_ACTIVE_UPLOADS=2) all advance cleanly.
    let runs = ["1".repeat(32), "2".repeat(32), "3".repeat(32), "4".repeat(32)];
    let split = pack.len() / 2;
    for run in &runs {
        let mut first = upload(&pack, 0, run);
        first.commit = commit.clone();
        first.data = encode64(&pack[..split]);
        first.chunk_sha256 = aether_run::sha256(&pack[..split]);
        let ack = accept(&temp.0, &mirror, "node-test", "build", &first, 10).unwrap();
        assert_eq!(ack["next_offset"], split as u64);
        assert_eq!(ack["complete"], false);
    }
    // Completing two distinct runs for the same (project, commit) converges cleanly.
    for run in &runs[..2] {
        let mut rest = upload(&pack, split as u64, run);
        rest.commit = commit.clone();
        rest.data = encode64(&pack[split..]);
        rest.chunk_sha256 = aether_run::sha256(&pack[split..]);
        let ack = accept(&temp.0, &mirror, "node-test", "build", &rest, 11).unwrap();
        assert_eq!(ack["complete"], true);
        // Idempotent probe after completion also succeeds for both runs.
        let mut probe = rest.clone();
        probe.data.clear();
        probe.chunk_sha256 = aether_run::sha256(&[]);
        assert_eq!(accept(&temp.0, &mirror, "node-test", "build", &probe, 12).unwrap()["complete"], true);
    }
    // A forged pack targeting the already-imported commit is still rejected.
    let mut forged = upload(&pack, 0, &"5".repeat(32));
    forged.commit = commit.clone();
    forged.sha256 = "0".repeat(64);
    assert!(accept(&temp.0, &mirror, "node-test", "build", &forged, 12).is_err());
}
