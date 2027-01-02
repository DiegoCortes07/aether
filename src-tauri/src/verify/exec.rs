//! Runs a project's confirmed check on a snapshot, contained: in a job object that kills the whole process tree, at low
//! priority, with a minimal environment, a time limit, and an output that is bounded and redacted. It is not a sandbox: the
//! check runs the project's code with the user's permissions and no network isolation, and the window says so.
use std::io::{self, Read};
#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::allowlist::{self, Program};
use crate::assistant::run_text::redact_output;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const CREATE_SUSPENDED: u32 = 0x0000_0004;
#[cfg(windows)]
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
/// After the program ends its output pipes are closed by killing the container; this is how long we wait for them.
const DRAIN_WAIT: Duration = Duration::from_secs(5);

#[cfg(windows)]
#[link(name = "ntdll")]
extern "system" {
    /// Resumes every thread of a process created suspended.
    fn NtResumeProcess(process: *mut std::ffi::c_void) -> i32;
}

/// The default and the longest time a check may run.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10 * 60);
pub const MAX_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// Output kept from the start and from the end of a run, in bytes, before redaction.
pub const HEAD_BYTES: usize = 8 * 1024;
pub const TAIL_BYTES: usize = 56 * 1024;
/// The same for who follows a run while it goes on (`Live`): 1 MiB in all.
const LIVE_ROOM: (usize, usize) = (256 * 1024, 768 * 1024);
/// Summary lines kept, and the most of one: a run that writes more has them cut and says so.
pub const MAX_SUMMARY_LINES: usize = 400;
pub const MAX_SUMMARY_LINE_CHARS: usize = 300;

/// The variables a check may see, by name (case-insensitive on Windows). Nothing else of the app's environment passes:
/// no API key, no token, no `NODE_OPTIONS`, no `GIT_*`.
pub const ENV_ALLOW: [&str; 27] = [
    "PATH", "PATHEXT", "SystemRoot", "SystemDrive", "windir", "ComSpec", "USERPROFILE", "HOMEDRIVE", "HOMEPATH", "APPDATA", "LOCALAPPDATA",
    "ProgramData", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "CommonProgramFiles", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE",
    "OS", "USERNAME", "CARGO_HOME", "RUSTUP_HOME", "RUSTUP_TOOLCHAIN", "GOPATH", "GOROOT", "GOCACHE", "DOTNET_ROOT",
];

/// What a check may also see on Unix, where the Windows names above mean nothing. `TMPDIR` and `TERM` are passed on but
/// replaced by the run's own fixed values (see `build_env`).
#[cfg(unix)]
const ENV_ALLOW_UNIX: [&str; 9] = ["HOME", "TMPDIR", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "LD_LIBRARY_PATH", "TERM", "LANG", "LC_ALL"];
#[cfg(not(unix))]
const ENV_ALLOW_UNIX: [&str; 0] = [];

/// Environment names are case-insensitive on Windows only.
pub fn same_name(a: &str, b: &str) -> bool { if cfg!(windows) { a.eq_ignore_ascii_case(b) } else { a == b } }

#[derive(Debug, Clone)]
pub struct Spec {
    /// Absolute path of the program (see `resolve_program`).
    pub program: PathBuf,
    pub args: Vec<String>,
    /// The snapshot folder the check runs in.
    pub cwd: PathBuf,
    /// A folder outside the snapshot for the run's temporary files (`TEMP` and `TMP` point inside it).
    pub scratch: PathBuf,
    /// Build output shared between runs, outside both the project and the snapshot.
    pub target_dir: Option<PathBuf>,
    /// The environment of the app; only `ENV_ALLOW` names are passed on.
    pub host_env: Vec<(String, String)>,
    pub timeout: Duration,
    /// Folders the `PATH` of the check must not include (the snapshot and the project).
    pub forbidden: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Exited(i32),
    TimedOut,
    Stopped,
    /// Nothing was started: the reason is why it was refused.
    NotRun(String),
    /// It was started and could not be completed.
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub outcome: Outcome,
    pub duration_ms: u64,
    /// Redacted, one run of text, cut at line boundaries with a marker where bytes were left out.
    pub output: String,
    pub total_bytes: u64,
    pub truncated: bool,
    /// The lines that look like a test summary (`test result: ...`, `running N tests`, `ℹ tests N`...), kept whole even when the
    /// output was cut, one per line, redacted.
    pub summary: String,
    /// More summary lines were written than are kept.
    pub summary_truncated: bool,
}

/// What keeps a process tree from outliving the run.
pub trait Containment: Send {
    /// Puts the process in the container: still suspended on Windows, already leading its own process group on Unix.
    fn assign(&self, process: crate::terminal::sys::ProcessRef) -> io::Result<()>;
    /// Kills everything in the container.
    fn terminate(&self);
}

pub type NewContainment = dyn Fn() -> io::Result<Box<dyn Containment>>;

/// The job the terminal host already uses (a job object on Windows, a process group on Unix): it kills every process in
/// it when terminated or closed.
struct JobContainment(crate::terminal::sys::Job);

impl Containment for JobContainment {
    fn assign(&self, process: crate::terminal::sys::ProcessRef) -> io::Result<()> { self.0.assign(process) }
    fn terminate(&self) { let _ = self.0.terminate(1); }
}

pub fn job_containment() -> io::Result<Box<dyn Containment>> {
    Ok(Box::new(JobContainment(crate::terminal::sys::Job::new()?)))
}

/// Where a path is and why it may not be used: a network share, a UNC or device path or something that is not absolute.
pub fn location_problem(path: &Path, is_remote: &dyn Fn(char) -> bool) -> Option<String> {
    if !path.is_absolute() {
        return Some("debe ser una ruta absoluta".to_string());
    }
    #[cfg(unix)]
    {
        // No drive letters, UNC or device paths here: an absolute path is local unless it sits on a network file system.
        let _ = is_remote;
        return crate::terminal::sys::is_remote_path(path).then(|| "está en un sistema de archivos de red".to_string());
    }
    #[cfg(windows)]
    windows_location_problem(path, is_remote)
}

#[cfg(windows)]
fn windows_location_problem(path: &Path, is_remote: &dyn Fn(char) -> bool) -> Option<String> {
    let text = path.to_string_lossy().replace('/', "\\");
    let lower = text.to_ascii_lowercase();
    let rest = if lower.starts_with("\\\\?\\unc\\") {
        return Some("es una ruta de red (UNC)".to_string());
    } else if let Some(rest) = text.strip_prefix("\\\\?\\") {
        rest
    } else if text.starts_with("\\\\.\\") {
        return Some("es una ruta de dispositivo".to_string());
    } else if text.starts_with("\\\\") {
        return Some("es una ruta de red (UNC)".to_string());
    } else {
        text.as_str()
    };
    let mut chars = rest.chars();
    match (chars.next(), chars.next()) {
        (Some(letter), Some(':')) if letter.is_ascii_alphabetic() => is_remote(letter).then(|| "está en una unidad de red".to_string()),
        _ => Some("no es una ruta local con letra de unidad".to_string()),
    }
}

/// `location_problem` on the path as written and on the place it really is (links and junctions followed): a folder on a
/// local drive can be a link to a network share. A folder that does not exist yet is judged by the part that does.
pub fn canonical_location_problem(path: &Path, is_remote: &dyn Fn(char) -> bool) -> Option<String> {
    if let Some(why) = location_problem(path, is_remote) {
        return Some(why);
    }
    let mut existing = path.to_path_buf();
    while !existing.exists() {
        if !existing.pop() {
            break;
        }
    }
    match std::fs::canonicalize(&existing) {
        Ok(real) => location_problem(&real, is_remote).map(|why| format!("{why} (su ubicación real)")),
        Err(_) => Some("no se pudo comprobar dónde está".to_string()),
    }
}

/// The drive check `location_problem` takes: the drive type on Windows; Unix has no drive letters and checks the path itself.
pub fn drive_is_remote(letter: char) -> bool {
    #[cfg(windows)]
    return crate::terminal::sys::is_remote_drive(letter);
    #[cfg(unix)]
    return { let _ = letter; false };
}

pub(crate) fn real_location_problem(path: &Path) -> Option<String> { canonical_location_problem(path, &drive_is_remote) }

/// True when `path` is `base` or inside it (case-insensitive on Windows, links resolved when they can be).
fn inside(path: &Path, base: &Path) -> bool {
    let fold = |text: String| if cfg!(windows) { text.to_lowercase() } else { text };
    let parts = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()).components().map(|c| fold(c.as_os_str().to_string_lossy().into_owned())).collect::<Vec<_>>();
    let (p, b) = (parts(path), parts(base));
    p.len() >= b.len() && p[..b.len()] == b[..]
}

fn good_dirs(path_var: &str, forbidden: &[&Path]) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    #[cfg(windows)]
    let entries = path_var.split(';').map(str::trim).filter(|entry| !entry.is_empty()).map(PathBuf::from);
    #[cfg(unix)]
    let entries = std::env::split_paths(path_var).filter(|entry| !entry.as_os_str().is_empty());
    entries
        .filter(|dir| real_location_problem(dir).is_none() && dir.is_dir() && !forbidden.iter().any(|f| inside(dir, f)))
        .filter(|dir| seen.insert(if cfg!(windows) { dir.to_string_lossy().to_lowercase() } else { dir.to_string_lossy().into_owned() }))
        .collect()
}

/// A file a check may run: on Unix it must have an execute bit.
fn is_program(path: &Path) -> bool {
    #[cfg(unix)]
    return path.metadata().is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0);
    #[cfg(windows)]
    return path.is_file();
}

/// The first folder of `path_var` with the program in it: absolute folders that exist, outside `forbidden`.
pub fn resolve_program(program: Program, path_var: &str, forbidden: &[&Path]) -> Option<PathBuf> {
    #[cfg(unix)]
    let files: &[&str] = match program {
        Program::Cargo => &["cargo"],
        Program::Node => &["node"],
        Program::Npm => &["npm"],
        Program::Pnpm => &["pnpm"],
        Program::Pytest => &["pytest"],
        Program::Go => &["go"],
        Program::Dotnet => &["dotnet"],
    };
    #[cfg(windows)]
    let files: &[&str] = match program {
        Program::Cargo => &["cargo.exe"],
        Program::Node => &["node.exe"],
        Program::Npm => &["npm.cmd"],
        Program::Pnpm => &["pnpm.exe", "pnpm.cmd"],
        Program::Pytest => &["pytest.exe"],
        Program::Go => &["go.exe"],
        Program::Dotnet => &["dotnet.exe"],
    };
    resolve_in_path(files, path_var, forbidden)
}

pub(crate) fn resolve_in_path(files: &[&str], path_var: &str, forbidden: &[&Path]) -> Option<PathBuf> {
    good_dirs(path_var, forbidden).into_iter().find_map(|dir| files.iter().map(|f| dir.join(f)).find(|candidate| is_program(candidate)))
}

pub(crate) fn safe_executable(file: &Path, root: &Path) -> bool {
    file.is_absolute() && is_program(file) && real_location_problem(file).is_none() && !inside(file, root)
}

/// `PATH` reduced to absolute local folders that exist and are not inside `forbidden`.
pub fn clean_path(path_var: &str, forbidden: &[&Path]) -> String {
    #[cfg(windows)]
    return good_dirs(path_var, forbidden).iter().map(|d| d.to_string_lossy().into_owned()).collect::<Vec<_>>().join(";");
    #[cfg(unix)]
    return std::env::join_paths(good_dirs(path_var, forbidden)).map(|joined| joined.to_string_lossy().into_owned()).unwrap_or_default();
}

/// The environment the check gets: the listed names of the app's own, a clean `PATH`, and a few fixed ones.
pub fn build_env(spec: &Spec) -> Vec<(String, String)> {
    let tmp = spec.scratch.join("tmp").to_string_lossy().into_owned();
    #[cfg(windows)]
    let own = vec![("TEMP", tmp.clone()), ("TMP", tmp)];
    #[cfg(unix)]
    let own = vec![("TEMP", tmp.clone()), ("TMP", tmp.clone()), ("TMPDIR", tmp)];
    env_with(spec, &|name, _| ENV_ALLOW.iter().chain(&ENV_ALLOW_UNIX).any(|allowed| same_name(allowed, name)), own)
}

/// The environment of a command of the user's: theirs, but for what opens an account of a provider. What it leaves in
/// their temporary folder is there for the next one. Each PowerShell finds its own modules: the list of the one that
/// started Aether breaks the other.
pub(crate) fn user_env(spec: &Spec) -> Vec<(String, String)> {
    let passes = |name: &str, value: &str| !name.starts_with('=') && !name.eq_ignore_ascii_case("PSModulePath") && !crate::assistant::run_text::opens_an_account(name, value);
    env_with(spec, &passes, Vec::new())
}

fn env_with(spec: &Spec, passes: &dyn Fn(&str, &str) -> bool, own: Vec<(&'static str, String)>) -> Vec<(String, String)> {
    let forbidden: Vec<&Path> = spec.forbidden.iter().map(PathBuf::as_path).collect();
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, value) in &spec.host_env {
        if name.is_empty() || !passes(name, value) || out.iter().any(|(n, _)| same_name(n, name)) {
            continue;
        }
        let value = if same_name(name, "PATH") { clean_path(value, &forbidden) } else { value.clone() };
        out.push((name.clone(), value));
    }
    let mut fixed = own;
    fixed.extend([
        ("CI", "1".to_string()), ("NO_COLOR", "1".to_string()), ("TERM", "dumb".to_string()),
        ("CARGO_TERM_COLOR", "never".to_string()), ("DOTNET_CLI_TELEMETRY_OPTOUT", "1".to_string()), ("DOTNET_NOLOGO", "1".to_string()),
        ("NoDefaultCurrentDirectoryInExePath", "1".to_string()),
    ]);
    if let Some(target) = &spec.target_dir {
        fixed.push(("CARGO_TARGET_DIR", target.to_string_lossy().into_owned()));
    }
    // A fixed value wins over the app's own of the same name (`TERM`, and `TMPDIR` on Unix).
    out.retain(|(name, _)| !fixed.iter().any(|(fixed_name, _)| same_name(fixed_name, name)));
    out.extend(fixed.into_iter().map(|(n, v)| (n.to_string(), v)));
    out
}

/// The time a check really gets: what was asked, never more than `MAX_TIMEOUT`.
pub fn effective_timeout(asked: Duration) -> Duration { asked.min(MAX_TIMEOUT) }

/// What the program wrote: the first bytes, the last bytes and how many there were in all.
pub(super) struct Buf {
    /// The most of each.
    room: (usize, usize),
    head: Vec<u8>,
    tail: Vec<u8>,
    total: u64,
    pub(super) summary: Vec<String>,
    pub(super) summary_truncated: bool,
}

impl Default for Buf {
    fn default() -> Self { Self { room: (HEAD_BYTES, TAIL_BYTES), head: Vec::new(), tail: Vec::new(), total: 0, summary: Vec::new(), summary_truncated: false } }
}

/// What a run has written so far, for the chat that started it (`followed`).
#[derive(Clone)]
pub(crate) struct Live(Arc<Mutex<Buf>>);

impl Default for Live {
    fn default() -> Self { Self(Arc::new(Mutex::new(Buf { room: LIVE_ROOM, ..Buf::default() }))) }
}

impl Live {
    fn push(&self, data: &[u8]) { self.0.lock().unwrap_or_else(|p| p.into_inner()).push(data); }

    /// Masked; where bytes were left out, a line says how many.
    pub(crate) fn text(&self) -> String { self.0.lock().unwrap_or_else(|p| p.into_inner()).render().0 }

    /// The last `most` bytes of it, not masked: for who looks often and only shows the last lines.
    pub(crate) fn recent(&self, most: usize) -> String {
        let buf = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if buf.tail.len() >= most {
            return String::from_utf8_lossy(&buf.tail[buf.tail.len() - most..]).into_owned();
        }
        if buf.tail.is_empty() {
            return String::from_utf8_lossy(&buf.head[buf.head.len().saturating_sub(most)..]).into_owned();
        }
        // While nothing has been drained between `head` and `tail`, stitch the end of `head` before `tail`
        // so crossing the `head` boundary never drops the preceding lines.
        if (buf.head.len() + buf.tail.len()) as u64 == buf.total {
            let need = most - buf.tail.len();
            let head_part = &buf.head[buf.head.len().saturating_sub(need)..];
            let mut joined = Vec::with_capacity(head_part.len() + buf.tail.len());
            joined.extend_from_slice(head_part);
            joined.extend_from_slice(&buf.tail);
            return String::from_utf8_lossy(&joined).into_owned();
        }
        String::from_utf8_lossy(&buf.tail).into_owned()
    }
}

thread_local! {
    static FOLLOWED: std::cell::RefCell<Option<Live>> = const { std::cell::RefCell::new(None) };
}

/// What `run` starts on this thread is a job of a chat: `live` gets its output as it comes, and where something else is
/// told to come back later it waits for its turn (`aether::edit::run::turn`).
pub(crate) fn followed<R>(live: &Live, run: impl FnOnce() -> R) -> R {
    struct Restore(Option<Live>);
    impl Drop for Restore {
        fn drop(&mut self) { FOLLOWED.replace(self.0.take()); }
    }
    let _restore = Restore(FOLLOWED.replace(Some(live.clone())));
    run()
}

/// Who follows what runs on this thread.
pub(crate) fn follower() -> Option<Live> { FOLLOWED.with(|live| live.borrow().clone()) }

/// A line of Aether's own in what the follower reads, between the steps of one job.
pub(crate) fn tell_follower(line: &str) {
    if let Some(live) = follower() { live.push(format!("{line}\n").as_bytes()); }
}

/// A line that says how many tests ran, in the first column: libtest's `running N tests` and `test result:`, node's `ℹ tests N`
/// and TAP's `# tests N`, dotnet's `Passed! ... Total: N`, jest's and vitest's `Tests ...`, pytest's `12 passed in 0.5s`.
pub(super) fn is_summary_line(text: &str) -> bool {
    if text.starts_with("test result:") || text.starts_with("ℹ tests ") || text.starts_with("# tests ") || text.starts_with("Tests:") {
        return true;
    }
    if text.starts_with("running ") && (text.ends_with(" tests") || text.ends_with(" test")) {
        return true;
    }
    if (text.contains("Passed!") || text.contains("Failed!")) && text.contains("Total:") {
        return true;
    }
    if text.starts_with("Tests ") && text.ends_with(')') {
        return true;
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let counted = text.contains(" passed") || text.contains(" failed") || text.contains(" error");
    counted && words.windows(2).any(|w| {
        w[0] == "in" && {
            let time = w[1].trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.');
            time.ends_with('s') && time.chars().next().is_some_and(|c| c.is_ascii_digit())
        }
    })
}

impl Buf {
    /// Keeps the summary lines of whole lines of output, redacted and cut, up to `MAX_SUMMARY_LINES`.
    pub(super) fn note_summary(&mut self, data: &[u8]) {
        for line in data.split(|b| *b == b'\n') {
            if line.len() > 4096 {
                continue;
            }
            let text = plain(line);
            if !is_summary_line(&text) {
                continue;
            }
            if self.summary.len() >= MAX_SUMMARY_LINES {
                self.summary_truncated = true;
                return;
            }
            self.summary.push(redact_output(&text).chars().take(MAX_SUMMARY_LINE_CHARS).collect());
        }
    }

    fn push(&mut self, data: &[u8]) {
        self.total += data.len() as u64;
        let room = self.room.0 - self.head.len();
        let (first, rest) = data.split_at(room.min(data.len()));
        self.head.extend_from_slice(first);
        self.tail.extend_from_slice(rest);
        if self.tail.len() > 2 * self.room.1 {
            let cut = self.tail.len() - self.room.1;
            self.tail.drain(..cut);
        }
    }

    /// The text to show and whether bytes were left out. Control characters go first (an escape code stuck to a token must
    /// not hide it from the redaction). Where bytes were left out the cut falls on a line boundary, a private key block the
    /// window cut in two is dropped on the side that has half of it, and each side is redacted on its own.
    fn render(&self) -> (String, bool) {
        let tail = &self.tail[self.tail.len().saturating_sub(self.room.1)..];
        let kept = (self.head.len() + tail.len()) as u64;
        if kept == self.total {
            let mut all = self.head.clone();
            all.extend_from_slice(tail);
            return (redact_output(&plain(&all)), false);
        }
        let head_end = self.head.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        let tail_start = tail.iter().position(|b| *b == b'\n').map_or(tail.len(), |i| i + 1);
        let head_text = plain(&self.head[..head_end]);
        let tail_text = plain(&tail[tail_start..]);
        let (head, tail) = (head_before_open_key(&head_text), tail_after_stray_end(&tail_text));
        let omitted = self.total - (head.len() + tail.len()) as u64;
        let joined = format!("{}[… {omitted} bytes omitidos …]\n{}", redact_output(head), redact_output(tail));
        (joined, true)
    }
}

/// The longest operating-system command (the text between ESC ] and its end) that is skipped as one piece.
const MAX_OSC_CHARS: usize = 4096;

/// The text of some bytes as plain text: terminal escape sequences removed WHOLE (the printable rest of one, like `[32m`,
/// would otherwise stick to a token and hide it from the redaction) and the other control characters dropped. A tab and a
/// new line are text.
fn plain(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            match chars.peek().copied() {
                // CSI: parameter and intermediate bytes, then one final byte. A new line ends it without being eaten.
                Some('[') => {
                    chars.next();
                    while let Some(&n) = chars.peek() {
                        if ('\u{20}'..='\u{3f}').contains(&n) {
                            chars.next();
                        } else {
                            if ('\u{40}'..='\u{7e}').contains(&n) {
                                chars.next();
                            }
                            break;
                        }
                    }
                }
                // OSC: up to BEL or ST (ESC \); never past a new line, never more than MAX_OSC_CHARS.
                Some(']') => {
                    chars.next();
                    for _ in 0..MAX_OSC_CHARS {
                        match chars.peek().copied() {
                            Some('\u{7}') => { chars.next(); break; }
                            Some('\u{1b}') => {
                                chars.next();
                                if chars.peek() == Some(&'\\') { chars.next(); }
                                break;
                            }
                            Some('\n') | None => break,
                            Some(_) => { chars.next(); }
                        }
                    }
                }
                // Two-character sequences (ESC c, ESC 7, ESC =...): the character after ESC goes with it.
                Some(n) if ('\u{40}'..='\u{5f}').contains(&n) => { chars.next(); }
                _ => {}
            }
        } else if !c.is_control() || c == '\n' || c == '\t' {
            out.push(c);
        }
    }
    out
}

/// The start of a text without a private key block that begins in it and does not end in it.
fn head_before_open_key(text: &str) -> &str {
    let (mut open, mut offset) = (None, 0);
    for line in text.split_inclusive('\n') {
        if line.contains("-----BEGIN ") {
            open = Some(offset);
        } else if line.contains("-----END ") {
            open = None;
        }
        offset += line.len();
    }
    &text[..open.unwrap_or(text.len())]
}

/// The end of a text without the tail of a private key block that began before it.
fn tail_after_stray_end(text: &str) -> &str {
    let (mut began, mut offset) = (false, 0);
    for line in text.split_inclusive('\n') {
        offset += line.len();
        if line.contains("-----BEGIN ") {
            began = true;
        } else if line.contains("-----END ") {
            if !began {
                return &text[offset..];
            }
            began = false;
        }
    }
    text
}

/// A line longer than this is pushed in pieces: there is no end of line to wait for.
const MAX_PENDING_LINE: usize = 64 * 1024;

/// Reads one pipe and hands the buffer whole lines, so that what the other pipe writes never lands in the middle of one.
fn reader<R: Read + Send + 'static>(mut pipe: R, buf: Arc<Mutex<Buf>>, live: Option<Live>) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let push = |bytes: &[u8]| {
            let mut buf = buf.lock().unwrap_or_else(|p| p.into_inner());
            buf.note_summary(bytes);
            buf.push(bytes);
            if let Some(live) = &live { live.push(bytes); }
        };
        let mut chunk = [0u8; 8192];
        let mut pending: Vec<u8> = Vec::new();
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    pending.extend_from_slice(&chunk[..n]);
                    if let Some(end) = pending.iter().rposition(|b| *b == b'\n') {
                        let rest = pending.split_off(end + 1);
                        push(&pending);
                        pending = rest;
                    } else if pending.len() >= MAX_PENDING_LINE {
                        push(&pending);
                        pending.clear();
                    }
                }
            }
        }
        if !pending.is_empty() {
            push(&pending);
        }
    })
}

fn join_within(handle: JoinHandle<()>, limit: Duration) {
    let end = Instant::now() + limit;
    while !handle.is_finished() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
    if handle.is_finished() {
        let _ = handle.join();
    }
}

fn finished(outcome: Outcome, started: Instant, buf: &Mutex<Buf>) -> Run {
    let buf = buf.lock().unwrap_or_else(|p| p.into_inner());
    let (output, truncated) = buf.render();
    Run { outcome, duration_ms: started.elapsed().as_millis() as u64, output, total_bytes: buf.total, truncated, summary: buf.summary.join("\n"), summary_truncated: buf.summary_truncated }
}

pub(crate) fn not_run(why: impl Into<String>) -> Run {
    Run { outcome: Outcome::NotRun(why.into()), duration_ms: 0, output: String::new(), total_bytes: 0, truncated: false, summary: String::new(), summary_truncated: false }
}

/// Runs the program contained. Nothing is started unless the container exists and the process is inside it before it
/// executes a single instruction: on Windows it is created suspended, put in the container and only then resumed; on
/// Unix it is born leading its own process group (`process_group(0)`), which is the container.
pub fn run(spec: &Spec, new_containment: &NewContainment, stop: &AtomicBool) -> Run {
    run_in(spec, build_env(spec), effective_timeout(spec.timeout), new_containment, stop)
}

/// Runs a command and reports its PID only after it is contained and, on Windows, resumed.
/// The callback is observational; it does not participate in admission or process control.
pub(crate) fn run_observed(
    spec: &Spec, env: Vec<(String, String)>, new_containment: &NewContainment, stop: &AtomicBool,
    started: impl FnOnce(u32),
) -> Run {
    run_inner(spec, env, effective_timeout(spec.timeout), new_containment, stop, started)
}

/// `run` with the environment and the time limit the caller settled: a project's declared verification names its own
/// variables and may take longer than `MAX_TIMEOUT` (`aether::edit::declared`).
pub(crate) fn run_in(spec: &Spec, env: Vec<(String, String)>, timeout: Duration, new_containment: &NewContainment, stop: &AtomicBool) -> Run {
    run_inner(spec, env, timeout, new_containment, stop, |_| {})
}

fn run_inner(
    spec: &Spec, env: Vec<(String, String)>, timeout: Duration,
    new_containment: &NewContainment, stop: &AtomicBool, on_start: impl FnOnce(u32),
) -> Run {
    if stop.load(Ordering::SeqCst) {
        return not_run("la ejecución fue detenida antes de empezar");
    }
    for (what, path) in [("la carpeta de trabajo", Some(&spec.cwd)), ("la carpeta temporal", Some(&spec.scratch)), ("la carpeta de compilación", spec.target_dir.as_ref())] {
        if let Some(why) = path.and_then(|p| real_location_problem(p)) {
            return not_run(format!("{what} {why}"));
        }
    }
    if !spec.cwd.is_dir() {
        return not_run("la carpeta de trabajo no existe");
    }
    if !spec.program.is_absolute() || !spec.program.is_file() {
        return not_run("el programa no se encontró en una carpeta de confianza");
    }
    let contain = match new_containment() {
        Ok(contain) => contain,
        Err(e) => return not_run(format!("no se pudo crear el contenedor de procesos ({}): no se ejecuta", e.kind())),
    };
    if let Err(e) = std::fs::create_dir_all(spec.scratch.join("tmp")) {
        return not_run(format!("no se pudo crear la carpeta temporal ({}): no se ejecuta", e.kind()));
    }
    let started = Instant::now();
    let mut command = Command::new(&spec.program);
    command
        .args(&spec.args)
        .current_dir(&spec.cwd)
        .env_clear()
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED | BELOW_NORMAL_PRIORITY_CLASS);
    #[cfg(unix)]
    {
        command.process_group(0);
        // Low priority, like the Windows class; failing to lower it is not worth refusing the run.
        unsafe {
            command.pre_exec(|| {
                libc::nice(5);
                Ok(())
            });
        }
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => return Run { outcome: Outcome::Failed(format!("no se pudo iniciar el programa ({})", e.kind())), duration_ms: 0, output: String::new(), total_bytes: 0, truncated: false, summary: String::new(), summary_truncated: false },
    };
    if let Err(e) = contain.assign(crate::terminal::sys::child_ref(&child)) {
        // Windows: still suspended, it has not run anything and never will. Unix: it leads its own group, so the kill
        // takes everything it has started by now.
        #[cfg(unix)]
        let _ = unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
        let _ = child.kill();
        let _ = child.wait();
        return not_run(format!("no se pudo meter el proceso en el contenedor ({}): no se ejecuta", e.kind()));
    }
    #[cfg(windows)]
    if unsafe { NtResumeProcess(child.as_raw_handle()) } < 0 {
        contain.terminate();
        let _ = child.wait();
        return not_run("no se pudo reanudar el proceso: no se ejecuta");
    }
    on_start(child.id());
    let buf = Arc::new(Mutex::new(Buf::default()));
    let mut readers = Vec::new();
    if let Some(pipe) = child.stdout.take() { readers.push(reader(pipe, buf.clone(), follower())); }
    if let Some(pipe) = child.stderr.take() { readers.push(reader(pipe, buf.clone(), follower())); }
    let deadline = started.checked_add(timeout).unwrap_or_else(|| started + MAX_TIMEOUT);
    let outcome = loop {
        if stop.load(Ordering::SeqCst) {
            contain.terminate();
            let _ = child.wait();
            break Outcome::Stopped;
        }
        match child.try_wait() {
            Ok(Some(status)) => break Outcome::Exited(status.code().unwrap_or(-1)),
            Ok(None) if Instant::now() >= deadline => {
                contain.terminate();
                let _ = child.wait();
                break Outcome::TimedOut;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => {
                contain.terminate();
                #[cfg(unix)]
                let _ = child.wait();
                break Outcome::Failed("no se pudo esperar al programa".to_string());
            }
        }
    };
    // Whatever the program left running dies with the run, which also closes the pipes the readers are waiting on.
    contain.terminate();
    for handle in readers {
        join_within(handle, DRAIN_WAIT);
    }
    finished(outcome, started, &buf)
}

/// Everything the app decides about one run, for `execute`.
#[derive(Debug, Clone)]
pub struct Context {
    pub cwd: PathBuf,
    pub scratch: PathBuf,
    pub target_dir: Option<PathBuf>,
    pub host_env: Vec<(String, String)>,
    pub timeout: Duration,
    /// Folders the program must not be taken from (the snapshot and the project).
    pub forbidden: Vec<PathBuf>,
}

/// The confirmed command, checked against the list, resolved to a program in a trusted folder and run.
pub fn execute(command: &str, ctx: &Context, new_containment: &NewContainment, stop: &AtomicBool) -> Run {
    let checked = match allowlist::check(command) {
        Ok(checked) => checked,
        Err(why) => return not_run(why),
    };
    let path_var = ctx.host_env.iter().find(|(name, _)| same_name(name, "PATH")).map_or("", |(_, value)| value.as_str());
    let forbidden: Vec<&Path> = ctx.forbidden.iter().map(PathBuf::as_path).collect();
    let Some(program) = resolve_program(checked.program, path_var, &forbidden) else {
        return not_run(format!("no se encontró `{}` en el PATH", checked.program.name()));
    };
    run(&spec_from(program, checked.args, ctx), new_containment, stop)
}

/// The spec of one run: the resolved program and the checked arguments with everything the app decided in \`ctx\`.
pub fn spec_from(program: PathBuf, args: Vec<String>, ctx: &Context) -> Spec {
    Spec {
        program,
        args,
        cwd: ctx.cwd.clone(),
        scratch: ctx.scratch.clone(),
        target_dir: ctx.target_dir.clone(),
        host_env: ctx.host_env.clone(),
        timeout: ctx.timeout,
        forbidden: ctx.forbidden.clone(),
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;

    #[test]
    fn live_recent_stitches_head_and_tail_across_the_head_boundary() {
        let live = Live::default();
        // Fill just under LIVE_ROOM.0 (256 KiB), ending with a marker line and a split multi-byte UTF-8 char.
        let marker = "linea previa antes del borde\n";
        let utf8 = "á";
        let pad_len = LIVE_ROOM.0 - marker.len() - 1;
        live.push(&vec![b'x'; pad_len]);
        live.push(marker.as_bytes());
        live.push(utf8.as_bytes());
        live.push(b" despues\n");
        let recent = live.recent(64);
        assert!(recent.ends_with(&format!("{marker}{utf8} despues\n")), "{recent:?}");
        assert_eq!(live.recent(0), "");
    }

    #[test]
    fn live_recent_does_not_stitch_stale_head_after_tail_drains() {
        let live = Live(Arc::new(Mutex::new(Buf { room: (16, 16), ..Buf::default() })));
        live.push(b"HEAD_0123456789\n");
        live.push(b"middle_dropped_0123456789_abcdef_TAIL_FINAL!");
        let recent = live.recent(64);
        assert!(!recent.contains("HEAD_"), "stale head must not leak after drain: {recent:?}");
        assert!(recent.ends_with("TAIL_FINAL!"), "{recent:?}");
    }
}
