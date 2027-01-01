use super::checkpoint::{
    hash_file, Change, CheckpointStore, RestoreError, RestoreOutcome, MAX_BYTES_PER_TURN,
    MAX_FILES_PER_TURN, MAX_TURNS_KEPT,
};
use crate::aether::workspace::SystemRunner;
use std::path::{Path, PathBuf};
use std::process::Command;

fn temp_dir(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "aether_ckpt_{name}_{}_{}",
        std::process::id(),
        nanos
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn git(repo: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .expect("git must run");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
}

fn init_repo(name: &str, autocrlf: &str) -> PathBuf {
    let dir = temp_dir(name);
    git(&dir, &["init"]);
    git(&dir, &["config", "user.email", "test@example.com"]);
    git(&dir, &["config", "user.name", "Test"]);
    git(&dir, &["config", "core.autocrlf", autocrlf]);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/lib.rs"), "fn a() {}\nfn b() {}\n").unwrap();
    std::fs::write(dir.join("src/other.rs"), "fn c() {}\n").unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-m", "init"]);
    dir
}

#[test]
fn hash_file_uses_no_filters_so_crlf_only_change_changes_hash() {
    let repo = init_repo("crlf_hash", "true");
    let runner = SystemRunner;

    std::fs::write(repo.join("src/lib.rs"), b"fn a() {}\nfn b() {}\n").unwrap();
    let h_lf = hash_file(&runner, &repo, Path::new("src/lib.rs")).unwrap();

    std::fs::write(repo.join("src/lib.rs"), b"fn a() {}\r\nfn b() {}\r\n").unwrap();
    let h_crlf = hash_file(&runner, &repo, Path::new("src/lib.rs")).unwrap();

    assert_ne!(h_lf, h_crlf);
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn delegation_checkpoint_restores_raw_bom_and_crlf_with_real_git() {
    use crate::aether::workspace::Runner;

    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target/aether-autonomy-tests")
        .join(uuid::Uuid::new_v4().to_string());
    let repo = root.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let runner = SystemRunner;
    let git = |args: &[&str]| {
        let (code, out) = runner.run("git", &args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(), &repo).unwrap();
        assert_eq!(code, 0, "git {args:?}: {out}");
        out
    };
    git(&["init"]);
    git(&["config", "core.autocrlf", "true"]);
    let path = Path::new("sample.txt");
    let file = repo.join(path);
    let before = b"\xef\xbb\xbforiginal\r\n";
    let after = b"\xef\xbb\xbfupdated\r\n";
    std::fs::write(&file, before).unwrap();
    git(&["add", "--", "sample.txt"]);
    git(&["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-m", "fixture"]);
    assert_eq!(git(&["cat-file", "blob", ":sample.txt"]).as_bytes(), b"\xef\xbb\xbforiginal\n");
    let before_hash = hash_file(&runner, &repo, path).unwrap();
    assert_ne!(before_hash, git(&["rev-parse", "--verify", ":sample.txt"]).trim());
    std::fs::write(&file, after).unwrap();
    let after_hash = hash_file(&runner, &repo, path).unwrap();
    let store = CheckpointStore::new(root.join("checkpoints"));
    store.record_before_and_after(&repo, "tui", 1, path, before, before_hash, after_hash).unwrap();
    let checkpoint = store.delegation_checkpoint(&runner, "tui", &repo, false).unwrap().unwrap();
    let (diff, lines) = checkpoint.diff(&runner, &repo).unwrap();
    assert_eq!(lines, 2);
    assert!(diff.contains("-\u{feff}original\n") && diff.contains("+\u{feff}updated\n"));
    let external = b"\xef\xbb\xbfupdated\n";
    std::fs::write(&file, external).unwrap();
    assert!(checkpoint.restore(&runner, &repo).unwrap_err().contains("changed_since_proposal"));
    assert_eq!(std::fs::read(&file).unwrap(), external);
    std::fs::write(&file, after).unwrap();
    checkpoint.restore(&runner, &repo).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), before);
    assert!(store.delegation_checkpoint(&runner, "tui", &repo, false).unwrap().is_none());
}

#[test]
fn checkpoint_backup_restore_and_refuse_on_external_modification() {
    let repo = init_repo("restore", "false");
    let ckpt_root = temp_dir("ckpt_store");
    let store = CheckpointStore::new(ckpt_root.clone());
    let runner = SystemRunner;

    assert_eq!(
        store.restore_turn(&runner, "conv1", 1).unwrap(),
        RestoreOutcome::NoCheckpoint
    );

    let orig = std::fs::read(repo.join("src/lib.rs")).unwrap();
    let h_before = hash_file(&runner, &repo, Path::new("src/lib.rs")).unwrap();
    let updated = b"fn a() { 1 }\nfn b() {}\n";
    std::fs::write(repo.join("src/lib.rs"), updated).unwrap();
    let h_after = hash_file(&runner, &repo, Path::new("src/lib.rs")).unwrap();

    store
        .record_before_and_after(
            &repo,
            "conv1",
            1,
            Path::new("src/lib.rs"),
            &orig,
            h_before,
            h_after,
        )
        .unwrap();

    // External modification -> restore_turn must refuse and leave both file and manifest untouched.
    std::fs::write(repo.join("src/lib.rs"), b"fn a() { 999 }\n").unwrap();
    let err = store.restore_turn(&runner, "conv1", 1).unwrap_err();
    assert_eq!(
        err,
        RestoreError::ExternallyModified(vec![PathBuf::from("src/lib.rs")])
    );
    assert_eq!(
        std::fs::read(repo.join("src/lib.rs")).unwrap(),
        b"fn a() { 999 }\n"
    );

    // Restore file back to hash_after, then restore_turn succeeds and removes checkpoint.
    std::fs::write(repo.join("src/lib.rs"), updated).unwrap();
    let restored = store.restore_turn(&runner, "conv1", 1).unwrap();
    assert_eq!(
        restored,
        RestoreOutcome::Restored(vec![PathBuf::from("src/lib.rs")])
    );
    assert_eq!(std::fs::read(repo.join("src/lib.rs")).unwrap(), orig);
    assert_eq!(
        store.restore_turn(&runner, "conv1", 1).unwrap(),
        RestoreOutcome::NoCheckpoint
    );

    let _ = std::fs::remove_dir_all(&repo);
    let _ = std::fs::remove_dir_all(&ckpt_root);
}

#[test]
fn exact_command_delta_opens_a_fresh_edit_undo_boundary_but_later_user_changes_still_refuse() {
    let repo = init_repo("command_boundary", "false");
    let ckpt_root = temp_dir("command_boundary_store");
    let store = CheckpointStore::new(ckpt_root.clone());
    let runner = SystemRunner;
    let path = Path::new("src/lib.rs");
    let original = std::fs::read(repo.join(path)).unwrap();
    let before_hash = hash_file(&runner, &repo, path).unwrap();
    let aether = b"Aether's first edit\n";
    let aether_hash = crate::aether::edit::checkpoint::hash_bytes(&runner, &repo, aether).unwrap();
    std::fs::write(repo.join(path), aether).unwrap();
    store.record_before_and_after(&repo, "conv_boundary", 1, path, &original, before_hash, aether_hash).unwrap();

    // The command overwrites the earlier Aether version; it is not itself an undo entry.
    let command = b"command output\n";
    std::fs::write(repo.join(path), command).unwrap();
    let command_hash = hash_file(&runner, &repo, path).unwrap();
    let edited = b"command output plus edit\n";
    let edited_hash = crate::aether::edit::checkpoint::hash_bytes(&runner, &repo, edited).unwrap();
    let change = Change { path, before: Some((command, command_hash.clone())), after: Some(edited_hash), yours: false, mode: None };
    assert!(store.record(&repo, "conv_boundary", 1, std::slice::from_ref(&change), &[]).is_err(), "ordinary edits still fail closed");

    let noted = store.record_after_command(&runner, &repo, "conv_boundary", 1, &[change], &[], &[(path.to_owned(), command_hash.clone())]).unwrap();
    std::fs::write(repo.join(path), edited).unwrap();
    store.commit(noted);

    std::fs::write(repo.join(path), b"later user change\n").unwrap();
    let user = b"later user change\n";
    let user_hash = hash_file(&runner, &repo, path).unwrap();
    let user_edit = Change { path, before: Some((user, user_hash)), after: Some("next".into()), yours: false, mode: None };
    assert!(store.record_after_command(&runner, &repo, "conv_boundary", 1, &[user_edit], &[], &[(path.to_owned(), command_hash.clone())]).is_err(),
        "a later independent user change must not inherit command attribution");

    std::fs::write(repo.join(path), edited).unwrap();
    assert_eq!(store.restore_turn(&runner, "conv_boundary", 1).unwrap(), RestoreOutcome::Restored(vec![path.to_owned()]));
    assert_eq!(std::fs::read(repo.join(path)).unwrap(), command, "undo returns to command output, not before it");

    let _ = std::fs::remove_dir_all(&repo);
    let _ = std::fs::remove_dir_all(&ckpt_root);
}

#[test]
fn checkpoint_enforces_limits_and_prunes_beyond_20_turns() {
    let repo = init_repo("limits", "false");
    let ckpt_root = temp_dir("ckpt_limits");
    let store = CheckpointStore::new(ckpt_root.clone());

    for i in 0..MAX_FILES_PER_TURN {
        store
            .record_before_and_after(
                &repo,
                "conv_lim",
                1,
                Path::new(&format!("src/f{i}.rs")),
                b"x",
                "a".repeat(40),
                "b".repeat(40),
            )
            .unwrap();
    }
    assert!(store
        .record_before_and_after(
            &repo,
            "conv_lim",
            1,
            Path::new("src/extra.rs"),
            b"x",
            "a".repeat(40),
            "b".repeat(40),
        )
        .is_err());

    // 20 MiB max per turn
    let big = vec![b'a'; (MAX_BYTES_PER_TURN as usize) + 1];
    assert!(store
        .record_before_and_after(
            &repo,
            "conv_lim",
            2,
            Path::new("src/big.rs"),
            &big,
            "a".repeat(40),
            "b".repeat(40),
        )
        .is_err());

    // Pruning past 20 turns keeps newest 20
    for turn in 1..=(MAX_TURNS_KEPT as i64 + 3) {
        store
            .record_before_and_after(
                &repo,
                "conv_prune",
                turn,
                Path::new("src/lib.rs"),
                b"fn a() {}\n",
                "a".repeat(40),
                "b".repeat(40),
            )
            .unwrap();
    }
    let kept: Vec<_> = std::fs::read_dir(ckpt_root.join("conv_prune"))
        .unwrap()
        .filter_map(|e| e.ok())
        .collect();
    assert_eq!(kept.len(), MAX_TURNS_KEPT);
    assert!(!ckpt_root.join("conv_prune").join("1").exists());
    assert!(!ckpt_root.join("conv_prune").join("2").exists());
    assert!(!ckpt_root.join("conv_prune").join("3").exists());
    assert!(ckpt_root.join("conv_prune").join("23").exists());

    let _ = std::fs::remove_dir_all(&repo);
    let _ = std::fs::remove_dir_all(&ckpt_root);
}

#[test]
fn reconstruct_ledger_accumulates_survives_restart_and_drops_on_commit_or_discard() {
    let repo = init_repo("ledger", "false");
    let ckpt_root = temp_dir("ckpt_ledger");
    let runner = SystemRunner;

    {
        let store = CheckpointStore::new(ckpt_root.clone());
        let orig = std::fs::read(repo.join("src/lib.rs")).unwrap();
        let h0 = hash_file(&runner, &repo, Path::new("src/lib.rs")).unwrap();

        // Turn 1: edit line 1
        std::fs::write(repo.join("src/lib.rs"), b"fn a() { 1 }\nfn b() {}\n").unwrap();
        let h1 = hash_file(&runner, &repo, Path::new("src/lib.rs")).unwrap();
        store
            .record_before_and_after(&repo, "conv_r", 1, Path::new("src/lib.rs"), &orig, h0, h1.clone())
            .unwrap();

        // Turn 2: edit line 2 as well
        let mid = std::fs::read(repo.join("src/lib.rs")).unwrap();
        std::fs::write(repo.join("src/lib.rs"), b"fn a() { 1 }\nfn b() { 2 }\n").unwrap();
        let h2 = hash_file(&runner, &repo, Path::new("src/lib.rs")).unwrap();
        store
            .record_before_and_after(&repo, "conv_r", 2, Path::new("src/lib.rs"), &mid, h1, h2)
            .unwrap();
    }

    // Re-open store (simulates restart): 2 removed + 2 added = 4 changed lines vs earliest backup.
    let store = CheckpointStore::new(ckpt_root.clone());
    let ledger = store.reconstruct_ledger(&runner, &repo, "conv_r");
    assert_eq!(ledger.files.get(Path::new("src/lib.rs")), Some(&4));
    assert!(store
        .aether_modified_paths(&runner, &repo, "conv_r")
        .contains(Path::new("src/lib.rs")));

    // Discard via git checkout -- -> drops from ledger.
    git(&repo, &["checkout", "--", "src/lib.rs"]);
    let ledger_after = store.reconstruct_ledger(&runner, &repo, "conv_r");
    assert!(ledger_after.files.is_empty());

    let _ = std::fs::remove_dir_all(&repo);
    let _ = std::fs::remove_dir_all(&ckpt_root);
}

#[test]
fn git_modified_paths_fails_closed_when_git_status_fails() {
    struct FailingRunner;
    impl crate::aether::workspace::Runner for FailingRunner {
        fn run(&self, _program: &str, _args: &[String], _cwd: &Path) -> Result<(i32, String), String> {
            Ok((128, "fatal: Unable to create '.git/index.lock': File exists.".to_owned()))
        }
    }

    let err = super::checkpoint::git_modified_paths(&FailingRunner, Path::new("."))
        .expect_err("git status failure must fail closed");
    assert!(err.contains("git status falló"), "{err}");
}

#[test]
fn the_limit_of_a_request_is_of_all_its_projects_together() {
    use super::checkpoint::Change;
    let (one, two, root) = (init_repo("limit_one", "false"), init_repo("limit_two", "false"), temp_dir("ckpt_both"));
    let store = CheckpointStore::new(root.clone());
    let record = |repo: &Path, name: String| {
        let change = Change { path: Path::new(&name), before: None, after: Some("b".repeat(40)), yours: false, mode: None };
        store.record(repo, "conv", 1, &[change], &[]).map(|_| ())
    };
    for n in 0..MAX_FILES_PER_TURN { record(if n % 2 == 0 { &one } else { &two }, format!("f{n}.rs")).unwrap(); }
    assert!(record(&two, "extra.rs".into()).unwrap_err().contains("200 archivos por petición"));
    assert!(record(&one, "f0.rs".into()).unwrap_err().contains("cambió después"), "it was not there, and now it is");
    for dir in [one, two, root] { let _ = std::fs::remove_dir_all(&dir); }
}

#[test]
fn a_change_that_was_not_made_leaves_the_record_as_it_was() {
    use super::checkpoint::Change;
    let (repo, root) = (init_repo("forget", "false"), temp_dir("ckpt_forget"));
    let store = CheckpointStore::new(root.clone());
    let record = |path: &str| {
        let change = Change { path: Path::new(path), before: Some((&b"x"[..], "a".repeat(40))), after: None, yours: false, mode: None };
        store.record(&repo, "conv", 1, &[change], &[]).unwrap()
    };
    store.forget(record("src/one.rs"));
    assert!(!root.join("conv/1").exists());
    let _kept = record("src/one.rs");
    let manifest = std::fs::read_to_string(root.join("conv/1/manifest.json")).unwrap();
    store.forget(record("src/two.rs"));
    assert_eq!(std::fs::read_to_string(root.join("conv/1/manifest.json")).unwrap(), manifest);
    assert!(!root.join("conv/1/file_1.bak").exists());
    for dir in [repo, root] { let _ = std::fs::remove_dir_all(&dir); }
}

#[test]
fn what_was_committed_in_between_is_not_pending_any_more() {
    let (repo, root) = (init_repo("between", "false"), temp_dir("ckpt_between"));
    let (store, runner, path) = (CheckpointStore::new(root.clone()), SystemRunner, Path::new("src/lib.rs"));
    let change = |turn: i64, text: &str| {
        let before = std::fs::read(repo.join(path)).unwrap();
        let hash = hash_file(&runner, &repo, path).unwrap();
        std::fs::write(repo.join(path), text).unwrap();
        store.record_before_and_after(&repo, "conv", turn, path, &before, hash, hash_file(&runner, &repo, path).unwrap()).unwrap();
    };
    change(1, "fn a() { 1 }\nfn b() {}\n");
    git(&repo, &["commit", "-qam", "first"]);
    change(2, "fn a() { 1 }\nfn b() { 2 }\n");
    let diff = store.pending_diff(&runner, "conv", &repo).unwrap().unwrap();
    assert!(diff.contains("+fn b() { 2 }") && !diff.contains("+fn a() { 1 }"), "{diff}");
    for dir in [repo, root] { let _ = std::fs::remove_dir_all(&dir); }
}

#[cfg(unix)]
#[test]
fn a_deleted_script_comes_back_executable() {
    use super::checkpoint::Change;
    use std::os::unix::fs::PermissionsExt;
    let (repo, root) = (init_repo("script", "false"), temp_dir("ckpt_script"));
    let (store, runner, path) = (CheckpointStore::new(root.clone()), SystemRunner, Path::new("src/lib.rs"));
    let file = repo.join(path);
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    let bytes = std::fs::read(&file).unwrap();
    let change = Change { path, before: Some((bytes.as_slice(), hash_file(&runner, &repo, path).unwrap())), after: None, yours: false, mode: super::patch::mode_of(&file) };
    store.record(&repo, "conv", 1, &[change], &[]).unwrap();
    std::fs::remove_file(&file).unwrap();
    store.restore_turn(&runner, "conv", 1).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o755);
    for dir in [repo, root] { let _ = std::fs::remove_dir_all(&dir); }
}
