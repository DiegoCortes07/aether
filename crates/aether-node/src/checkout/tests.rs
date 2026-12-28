use super::*;
use std::{os::unix::fs::PermissionsExt, sync::atomic::{AtomicUsize, Ordering}};

static NEXT: AtomicUsize = AtomicUsize::new(0);

#[test]
fn oversized_blobs_and_repeated_expansion_are_rejected_before_checkout() {
    let record = |size: u64, name: &str| {
        format!("100644 blob {} {size:>7}\t{name}\0", "a".repeat(40))
    };
    let largest = record(source_guard::MAX_SOURCE_FILE_BYTES, "name\tand spaces");
    assert!(check_tree(largest.as_bytes()).is_ok());
    let too_large = record(source_guard::MAX_SOURCE_FILE_BYTES + 1, "large");
    assert!(check_tree(too_large.as_bytes()).is_err());
    let repeated = (0..9).map(|n| record(source_guard::MAX_SOURCE_FILE_BYTES, &n.to_string()))
        .collect::<String>();
    assert!(check_tree(repeated.as_bytes()).is_err());
    let deep = record(1, &format!("{}file", "part/".repeat(MAX_TREE_DEPTH + 1)));
    assert!(check_tree(deep.as_bytes()).is_err());
    assert!(check_tree(format!("120000 blob {} 4\tlink\0", "b".repeat(40)).as_bytes()).is_err());
}

#[test]
fn shared_git_runner_is_fixed_and_rejects_output_over_its_bound() {
    let root = Temp::new();
    let version = git_output(&root.0, &["--version"], 4096).unwrap();
    assert!(String::from_utf8(version).unwrap().starts_with("git version "));
    assert!(git_output(&root.0, &["--version"], 1).is_err());
}

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("aether-node-git-limit-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        Self(path)
    }
}

impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
