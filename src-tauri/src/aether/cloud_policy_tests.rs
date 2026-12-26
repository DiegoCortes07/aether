use super::cloud_policy;
use crate::persistence::Memory;
use std::path::PathBuf;

struct Folder(PathBuf);

impl Folder {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!("aether-cloud-policy-{label}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

#[test]
fn only_the_opted_in_repository_gets_a_local_check_refusal() {
    let folder = Folder::new("enabled");
    let unrelated = Folder::new("unrelated");
    let memory = Memory::open_in_memory().unwrap();
    memory.cloud_enable_for_test(&folder.0);

    assert!(cloud_policy::git_only(Some(&memory), &folder.0));
    assert!(!cloud_policy::git_only(Some(&memory), &unrelated.0));
    assert!(!cloud_policy::git_only(None, &folder.0));
    assert!(cloud_policy::blocks_command("cargo +stable test"));
    assert!(cloud_policy::blocks_command("node scripts/verify.mjs full"));
    assert!(cloud_policy::blocks_command("dotnet test"));
    assert!(!cloud_policy::blocks_command("git status --short"));
    assert!(!cloud_policy::blocks_command("git diff --check"));
    assert!(!cloud_policy::blocks_command("git worktree list"));
    assert!(!cloud_policy::blocks_command("git branch --list"));
    assert!(cloud_policy::blocks_command("git branch -D topic"));
    assert!(cloud_policy::blocks_command("git worktree prune"));
    assert!(cloud_policy::MISSION_INSTRUCTION.contains("exact commit SHA"));
    assert!(cloud_policy::MISSION_INSTRUCTION.contains("Do not integrate branches, publish, push"));
}
