use super::checkpoint::{
    hash_file, CheckpointStore, RestoreError, RestoreOutcome, MAX_BYTES_PER_TURN,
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
    let checkpoint = store.delegation_checkpoint(&runner, "tui", &repo).unwrap().unwrap();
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
    assert!(store.delegation_checkpoint(&runner, "tui", &repo).unwrap().is_none());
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
fn checkpoint_enforces_limits_and_prunes_beyond_20_turns() {
    let repo = init_repo("limits", "false");
    let ckpt_root = temp_dir("ckpt_limits");
    let store = CheckpointStore::new(ckpt_root.clone());

    // 10 files max per turn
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
            Path::new("src/f10.rs"),
            b"x",
            "a".repeat(40),
            "b".repeat(40),
        )
        .is_err());

    // 5 MiB max per turn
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
