use super::{command, digest, parse_status, Blob};
use crate::aether::{compute::{source::Checkout, store::Store}, workspace::Runner};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Temp(PathBuf);
impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

struct LocalGit { global_config: PathBuf }
impl LocalGit {
    fn run_git(&self, args: &[String], cwd: &Path, index: Option<&Path>) -> Result<(i32, String), String> {
        let mut command = Command::new("git");
        crate::aether::workspace::pin_git_env(&mut command);
        command.env_remove("GIT_CONFIG_PARAMETERS").env("GIT_ALLOW_PROTOCOL", "").env("GIT_OPTIONAL_LOCKS", "0")
            .args(args).current_dir(cwd).env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", &self.global_config).env("GIT_TERMINAL_PROMPT", "0");
        if let Some(index) = index { command.env("GIT_INDEX_FILE", index); }
        let output = command.output().map_err(|error| error.to_string())?;
        let mut text = String::from_utf8(output.stdout).map_err(|error| error.to_string())?;
        text.push_str(&String::from_utf8(output.stderr).map_err(|error| error.to_string())?);
        Ok((output.status.code().unwrap_or(1), text))
    }
}
impl Runner for LocalGit {
    fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        if program != "git" { return Err("only Git is permitted in this test runner".into()); }
        self.run_git(args, cwd, None)
    }
    fn run_readonly_git(&self, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        self.run_git(args, cwd, None)
    }
    fn compute_listing(&self, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        self.run_git(args, cwd, None)
    }
    fn compute_snapshot_git(&self, cwd: &Path, index: &Path, args: &[String]) -> Result<(i32, String), String> {
        self.run_git(args, cwd, Some(index))
    }
}

fn git_text(runner: &LocalGit, root: &Path, args: &[&str]) -> String {
    let args = args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
    let (code, output) = runner.run_git(&args, root, None).unwrap();
    assert_eq!(code, 0, "git {args:?}: {output}");
    output.trim_end_matches(['\r', '\n']).to_owned()
}

fn fixture() -> (Temp, Store, LocalGit, PathBuf, String) {
    let temp = Temp(std::env::temp_dir().join(format!("compute-snapshot-{}", uuid::Uuid::new_v4())));
    let root = temp.0.join("repo");
    fs::create_dir_all(&root).unwrap();
    let global_config = temp.0.join("empty.gitconfig");
    fs::write(&global_config, "").unwrap();
    let git = LocalGit { global_config };
    git_text(&git, &root, &["init", "--quiet", "--template="]);
    fs::write(root.join("staged.txt"), b"base staged file").unwrap();
    fs::write(root.join("unstaged.txt"), b"base unstaged file").unwrap();
    fs::create_dir_all(root.join("gone/sub")).unwrap();
    fs::write(root.join("gone/sub/deleted.txt"), b"to be deleted").unwrap();
    let add = ["add", "--", "staged.txt", "unstaged.txt", "gone/sub/deleted.txt"].map(str::to_owned);
    assert_eq!(git.run_git(&add, &root, None).unwrap().0, 0);
    let commit = ["-c", "user.name=Snapshot Test", "-c", "user.email=snapshot@local.invalid", "commit", "--quiet", "-m", "base"]
        .map(str::to_owned);
    assert_eq!(git.run_git(&commit, &root, None).unwrap().0, 0);
    fs::write(root.join("staged.txt"), b"approved staged bytes").unwrap();
    let add = ["add", "--", "staged.txt"].map(str::to_owned);
    assert_eq!(git.run_git(&add, &root, None).unwrap().0, 0);
    fs::write(root.join("unstaged.txt"), b"approved unstaged bytes").unwrap();
    fs::remove_dir_all(root.join("gone")).unwrap();

    let data = temp.0.join("data");
    fs::create_dir_all(&data).unwrap();
    let mut db = Store::open(&data).unwrap();
    let repo = Checkout::new(&git, &root);
    let project = db.project(&repo.project_key().unwrap()).unwrap();
    (temp, db, git, root, project)
}

#[test]
fn status_capture_accepts_tracked_changes_untracked_files_and_deletes() {
    let status = " M src/main.rs\0?? notes.txt\0 D old.txt\0";
    let changes = parse_status(status).unwrap();
    assert_eq!(changes.iter().map(|change| change.path.as_str()).collect::<Vec<_>>(),
        ["src/main.rs", "notes.txt", "old.txt"]);
    assert!(changes[2].deleted);
}

#[test]
fn status_capture_rejects_ambiguous_renames_conflicts_and_nonportable_paths() {
    assert!(parse_status("MM file.txt\0").is_err());
    assert!(parse_status("R  new.txt\0old.txt\0").is_err());
    assert!(parse_status("UU file.txt\0").is_err());
    assert!(parse_status("?? .ssh/id_rsa\0").is_err());
    assert!(parse_status("?? bad\\name\0").is_err());
    assert!(parse_status("?? missing terminator").is_err());
}

#[test]
fn snapshot_fingerprint_binds_paths_modes_bytes_project_worktree_head_and_deletions() {
    let a = Blob { path: "src/a.rs".into(), mode: 0o100644, bytes: Some(b"a".to_vec()) };
    let b = Blob { path: "src/b.rs".into(), mode: 0o100755, bytes: Some(b"b".to_vec()) };
    let fingerprint = |project: &str, worktree: &str, head: &str, files: &[Blob]| digest(project, Path::new(worktree), head, files);
    assert_eq!(fingerprint("p", "/repo", "h", &[a.clone(), b.clone()]), fingerprint("p", "/repo", "h", &[b.clone(), a.clone()]));
    assert_ne!(fingerprint("p", "/repo", "h", &[a.clone(), b.clone()]), fingerprint("p", "/repo", "h", &[Blob { mode: 0o100644, ..b.clone() }, a.clone()]));
    assert_ne!(fingerprint("p", "/repo", "h", &[a.clone(), b.clone()]), fingerprint("p", "/repo", "h", &[Blob { bytes: Some(b"changed".to_vec()), ..b.clone() }, a.clone()]));
    assert_ne!(fingerprint("p", "/repo", "h", &[a.clone()]), fingerprint("p", "/repo", "h", &[Blob { path: "src/c.rs".into(), ..a.clone() }]));
    assert_ne!(fingerprint("p", "/repo", "h", &[a.clone()]), fingerprint("other", "/repo", "h", &[a.clone()]));
    assert_ne!(fingerprint("p", "/repo", "h", &[a.clone()]), fingerprint("p", "/other", "h", &[a.clone()]));
    assert_ne!(fingerprint("p", "/repo", "h", &[a.clone()]), fingerprint("p", "/repo", "other", &[a.clone()]));
    let deleted = Blob { path: "gone.rs".into(), mode: 0, bytes: None };
    let empty = Blob { path: "gone.rs".into(), mode: 0o100644, bytes: Some(Vec::new()) };
    assert_ne!(fingerprint("p", "/repo", "h", &[deleted]), fingerprint("p", "/repo", "h", &[empty]));
}

#[test]
fn public_preview_and_capture_keep_real_index_refs_and_working_tree_unchanged() {
    let (_temp, db, git, root, project) = fixture();
    let repo = Checkout::new(&crate::aether::workspace::SystemRunner, &root);
    let head_before = git_text(&git, &root, &["rev-parse", "HEAD"]);
    let tree_before = git_text(&git, &root, &["write-tree"]);
    let refs_before = git_text(&git, &root, &["for-each-ref", "--format=%(refname)=%(objectname)"]);
    let objects_before = git_text(&git, &root, &["count-objects", "-v"]);
    let index_before = fs::read(root.join(".git/index")).unwrap();
    let staged_before = fs::read(root.join("staged.txt")).unwrap();
    let unstaged_before = fs::read(root.join("unstaged.txt")).unwrap();

    let preview = command(&db, &repo, &project, "").unwrap();
    assert!(preview.contains("staged.txt") && preview.contains("unstaged.txt") && preview.contains("deleted.txt") && preview.contains("Huella:"), "{preview}");
    let approved = preview.lines().find_map(|line| line.strip_prefix("Huella: ")).unwrap();
    assert_eq!(git_text(&git, &root, &["count-objects", "-v"]), objects_before);
    assert_eq!(git_text(&git, &root, &["rev-parse", "HEAD"]), head_before);
    assert_eq!(git_text(&git, &root, &["write-tree"]), tree_before);
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index_before);
    let created = command(&db, &repo, &project, &format!("crear {approved}")).unwrap();
    let commit = created.lines().find_map(|line| line.strip_prefix("Instantánea privada creada: ")).unwrap();
    assert_eq!(git_text(&git, &root, &["show", &format!("{commit}:staged.txt")]), "approved staged bytes");
    assert_eq!(git_text(&git, &root, &["show", &format!("{commit}:unstaged.txt")]), "approved unstaged bytes");
    let absent = ["cat-file", "-e", &format!("{commit}:gone/sub/deleted.txt")].map(str::to_owned);
    assert_ne!(git.run_git(&absent, &root, None).unwrap().0, 0);
    assert_eq!(git_text(&git, &root, &["rev-list", "--parents", "-n", "1", commit]), format!("{commit} {head_before}"));

    assert_eq!(git_text(&git, &root, &["rev-parse", "HEAD"]), head_before);
    assert_eq!(git_text(&git, &root, &["write-tree"]), tree_before);
    assert_eq!(git_text(&git, &root, &["for-each-ref", "--format=%(refname)=%(objectname)"]), refs_before);
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index_before);
    assert_eq!(fs::read(root.join("staged.txt")).unwrap(), staged_before);
    assert_eq!(fs::read(root.join("unstaged.txt")).unwrap(), unstaged_before);
}

#[test]
fn public_confirmation_rejects_changed_tree_before_object_creation() {
    let (_temp, db, git, root, project) = fixture();
    let repo = Checkout::new(&git, &root);
    let preview = command(&db, &repo, &project, "").unwrap();
    let approved = preview.lines().find_map(|line| line.strip_prefix("Huella: ")).unwrap();
    let objects_before = git_text(&git, &root, &["count-objects", "-v"]);
    fs::write(root.join("unstaged.txt"), b"substituted bytes").unwrap();
    assert!(command(&db, &repo, &project, &format!("crear {approved}")).unwrap_err().contains("unstable_tree"));
    assert_eq!(git_text(&git, &root, &["count-objects", "-v"]), objects_before);
}

#[test]
fn public_preview_rejects_a_checkout_subfolder_instead_of_listing_relative_paths() {
    let (_temp, db, git, root, project) = fixture();
    let nested = root.join("nested");
    fs::create_dir(&nested).unwrap();
    let repo = Checkout::new(&git, &nested);
    assert!(command(&db, &repo, &project, "").is_err());
}

#[test]
fn snapshot_preview_refuses_custom_filters_before_asking_git_to_read_working_files() {
    let (_temp, db, git, root, project) = fixture();
    git_text(&git, &root, &["config", "filter.example.required", "true"]);
    let repo = Checkout::new(&crate::aether::workspace::SystemRunner, &root);
    assert!(command(&db, &repo, &project, "").is_err());
    assert!(repo.select(None).is_err());
}
