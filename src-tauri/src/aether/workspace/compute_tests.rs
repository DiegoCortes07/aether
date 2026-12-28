use super::{Runner, SystemRunner};
use std::{fs, path::Path};

fn args(command: &[&str]) -> Vec<String> { command.iter().map(|v| v.to_string()).collect() }

#[test]
fn private_snapshot_plumbing_uses_a_real_isolated_index_and_cannot_move_refs() {
    use std::process::Command;
    let tmp = std::env::temp_dir().join(format!("aether-index-{}", uuid::Uuid::new_v4()));
    let repo = tmp.join("repo");
    let slot = tmp.join(format!("private-{}", uuid::Uuid::new_v4().simple()));
    let index = slot.join("index");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&slot).unwrap();
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
    let _cleanup = Scratch(tmp);
    let git = |command: &[&str]| {
        let mut cmd = Command::new("git");
        super::pin_git_env(&mut cmd);
        let output = cmd.current_dir(&repo).env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", super::null_device()).env_remove("GIT_CONFIG_PARAMETERS")
            .env("GIT_ALLOW_PROTOCOL", "").args(["-c", "user.name=Test", "-c", "user.email=test@local.invalid"])
            .args(command).output().unwrap();
        assert!(output.status.success(), "failed Git fixture: {command:?}");
        String::from_utf8(output.stdout).unwrap().trim_end().to_owned()
    };
    git(&["init", "-q", "--template="]);
    fs::write(repo.join("first"), "original").unwrap();
    git(&["add", "--", "first"]);
    git(&["commit", "-qm", "base"]);
    let head = git(&["rev-parse", "HEAD"]);
    let original_tree = git(&["rev-parse", "HEAD^{tree}"]);
    let blob = git(&["rev-parse", "HEAD:first"]);
    assert_eq!(SystemRunner.compute_quarantine_blob(&repo.join(".git"), &blob).unwrap(), b"original");
    assert!(SystemRunner.compute_quarantine_blob(&repo.join(".git"), "--help").is_err());
    let listing = SystemRunner.compute_listing(&args(&["ls-files", "--stage", "-z"]), &repo).unwrap();
    assert_eq!(listing.0, 0);
    assert!(listing.1.ends_with("0\tfirst\0"));
    assert!(SystemRunner.compute_listing(&args(&["status"]), &repo).is_err());
    fs::write(repo.join("first"), "staged").unwrap();
    git(&["add", "--", "first"]);
    fs::write(repo.join("first"), "working").unwrap();
    let original_index = fs::read(repo.join(".git/index")).unwrap();
    let call = |path: &Path, command: &[&str]| SystemRunner.compute_snapshot_git(&repo, path, &args(command));
    assert!(call(&repo.join(".git/index"), &["read-tree", &head]).is_err());
    assert!(call(&index, &["update-ref", "refs/heads/new", &head]).is_err());
    assert!(call(&index, &["read-tree", "-u", &head]).is_err());
    assert_eq!(call(&index, &["read-tree", &head]).unwrap().0, 0);
    assert!(index.is_file());
    assert_eq!(call(&index, &["write-tree"]).unwrap().1.trim(), original_tree);
    assert_eq!(call(&index, &["update-index", "--force-remove", "--", "first"]).unwrap().0, 0);
    assert_ne!(call(&index, &["write-tree"]).unwrap().1.trim(), original_tree);
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), original_index);
    assert_eq!(fs::read(repo.join("first")).unwrap(), b"working");
    assert_eq!(git(&["rev-parse", "HEAD"]), head);
}
