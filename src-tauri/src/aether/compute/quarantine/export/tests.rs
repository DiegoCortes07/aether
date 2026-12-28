use super::{diff_args, publish_patch_file, summary};
use std::{fs, path::PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("aether-quarantine-export-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

#[test]
fn private_patch_publication_is_idempotent_only_for_identical_bytes() {
    let temp = Temp::new();
    let path = temp.0.join("changes.patch");
    let patch = b"diff --git a/a.txt b/a.txt\n";
    publish_patch_file(&path, patch).unwrap();
    publish_patch_file(&path, patch).unwrap();
    assert_eq!(fs::read(&path).unwrap(), patch);
    assert!(publish_patch_file(&path, b"different patch").is_err());
    assert_eq!(fs::read(&path).unwrap(), patch);
}

#[test]
fn patch_summary_reports_digest_and_fixed_destination_without_patch_content() {
    let run = "a".repeat(32);
    let patch = b"diff --git a/private.txt b/private.txt\nsecret body\n";
    let output = summary(&run, patch);
    assert!(output.contains(&aether_run::sha256(patch)));
    assert!(output.contains(&format!("compute/exports/{run}/changes.patch")));
    assert!(!output.contains("secret body"));
    assert!(output.contains("no se aplicó"));
}

#[test]
fn diff_args_are_binary_safe_fixed_and_require_lowercase_distinct_full_oids() {
    let base = "a".repeat(40);
    let commit = "b".repeat(40);
    let args = diff_args(&base, &commit).unwrap();
    for option in ["--binary", "--full-index", "--no-ext-diff", "--no-textconv", "--no-renames"] {
        assert!(args.iter().any(|arg| arg == option));
    }
    assert_eq!(args[args.len() - 3], base);
    assert_eq!(args[args.len() - 2], commit);
    assert_eq!(args[args.len() - 1], "--");
    assert!(diff_args(&"A".repeat(40), &commit).is_err());
    assert!(diff_args(&base, &base).is_err());
    assert!(diff_args(&base[..39], &commit).is_err());
}
