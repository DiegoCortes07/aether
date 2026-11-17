//! The `!` prefix of the chat (aether-tui-terminal-manager S14 «Prefijo `!comando`: ejecutar un comando de shell directo»):
//! one line the user typed, run by the system shell in a folder, with a time limit and a bounded output. This module
//! only runs it; the chat panel decides when (`chat::Panel::run_shell`) and the key machine decides what counts as a
//! typed `!` (`keys` rule 24). Nothing here talks to AETHER: the line and its output never reach the model.
//!
//! How. `powershell.exe -NoProfile -NonInteractive -Command <line>` on Windows (the system's own copy, by its absolute
//! path; the line runs after `UTF8_PREFIX`, so what PowerShell prints reaches the pipe as UTF-8), `sh -c <line>`
//! elsewhere. The working folder is the one given; stdin is null; stdout and stderr go into ONE pipe, so their lines
//! keep the order they were written in. On Windows the shell starts suspended inside a job object
//! (`verify::exec::job_containment`, the container the project checks use, which kills every process in it) and only
//! then runs: whatever it starts is in the job too, so a timeout, a Ctrl+C (`stop`) or the end of the shell kills the
//! whole tree, and nothing of it outlives the run. It gets a hidden console of its own (`CREATE_NO_WINDOW`), never the
//! TUI's screen. Elsewhere it leads its own process group, which `kill -KILL -<pgid>` ends (not exercised by the tests,
//! which run on Windows).
//!
//! What is kept: the last `MAX_LINES` lines and at most `MAX_BYTES` of the output, with escape sequences and control
//! characters removed (`bounded`); the chat cleans it once more when it enters the log.
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

/// How long a line may run before its whole process tree is killed.
pub(crate) const TIMEOUT: Duration = Duration::from_secs(30);
/// Most lines of output kept (the last ones).
pub(crate) const MAX_LINES: usize = 200;
/// Most bytes of output kept (the last ones).
pub(crate) const MAX_BYTES: usize = 16 * 1024;
/// Raw bytes read and kept before the cleaning (the last ones): enough for `MAX_BYTES` once escape sequences go.
const RAW_BYTES: usize = 256 * 1024;
/// After the shell ended and its tree was killed, how long the reader may take to see the end of the pipe.
const DRAIN_WAIT: Duration = Duration::from_secs(2);
/// What PowerShell runs before the line: its own output as UTF-8, whatever the console code page.
#[cfg(windows)]
pub(crate) const UTF8_PREFIX: &str = "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); $OutputEncoding = [Console]::OutputEncoding; ";

/// How a run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    /// The shell exited with this code.
    Exited(i32),
    /// It ran past its time limit; its tree was killed.
    TimedOut(Duration),
    /// Ctrl+C asked to stop it; its tree was killed.
    Killed,
    /// It could not be started or waited for: one sentence of why.
    Failed(String),
}

/// What a run left: how it ended, its output (bounded and cleaned), and whether output was left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ran {
    pub(crate) ended: Ended,
    pub(crate) output: String,
    pub(crate) cut: bool,
}

/// Runs a line (the system's shell, or a test's fake). Blocking: the panel calls it on a thread of its own.
pub(crate) trait Runner: Send + Sync {
    fn run(&self, line: &str, folder: &Path, timeout: Duration, stop: &AtomicBool) -> Ran;
}

/// The system's shell.
pub(crate) struct System;

/// The last bytes of a pipe, and how many were left out before them.
#[derive(Default)]
struct Tail {
    bytes: std::collections::VecDeque<u8>,
    dropped: bool,
}

fn failed(why: impl Into<String>) -> Ran {
    Ran { ended: Ended::Failed(why.into()), output: String::new(), cut: false }
}

/// The output as it is shown: escape sequences and control characters out (a lone carriage return, a progress bar's,
/// starts a new line), then the last `MAX_LINES` lines and at most the last `MAX_BYTES` bytes of them, cut at a line
/// start. `dropped`: bytes were already left out before `raw`. True in the second field when anything was left out.
pub(crate) fn bounded(raw: &[u8], dropped: bool) -> (String, bool) {
    let text = String::from_utf8_lossy(raw).replace("\r\n", "\n").replace('\r', "\n");
    let clean = super::last::sanitize_bounded(&text, RAW_BYTES);
    let lines: Vec<&str> = clean.split('\n').collect();
    let mut cut = dropped || lines.len() > MAX_LINES;
    let mut kept = lines[lines.len().saturating_sub(MAX_LINES)..].join("\n");
    if kept.len() > MAX_BYTES {
        cut = true;
        let mut start = kept.len() - MAX_BYTES;
        while !kept.is_char_boundary(start) {
            start += 1;
        }
        // From the next line start, when the cut fell inside a line that has one after it.
        if let Some(newline) = kept[start..].find('\n').filter(|at| start + at + 1 < kept.len()) {
            start += newline + 1;
        }
        kept = kept[start..].to_owned();
    }
    (kept, cut)
}

impl Runner for System {
    fn run(&self, line: &str, folder: &Path, timeout: Duration, stop: &AtomicBool) -> Ran {
        let (mut reader, writer) = match std::io::pipe() {
            Ok(pipe) => pipe,
            Err(e) => return failed(format!("no pude crear la tubería de salida ({})", e.kind())),
        };
        let Ok(also) = writer.try_clone() else { return failed("no pude crear la tubería de salida") };
        let mut command = shell_command(line);
        command.current_dir(folder).stdin(Stdio::null()).stdout(writer).stderr(also);
        let started = Instant::now();
        let mut child = match Tree::spawn(&mut command) {
            Ok(child) => child,
            Err(why) => return failed(why),
        };
        // The write ends left in `command` would keep the pipe open after the tree ended.
        drop(command);
        let tail = Arc::new(Mutex::new(Tail::default()));
        let reading = {
            let tail = Arc::clone(&tail);
            std::thread::Builder::new().name("aether-shell-out".into()).spawn(move || {
                let mut chunk = [0u8; 8192];
                while let Ok(n) = reader.read(&mut chunk) {
                    if n == 0 {
                        break;
                    }
                    let mut tail = tail.lock().unwrap_or_else(|p| p.into_inner());
                    tail.bytes.extend(&chunk[..n]);
                    while tail.bytes.len() > RAW_BYTES {
                        tail.bytes.pop_front();
                        tail.dropped = true;
                    }
                }
            })
        };
        let ended = loop {
            if stop.load(Ordering::SeqCst) {
                child.kill_tree();
                break Ended::Killed;
            }
            match child.try_wait() {
                Ok(Some(code)) => break Ended::Exited(code),
                Ok(None) if started.elapsed() >= timeout => {
                    child.kill_tree();
                    break Ended::TimedOut(timeout);
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                Err(_) => {
                    child.kill_tree();
                    break Ended::Failed("no pude esperar al comando".to_owned());
                }
            }
        };
        // What the shell left running goes with it, which also closes the pipe the reader waits on.
        child.kill_tree();
        if let Ok(reading) = reading {
            let end = Instant::now() + DRAIN_WAIT;
            while !reading.is_finished() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(10));
            }
            if reading.is_finished() {
                let _ = reading.join();
            }
        }
        let tail = tail.lock().unwrap_or_else(|p| p.into_inner());
        let raw: Vec<u8> = tail.bytes.iter().copied().collect();
        let (output, cut) = bounded(&raw, tail.dropped);
        Ran { ended, output, cut }
    }
}

/// The shell command for `line`, without its folder or pipes.
#[cfg(windows)]
fn shell_command(line: &str) -> Command {
    // The system's own PowerShell by its absolute path, never one found in the working folder.
    let system = std::env::var_os("SystemRoot").map(|root| Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")).filter(|path| path.is_file());
    let mut command = Command::new(system.as_deref().unwrap_or(Path::new("powershell.exe")));
    command.args(["-NoProfile", "-NonInteractive", "-Command", &format!("{UTF8_PREFIX}{line}")]);
    command
}

#[cfg(not(windows))]
fn shell_command(line: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", line]);
    command
}

/// A started shell and the container of its process tree.
struct Tree {
    child: std::process::Child,
    #[cfg(windows)]
    job: Box<dyn crate::verify::exec::Containment>,
}

#[cfg(windows)]
#[link(name = "ntdll")]
extern "system" {
    /// Resumes every thread of a process created suspended.
    fn NtResumeProcess(process: *mut std::ffi::c_void) -> i32;
}

impl Tree {
    /// Starts `command` with its whole tree contained. On Windows it is created suspended, put in a new job and only then
    /// resumed, so not one instruction of it runs outside the job; nothing is started when the job cannot be made.
    #[cfg(windows)]
    fn spawn(command: &mut Command) -> Result<Tree, String> {
        use std::os::windows::io::AsRawHandle;
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_SUSPENDED: u32 = 0x0000_0004;
        let job = crate::verify::exec::job_containment().map_err(|e| format!("no pude crear el contenedor de procesos ({}): no ejecuté nada", e.kind()))?;
        command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
        let mut child = command.spawn().map_err(|e| format!("no pude iniciar PowerShell ({})", e.kind()))?;
        if job.assign(child.as_raw_handle()).is_err() {
            // Still suspended: it never ran.
            let _ = child.kill();
            let _ = child.wait();
            return Err("no pude meter el comando en su contenedor: no ejecuté nada".to_owned());
        }
        // SAFETY: the handle is the live process this call just created, owned by `child`.
        if unsafe { NtResumeProcess(child.as_raw_handle()) } < 0 {
            job.terminate();
            let _ = child.wait();
            return Err("no pude reanudar el comando: no ejecuté nada".to_owned());
        }
        Ok(Tree { child, job })
    }

    /// Starts `command` as the leader of a process group of its own, so `kill_tree` reaches what it starts.
    #[cfg(not(windows))]
    fn spawn(command: &mut Command) -> Result<Tree, String> {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
        let child = command.spawn().map_err(|e| format!("no pude iniciar sh ({})", e.kind()))?;
        Ok(Tree { child })
    }

    /// The exit code once the shell ended (a code it did not give reads -1).
    fn try_wait(&mut self) -> std::io::Result<Option<i32>> {
        Ok(self.child.try_wait()?.map(|status| status.code().unwrap_or(-1)))
    }

    /// Kills every process of the tree, the shell included, and reaps the shell. Safe to call again.
    #[cfg(windows)]
    fn kill_tree(&mut self) {
        self.job.terminate();
        let _ = self.child.wait();
    }

    #[cfg(not(windows))]
    fn kill_tree(&mut self) {
        let group = format!("-{}", self.child.id());
        let _ = Command::new("kill").args(["-KILL", "--", &group]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
