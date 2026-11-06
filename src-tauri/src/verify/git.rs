//! Reads the state of a work tree through git with its own limits: a read-only `status`, bounded in time and in bytes.
//! It does not use `workspace::Runner` (90 s and 64 KiB are made for short commands), and it pins git the same way.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// A status listing larger than this is cut and marked.
pub const MAX_STATUS_BYTES: usize = 1 << 20;
pub const STATUS_TIMEOUT: Duration = Duration::from_secs(20);
/// The answer of the small commands (`rev-parse`, `config`) is a line or a few; more is not an answer.
const SMALL_BYTES: usize = 8 * 1024;
/// The list of files of a work tree: tens of thousands of paths are an answer, an endless one is not.
pub const MAX_LIST_BYTES: usize = 16 * 1024 * 1024;
const STOPPED: &str = "la lectura de git fue detenida";
const FILTERS: &str = "el repositorio define filtros de git (filter.*) que podrían ejecutar programas; no se lee su estado";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitOutput {
    pub bytes: Vec<u8>,
    /// More was written than `MAX_STATUS_BYTES`.
    pub truncated: bool,
}

pub trait GitReader: Send + Sync {
    /// `git status --porcelain=v2 -z --untracked-files=all --no-renames` of the folder. Gives up when `stop` is set.
    fn status(&self, dir: &Path, stop: &AtomicBool) -> Result<GitOutput, String>;

    /// The root of the work tree the folder belongs to: `status` prints paths relative to it, not to the folder.
    fn toplevel(&self, dir: &Path, stop: &AtomicBool) -> Result<PathBuf, String> {
        let _ = stop;
        Ok(dir.to_path_buf())
    }

    /// Where the folder sits inside its work tree, with forward slashes and a trailing slash (empty at the root).
    fn prefix(&self, dir: &Path, stop: &AtomicBool) -> Result<String, String> {
        let _ = (dir, stop);
        Ok(String::new())
    }

    /// The files of the work tree at `root` that exist or may exist: tracked, plus untracked and not ignored, NUL separated,
    /// relative to `root`. Reads names only: no file content, so no filter or other program of the repository runs.
    fn list_files(&self, root: &Path, stop: &AtomicBool) -> Result<GitOutput, String> {
        let _ = (root, stop);
        Err("no se puede listar los archivos".to_string())
    }
}

pub struct SystemGit;

/// Runs git (pinned) in the folder and returns its exit code, its stdout up to `cap` bytes and whether more was cut.
/// Stops at once, killing git, when `stop` is set or `STATUS_TIMEOUT` passes.
fn run_git(dir: &Path, args: &[&str], cap: usize, stop: &AtomicBool) -> Result<(i32, Vec<u8>, bool), String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    if stop.load(Ordering::SeqCst) {
        return Err(STOPPED.to_string());
    }
    let mut cmd = Command::new("git");
    // `--no-optional-locks`: a plain read must not refresh (rewrite) the index of the user's repository.
    cmd.args(["--no-optional-locks", "--literal-pathspecs", "-c", "core.safecrlf=false", "-c", "core.longpaths=true"])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    crate::aether::workspace::pin_git_env(&mut cmd);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|_| "git no está disponible".to_string())?;
    let mut pipe = child.stdout.take().ok_or_else(|| "no se pudo leer la salida de git".to_string())?;
    // Keep draining after the limit so git never stalls on a full pipe; what does not fit is dropped.
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut truncated = false;
        let mut buf = [0u8; 8192];
        loop {
            match pipe.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let room = cap.saturating_sub(bytes.len());
                    if n > room { truncated = true; }
                    bytes.extend_from_slice(&buf[..n.min(room)]);
                }
            }
        }
        (bytes, truncated)
    });
    let started = std::time::Instant::now();
    let code = loop {
        if stop.load(Ordering::SeqCst) {
            crate::aether::workspace::kill_tree(&mut child);
            let _ = reader.join();
            return Err(STOPPED.to_string());
        }
        match child.try_wait() {
            Ok(Some(status)) => break status.code().unwrap_or(-1),
            Ok(None) if started.elapsed() > STATUS_TIMEOUT => {
                crate::aether::workspace::kill_tree(&mut child);
                let _ = reader.join();
                return Err("git tardó demasiado y se detuvo".to_string());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => {
                crate::aether::workspace::kill_tree(&mut child);
                let _ = reader.join();
                return Err("no se pudo esperar a git".to_string());
            }
        }
    };
    let (bytes, truncated) = reader.join().map_err(|_| "no se pudo leer la salida de git".to_string())?;
    Ok((code, bytes, truncated))
}

impl GitReader for SystemGit {
    fn status(&self, dir: &Path, stop: &AtomicBool) -> Result<GitOutput, String> {
        // `status` runs a repository's `filter.*.clean` program to compare a file whose stat changed, and no
        // command-line pin turns that off. A repository that defines its own filters is not read.
        let (code, _, _) = run_git(dir, &["config", "--local", "--includes", "--name-only", "--get-regexp", "^filter\\."], SMALL_BYTES, stop)?;
        if code == 0 {
            return Err(FILTERS.to_string());
        }
        let (code, bytes, truncated) = run_git(dir, &["status", "--porcelain=v2", "-z", "--untracked-files=all", "--no-renames"], MAX_STATUS_BYTES, stop)?;
        if code != 0 {
            return Err(format!("la carpeta no es un repositorio git o git falló (código {code})"));
        }
        Ok(GitOutput { bytes, truncated })
    }

    fn prefix(&self, dir: &Path, stop: &AtomicBool) -> Result<String, String> {
        let (code, bytes, _) = run_git(dir, &["rev-parse", "--show-prefix"], SMALL_BYTES, stop)?;
        if code != 0 {
            return Err("la carpeta no es un repositorio git".to_string());
        }
        Ok(String::from_utf8_lossy(&bytes).trim().to_string())
    }

    fn list_files(&self, root: &Path, stop: &AtomicBool) -> Result<GitOutput, String> {
        let (code, bytes, truncated) = run_git(root, &["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--deduplicate"], MAX_LIST_BYTES, stop)?;
        if code != 0 {
            return Err(format!("git no pudo listar los archivos (código {code})"));
        }
        Ok(GitOutput { bytes, truncated })
    }

    fn toplevel(&self, dir: &Path, stop: &AtomicBool) -> Result<PathBuf, String> {
        let (code, bytes, _) = run_git(dir, &["rev-parse", "--show-toplevel"], SMALL_BYTES, stop)?;
        let text = String::from_utf8_lossy(&bytes);
        let root = text.trim();
        if code != 0 || root.is_empty() {
            return Err("la carpeta no es un repositorio git".to_string());
        }
        Ok(PathBuf::from(root))
    }
}
