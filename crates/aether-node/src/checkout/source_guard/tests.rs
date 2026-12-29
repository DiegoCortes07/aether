use super::*;
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "aether-source-guard-{}-{id}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        fs::create_dir(path.join(".git")).unwrap();
        fs::set_permissions(path.join(".git"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(
            path.join(".git/HEAD"),
            format!("{COMMIT}\n"),
        )
        .unwrap();
        fs::write(
            path.join(".git/config"),
            b"[core]\n\trepositoryformatversion = 0\n",
        )
        .unwrap();
        fs::create_dir(path.join("src")).unwrap();
        fs::set_permissions(path.join("src"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(path.join("src/lib.rs"), b"pub fn build() {}\n").unwrap();
        for name in [".git/HEAD", ".git/config", "src/lib.rs"] {
            fs::set_permissions(path.join(name), fs::Permissions::from_mode(0o600)).unwrap();
        }
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn capture_binds_the_approved_head_and_requires_original_lockfiles() {
    let temp = Temp::new();
    assert!(SourceSnapshot::capture(&temp.0, &"b".repeat(40)).is_err());
    let stamp = SourceSnapshot::capture(&temp.0, COMMIT).unwrap();
    assert!(stamp.includes_all(&["src/lib.rs"]));
    fs::write(temp.0.join("Cargo.lock"), b"later").unwrap();
    assert!(!stamp.includes_all(&["Cargo.lock"]));
}

#[test]
fn same_size_source_drift_invalidates_the_snapshot() {
    let temp = Temp::new();
    let snapshot = SourceSnapshot::capture(&temp.0, COMMIT).unwrap();
    fs::write(temp.0.join("src/lib.rs"), b"pub fn builD() {}\n").unwrap();
    assert!(snapshot.validate(&temp.0).is_err());
}

#[test]
fn executable_mode_drift_invalidates_the_snapshot() {
    let temp = Temp::new();
    let snapshot = SourceSnapshot::capture(&temp.0, COMMIT).unwrap();
    fs::set_permissions(
        temp.0.join("src/lib.rs"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    assert!(snapshot.validate(&temp.0).is_err());
}

#[test]
fn replacing_a_source_ancestor_with_a_symlink_is_rejected_without_reading_outside() {
    let temp = Temp::new();
    let outside = Temp::new();
    fs::write(outside.0.join("lib.rs"), b"outside secret bytes").unwrap();
    let snapshot = SourceSnapshot::capture(&temp.0, COMMIT).unwrap();
    fs::rename(temp.0.join("src"), temp.0.join("src-saved")).unwrap();
    symlink(&outside.0, temp.0.join("src")).unwrap();
    assert!(snapshot.validate(&temp.0).is_err());
    assert_eq!(fs::read(outside.0.join("lib.rs")).unwrap(), b"outside secret bytes");
}

#[test]
fn generated_outputs_and_git_index_changes_do_not_invalidate_original_sources() {
    let temp = Temp::new();
    let snapshot = SourceSnapshot::capture(&temp.0, COMMIT).unwrap();
    fs::write(temp.0.join(".git/index"), b"changed index").unwrap();
    fs::create_dir_all(temp.0.join("target/debug")).unwrap();
    fs::write(temp.0.join("target/debug/generated"), b"new output").unwrap();
    assert!(snapshot.validate(&temp.0).is_ok());
}

#[test]
fn changed_git_head_or_config_invalidates_the_snapshot() {
    let temp = Temp::new();
    let snapshot = SourceSnapshot::capture(&temp.0, COMMIT).unwrap();
    fs::write(temp.0.join(".git/HEAD"), b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n").unwrap();
    assert!(snapshot.validate(&temp.0).is_err());

    let temp = Temp::new();
    let snapshot = SourceSnapshot::capture(&temp.0, COMMIT).unwrap();
    fs::write(temp.0.join(".git/config"), b"[core]\n\tbare = true\n").unwrap();
    assert!(snapshot.validate(&temp.0).is_err());
}

#[test]
fn release_output_shadow_before_verification_is_rejected() {
    let temp = Temp::new();
    let _snapshot = SourceSnapshot::capture(&temp.0, COMMIT).unwrap();
    assert!(release_outputs_absent(&temp.0, "release").is_ok());
    let output = temp.0.join("src-tauri/target/release/aether-tui");
    fs::create_dir_all(output.parent().unwrap()).unwrap();
    fs::write(&output, b"old or shadowed binary").unwrap();
    assert!(release_outputs_absent(&temp.0, "release").is_err());
}

#[test]
fn windows_release_rejects_preexisting_exe_and_uses_the_cross_target_tree() {
    let temp = Temp::new();
    assert!(release_outputs_absent(&temp.0, aether_run::windows_release::RECIPE).is_ok());
    let output = temp.0.join("src-tauri/target/x86_64-pc-windows-gnu/release/aether-tui.exe");
    fs::create_dir_all(output.parent().unwrap()).unwrap();
    fs::write(&output, b"stale executable").unwrap();
    assert!(release_outputs_absent(&temp.0, aether_run::windows_release::RECIPE).is_err());
    assert_eq!(super::super::release_relative("aether-worktrees.exe", aether_run::windows_release::RECIPE),
        std::path::PathBuf::from("crates/aether-worktrees/target/x86_64-pc-windows-gnu/release/aether-worktrees.exe"));
}

#[test]
fn deliver_rejects_preexisting_linux_or_windows_outputs_and_resolves_both_trees() {
    let temp = Temp::new();
    assert!(release_outputs_absent(&temp.0, aether_run::deliver::RECIPE).is_ok());
    let linux = temp.0.join("src-tauri/target/release/aether-tui");
    fs::create_dir_all(linux.parent().unwrap()).unwrap();
    fs::write(&linux, b"stale linux binary").unwrap();
    assert!(release_outputs_absent(&temp.0, aether_run::deliver::RECIPE).is_err());
    fs::remove_file(&linux).unwrap();
    assert!(release_outputs_absent(&temp.0, aether_run::deliver::RECIPE).is_ok());

    let windows = temp.0.join("crates/aether-worktrees/target/x86_64-pc-windows-gnu/release/aether-worktrees.exe");
    fs::create_dir_all(windows.parent().unwrap()).unwrap();
    fs::write(&windows, b"stale exe").unwrap();
    assert!(release_outputs_absent(&temp.0, aether_run::deliver::RECIPE).is_err());
    assert_eq!(super::super::release_relative("aether-tui", aether_run::deliver::RECIPE),
        std::path::PathBuf::from("src-tauri/target/release/aether-tui"));
    assert_eq!(super::super::release_relative("aether-worktrees.exe", aether_run::deliver::RECIPE),
        std::path::PathBuf::from("crates/aether-worktrees/target/x86_64-pc-windows-gnu/release/aether-worktrees.exe"));
}
