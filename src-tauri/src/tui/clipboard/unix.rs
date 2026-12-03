//! The clipboard on Unix (linux-port S16): the tools of the desktop, never a library.
//!
//! The backend is a pure function of the environment and of what is on `PATH` (`choose`): Wayland (`WAYLAND_DISPLAY` set)
//! with `wl-copy` / `wl-paste`, else X11 (`DISPLAY` set) with `xclip`, else `xsel`, else none. Each tool is resolved to an
//! absolute path from the absolute directories of `PATH`, executable only (`find_on_path`), and runs with a timeout and a bounded
//! output. `set` goes through the backend and, when there is none or the tool fails, through OSC 52 (`super::osc52`), so a
//! copy over SSH still reaches the user's own terminal. `get` has no fallback: no backend is `ErrorKind::Unsupported`.
//!
//! `wl-copy` and `xclip` fork a background process that owns the selection and keeps serving it after they return. So `set`
//! starts them in a group of their own, gives them a null stdout and stderr, waits only for the process it started and, on a
//! timeout, kills only that process (never its group, which holds the selection owner). The readers go through
//! `opencode_process::run`: own group, killed whole on a timeout, output capped.

use super::dib::{MAX_RAW, MAX_SIDE};
use super::ImageError;
use crate::opencode_process::Failure;
use std::ffi::OsStr;
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

/// How long a tool may take; a paste runs on the interface thread, so it is short.
const TOOL_TIMEOUT: Duration = Duration::from_secs(2);
/// Most bytes of text a tool is given or returns; a longer copy goes over OSC 52, which refuses it in its own words.
const TEXT_LIMIT: usize = 1024 * 1024;
/// Most bytes of a PNG read off the clipboard: the same bound as a Windows DIB (`dib::MAX_RAW` plus room for a header).
const MAX_PNG: usize = MAX_RAW as usize + 64 * 1024;
const PNG_SIGNATURE: [u8; 8] = *b"\x89PNG\r\n\x1a\n";

/// Where the clipboard is reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Backend {
    /// `wl-copy` and `wl-paste`; either may be missing.
    Wayland { copy: Option<PathBuf>, paste: Option<PathBuf> },
    Xclip(PathBuf),
    Xsel(PathBuf),
    None,
}

/// The backend for a session: `wayland` and `x11` say whether `WAYLAND_DISPLAY` and `DISPLAY` are set (and not empty), `find`
/// resolves a tool name. A Wayland session without either tool falls through to X11 (XWayland), then to none.
pub(super) fn choose(wayland: bool, x11: bool, find: impl Fn(&str) -> Option<PathBuf>) -> Backend {
    if wayland {
        let (copy, paste) = (find("wl-copy"), find("wl-paste"));
        if copy.is_some() || paste.is_some() {
            return Backend::Wayland { copy, paste };
        }
    }
    if x11 {
        if let Some(xclip) = find("xclip") {
            return Backend::Xclip(xclip);
        }
        if let Some(xsel) = find("xsel") {
            return Backend::Xsel(xsel);
        }
    }
    Backend::None
}

/// The backend of this process: its environment and its `PATH`.
#[cfg_attr(test, allow(dead_code))]
pub(super) fn detect() -> Backend {
    let set = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    let path = std::env::var_os("PATH");
    choose(set("WAYLAND_DISPLAY"), set("DISPLAY"), |name| find_on_path(name, path.as_deref()))
}

/// `name` in the first absolute directory of `path` that holds a regular file with an execute bit. A relative entry (`.`,
/// an empty one) is skipped, so nothing in the current folder can stand in for a tool.
pub(super) fn find_on_path(name: &str, path: Option<&OsStr>) -> Option<PathBuf> {
    std::env::split_paths(path?).filter(|dir| dir.is_absolute()).map(|dir| dir.join(name)).find(|candidate| {
        std::fs::metadata(candidate).is_ok_and(|meta| meta.is_file() && meta.mode() & 0o111 != 0)
    })
}

/// The assistant's keys: a clipboard tool has no use for them, so no tool inherits them.
const SECRET_ENV: [&str; 3] = ["DEEPSEEK_API_KEY", "ANTHROPIC_API_KEY", "OPENAI_API_KEY"];

/// One run of a tool: its absolute path and its exact arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Call {
    pub(super) program: PathBuf,
    pub(super) args: &'static [&'static str],
}

fn call(program: &Path, args: &'static [&'static str]) -> Call {
    Call { program: program.to_path_buf(), args }
}

impl Backend {
    /// The call that puts text on the clipboard (the text goes to its stdin).
    pub(super) fn copy(&self) -> Option<Call> {
        match self {
            Backend::Wayland { copy, .. } => copy.as_deref().map(|p| call(p, &["--type", "text/plain"])),
            Backend::Xclip(p) => Some(call(p, &["-selection", "clipboard", "-in"])),
            Backend::Xsel(p) => Some(call(p, &["--clipboard", "--input"])),
            Backend::None => None,
        }
    }

    /// The call that prints the clipboard's text.
    pub(super) fn paste(&self) -> Option<Call> {
        match self {
            Backend::Wayland { paste, .. } => paste.as_deref().map(|p| call(p, &["--no-newline", "--type", "text"])),
            Backend::Xclip(p) => Some(call(p, &["-selection", "clipboard", "-o"])),
            Backend::Xsel(p) => Some(call(p, &["--clipboard", "--output"])),
            Backend::None => None,
        }
    }

    /// The call that prints the clipboard's image as a PNG; `xsel` cannot ask for a type.
    pub(super) fn image(&self) -> Option<Call> {
        match self {
            Backend::Wayland { paste, .. } => paste.as_deref().map(|p| call(p, &["--type", "image/png"])),
            Backend::Xclip(p) => Some(call(p, &["-selection", "clipboard", "-t", "image/png", "-o"])),
            Backend::Xsel(_) | Backend::None => None,
        }
    }
}

/// What starts the tools; the real one is `System`, the tests use a script.
pub(super) trait Runner {
    /// Runs `call` with stdin closed and returns what it printed; `Failure::Exit` is a non-zero exit.
    fn read(&self, call: &Call, cap: usize) -> Result<Vec<u8>, Failure>;
    /// Runs `call` feeding it `input`, until it exits (a tool that leaves a background owner exits at once).
    fn write(&self, call: &Call, input: &[u8]) -> io::Result<()>;
}

pub(super) struct System {
    pub(super) timeout: Duration,
    /// Variables a test puts on the tool's command before the secrets are taken out, so the process environment of the
    /// parallel tests is never touched.
    #[cfg(test)]
    pub(super) inherited: Vec<(&'static str, &'static str)>,
}

impl Default for System {
    fn default() -> Self {
        Self {
            timeout: TOOL_TIMEOUT,
            #[cfg(test)]
            inherited: Vec::new(),
        }
    }
}

impl System {
    /// The command of one tool run: the environment of the process, so `WAYLAND_DISPLAY`, `DISPLAY`, `XDG_RUNTIME_DIR`,
    /// `XAUTHORITY`, `HOME` and `PATH` reach it, without the assistant's keys.
    fn command(&self, call: &Call) -> Command {
        let mut command = Command::new(&call.program);
        command.args(call.args);
        #[cfg(test)]
        command.envs(self.inherited.iter().copied());
        for key in SECRET_ENV {
            command.env_remove(key);
        }
        command
    }
}

impl Runner for System {
    fn read(&self, call: &Call, cap: usize) -> Result<Vec<u8>, Failure> {
        let command = self.command(call);
        crate::opencode_process::run(command, &AtomicBool::new(false), self.timeout, cap)
    }

    fn write(&self, call: &Call, input: &[u8]) -> io::Result<()> {
        use std::os::unix::process::CommandExt;
        // Its own group, so a terminal signal aimed at the TUI does not reach the process that owns the selection; the
        // group is never signalled. stdout and stderr are null: the background process must not hold a pipe of ours.
        let mut child = self.command(call)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()?;
        let mut stdin = child.stdin.take().ok_or_else(|| io::Error::other("sin entrada"))?;
        let data = input.to_vec();
        // Ends by itself: the payload is written, or the pipe breaks when the tool exits or is killed.
        let writer = std::thread::spawn(move || stdin.write_all(&data));
        let deadline = Instant::now() + self.timeout;
        let status = loop {
            match child.try_wait()? {
                Some(status) => break status,
                None if Instant::now() >= deadline => {
                    // Only the process this call started, never its group: a forked owner of the selection is not ours to kill.
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "la herramienta del portapapeles no respondió"));
                }
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        };
        let _ = writer.join();
        if status.success() { Ok(()) } else { Err(io::Error::other("la herramienta del portapapeles falló")) }
    }
}

/// `set`: through the backend's tool; when there is none, or it fails, `osc52` asks the terminal.
pub(super) fn set(backend: &Backend, runner: &dyn Runner, text: &str, osc52: impl FnOnce(&str) -> io::Result<()>) -> io::Result<()> {
    if text.len() <= TEXT_LIMIT {
        if let Some(call) = backend.copy() {
            if runner.write(&call, text.as_bytes()).is_ok() {
                return Ok(());
            }
        }
    }
    osc52(text)
}

/// `get`: the clipboard's text, `None` when it holds none (the tool answered with a failure, or with nothing). No backend is
/// `Unsupported`; a tool that cannot run or answers too much is an error.
pub(super) fn get(backend: &Backend, runner: &dyn Runner) -> io::Result<Option<String>> {
    let Some(call) = backend.paste() else {
        return Err(io::Error::new(io::ErrorKind::Unsupported, "sin portapapeles"));
    };
    match runner.read(&call, TEXT_LIMIT) {
        Ok(bytes) if bytes.is_empty() => Ok(None),
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(Failure::Exit) => Ok(None),
        Err(_) => Err(io::Error::other("el portapapeles no respondió")),
    }
}

/// The clipboard's image as PNG bytes, `None` when it offers none. Checked before it is kept: the PNG signature, and the size
/// `dib` allows (`MAX_RAW` bytes of RGBA, `MAX_SIDE` pixels on a side, read from the header; a read longer than `MAX_PNG` is cut).
pub(super) fn png(backend: &Backend, runner: &dyn Runner) -> Result<Option<Vec<u8>>, ImageError> {
    let Some(call) = backend.image() else { return Ok(None) };
    let bytes = match runner.read(&call, MAX_PNG) {
        Ok(bytes) => bytes,
        Err(Failure::Exit) => return Ok(None),
        Err(Failure::Oversize) => return Err(ImageError::TooBig),
        Err(_) => return Err(ImageError::Read),
    };
    if bytes.is_empty() {
        return Ok(None);
    }
    check_png(&bytes)?;
    Ok(Some(bytes))
}

/// The signature, a first chunk that is `IHDR`, and the size limits of `dib`.
fn check_png(bytes: &[u8]) -> Result<(), ImageError> {
    if bytes.len() < 24 || bytes[..8] != PNG_SIGNATURE || &bytes[12..16] != b"IHDR" {
        return Err(ImageError::Format);
    }
    let side = |at: usize| u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let (width, height) = (side(16), side(20));
    if width == 0 || height == 0 {
        return Err(ImageError::Format);
    }
    if width > MAX_SIDE || height > MAX_SIDE || u64::from(width) * u64::from(height) * 4 > MAX_RAW {
        return Err(ImageError::TooBig);
    }
    Ok(())
}

/// Creates `dir` (and its missing parents) for the pasted images: private to the user.
pub(super) fn create_private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

/// Options for a new pasted file: readable by its owner only.
pub(super) fn private_file() -> std::fs::OpenOptions {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true).mode(0o600);
    options
}
