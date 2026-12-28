use super::*;
use std::{os::unix::fs::PermissionsExt, sync::atomic::{AtomicUsize, Ordering}};

static NEXT: AtomicUsize = AtomicUsize::new(0);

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
