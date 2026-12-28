//! Real git, only inside synthetic repositories under the system temp folder.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use super::diff;
use super::worktree::{self, slugify, valid_slug};
use crate::aether::workspace::SystemRunner;
use crate::verify::integrity::Kind;
use crate::verify::SystemGit;

/// A temp root holding `proj`, a repository with one commit. Removed on drop.
pub(crate) struct TempRepo { pub root: PathBuf, pub repo: PathBuf }
impl Drop for TempRepo {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); }
}

pub(crate) fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").args(args).current_dir(dir)
        .env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").env_remove("GIT_INDEX_FILE")
        .output().expect("git runs");
    assert!(out.status.success(), "git {args:?} failed: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

pub(crate) fn temp_repo() -> TempRepo {
    let root = std::env::temp_dir().join(format!("aether-dispatch-test-{}", uuid::Uuid::new_v4()));
    let repo = root.join("proj");
    std::fs::create_dir_all(&repo).unwrap();
    let root = root.canonicalize().unwrap();
    let repo = crate::aether::workspace::real_path(&root.join("proj")).unwrap();
    let root = crate::aether::workspace::real_path(&root).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Aether Test"]);
    git(&repo, &["config", "user.email", "aether@example.invalid"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    std::fs::write(repo.join("README.md"), "# proj\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    TempRepo { root, repo }
}

#[test]
fn slugs_are_short_lowercase_ascii_words_joined_by_dashes() {
    assert_eq!(slugify("Arregla el CSS de la Pantalla de ajustes!"), "arregla-el-css-de-la-pantalla-de-ajustes");
    assert_eq!(slugify("Diseño   de   menú"), "diseno-de-menu");
    assert!(slugify(&"palabra ".repeat(30)).len() <= 40);
    assert!(!slugify(&"palabra ".repeat(30)).ends_with('-'));
    assert_eq!(slugify("¡¿!?"), "mision", "nothing usable falls back to a fixed word");
    assert!(valid_slug("fix-css-2").is_ok());
    for bad in ["", "-x", "x-", "a--b", "Mayus", "con espacio", "a/b", "..", "a.b", &"a".repeat(41)] {
        assert!(valid_slug(bad).is_err(), "{bad:?} must be refused");
    }
}

#[test]
fn a_plan_puts_the_worktree_next_to_the_repo_on_its_own_branch_from_head() {
    let t = temp_repo();
    let head = git(&t.repo, &["rev-parse", "HEAD"]);
    let p = worktree::plan(&SystemRunner, &t.repo, "fix-css", "a1b2c3").unwrap();
    assert_eq!(p.path, t.root.join("proj-worktrees").join("fix-css"));
    assert_eq!(p.branch, "aether/fix-css-a1b2c3");
    assert_eq!(p.commit_base, head);
    assert!(!p.path.exists(), "planning creates nothing");
}

#[test]
fn a_plan_records_the_branch_the_repository_is_on_and_none_on_a_detached_head() {
    let t = temp_repo();
    let p = worktree::plan(&SystemRunner, &t.repo, "on-main", "a1b2c3").unwrap();
    assert_eq!(p.source_branch.as_deref(), Some("main"), "what /merge integrates into");
    git(&t.repo, &["switch", "-q", "-c", "feature/x"]);
    assert_eq!(worktree::plan(&SystemRunner, &t.repo, "on-feature", "a1b2c3").unwrap().source_branch.as_deref(), Some("feature/x"));
    git(&t.repo, &["switch", "-q", "--detach"]);
    let detached = worktree::plan(&SystemRunner, &t.repo, "detached", "a1b2c3").unwrap();
    assert_eq!(detached.source_branch, None, "a detached HEAD has no branch to merge into");
    assert_eq!(detached.commit_base, git(&t.repo, &["rev-parse", "HEAD"]), "the plan itself is unchanged");
}

#[test]
fn a_plan_refuses_what_is_not_a_repo_top_level_with_a_commit_or_has_bad_ids() {
    let t = temp_repo();
    std::fs::create_dir_all(t.repo.join("sub")).unwrap();
    assert!(worktree::plan(&SystemRunner, &t.repo.join("sub"), "x", "a1b2c3").is_err(), "a subfolder is not the repo");
    let empty = t.root.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    git(&empty, &["init", "-q", "-b", "main"]);
    assert!(worktree::plan(&SystemRunner, &empty, "x", "a1b2c3").unwrap_err().contains("commit"));
    assert!(worktree::plan(&SystemRunner, &t.repo, "Bad Slug", "a1b2c3").is_err());
    assert!(worktree::plan(&SystemRunner, &t.repo, "ok", "zz").is_err(), "the short id is 6 hex digits");
}

#[test]
fn a_plan_refuses_an_existing_target_folder_or_branch() {
    let t = temp_repo();
    std::fs::create_dir_all(t.root.join("proj-worktrees").join("taken")).unwrap();
    assert!(worktree::plan(&SystemRunner, &t.repo, "taken", "a1b2c3").unwrap_err().contains("ya existe"));
    git(&t.repo, &["branch", "aether/free-a1b2c3"]);
    assert!(worktree::plan(&SystemRunner, &t.repo, "free", "a1b2c3").unwrap_err().contains("rama"));
}

#[cfg(windows)]
#[test]
fn a_link_at_the_worktrees_folder_cannot_redirect_the_mission() {
    let t = temp_repo();
    let elsewhere = t.root.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let link = t.root.join("proj-worktrees");
    let made = Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(&elsewhere).output().unwrap();
    assert!(made.status.success(), "junction for the test");
    assert!(worktree::plan(&SystemRunner, &t.repo, "x", "a1b2c3").unwrap_err().contains("enlace"));
    assert!(std::fs::read_dir(&elsewhere).unwrap().next().is_none(), "nothing was created through the link");
}

#[test]
fn mission_spawn_scope_requires_the_registered_destination_branch_and_commit() {
    let t = temp_repo();
    let p = worktree::plan(&SystemRunner, &t.repo, "scope", "0f0f0f").unwrap();
    assert!(worktree::spawn_scope(&SystemRunner, &p).is_err());
    worktree::create(&SystemRunner, &p).unwrap();
    assert_eq!(worktree::spawn_scope(&SystemRunner, &p).unwrap(), p.path.parent().unwrap().to_string_lossy());
    let before = git(&t.repo, &["worktree", "list", "--porcelain"]);
    let mut changed = p.clone();
    changed.path = t.repo.clone();
    assert!(worktree::spawn_scope(&SystemRunner, &changed).is_err());
    changed = p.clone();
    changed.branch = "main".into();
    assert!(worktree::spawn_scope(&SystemRunner, &changed).is_err());
    changed = p.clone();
    changed.commit_base = "0".repeat(40);
    assert!(worktree::spawn_scope(&SystemRunner, &changed).is_err());
    assert_eq!(git(&t.repo, &["worktree", "list", "--porcelain"]), before);
    assert!(git(&p.path, &["status", "--porcelain"]).is_empty());
}

#[test]
fn create_makes_a_real_worktree_and_leaves_the_users_tree_alone() {
    let t = temp_repo();
    std::fs::write(t.repo.join("README.md"), "# proj\nuser edit in progress\n").unwrap();
    let before = git(&t.repo, &["status", "--porcelain"]);
    let branch_before = git(&t.repo, &["branch", "--show-current"]);
    let p = worktree::plan(&SystemRunner, &t.repo, "feature", "0f0f0f").unwrap();
    worktree::create(&SystemRunner, &p).unwrap();
    assert!(p.path.join("README.md").is_file());
    assert_eq!(std::fs::read_to_string(p.path.join("README.md")).unwrap().replace("\r\n", "\n"), "# proj\n", "uncommitted user edits are not part of the mission");
    assert_eq!(git(&p.path, &["branch", "--show-current"]), "aether/feature-0f0f0f");
    assert_eq!(git(&p.path, &["rev-parse", "HEAD"]), p.commit_base);
    assert_eq!(git(&t.repo, &["status", "--porcelain"]), before, "the user's tree is untouched");
    assert_eq!(git(&t.repo, &["branch", "--show-current"]), branch_before);
    assert!(git(&t.repo, &["worktree", "list"]).contains("aether/feature-0f0f0f"));
    assert!(worktree::create(&SystemRunner, &p).is_err(), "never adopts an existing folder");
}

#[test]
fn remove_undoes_a_fresh_mission_but_never_one_with_work_in_it() {
    let t = temp_repo();
    let p = worktree::plan(&SystemRunner, &t.repo, "fresh", "111111").unwrap();
    worktree::create(&SystemRunner, &p).unwrap();
    worktree::remove(&SystemRunner, &p).unwrap();
    assert!(!p.path.exists());
    assert_eq!(git(&t.repo, &["branch", "--list", "aether/fresh-111111"]), "", "the commit-less branch is gone too");

    let q = worktree::plan(&SystemRunner, &t.repo, "busy", "222222").unwrap();
    worktree::create(&SystemRunner, &q).unwrap();
    std::fs::write(q.path.join("new.txt"), "work\n").unwrap();
    assert!(worktree::remove(&SystemRunner, &q).is_err(), "uncommitted work is kept");
    assert!(q.path.join("new.txt").is_file());
    std::fs::remove_file(q.path.join("new.txt")).unwrap();
    std::fs::write(q.path.join("README.md"), "changed\n").unwrap();
    git(&q.path, &["commit", "-q", "-am", "agent work"]);
    assert!(worktree::remove(&SystemRunner, &q).is_err(), "a branch with its own commits is kept");
    assert!(q.path.exists());
    assert_eq!(git(&t.repo, &["branch", "--list", "aether/busy-222222"]).trim_start_matches(['*', '+', ' ']), "aether/busy-222222");
}

#[test]
fn the_diff_shows_committed_and_uncommitted_work_inside_the_worktree_only() {
    let t = temp_repo();
    let p = worktree::plan(&SystemRunner, &t.repo, "diffy", "333333").unwrap();
    worktree::create(&SystemRunner, &p).unwrap();
    let stop = AtomicBool::new(false);
    let none = diff::read(&SystemGit, &p.path, &p.commit_base, &stop).unwrap();
    assert!(none.is_empty());
    assert!(diff::summary(&none, &p.commit_base, 10).contains("sin cambios"));

    std::fs::write(p.path.join("README.md"), "# proj\nmore\n").unwrap();
    std::fs::write(p.path.join("lib.rs"), "fn a() {}\n").unwrap();
    git(&p.path, &["add", "lib.rs", "README.md"]);
    git(&p.path, &["commit", "-q", "-m", "agent"]);
    std::fs::write(p.path.join("notes.md"), "todo\n").unwrap();
    std::fs::write(t.repo.join("user.txt"), "the user's own file\n").unwrap();

    let d = diff::read(&SystemGit, &p.path, &p.commit_base, &stop).unwrap();
    assert_ne!(d.head.as_deref(), Some(p.commit_base.as_str()));
    let committed: Vec<(&str, &Kind)> = d.committed.iter().map(|c| (c.path.as_str(), &c.kind)).collect();
    assert!(committed.contains(&("lib.rs", &Kind::Added)), "{committed:?}");
    assert!(committed.contains(&("README.md", &Kind::Modified)), "{committed:?}");
    assert_eq!(d.uncommitted, vec![("notes.md".to_string(), "?".to_string())]);
    assert!(!d.uncommitted.iter().any(|(path, _)| path.contains("user.txt")), "the user's tree is not read");
    let text = diff::summary(&d, &p.commit_base, 10);
    assert!(text.contains("lib.rs") && text.contains("README.md") && text.contains("notes.md"), "{text}");
    assert!(text.contains("3 archivos"), "{text}");
    let short = diff::summary(&d, &p.commit_base, 1);
    assert!(short.contains("y 2 más"), "{short}");
}

#[test]
fn folder_reason_classifies_no_git_no_commits_normal_and_bare_repos() {
    use super::worktree::FolderReason;
    use crate::aether::workspace::Runner;

    struct PanicRunner;
    impl Runner for PanicRunner {
        fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
            panic!("unexpected command: {program} {args:?} in {}", cwd.display());
        }
    }

    let t = temp_repo();
    // 1. Folder without Git: classified as NoGit with zero git commands.
    let plain = t.root.join("plain-folder");
    std::fs::create_dir_all(&plain).unwrap();
    assert_eq!(worktree::folder_reason(&PanicRunner, &plain), Some(FolderReason::NoGit));
    assert_eq!(worktree::inspect_folder_git_state(&plain), Some(FolderReason::NoGit));

    // 2. Bare repo: refused (None) with zero git commands.
    let bare = t.root.join("bare.git");
    std::fs::create_dir_all(bare.join("objects")).unwrap();
    std::fs::create_dir_all(bare.join("refs")).unwrap();
    std::fs::write(bare.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    assert_eq!(worktree::folder_reason(&PanicRunner, &bare), None);

    // 3. Normal Git repo with commits (root and subfolder): None (keeps worktree mode).
    let sub = t.repo.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    assert_eq!(worktree::folder_reason(&SystemRunner, &t.repo), None);
    assert_eq!(worktree::folder_reason(&SystemRunner, &sub), None);
    assert_eq!(worktree::inspect_folder_git_state(&t.repo), None);
    assert_eq!(worktree::folder_reason(&PanicRunner, &t.repo.join(".git")), None);

    // 4. Git repo with 0 commits (root and subfolder): NoCommits, while worktree::plan still fails closed.
    let empty = t.root.join("zero-commits");
    std::fs::create_dir_all(&empty).unwrap();
    git(&empty, &["init", "-q", "-b", "main"]);
    let empty_sub = empty.join("parte");
    std::fs::create_dir_all(&empty_sub).unwrap();
    assert_eq!(worktree::folder_reason(&SystemRunner, &empty), Some(FolderReason::NoCommits));
    assert_eq!(worktree::folder_reason(&SystemRunner, &empty_sub), Some(FolderReason::NoCommits));
    assert_eq!(worktree::inspect_folder_git_state(&empty), Some(FolderReason::NoCommits));
    assert!(worktree::plan(&SystemRunner, &empty, "x", "a1b2c3").unwrap_err().contains("ningún commit"));

    // 5. Missing directory returns None cleanly.
    assert_eq!(worktree::inspect_folder_git_state(&t.root.join("does-not-exist")), None);

    // 6. Plan constructors preserve folder_reason and honest notices.
    let no_git_plan = worktree::Plan::folder(plain.clone(), "notas");
    assert_eq!(no_git_plan.folder_reason, Some(FolderReason::NoGit));
    assert_eq!(no_git_plan.folder_notice(), Some(super::tools::FOLDER_NOTICE));
    let no_commits_plan = worktree::Plan::folder_with_reason(empty.clone(), "power", FolderReason::NoCommits);
    assert_eq!(no_commits_plan.folder_reason, Some(FolderReason::NoCommits));
    assert_eq!(no_commits_plan.folder_notice(), Some(super::tools::NO_COMMITS_NOTICE));
    let worktree_plan = worktree::plan(&SystemRunner, &t.repo, "ok", "a1b2c3").unwrap();
    assert_eq!(worktree_plan.folder_reason, None);
    assert_eq!(worktree_plan.folder_notice(), None);
}

#[test]
fn folder_reason_fails_closed_on_unborn_orphan_branch_when_repo_already_has_commits() {
    let t = temp_repo();
    git(&t.repo, &["checkout", "-q", "--orphan", "wip"]);
    assert_eq!(
        worktree::folder_reason(&SystemRunner, &t.repo),
        None,
        "an unborn orphan branch in a repo with existing commits must never downgrade to NoCommits"
    );
    assert_eq!(worktree::inspect_folder_git_state(&t.repo), None);
}
