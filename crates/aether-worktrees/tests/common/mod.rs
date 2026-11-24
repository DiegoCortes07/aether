//! Shared helpers: throwaway git repositories and runs of the compiled binary.
#![allow(dead_code)]

use serde_json::Value;
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A temporary directory under the system temp dir, removed when dropped.
pub struct Sandbox {
    pub root: PathBuf,
}

impl Sandbox {
    pub fn new() -> Self {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let unique = format!("{nanos}-{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed));
        let root = std::env::temp_dir().join(format!("aether-worktrees-test-{unique}"));
        fs::create_dir_all(&root).unwrap();
        // An empty global config keeps the user's own git settings out of every test.
        fs::write(root.join("gitconfig"), "").unwrap();
        Sandbox { root }
    }

    pub fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    /// `git init -b <branch>` with a local identity and signing disabled.
    pub fn init_repo(&self, name: &str, branch: &str) -> Repo {
        let dir = self.root.join(name);
        fs::create_dir_all(&dir).unwrap();
        let repo = Repo { dir, gitconfig: self.root.join("gitconfig") };
        repo.git(&["init", "-q", "-b", branch]);
        repo.git(&["config", "user.name", "Test Author"]);
        repo.git(&["config", "user.email", "test@example.invalid"]);
        repo.git(&["config", "commit.gpgsign", "false"]);
        repo
    }

    /// The compiled binary, with the same isolated git configuration as the repositories.
    pub fn tool(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_aether-worktrees"));
        isolate(&mut command, &self.root.join("gitconfig"));
        command.current_dir(&self.root).stdin(Stdio::null());
        command
    }

    /// Runs the binary with `args` from the sandbox root.
    pub fn run(&self, args: &[&str]) -> Run {
        run(self.tool().args(args))
    }

    /// A directory of fake executables (see [`fake_tool`]).
    pub fn bin_dir(&self) -> PathBuf {
        let dir = self.root.join("fake-bin");
        fs::create_dir_all(&dir).unwrap();
        dir
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        if fs::remove_dir_all(&self.root).is_err() {
            // Git marks object files read-only; clear that and retry once.
            make_writable(&self.root);
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

fn make_writable(path: &Path) {
    let Ok(metadata) = fs::symlink_metadata(path) else { return };
    let mut permissions = metadata.permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    let _ = fs::set_permissions(path, permissions);
    if metadata.is_dir() {
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            make_writable(&entry.path());
        }
    }
}

fn isolate(command: &mut Command, gitconfig: &Path) {
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_PREFIX", "RUSTC_WRAPPER"] {
        command.env_remove(name);
    }
    command.env("GIT_CONFIG_GLOBAL", gitconfig).env("GIT_CONFIG_NOSYSTEM", "1");
}

pub struct Repo {
    pub dir: PathBuf,
    gitconfig: PathBuf,
}

impl Repo {
    /// Runs git in the main checkout and returns its trimmed stdout; panics when git fails.
    pub fn git(&self, args: &[&str]) -> String {
        self.git_in(&self.dir, args)
    }

    pub fn git_in(&self, dir: &Path, args: &[&str]) -> String {
        let output = self.try_git_in(dir, args);
        assert!(
            output.status.success(),
            "git {args:?} failed in {}:\n{}{}",
            dir.display(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim_end().to_owned()
    }

    /// Runs git without asserting success (for commands expected to stop on a conflict).
    pub fn try_git_in(&self, dir: &Path, args: &[&str]) -> std::process::Output {
        let mut command = Command::new("git");
        isolate(&mut command, &self.gitconfig);
        command.current_dir(dir).args(args).stdin(Stdio::null()).output().unwrap()
    }

    pub fn write(&self, relative: &str, content: &str) {
        write_file(&self.dir.join(relative), content);
    }

    pub fn commit_file(&self, file: &str, content: &str, message: &str) {
        self.commit_file_in(&self.dir.clone(), file, content, message);
    }

    pub fn commit_file_in(&self, dir: &Path, file: &str, content: &str, message: &str) {
        write_file(&dir.join(file), content);
        self.git_in(dir, &["add", "--", file]);
        self.git_in(dir, &["commit", "-q", "-m", message]);
    }

    /// Writes `.aether/project.json` in the main checkout.
    pub fn config(&self, json: &str) {
        self.write(".aether/project.json", json);
    }

    /// Everything a read-only command must leave untouched: refs, worktree list, HEADs and
    /// the working-tree state of every given checkout.
    pub fn snapshot(&self, checkouts: &[&Path]) -> String {
        let mut text = String::new();
        text.push_str(&self.git(&["rev-parse", "--all"]));
        text.push_str("\n--refs--\n");
        text.push_str(&self.git(&["for-each-ref", "--format=%(refname) %(objectname)"]));
        text.push_str("\n--worktrees--\n");
        text.push_str(&self.git(&["worktree", "list", "--porcelain"]));
        for checkout in checkouts {
            text.push_str("\n--checkout--\n");
            text.push_str(&self.git_in(checkout, &["rev-parse", "HEAD"]));
            text.push('\n');
            text.push_str(&self.git_in(checkout, &["status", "--porcelain"]));
        }
        text
    }

    /// The raw index file of a checkout: a read-only command must not even refresh it.
    pub fn index_bytes(&self, checkout: &Path) -> Vec<u8> {
        let git_dir = self.git_in(checkout, &["rev-parse", "--absolute-git-dir"]);
        fs::read(Path::new(&git_dir).join("index")).unwrap()
    }
}

pub fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

/// The observable result of one run of the binary.
pub struct Run {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Run {
    /// Parses stdout as the single JSON document `--json` promises.
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.stdout)
            .unwrap_or_else(|error| panic!("stdout is not one JSON document ({error}):\n{}\nstderr:\n{}", self.stdout, self.stderr))
    }
}

pub fn run(command: &mut Command) -> Run {
    let output = command.output().unwrap();
    Run {
        code: output.status.code().expect("the binary exits with a code"),
        stdout: String::from_utf8(output.stdout).expect("stdout is UTF-8"),
        stderr: String::from_utf8(output.stderr).expect("stderr is UTF-8"),
    }
}

/// True when both paths name the same existing directory (tolerates `/` vs `\` and short names).
pub fn same_path(left: &str, right: &Path) -> bool {
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

pub fn path_arg(path: &Path) -> &str {
    path.to_str().expect("test paths are UTF-8")
}

/// What a fake executable does when a verification step runs it.
pub enum Fake {
    /// Prints `FAKE <name> <arguments>` and exits 0.
    Echo,
    /// Prints `RUSTC_WRAPPER=[<value>]` and exits 0.
    PrintRustcWrapper,
}

/// Creates an executable named `name` in `bin_dir`: a `.cmd` shim on Windows (the shape npm and
/// pnpm ship), a shell script elsewhere.
pub fn fake_tool(bin_dir: &Path, name: &str, fake: Fake) {
    #[cfg(windows)]
    {
        let body = match fake {
            Fake::Echo => format!("@echo off\r\necho FAKE {name} %*\r\n"),
            Fake::PrintRustcWrapper => "@echo off\r\necho RUSTC_WRAPPER=[%RUSTC_WRAPPER%]\r\n".to_owned(),
        };
        fs::write(bin_dir.join(format!("{name}.cmd")), body).unwrap();
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let body = match fake {
            Fake::Echo => format!("#!/bin/sh\necho \"FAKE {name} $*\"\n"),
            Fake::PrintRustcWrapper => "#!/bin/sh\necho \"RUSTC_WRAPPER=[$RUSTC_WRAPPER]\"\n".to_owned(),
        };
        let path = bin_dir.join(name);
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// The directory that holds the `git` executable found on the current `PATH`.
pub fn git_dir_on_path() -> PathBuf {
    let names: &[&str] = if cfg!(windows) { &["git.exe", "git.cmd"] } else { &["git"] };
    let path = std::env::var_os("PATH").expect("PATH is set");
    std::env::split_paths(&path)
        .find(|dir| names.iter().any(|name| dir.join(name).is_file()))
        .expect("git is on PATH")
}

/// A `PATH` holding only the fake executables and git, so nothing else on the machine (a real
/// cargo, a real sccache) can leak into a test.
pub fn fake_path(bin_dir: &Path) -> OsString {
    std::env::join_paths([bin_dir.to_path_buf(), git_dir_on_path()]).unwrap()
}

/// The command of a step in `verify --json`, joined with single spaces.
pub fn command_of(step: &Value) -> String {
    step["command"]
        .as_array()
        .expect("a step has a command array")
        .iter()
        .map(|part| part.as_str().expect("command parts are strings"))
        .collect::<Vec<_>>()
        .join(" ")
}

impl Repo {
    /// Commits `file` in `dir` with fixed author and committer dates (`2024-03-01T12:00:00Z`
    /// form), for tests where the order of commits in time matters.
    pub fn commit_dated(&self, dir: &Path, file: &str, content: &str, message: &str, date: &str) {
        write_file(&dir.join(file), content);
        self.git_in(dir, &["add", "--", file]);
        let mut command = Command::new("git");
        isolate(&mut command, &self.gitconfig);
        let output = command
            .current_dir(dir)
            .env("GIT_AUTHOR_DATE", date)
            .env("GIT_COMMITTER_DATE", date)
            .args(["commit", "-q", "-m", message])
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(output.status.success(), "dated commit failed: {}", String::from_utf8_lossy(&output.stderr));
    }

    /// True when `refs/heads/<branch>` exists.
    pub fn has_branch(&self, branch: &str) -> bool {
        self.try_git_in(&self.dir, &["show-ref", "--verify", "--quiet", &format!("refs/heads/{branch}")]).status.success()
    }

    /// Adds a linked worktree for a new `branch` starting at `from`, in a sibling directory of
    /// the repository named after the branch.
    pub fn add_worktree(&self, branch: &str, from: &str) -> PathBuf {
        let name: String = branch.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let path = self.dir.parent().unwrap().join(format!("wt-{name}"));
        self.git(&["worktree", "add", "-q", "-b", branch, path_arg(&path), from]);
        path
    }
}
