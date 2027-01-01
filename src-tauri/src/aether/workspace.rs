//! Creating things on disk and on GitHub, in a few closed steps.
//!
//! Every step is a plain function over a `Runner` (the way `git` and `gh` are launched), so tests use a
//! fake and the real one never goes through a shell: arguments are passed as a list. Names are checked
//! before anything is created, nothing is ever overwritten or deleted except what this very call just
//! created (and only to undo itself), and GitHub steps use the user's own `gh` login without ever seeing
//! the token.
//!
//! Folders that already exist are not trusted: the real runner pins git's hooks and fsmonitor off for
//! every command (a repository an agent has been working in may carry hooks or settings that run code),
//! and a folder only counts as a repository when it is the top level of one, never a subfolder of
//! some other repository.
use std::path::{Path, PathBuf};

/// Display-only external worktree metadata. Never use this association for authorization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorktreeProject {
    pub path: PathBuf,
    pub parent: PathBuf,
    pub branch: Option<String>,
}

/// Reads only bounded Git administrative pointer files, without spawning Git or scanning directories.
/// Positive and negative results are cached briefly; at most 64 distinct paths are retained.
pub(crate) fn worktree_project(path: &Path) -> Option<WorktreeProject> {
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};
    type Cache = Vec<(PathBuf, Instant, Option<WorktreeProject>)>;
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    if let Some((_, _, result)) = cache.lock().unwrap().iter().find(|(p, at, _)| p == path && at.elapsed() < Duration::from_secs(5)) {
        return result.clone();
    }
    let result = linked_worktree(path);
    let mut cache = cache.lock().unwrap();
    cache.retain(|(p, _, _)| p != path);
    if cache.len() >= 64 { cache.remove(0); }
    cache.push((path.to_path_buf(), Instant::now(), result.clone()));
    result
}

/// Revalidates a worktree's bounded pointer chain without consulting the short-lived display cache.
pub(crate) fn linked_worktree(path: &Path) -> Option<WorktreeProject> {
    fn pointer(path: &Path) -> Option<String> {
        use std::io::Read;
        if !std::fs::symlink_metadata(path).ok()?.is_file() { return None; }
        let mut text = String::new();
        std::fs::File::open(path).ok()?.take(4097).read_to_string(&mut text).ok()?;
        (text.len() <= 4096).then(|| text.trim().to_owned())
    }
    (|| {
        if !path.is_absolute() || path.to_string_lossy().replace('\\', "/").starts_with("//") { return None; }
        #[cfg(windows)] {
            let text = path.to_string_lossy();
            if text.as_bytes().get(1) == Some(&b':') && crate::terminal::sys::is_remote_drive(text.as_bytes()[0] as char) { return None; }
        }
        #[cfg(unix)]
        if crate::terminal::sys::is_remote_path(path) { return None; }
        let mut path = path.canonicalize().ok()?;
        // First Git boundary wins, including an ordinary repository or malformed pointer.
        // Never walk through a nested repository to claim its enclosing worktree.
        let git_file = (0..32).find_map(|_| {
            let marker = path.join(".git");
            if std::fs::symlink_metadata(&marker).is_ok() { return Some(marker); }
            if !path.pop() { return Some(PathBuf::new()); }
            None
        })?;
        let text = pointer(&git_file)?;
        let target = text.strip_prefix("gitdir: ")?;
        if target.replace('\\', "/").starts_with("//") { return None; }
        let gitdir = path.join(target).canonicalize().ok()?;
        // Worktree administrative directories are under <parent>/.git/worktrees/<id>.
        if gitdir.parent()?.file_name()? != "worktrees" || gitdir.parent()?.parent()?.file_name()? != ".git" { return None; }
        let common = pointer(&gitdir.join("commondir"))?;
        if common.replace('\\', "/").starts_with("//") { return None; }
        let common = gitdir.join(common).canonicalize().ok()?;
        if common.file_name()? != ".git" || gitdir.parent()? != common.join("worktrees") { return None; }
        // Reciprocal pointer prevents a forged .git file from claiming somebody else's worktree.
        let backlink = pointer(&gitdir.join("gitdir"))?;
        if backlink.replace('\\', "/").starts_with("//") { return None; }
        let backlink = gitdir.join(backlink).canonicalize().ok()?;
        if backlink != git_file.canonicalize().ok()? { return None; }
        let branch = pointer(&gitdir.join("HEAD")).and_then(|head| head.strip_prefix("ref: refs/heads/").map(str::to_owned));
        Some(WorktreeProject { parent: real_path(common.parent()?).ok()?, path: real_path(&path).ok()?, branch })
    })()
}

/// Pins git for a folder we do not trust: nothing from `GIT_*` in our own environment, and command-line level settings
/// (they beat the repository's own) with no hooks, no fsmonitor program and no custom ssh command. One source of truth for
/// every place that runs git on a user folder (`SystemRunner`, the verification reader).
pub(crate) fn pin_git_env(cmd: &mut std::process::Command) {
    for var in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY"] { cmd.env_remove(var); }
    cmd.env("GIT_NO_REPLACE_OBJECTS", "1").env("GIT_NO_LAZY_FETCH", "1");
    cmd.env("GIT_CONFIG_COUNT", "3")
        .env("GIT_CONFIG_KEY_0", "core.hooksPath").env("GIT_CONFIG_VALUE_0", null_device())
        .env("GIT_CONFIG_KEY_1", "core.fsmonitor").env("GIT_CONFIG_VALUE_1", "false")
        .env("GIT_CONFIG_KEY_2", "core.sshCommand").env("GIT_CONFIG_VALUE_2", "ssh");
}

/// Only the session explicitly named in the Compute confirmation is eligible.
/// Do not read the values of inherited tokens or pass them to gh.
pub(crate) fn pin_saved_gh(cmd: &mut std::process::Command) {
    for name in ["GH_REPO","GH_HOST","GH_TOKEN","GITHUB_TOKEN","GH_ENTERPRISE_TOKEN","GITHUB_ENTERPRISE_TOKEN","GH_DEBUG"] {
        cmd.env_remove(name);
    }
    cmd.env("GH_PROMPT_DISABLED", "1").env("GH_PAGER", "").env("PAGER", "")
        .env("GH_NO_UPDATE_NOTIFIER","1").env("GH_NO_EXTENSION_UPDATE_NOTIFIER","1");
}

#[derive(Clone, Copy)]
enum ChildPolicy<'a> { Normal, ReadOnlyGit, Snapshot(&'a Path), GitHub, SavedGitHub }

/// Runs a program in a folder and returns (exit code, stdout+stderr).
pub trait Runner: Send + Sync {
    fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String>;

    /// One fixed, local Compute-only binary pack operation. General runners decline it by default.
    fn local_compute_pack(&self, _cwd: &Path, _commit: &str, _base: Option<&str>) -> Result<Vec<u8>, String> {
        Err("local Git-pack capture is unavailable".into())
    }

    /// Reads one bounded blob from a private Compute quarantine object store.
    /// General/fake runners deny by default; this is never a checkout operation.
    fn compute_quarantine_blob(&self, _git_dir: &Path, _oid: &str) -> Result<Vec<u8>, String> {
        Err("bounded quarantine blob inspection is unavailable".into())
    }

    /// Exports a binary-safe patch for two exact commits in a private quarantine.
    /// General runners deny this operation unless they explicitly implement it.
    fn compute_quarantine_patch(&self, _git_dir: &Path, _args: &[String]) -> Result<Vec<u8>, String> {
        Err("private quarantine patch export is unavailable".into())
    }

    /// Fixed local snapshot plumbing. No fallback to the checkout index, even in a fake runner.
    fn compute_snapshot_git(&self, _cwd: &Path, _index: &Path, _args: &[String]) -> Result<(i32, String), String> {
        Err("private Git index is unavailable".into())
    }

    /// Bounded NUL-delimited listings may legitimately exceed the ordinary 64 KiB cap.
    fn compute_listing(&self, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        let mut command = vec!["--no-replace-objects".into(), "-c".into(), "core.fsmonitor=false".into()];
        command.extend_from_slice(args);
        self.run_readonly_git(&command, cwd)
    }

    /// Git for an explicitly confirmed read-only worktree; production overrides this with safer config isolation.
    fn run_readonly_git(&self, args: &[String], cwd: &Path) -> Result<(i32, String), String> { self.run("git", args, cwd) }

    /// Read-only Git with a larger output cap (`LONG_LIMIT`, 4 MiB) for bounded history inspections.
    fn run_readonly_git_long(&self, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        self.run_readonly_git(args, cwd)
    }

    /// `run` for the list of a whole folder's files, which may be much longer than what anything else reads. The default is
    /// plain `run`, so every other runner behaves as before.
    fn run_long(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> { self.run(program, args, cwd) }

    /// `gh` with its arguments, for the read-only GitHub client. `keep_tail` asks for the LAST bytes of a long output instead of
    /// an error (a CI log). The default is plain `run`, so every other runner behaves as before.
    fn run_gh(&self, args: &[String], cwd: &Path, _keep_tail: bool) -> Result<(i32, String), String> { self.run("gh", args, cwd) }

    /// Separate from ordinary GitHub operations, which retain their existing credential policy.
    fn run_saved_gh(&self, args: &[String], cwd: &Path) -> Result<(i32, String), String> { self.run_gh(args, cwd, false) }
}

const TIME_LIMIT: std::time::Duration = std::time::Duration::from_secs(90);
const OUTPUT_LIMIT: usize = 64 * 1024;
const LONG_LIMIT: usize = 4 * 1024 * 1024;
/// How much of a long output `run_gh(.., keep_tail = true)` holds on to; the caller cuts it further.
const TAIL_KEEP: usize = 256 * 1024;

fn null_device() -> &'static str { if cfg!(windows) { "NUL" } else { "/dev/null" } }

/// The real thing: no shell, no console window, a time limit, git's code-running settings pinned off.
pub struct SystemRunner;

// Only this fixed, non-recursive query may see the normal checkout setting.
const CHECKOUT_EOL: [&str; 4] = ["config", "--no-includes", "--get", "core.autocrlf"];
const AUTOCRLF_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(30);
const AUTOCRLF_CACHE_CAP: usize = 64;

#[derive(Clone, PartialEq, Eq)]
struct AutocrlfStamp {
    config: Option<(std::time::SystemTime, u64)>,
}

struct AutocrlfEntry {
    key: PathBuf,
    at: std::time::Instant,
    stamp: AutocrlfStamp,
    mode: Option<&'static str>,
}

fn autocrlf_cache() -> &'static std::sync::Mutex<Vec<AutocrlfEntry>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Vec<AutocrlfEntry>>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

#[cfg(test)]
thread_local! { static AUTOCRLF_LOOKUPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }

fn autocrlf_stamp(cwd: &Path) -> AutocrlfStamp {
    let dot_git = cwd.join(".git");
    let config_path = if dot_git.is_dir() {
        Some(dot_git.join("config"))
    } else {
        worktree_project(cwd).map(|wt| wt.parent.join(".git").join("config"))
    };
    let config = config_path
        .and_then(|p| std::fs::metadata(p).ok())
        .and_then(|m| Some((m.modified().ok()?, m.len())));
    AutocrlfStamp { config }
}

impl Runner for SystemRunner {
    fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> { self.exec(program, args, cwd, false, None) }

    fn local_compute_pack(&self, cwd: &Path, commit: &str, base: Option<&str>) -> Result<Vec<u8>, String> {
        self.capture_compute_pack(cwd, commit, base)
    }

    fn compute_quarantine_blob(&self, git_dir: &Path, oid: &str) -> Result<Vec<u8>, String> {
        self.capture_compute_quarantine_blob(git_dir, oid)
    }

    fn compute_quarantine_patch(&self, git_dir: &Path, args: &[String]) -> Result<Vec<u8>, String> {
        self.capture_compute_quarantine_patch(git_dir, args)
    }

    fn compute_snapshot_git(&self, cwd: &Path, index: &Path, args: &[String]) -> Result<(i32, String), String> {
        let invalid = "no se pudo aislar el índice de la instantánea";
        let parent = index.parent().ok_or(invalid)?;
        let slot = parent.file_name().and_then(|name| name.to_str()).and_then(|name| name.strip_prefix("private-"));
        if !index.is_absolute() || index.file_name().and_then(|s| s.to_str()) != Some("index")
            || !slot.is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            || real_path(parent)?.starts_with(real_path(cwd)?)
            || !std::fs::symlink_metadata(parent).is_ok_and(|meta| meta.is_dir() && !meta.is_symlink())
        { return Err(invalid.into()); }
        let oid = |v: &str| matches!(v.len(), 40 | 64) && v.bytes().all(|b| b.is_ascii_hexdigit());
        let path = aether_run::bundle::portable_path;
        let input = |v: &str| {
            let file = Path::new(v);
            file.parent() == Some(parent) && file.file_name().and_then(|s| s.to_str())
                .and_then(|s| s.strip_prefix("blob-")).is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                && std::fs::symlink_metadata(file).is_ok_and(|m| m.is_file() && !m.is_symlink())
        };
        let tokens: Vec<_> = args.iter().map(String::as_str).collect();
        match tokens.as_slice() {
            ["read-tree", id] if oid(id) => {}
            ["update-index", "--add", "--cacheinfo", "100644" | "100755", id, name] if oid(id) && path(name) => {}
            ["update-index", "--force-remove", "--", name] if path(name) => {}
            ["write-tree"] => {}
            ["hash-object", "-w", "--no-filters", "--", file]
            | ["hash-object", "-w", "-t", "commit", "--no-filters", "--", file] if input(file) => {}
            _ => return Err(invalid.into()),
        }
        let mut cmd = vec!["--no-replace-objects".into(), "--literal-pathspecs".into(),
            "-c".into(), "core.splitIndex=false".into(), "-c".into(), "core.sparseCheckout=false".into(),
            "-c".into(), "index.sparse=false".into(), "-c".into(), "core.untrackedCache=false".into()];
        cmd.extend_from_slice(args);
        self.exec_up_to(OUTPUT_LIMIT, "git", &cmd, cwd, ChildPolicy::Snapshot(index), None)
    }

    fn compute_listing(&self, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        if !matches!(args.first().map(String::as_str), Some("status" | "ls-files" | "diff-tree"))
            || !args.iter().any(|s| s == "-z") {
            return Err("se esperaba una lista de rutas de Git".into());
        }
        if args[0] == "status" {
            // Even status can execute clean filters or recurse into a submodule.
            // Reject their presence before examining a selected working tree.
            let config = ["config", "--no-includes", "--name-only", "--get-regexp",
                r"^(filter\.|include(if)?\.|core\.(worktree|sparsecheckout)$)"].map(str::to_owned);
            let (code, matched) = self.exec_up_to(OUTPUT_LIMIT, "git", &config, cwd, ChildPolicy::ReadOnlyGit, None)?;
            if code != 1 || !matched.is_empty() { return Err("configuración Git incompatible con Compute".into()); }
            let index = ["ls-files", "--stage", "-z"].map(str::to_owned);
            let (code, paths) = self.exec_up_to(LONG_LIMIT, "git", &index, cwd, ChildPolicy::ReadOnlyGit, None)?;
            if code != 0 || paths.split_terminator('\0').any(|record| record.starts_with("160000 ")) {
                return Err("no se puede comprobar el índice local sin submódulos".into());
            }
        }
        let mut cmd = vec!["--no-replace-objects".into(), "--no-optional-locks".into(),
            "-c".into(), "core.untrackedCache=false".into()];
        if let Some(mode) = self.cached_autocrlf(cwd) {
            cmd.extend(["-c".to_owned(), format!("core.autocrlf={mode}")]);
        }
        cmd.extend_from_slice(args);
        if args[0] == "status" { cmd.push("--ignore-submodules=all".to_owned()); }
        self.exec_up_to(LONG_LIMIT, "git", &cmd, cwd, ChildPolicy::ReadOnlyGit, None)
    }

    fn run_readonly_git(&self, args: &[String], cwd: &Path) -> Result<(i32, String), String> { self.exec_readonly_git(args, cwd) }

    fn run_readonly_git_long(&self, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        self.exec_readonly_git_limit(LONG_LIMIT, args, cwd)
    }

    fn run_long(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> { self.exec_up_to(LONG_LIMIT, program, args, cwd, ChildPolicy::Normal, None) }

    fn run_saved_gh(&self, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        self.exec_up_to(OUTPUT_LIMIT, "gh", args, cwd, ChildPolicy::SavedGitHub, None)
    }

    fn run_gh(&self, args: &[String], cwd: &Path, keep_tail: bool) -> Result<(i32, String), String> {
        self.exec("gh", args, cwd, true, keep_tail.then_some(TAIL_KEEP))
    }
}

impl SystemRunner {
    fn capture_compute_quarantine_blob(&self, git_dir: &Path, oid: &str) -> Result<Vec<u8>, String> {
        const LIMIT: usize = aether_run::bundle::MAX_FILE_BYTES as usize;
        if !git_dir.is_absolute() || !git_dir.is_dir()
            || oid.len() != 40 || !oid.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        { return Err("invalid quarantine blob request".into()); }
        self.capture_compute_quarantine_bytes(git_dir, &["cat-file".into(), "blob".into(), oid.into()], LIMIT)
    }

    fn capture_compute_quarantine_patch(&self, git_dir: &Path, args: &[String]) -> Result<Vec<u8>, String> {
        const LIMIT: usize = aether_run::bundle::MAX_BYTES as usize;
        let valid_oid = |value: &str| value.len() == 40 && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        let tokens = args.iter().map(String::as_str).collect::<Vec<_>>();
        let expected = ["diff", "--binary", "--full-index", "--no-ext-diff", "--no-textconv", "--no-renames",
            "--no-color", "--no-relative", "--src-prefix=a/", "--dst-prefix=b/"];
        let Some([base, commit, "--"]) = tokens.strip_prefix(expected.as_slice()) else {
            return Err("invalid quarantine patch request".into());
        };
        if !git_dir.is_absolute() || !git_dir.is_dir() || !valid_oid(base) || !valid_oid(commit) || base == commit
        {
            return Err("invalid quarantine patch request".into());
        }
        self.capture_compute_quarantine_bytes(git_dir, args, LIMIT)
    }

    fn capture_compute_quarantine_bytes(&self, git_dir: &Path, args: &[String], limit: usize) -> Result<Vec<u8>, String> {
        use std::io::Read;
        use std::process::{Command, Stdio};
        use std::sync::{Arc, Condvar, Mutex};
        if crate::tool_time::cancelled() || crate::tool_time::remaining(TIME_LIMIT).is_zero() {
            return Err("quarantine inspection is unavailable".into());
        }
        let mut cmd = Command::new("git");
        cmd.args(["--no-replace-objects", "--git-dir"])
            .arg(git_dir).args(args)
            .current_dir(git_dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        pin_git_env(&mut cmd);
        for name in ["GIT_CONFIG", "GIT_CONFIG_PARAMETERS", "GIT_CONFIG_GLOBAL", "GIT_CONFIG_SYSTEM",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_NAMESPACE", "GIT_TRACE", "GIT_TRACE_SETUP",
            "GIT_TRACE_PACKET", "GIT_TRACE_PERFORMANCE"] { cmd.env_remove(name); }
        cmd.env("GIT_ALLOW_PROTOCOL", "").env("GIT_CONFIG_COUNT", "4")
            .env("GIT_CONFIG_KEY_0", "core.hooksPath").env("GIT_CONFIG_VALUE_0", null_device())
            .env("GIT_CONFIG_KEY_1", "core.fsmonitor").env("GIT_CONFIG_VALUE_1", "false")
            .env("GIT_CONFIG_KEY_2", "core.sshCommand").env("GIT_CONFIG_VALUE_2", "ssh")
            .env("GIT_CONFIG_KEY_3", "protocol.allow").env("GIT_CONFIG_VALUE_3", "never")
            .env("GIT_CONFIG_GLOBAL", null_device()).env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ATTR_NOSYSTEM", "1").env("GIT_TERMINAL_PROMPT", "0").env("GIT_PAGER", "cat").env("PAGER", "cat");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let (job, mut child) = if crate::tool_time::owns_tree() {
            let (job, child) = crate::opencode_process::spawn_owned(&mut cmd)
                .map_err(|_| "quarantine inspection is unavailable")?;
            (Some(job), child)
        } else {
            (None, cmd.spawn().map_err(|_| "quarantine inspection is unavailable")?)
        };
        let stop = |child: &mut std::process::Child| {
            if let Some(job) = &job { let _ = job.terminate(1); let _ = child.kill(); }
            else { kill_tree(child); }
        };
        let out = child.stdout.take().ok_or("quarantine stdout is unavailable")?;
        let err = child.stderr.take().ok_or("quarantine stderr is unavailable")?;
        let captured = Arc::new(Mutex::new((Vec::<u8>::new(), false)));
        let done = Arc::new((Mutex::new(0usize), Condvar::new()));
        let mut readers = Vec::new();
        for (mut pipe, keep) in [(Box::new(out) as Box<dyn Read + Send>, true), (Box::new(err) as Box<dyn Read + Send>, false)] {
            let sink = captured.clone(); let completed = done.clone();
            readers.push(std::thread::spawn(move || {
                let mut bytes = [0u8; 8192];
                loop {
                    match pipe.read(&mut bytes) {
                        Ok(0) => break,
                        Err(_) => { sink.lock().unwrap_or_else(|e| e.into_inner()).1 = true; break; }
                        Ok(n) if keep => {
                            let mut state = sink.lock().unwrap_or_else(|e| e.into_inner());
                            if state.0.len().saturating_add(n) > limit { state.1 = true; }
                            else { state.0.extend_from_slice(&bytes[..n]); }
                        }
                        Ok(_) => {}
                    }
                }
                let (lock, wake) = &*completed;
                *lock.lock().unwrap_or_else(|e| e.into_inner()) += 1;
                wake.notify_all();
            }));
        }
        let started = std::time::Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    let left = crate::tool_time::remaining(TIME_LIMIT.saturating_sub(started.elapsed()));
                    if left.is_zero() || crate::tool_time::cancelled() {
                        stop(&mut child); let _ = child.wait();
                        for reader in readers { let _ = reader.join(); }
                        return Err("quarantine inspection stopped".into());
                    }
                    let (lock, wake) = &*done;
                    let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                    if *guard < 2 { let _ = wake.wait_timeout(guard, left.min(std::time::Duration::from_millis(20))); }
                    else { drop(guard); std::thread::sleep(left.min(std::time::Duration::from_millis(10))); }
                }
                Err(_) => { stop(&mut child); let _ = child.wait(); return Err("quarantine inspection failed".into()); }
            }
        };
        drop(job);
        for reader in readers { if reader.join().is_err() { return Err("quarantine output could not be read".into()); } }
        let mut captured = captured.lock().unwrap_or_else(|e| e.into_inner());
        if !status.success() || captured.1 { return Err("quarantine output is missing, truncated, or oversized".into()); }
        Ok(std::mem::take(&mut captured.0))
    }

    /// Binary-safe child operation used only by Compute's exact-commit packer.
    fn capture_compute_pack(&self, cwd: &Path, commit: &str, base: Option<&str>) -> Result<Vec<u8>, String> {
        use std::io::{Read, Write};
        use std::process::{Command, Stdio};
        use std::sync::{Arc, Mutex};
        use std::time::Instant;
        const LIMIT: usize = crate::aether::compute::pack::MAX_PACKAGE_BYTES;
        let valid = |value: &str| (value.len() == 40 || value.len() == 64)
            && value.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        if !cwd.is_absolute() || !valid(commit) || base.is_some_and(|value| !valid(value)) {
            return Err("invalid local pack identity".into());
        }
        let mut cmd = Command::new("git");
        cmd.current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
            .args(["-c", "pack.useBitmaps=false", "-c", "pack.threads=1", "-c", "pack.compression=9",
                "pack-objects", "--stdout", "--revs", "--no-reuse-delta", "--no-reuse-object", "--threads=1",
                "--window=0", "--depth=50", "--compression=9", "--quiet"]);
        pin_git_env(&mut cmd);
        cmd.env_remove("GIT_CONFIG").env_remove("GIT_CONFIG_PARAMETERS").env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
            .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", null_device())
            .env("GIT_TERMINAL_PROMPT", "0").env("GIT_ALLOW_PROTOCOL", "").env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_NO_REPLACE_OBJECTS", "1").env("GIT_NO_LAZY_FETCH", "1");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let (job, mut child) = if crate::tool_time::owns_tree() {
            let (job, child) = crate::opencode_process::spawn_owned_with_stdin(&mut cmd, Stdio::piped())
                .map_err(|_| "Git pack process unavailable")?;
            (Some(job), child)
        } else { (None, cmd.spawn().map_err(|_| "Git pack process unavailable")?) };
        // The managed launcher supplies its own stderr pipe. Drain it without
        // retaining paths or splicing any diagnostics into the binary pack.
        if let Some(mut stderr) = child.stderr.take() {
            std::thread::spawn(move || { let _ = std::io::copy(&mut stderr, &mut std::io::sink()); });
        }
        let mut input = format!("{commit}\n");
        if let Some(base) = base { input.push('^'); input.push_str(base); input.push('\n'); }
        if child.stdin.as_mut().ok_or("Git pack input unavailable")?.write_all(input.as_bytes()).is_err() {
            if let Some(job) = &job { let _ = job.terminate(1); }
            kill_tree(&mut child);
            return Err("Git pack input failed".into());
        }
        drop(child.stdin.take());

        let output = Arc::new(Mutex::new((Vec::<u8>::new(), false, false)));
        let mut stdout = child.stdout.take().ok_or("Git pack output unavailable")?;
        let sink = Arc::clone(&output);
        let reader = std::thread::spawn(move || {
            let mut buffer = [0u8; 64 * 1024];
            loop {
                match stdout.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(size) => {
                        let mut state = sink.lock().unwrap_or_else(|error| error.into_inner());
                        if state.0.len().saturating_add(size) > LIMIT { state.1 = true; }
                        else if !state.1 { state.0.extend_from_slice(&buffer[..size]); }
                    }
                    Err(_) => { sink.lock().unwrap_or_else(|error| error.into_inner()).2 = true; break; }
                }
            }
        });
        let started = Instant::now();
        let status = loop {
            let (overflow, read_failed) = { let state = output.lock().unwrap_or_else(|error| error.into_inner()); (state.1, state.2) };
            if overflow || read_failed {
                if let Some(job) = &job { let _ = job.terminate(1); }
                kill_tree(&mut child);
                let _ = reader.join();
                return Err(if overflow { "Git pack exceeds the 100 MiB limit" } else { "Git pack output failed" }.into());
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    let remaining = crate::tool_time::remaining(TIME_LIMIT.saturating_sub(started.elapsed()));
                    if remaining.is_zero() || crate::tool_time::cancelled() {
                        if let Some(job) = &job { let _ = job.terminate(1); }
                        kill_tree(&mut child);
                        let _ = reader.join();
                        return Err(if crate::tool_time::cancelled() { "Git pack capture cancelled" } else { "Git pack capture timed out" }.into());
                    }
                    std::thread::sleep(remaining.min(std::time::Duration::from_millis(20)));
                }
                Err(_) => {
                    if let Some(job) = &job { let _ = job.terminate(1); }
                    kill_tree(&mut child);
                    let _ = reader.join();
                    return Err("Git pack process wait failed".into());
                }
            }
        };
        drop(job);
        if reader.join().is_err() { return Err("Git pack output reader failed".into()); }
        if !status.success() { return Err("Git rejected the bounded local pack request".into()); }
        let mut state = output.lock().unwrap_or_else(|error| error.into_inner());
        if state.1 || state.2 || state.0.is_empty() || state.0.len() > LIMIT { return Err("Git pack output is incomplete or over the limit".into()); }
        Ok(std::mem::take(&mut state.0))
    }

    /// `gh_env` drops `GH_REPO`/`GH_HOST` so gh cannot be pointed elsewhere; `keep_tail` keeps only the last bytes (lossy UTF-8)
    /// instead of failing when the output is long.
    pub(crate) fn exec(&self, program: &str, args: &[String], cwd: &Path, gh_env: bool, keep_tail: Option<usize>) -> Result<(i32, String), String> {
        let policy = if gh_env { ChildPolicy::GitHub } else { ChildPolicy::Normal };
        self.exec_up_to(OUTPUT_LIMIT, program, args, cwd, policy, keep_tail)
    }

    fn cached_autocrlf(&self, cwd: &Path) -> Option<&'static str> {
        let key = real_path(cwd).unwrap_or_else(|_| cwd.to_path_buf());
        let stamp = autocrlf_stamp(cwd);
        {
            let guard = autocrlf_cache().lock().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = guard
                .iter()
                .find(|e| e.key == key && e.at.elapsed() < AUTOCRLF_CACHE_TTL && e.stamp == stamp)
            {
                return entry.mode;
            }
        }
        #[cfg(test)]
        AUTOCRLF_LOOKUPS.with(|c| c.set(c.get() + 1));
        let query = CHECKOUT_EOL.map(str::to_owned);
        // Only cache clean query outcomes (0 = set, 1 = unset); never cache cancellations or errors.
        let mode = match self.exec_up_to(256, "git", &query, cwd, ChildPolicy::ReadOnlyGit, None) {
            Ok((0, value)) => match value.trim().to_ascii_lowercase().as_str() {
                "true" | "yes" | "on" | "1" => Some("true"),
                "input" => Some("input"),
                _ => None,
            },
            Ok((1, _)) => None,
            _ => return None,
        };
        let mut guard = autocrlf_cache().lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|e| e.key != key);
        if guard.len() >= AUTOCRLF_CACHE_CAP {
            guard.remove(0);
        }
        guard.push(AutocrlfEntry { key, at: std::time::Instant::now(), stamp, mode });
        mode
    }

    fn exec_readonly_git(&self, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        self.exec_readonly_git_limit(OUTPUT_LIMIT, args, cwd)
    }

    fn exec_readonly_git_limit(&self, limit: usize, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        // An LF blob checked out as CRLF by Git for Windows otherwise looks
        // modified whenever the index must actually re-read the file. Carry
        // over this one typed setting, never a filter, hook or include.
        if args.iter().any(|s| matches!(s.as_str(), "status" | "diff" | "ls-files" | "blame")) {
            if let Some(mode) = self.cached_autocrlf(cwd) {
                let mut adjusted = vec!["-c".to_owned(), format!("core.autocrlf={mode}")];
                adjusted.extend_from_slice(args);
                return self.exec_up_to(limit, "git", &adjusted, cwd, ChildPolicy::ReadOnlyGit, None);
            }
        }
        self.exec_up_to(limit, "git", args, cwd, ChildPolicy::ReadOnlyGit, None)
    }

    fn exec_up_to(&self, limit: usize, program: &str, args: &[String], cwd: &Path, policy: ChildPolicy<'_>, keep_tail: Option<usize>) -> Result<(i32, String), String> {
        use std::io::Read;
        use std::process::{Command, Stdio};
        use std::sync::{Arc, Condvar, Mutex};
        if crate::tool_time::cancelled() { return Err("llamada cancelada".to_owned()); }
        if crate::tool_time::remaining(TIME_LIMIT).is_zero() { return Err(format!("{program} excedió el tiempo límite")); }
        let mut cmd = Command::new(program);
        cmd.args(args).current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        pin_git_env(&mut cmd);
        // Git's -G regex must see bytes, including credentials after invalid
        // UTF-8 in a binary. Scope the locale to this child, not the chat.
        if matches!(policy, ChildPolicy::ReadOnlyGit) && args.iter().any(|arg| arg.starts_with("-G")) {
            cmd.env("LC_ALL", "C");
        }
        if matches!(policy, ChildPolicy::ReadOnlyGit | ChildPolicy::Snapshot(_)) {
            cmd.env_remove("GIT_CONFIG_PARAMETERS").env_remove("GIT_CONFIG").env("GIT_ALLOW_PROTOCOL", "")
                .env("GIT_OPTIONAL_LOCKS", "0").env("GIT_PAGER", "cat").env("PAGER", "cat")
                .env("GIT_TERMINAL_PROMPT", "0").env("GIT_ATTR_NOSYSTEM", "1");
            if args != CHECKOUT_EOL {
                cmd.env("GIT_CONFIG_GLOBAL", null_device()).env("GIT_CONFIG_NOSYSTEM", "1");
            }
        }
        match policy {
            ChildPolicy::Snapshot(index) => {
                // GIT_INDEX_FILE must be set AFTER pin_git_env removes inherited overrides.
                cmd.env("GIT_INDEX_FILE", index).env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
                    .env_remove("GIT_NAMESPACE").env_remove("GIT_QUARANTINE_PATH");
            }
            ChildPolicy::GitHub => { cmd.env_remove("GH_REPO").env_remove("GH_HOST"); }
            ChildPolicy::SavedGitHub => pin_saved_gh(&mut cmd),
            _ => {}
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let failure = || format!("no se pudo ejecutar {program}: ¿está instalado?");
        let (job, mut child) = if crate::tool_time::owns_tree() {
            let (job, child) = crate::opencode_process::spawn_owned(&mut cmd).map_err(|_| failure())?;
            (Some(job), child)
        } else {
            (None, cmd.spawn().map_err(|_| failure())?)
        };
        let stop = |child: &mut std::process::Child| {
            if let Some(job) = &job {
                let _ = job.terminate(1);
                let _ = child.kill();
            } else {
                kill_tree(child);
            }
        };
        // Read both pipes while the program runs, or a chatty one would stall on a full pipe.
        let collected = Arc::new(Mutex::new((Vec::<u8>::new(), false)));
        let pipes_done = Arc::new((Mutex::new(0usize), Condvar::new()));
        let mut readers = Vec::new();
        let pipes: Vec<Box<dyn Read + Send>> = [
            child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>),
            child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>),
        ].into_iter().flatten().collect();
        let total_pipes = pipes.len();
        for mut pipe in pipes {
            let sink = collected.clone();
            let done = pipes_done.clone();
            readers.push(std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                loop {
                    match pipe.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            let mut v = sink.lock().unwrap();
                            if let Some(keep) = keep_tail {
                                v.0.extend_from_slice(&buf[..n]);
                                if v.0.len() > keep { let extra = v.0.len() - keep; v.0.drain(..extra); }
                            }
                            else if v.0.len() + n > limit { v.1 = true; }
                            else { v.0.extend_from_slice(&buf[..n]); }
                        }
                        Err(_) => { sink.lock().unwrap().1 = true; break; }
                    }
                }
                let (lock, cv) = &*done;
                *lock.lock().unwrap_or_else(|e| e.into_inner()) += 1;
                cv.notify_all();
            }));
        }
        let started = std::time::Instant::now();
        let mut post_eof_wait = std::time::Duration::from_millis(1);
        let code = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.code().unwrap_or(-1),
                Ok(None) => {
                    let remaining = crate::tool_time::remaining(TIME_LIMIT.saturating_sub(started.elapsed()));
                    if remaining.is_zero() || crate::tool_time::cancelled() {
                        stop(&mut child);
                        let _ = child.wait();
                        for r in readers { let _ = r.join(); }
                        if crate::tool_time::cancelled() { return Err("llamada cancelada".to_owned()); }
                        return Err(format!("{program} tardó demasiado y se detuvo"));
                    }
                    let (lock, cv) = &*pipes_done;
                    let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                    if *guard < total_pipes {
                        let _ = cv.wait_timeout(guard, remaining.min(std::time::Duration::from_millis(20)));
                    } else {
                        drop(guard);
                        std::thread::sleep(remaining.min(post_eof_wait));
                        post_eof_wait = (post_eof_wait * 2).min(std::time::Duration::from_millis(20));
                    }
                }
                Err(_) => { stop(&mut child); let _ = child.wait(); return Err(format!("no se pudo esperar a {program}")); }
            }
        };
        drop(job); // Close the whole owned tree before joining inherited stdout/stderr.
        for r in readers { if r.join().is_err() { return Err("no se pudo leer la salida completa".into()); } }
        let data = collected.lock().unwrap();
        if data.1 { return Err("la salida excedió el límite o no se pudo leer".into()); }
        let text = if keep_tail.is_some() { String::from_utf8_lossy(&data.0).into_owned() }
            else { String::from_utf8(data.0.clone()).map_err(|_| "la salida no es UTF-8 válido".to_owned())? };
        Ok((code, text))
    }
}

/// Ends the program and everything it started.
pub(crate) fn kill_tree(child: &mut std::process::Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill").args(["/PID", &child.id().to_string(), "/T", "/F"]).creation_flags(0x0800_0000).output();
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod quarantine_patch_tests {
    use super::{Runner, SystemRunner};
    use std::{fs, io::Write, path::Path, process::{Command, Stdio}};

    struct Temp(std::path::PathBuf);
    impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

    fn git(root: &Path, config: &Path, args: &[&str], input: Option<&[u8]>) -> String {
        let mut command = Command::new("git");
        super::pin_git_env(&mut command);
        command.current_dir(root).args(["--no-replace-objects", "--git-dir"]).arg(root)
            .args(args).env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", config)
            .env("GIT_TERMINAL_PROMPT", "0").env("GIT_ALLOW_PROTOCOL", "")
            .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = command.spawn().unwrap();
        if let Some(input) = input { child.stdin.take().unwrap().write_all(input).unwrap(); }
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "git {:?} failed", args.first());
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn private_quarantine_patch_is_binary_safe_fixed_and_read_only() {
        let temp = Temp(std::env::temp_dir().join(format!("aether-patch-runner-{}", uuid::Uuid::new_v4())));
        fs::create_dir_all(&temp.0).unwrap();
        let git_dir = temp.0.join("quarantine.git");
        let config = temp.0.join("empty.gitconfig");
        fs::write(&config, "").unwrap();
        let mut init = Command::new("git");
        super::pin_git_env(&mut init);
        let initialized = init.args(["init", "--bare", "--quiet", "--template=", "--object-format=sha1"])
            .arg(&git_dir).current_dir(&temp.0).env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", &config).output().unwrap();
        assert!(initialized.status.success());

        let old = git(&git_dir, &config, &["hash-object", "-w", "--stdin"], Some(b"old\0bytes"));
        let new = git(&git_dir, &config, &["hash-object", "-w", "--stdin"], Some(b"new\0binary\xff"));
        let old_tree = git(&git_dir, &config, &["mktree"], Some(format!("100644 blob {old}\tfile.bin\n").as_bytes()));
        let new_tree = git(&git_dir, &config, &["mktree"], Some(format!("100644 blob {new}\tfile.bin\n").as_bytes()));
        let base = git(&git_dir, &config, &["-c", "user.name=Test", "-c", "user.email=test@local.invalid", "commit-tree", &old_tree, "-m", "base"], None);
        let commit = git(&git_dir, &config, &["-c", "user.name=Test", "-c", "user.email=test@local.invalid", "commit-tree", &new_tree, "-p", &base, "-m", "result"], None);
        let before = git(&git_dir, &config, &["count-objects", "-v"], None);
        let args = ["diff", "--binary", "--full-index", "--no-ext-diff", "--no-textconv", "--no-renames",
            "--no-color", "--no-relative", "--src-prefix=a/", "--dst-prefix=b/"]
            .into_iter().map(str::to_owned).chain([base.clone(), commit.clone(), "--".into()]).collect::<Vec<_>>();
        let patch = SystemRunner.compute_quarantine_patch(&git_dir, &args).unwrap();
        assert!(patch.windows(b"GIT binary patch".len()).any(|window| window == b"GIT binary patch"));
        assert_eq!(git(&git_dir, &config, &["count-objects", "-v"], None), before);
        let mut unsafe_args = args.clone();
        unsafe_args[0] = "show".into();
        assert!(SystemRunner.compute_quarantine_patch(&git_dir, &unsafe_args).is_err());
    }
}

/// A folder or repository name that is safe on disk and on GitHub: letters, digits, `.`, `_`, `-`.
pub fn valid_name(name: &str) -> Result<(), String> {
    let n = name;
    if n.is_empty() || n.len() > 64 { return Err("el nombre debe tener entre 1 y 64 caracteres".into()); }
    if !n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) {
        return Err("el nombre solo puede llevar letras, números, punto, guion y guion bajo (sin espacios)".into());
    }
    if n.starts_with(['.', '-']) || n.ends_with('.') || n.contains("..") { return Err("el nombre no puede empezar con punto o guion, ni terminar en punto".into()); }
    // Windows reserves these device names, with or without an extension ("con.txt" is still CON).
    let stem = n.split('.').next().unwrap_or("").to_lowercase();
    let reserved = ["con", "prn", "aux", "nul", "git"].contains(&stem.as_str())
        || (stem.len() == 4 && (stem.starts_with("com") || stem.starts_with("lpt")) && stem.chars().last().is_some_and(|c| ('1'..='9').contains(&c)));
    if reserved { return Err("ese nombre está reservado".into()); }
    Ok(())
}

/// The real (canonical) path of `p`, even when its last parts do not exist yet; verbatim prefix removed.
pub(crate) fn real_path(p: &Path) -> Result<PathBuf, String> {
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut probe = p.to_path_buf();
    while !probe.exists() {
        match probe.file_name() { Some(n) => tail.push(n.to_owned()), None => return Err("esa ruta no está en ningún disco".into()) }
        if !probe.pop() { return Err("esa ruta no está en ningún disco".into()); }
    }
    let mut real = probe.canonicalize().map_err(|_| "no se pudo comprobar la ruta".to_owned())?;
    for part in tail.into_iter().rev() { real.push(part); }
    let text = real.to_string_lossy().into_owned();
    if text.starts_with("\\\\?\\UNC\\") { return Err("las rutas de red no se aceptan".into()); }
    Ok(PathBuf::from(text.strip_prefix("\\\\?\\").unwrap_or(&text)))
}

/// Folders that are never a working root. Returns the real path to store.
pub fn root_is_acceptable(path: &str) -> Result<PathBuf, String> {
    check_root(path).map_err(|(why, _)| why)
}

/// `root_is_acceptable` for what the user or the model reads: a refusal of a whole broad folder (Desktop, Documents...)
/// also proposes `<folder>\Aether-Proyectos` as the safe subfolder. Text only: nothing is registered. Any other refusal is unchanged.
pub fn root_refusal(path: &str) -> Result<PathBuf, String> {
    check_root(path).map_err(|(why, broad)| match broad.map(|b| b.join("Aether-Proyectos")).filter(|p| root_is_acceptable(&p.to_string_lossy()).is_ok()) {
        Some(proposal) => format!("{why}. Puedo registrar {} como raíz segura (una subcarpeta) con un solo paso de confirmación: add_root con esa ruta.", proposal.display()),
        None => why,
    })
}

/// The refusal and, when the folder was refused only for being a whole broad one, that folder.
fn check_root(path: &str) -> Result<PathBuf, (String, Option<PathBuf>)> {
    let dry = |why: &str| (why.to_owned(), None);
    let p = Path::new(path.trim());
    if !p.is_absolute() { return Err(dry("la ruta debe ser absoluta")); }
    if path.trim_start().starts_with("\\\\") || path.trim_start().starts_with("//") { return Err(dry("las rutas de red no se aceptan")); }
    let real = real_path(p).map_err(|e| (e, None))?;
    let lower = real.to_string_lossy().to_lowercase().replace('/', "\\");
    let bad = ["\\windows", "\\program files", "\\programdata", "\\appdata", "\\$recycle.bin", "\\system volume information"];
    if real.parent().is_none() || crate::platform_paths::is_unix_system_path(&real) || bad.iter().any(|b| lower.contains(b)) { return Err(dry("esa carpeta es del sistema o una raíz de disco")); }
    if crate::platform_paths::is_aether_data_path(&real) { return Err(dry("esa carpeta guarda los datos de Aether; no puede ser una raíz")); }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).and_then(|h| real_path(Path::new(&h)).ok());
    if let Some(home) = home {
        if real == home || home.starts_with(&real) { return Err(dry("tu carpeta personal (o una que la contiene) es demasiado amplia como raíz")); }
        if let Ok(rel) = real.strip_prefix(&home) {
            let first = rel.components().next().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).unwrap_or_default();
            const SECRET: &[&str] = &[".ssh", ".aws", ".gnupg", ".kube", ".docker", ".azure", ".gcloud", ".config", ".claude", ".gemini", ".git", ".password-store"];
            if SECRET.contains(&first.as_str()) { return Err(dry("esa carpeta guarda configuración o claves; no puede ser una raíz")); }
            const WHOLE: &[&str] = &["documents", "desktop", "downloads", "pictures", "music", "videos", "contacts", "favorites", "links", "saved games"];
            if rel.components().count() == 1 && (WHOLE.contains(&first.as_str()) || first.starts_with("onedrive")) {
                return Err(("esa carpeta es demasiado amplia como raíz: elige una subcarpeta (por ejemplo Documents\\GitHub)".to_owned(), Some(real)));
            }
        }
    }
    Ok(real)
}

/// The root named by the user (empty = the first one), among the registered roots.
pub fn pick_root(roots: &[String], wanted: &str) -> Result<String, String> {
    if roots.is_empty() { return Err("no hay carpetas raíz definidas".into()); }
    if wanted.trim().is_empty() { return Ok(roots[0].clone()); }
    let w = crate::assistant::norm(wanted);
    roots.iter().find(|r| crate::assistant::norm(r) == w).cloned().ok_or_else(|| "esa carpeta no es una de tus raíces de trabajo".to_owned())
}

#[derive(Debug)]
pub struct Created { pub path: PathBuf, pub committed: bool, pub git: bool }

// Pin each pathname component, including the reparse point itself and its target. On Windows,
// omitting FILE_SHARE_DELETE prevents renaming or replacing it until the operation finishes.
#[cfg(windows)]
fn pin_directory(path: &Path, handles: &mut Vec<std::fs::File>) -> Result<(), String> {
    use std::os::windows::fs::OpenOptionsExt;
    for flags in [0x0200_0000, 0x0220_0000] { // BACKUP_SEMANTICS, optionally OPEN_REPARSE_POINT
        let f = std::fs::OpenOptions::new().access_mode(0x8000_0000).share_mode(1 | 2).custom_flags(flags)
            .open(path).map_err(|_| "no se pudo proteger la ruta raíz".to_owned())?;
        handles.push(f);
    }
    Ok(())
}
#[cfg(not(windows))]
fn pin_directory(_path: &Path, _handles: &mut Vec<std::fs::File>) -> Result<(), String> { Ok(()) }

pub(crate) fn unchanged_path(path: &Path) -> bool {
    let norm = |p: &Path| {
        let s = p.to_string_lossy().replace('\\', "/").trim_end_matches('/').to_owned();
        if cfg!(windows) { s.to_lowercase() } else { s }
    };
    real_path(path).is_ok_and(|real| norm(&real) == norm(path))
}

/// Like project creation, but never recreate a directory while applying
/// a checkpoint or undoing a file creation.
pub(super) fn protect_existing_directory(root: &Path) -> Result<Vec<std::fs::File>, String> {
    protect_root(root, false)
}

fn protect_root(root: &Path, create: bool) -> Result<Vec<std::fs::File>, String> {
    if !root.is_absolute() { return Err("la raíz debe ser absoluta".into()); }
    let mut handles = Vec::new();
    let mut current = PathBuf::new();
    for component in root.components() {
        current.push(component.as_os_str());
        // A Windows drive prefix alone is not a directory yet.
        if !current.has_root() { continue; }
        if create && !current.exists() {
            std::fs::create_dir(&current).map_err(|_| "no se pudo crear la carpeta raíz".to_owned())?;
        }
        pin_directory(&current, &mut handles)?;
        if !current.is_dir() || !unchanged_path(&current) { return Err("la ruta raíz cambió desde su autorización".into()); }
    }
    Ok(handles)
}

/// `<root>/<name>` with a README, a `.gitignore` that keeps secrets out, `git init` and a first commit.
/// On failure Windows retains the created folder rather than unpinning it for an unsafe rollback.
/// An existing folder is never entered.
pub fn create_project(runner: &dyn Runner, root: &str, name: &str, description: &str) -> Result<Created, String> {
    create_project_with(runner, root, name, description, true)
}

/// `create_project`, or with `git: false` just the folder and its README: no `.gitignore`, no git command.
pub fn create_project_with(runner: &dyn Runner, root: &str, name: &str, description: &str, git: bool) -> Result<Created, String> {
    use std::io::Write;
    valid_name(name)?;
    let root_path = Path::new(root);
    let existed = root_path.exists();
    let mut guards = protect_root(root_path, true)?;
    let dir = root_path.join(name);
    if dir.exists() { return Err(format!("ya existe «{name}» en esa carpeta; no lo toco")); }
    let undo_root = || {
        #[cfg(not(windows))]
        if !existed { let _ = std::fs::remove_dir(root_path); }
        #[cfg(windows)]
        let _ = existed; // Keep pinned directories rather than delete an unpinned replacement.
    };
    // `create_dir` (not `_all`) fails if the folder appeared in the meantime, so nothing existing is adopted.
    match std::fs::create_dir(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => { undo_root(); return Err(format!("ya existe «{name}» en esa carpeta; no lo toco")); }
        Err(_) => { undo_root(); return Err("no se pudo crear la carpeta".into()); }
    }
    // If the new directory was replaced before it could be pinned, never remove that pathname.
    pin_directory(&dir, &mut guards)?;
    if !unchanged_path(&dir) { return Err("la carpeta nueva cambió durante la creación".into()); }
    let undo = |why: String| -> String {
        #[cfg(not(windows))]
        { let _ = std::fs::remove_dir_all(&dir); undo_root(); why }
        #[cfg(windows)]
        { let _ = &guards; format!("{why} (la carpeta creada se conservó por seguridad)") }
    };
    let desc: String = description.chars().filter(|c| !c.is_control() || *c == '\n').take(400).collect();
    let readme = if desc.trim().is_empty() { format!("# {name}\n") } else { format!("# {name}\n\n{}\n", desc.trim()) };
    let write_new = |file: &str, text: &str| std::fs::OpenOptions::new().write(true).create_new(true).open(dir.join(file)).and_then(|mut f| f.write_all(text.as_bytes()));
    if write_new("README.md", &readme).is_err() || (git && write_new(".gitignore", ".env\n.env.*\nnode_modules/\ntarget/\n.DS_Store\n*.log\n").is_err()) {
        return Err(undo("no se pudieron escribir los archivos iniciales".into()));
    }
    if !git { return Ok(Created { path: dir, committed: false, git: false }); }
    let git = |args: &[&str]| runner.run("git", &args.iter().map(|a| a.to_string()).collect::<Vec<_>>(), &dir);
    for step in [&["init", "-b", "main"][..], &["add", "-A"][..]] {
        match git(step) {
            Ok((0, _)) => {}
            Ok((_, out)) => return Err(undo(format!("git {} falló: {}", step[0], first_line(&out)))),
            Err(e) => return Err(undo(e)),
        }
    }
    let committed = match git(&["commit", "-m", "Initial commit"]) {
        Ok((0, _)) => true,
        // No git identity configured: the repository is still there, just without a first commit.
        Ok(_) => false,
        Err(e) => return Err(undo(e)),
    };
    Ok(Created { path: dir, committed, git: true })
}

fn first_line(s: &str) -> String { s.lines().find(|l| !l.trim().is_empty()).unwrap_or("").chars().take(160).collect() }

fn same_path(a: &str, b: &Path) -> bool {
    let norm = |s: &str| s.trim().replace('\\', "/").trim_end_matches('/').to_lowercase();
    let real = |p: &Path| real_path(p).map(|r| r.to_string_lossy().into_owned()).unwrap_or_else(|_| p.to_string_lossy().into_owned());
    norm(&real(Path::new(a.trim()))) == norm(&real(b))
}

/// True only when `folder` is itself the top level of a git repository (not a subfolder of another one).
pub fn is_repo_root(runner: &dyn Runner, folder: &Path) -> Result<(), String> {
    match runner.run("git", &["rev-parse".into(), "--show-toplevel".into()], folder) {
        Ok((0, out)) if same_path(out.lines().next().unwrap_or(""), folder) => Ok(()),
        Ok((0, _)) => Err("esa carpeta está dentro de otro repositorio, no es un repositorio por sí misma".into()),
        _ => Err("esa carpeta no es un repositorio de git".into()),
    }
}

/// True when `folder` is a git repository (its own) with at least one commit and no remote yet.
pub fn ready_for_remote(runner: &dyn Runner, folder: &Path) -> Result<(), String> {
    is_repo_root(runner, folder)?;
    match runner.run("git", &["rev-parse".into(), "--verify".into(), "HEAD".into()], folder) {
        Ok((0, _)) => {}
        _ => return Err("esa carpeta no es un repositorio con al menos un commit".into()),
    }
    match runner.run("git", &["remote".into()], folder) {
        Ok((0, out)) if out.trim().is_empty() => Ok(()),
        Ok((0, _)) => Err("ese repositorio ya tiene un remoto".into()),
        _ => Err("no se pudo consultar los remotos".into()),
    }
}

/// The URL `origin` pushes to, only if it is a GitHub address.
pub fn origin_url(runner: &dyn Runner, folder: &Path) -> Result<String, String> {
    is_repo_root(runner, folder)?;
    let url = match runner.run("git", &["remote".into(), "get-url".into(), "--push".into(), "origin".into()], folder) {
        Ok((0, out)) => out.trim().to_owned(),
        _ => return Err("no hay un remoto «origin» al que subir".into()),
    };
    let ok = url.starts_with("https://github.com/") || url.starts_with("git@github.com:") || url.starts_with("ssh://git@github.com/");
    if !ok || url.chars().any(|c| c.is_control() || c == ' ') { return Err(format!("el remoto «origin» no es de GitHub ({})", url.chars().take(80).collect::<String>())); }
    Ok(url)
}

/// Creates the GitHub repository with the user's own `gh` login and links it as `origin`. Nothing is pushed.
pub fn create_remote(runner: &dyn Runner, folder: &Path, name: &str, public: bool, description: &str) -> Result<String, String> {
    valid_name(name)?;
    ready_for_remote(runner, folder)?;
    let mut args: Vec<String> = vec!["repo".into(), "create".into(), name.into(), if public { "--public".into() } else { "--private".into() }, "--source".into(), ".".into(), "--remote".into(), "origin".into()];
    let d: String = description.chars().filter(|c| !c.is_control()).take(200).collect();
    if !d.trim().is_empty() { args.push("--description".into()); args.push(d.trim().to_owned()); }
    match runner.run("gh", &args, folder) {
        Ok((0, out)) => Ok(out.lines().rev().find(|l| l.contains("github.com")).map(|l| l.trim().to_owned()).unwrap_or_else(|| format!("repositorio {name} creado"))),
        Ok((_, out)) => Err(format!("gh terminó con un error (el repositorio puede haberse creado ya; revisa tu GitHub): {}", first_line(&out))),
        Err(e) => Err(e),
    }
}

/// The first push of the current branch to `origin`, which must be the GitHub address the user was shown.
pub fn push_initial(runner: &dyn Runner, folder: &Path, expected_url: &str) -> Result<String, String> {
    let url = origin_url(runner, folder)?;
    if url != expected_url { return Err("el remoto «origin» cambió desde que te lo mostré; no subí nada".into()); }
    let (oid, branch) = super::push_safety::inspect(runner, folder)?;
    let refspec = format!("{oid}:refs/heads/{branch}");
    match runner.run("git", &["push".into(), "--no-verify".into(), "--no-follow-tags".into(), "--recurse-submodules=no".into(), "-u".into(), "origin".into(), refspec], folder) {
        Ok((0, _)) => {
            // The OID refspec does not make `push -u` configure a local branch's upstream.
            // Do not change tracking if the branch has moved since the inspected commit.
            let failed = || "el código se subió a origin, pero no se pudo configurar el seguimiento de la rama".to_owned();
            let local_ref = format!("refs/heads/{branch}^{{commit}}");
            match runner.run("git", &["rev-parse".into(), "--verify".into(), local_ref], folder) {
                Ok((0, out)) if out.trim() == oid => {},
                _ => return Err(failed()),
            }
            let upstream = format!("--set-upstream-to=origin/{branch}");
            match runner.run("git", &["branch".into(), upstream, branch], folder) {
                Ok((0, _)) => Ok("Subido a origin.".into()),
                _ => Err(failed()),
            }
        }
        Ok((_, out)) => Err(format!("git push falló: {}", first_line(&out))),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod compute_tests;

#[cfg(test)]
mod autocrlf_cache_tests {
    use super::*;

    #[test]
    fn readonly_git_caches_autocrlf_and_invalidates_when_repo_config_changes() {
        let dir = std::env::temp_dir().join(format!("aether-autocrlf-cache-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(&dir)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", null_device())
                .output()
                .unwrap();
            assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
        };
        git(&["init", "-b", "main"]);
        git(&["config", "--local", "core.autocrlf", "true"]);
        std::fs::write(dir.join("hello.txt"), "hello\n").unwrap();
        git(&["add", "hello.txt"]);
        git(&["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-m", "init"]);

        AUTOCRLF_LOOKUPS.with(|c| c.set(0));
        let status1 = SystemRunner.run_readonly_git(&["status".into(), "--porcelain".into()], &dir).unwrap();
        assert_eq!(status1.0, 0);
        assert_eq!(AUTOCRLF_LOOKUPS.with(|c| c.get()), 1, "first readonly status queries core.autocrlf once");

        let status2 = SystemRunner.run_readonly_git(&["status".into(), "--porcelain".into()], &dir).unwrap();
        let diff = SystemRunner.run_readonly_git(&["diff".into()], &dir).unwrap();
        assert_eq!((status2.0, diff.0), (0, 0));
        assert_eq!(AUTOCRLF_LOOKUPS.with(|c| c.get()), 1, "subsequent readonly git calls must hit autocrlf cache");

        // Changing local .git/config changes its size/mtime and invalidates the cache immediately.
        git(&["config", "--local", "core.autocrlf", "input"]);
        let status3 = SystemRunner.run_readonly_git(&["status".into(), "--porcelain".into()], &dir).unwrap();
        assert_eq!(status3.0, 0);
        assert_eq!(AUTOCRLF_LOOKUPS.with(|c| c.get()), 2, "config change must invalidate autocrlf cache");
        assert_eq!(SystemRunner.cached_autocrlf(&dir), Some("input"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn readonly_git_long_allows_output_beyond_64kib_while_default_caps_at_64kib() {
        let dir = std::env::temp_dir().join(format!("aether-readonly-long-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(&dir)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", null_device())
                .output()
                .unwrap();
            assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
        };
        git(&["init", "-b", "main"]);
        let body = "a".repeat(80 * 1024);
        std::fs::write(dir.join("big.txt"), &body).unwrap();
        git(&["add", "big.txt"]);
        git(&["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-m", "big"]);

        let args = vec!["cat-file".into(), "-p".into(), "HEAD:big.txt".into()];
        assert!(SystemRunner.run_readonly_git(&args, &dir).is_err(), "default readonly git must keep 64 KiB cap");
        let (code, out) = SystemRunner.run_readonly_git_long(&args, &dir).unwrap();
        assert_eq!(code, 0);
        assert_eq!(out.len(), body.len());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
