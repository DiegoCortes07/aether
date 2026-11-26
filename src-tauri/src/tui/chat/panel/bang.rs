//! The `!` prefix (aether-tui-terminal-manager S14), on the panel's side: one line the user typed and sent with Enter,
//! run by the system shell (`tui::shell`) on a thread of its own, while the conversation shows «ejecutando `!…`»; its
//! output lands in the log as an `Entry::Output` whose title says how it ended (the exit code) and in which folder.
//!
//! It never touches AETHER: no turn, no `say`, no stored turn, no prompt, no queue (it runs now, even while a turn
//! runs), and `/retry` never sends it. One runs at a time; Ctrl+C (`kill_shell`) or the quit stops its whole process
//! tree. Only the loop starts one, for the key machine's `Action::Shell`, which only a `!` the user typed with a key
//! makes (`keys` rule 24): nothing the model says, no card, no queued message, no own command, no `/prompt`, no radar
//! key and no paste can.
use super::{Entry, Panel};
use crate::tui::radar;
use crate::tui::shell::{self, Ended, Ran};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// What a second `!` says while one runs.
pub(in crate::tui) const RUNNING: &str = "Ya hay un comando «!» en curso: espera a que termine o pulsa Ctrl+C para detenerlo.";
/// What Ctrl+C says while it stops one.
pub(in crate::tui) const STOPPING: &str = "deteniendo el comando «!»…";
/// The first line of an output that was cut.
pub(in crate::tui) const CUT: &str = "[… salida anterior omitida: se muestran las últimas 200 líneas, 16 KB como mucho …]";
/// The body of a run that printed nothing.
pub(in crate::tui) const NOTHING: &str = "(sin salida)";
/// Characters of the line a title and the live row show.
pub(super) const LINE_CHARS: usize = 80;
/// Characters an output entry keeps: `shell::MAX_BYTES` and the line that says it was cut.
const OUTPUT_CHARS: usize = shell::MAX_BYTES + 200;

/// The running `!` line.
pub(super) struct Job {
    line: String,
    folder: PathBuf,
    stop: Arc<AtomicBool>,
    done: Receiver<Ran>,
    handle: JoinHandle<()>,
    started: Instant,
    /// The frame of its live row last drawn (`Panel::animate`).
    frame: usize,
}

/// The title of a run's output: the line, how it ended and the folder.
pub(in crate::tui) fn title(line: &str, folder: &Path, ended: &Ended) -> String {
    let (line, folder) = (radar::clean(line, LINE_CHARS), radar::clean(&folder.display().to_string(), LINE_CHARS));
    match ended {
        Ended::Exited(code) => format!("!{line} · terminó con código {code} · en {folder}"),
        Ended::TimedOut(after) => format!("!{line} · tiempo agotado a los {} s: lo detuve con todo lo que había iniciado · en {folder}", after.as_secs()),
        Ended::Killed => format!("!{line} · detenido con Ctrl+C · en {folder}"),
        Ended::Failed(why) => format!("!{line} · no se ejecutó: {why} · en {folder}"),
    }
}

impl Panel {
    /// Enter on a typed `!` line (S14): `line` (without its `!`) runs in `folder` on a thread of its own, now, whatever
    /// AETHER is doing. False, said in the note, when one already runs, the folder does not exist or the thread could
    /// not start; the caller then keeps the line in the input.
    pub(in crate::tui) fn run_shell(&mut self, line: &str, folder: &Path) -> bool {
        if self.shell.is_some() {
            self.note = Some(RUNNING.to_owned());
            return false;
        }
        if !folder.is_dir() {
            self.note = Some(format!("La carpeta {} no existe: no ejecuté nada.", radar::clean(&folder.display().to_string(), LINE_CHARS)));
            return false;
        }
        let (tx, done) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (runner, timeout) = (Arc::clone(&self.shell_runner), self.shell_timeout);
        let (owned, place, flag) = (line.to_owned(), folder.to_path_buf(), Arc::clone(&stop));
        let started = std::thread::Builder::new().name("aether-shell".into()).spawn(move || {
            let _ = tx.send(runner.run(&owned, &place, timeout, &flag));
        });
        let Ok(handle) = started else {
            self.note = Some("No pude iniciar el comando «!»: no ejecuté nada.".to_owned());
            return false;
        };
        self.shell = Some(Job { line: line.to_owned(), folder: folder.to_path_buf(), stop, done, handle, started: Instant::now(), frame: 0 });
        self.note = None;
        self.rendered.take();
        self.scroll.set(0);
        true
    }

    /// A `!` line is running (Ctrl+C stops it, `keys` rule 2).
    pub(in crate::tui) fn shell_running(&self) -> bool {
        self.shell.is_some()
    }

    /// The running `!` line, as its live row shows it: the line, the frame of its spinner and how long it has run.
    pub(in crate::tui) fn shell_activity(&self) -> Option<(&str, usize, Duration)> {
        self.shell.as_ref().map(|job| (job.line.as_str(), job.frame, job.started.elapsed()))
    }

    /// Ctrl+C while a `!` line runs: its whole tree is stopped; the entry says so once it ended. False when none runs.
    pub(in crate::tui) fn kill_shell(&mut self) -> bool {
        let Some(job) = self.shell.as_ref() else { return false };
        job.stop.store(true, Ordering::SeqCst);
        self.note = Some(STOPPING.to_owned());
        true
    }

    /// The live row's spinner of a running `!` line moves with the clock (ten frames a second, `super::FRAME`). True
    /// when that frame is not the one last shown.
    pub(super) fn animate_shell(&mut self) -> bool {
        let Some(job) = self.shell.as_mut() else { return false };
        let frame = (job.started.elapsed().as_millis() / super::FRAME.as_millis()) as usize;
        std::mem::replace(&mut job.frame, frame) != frame
    }

    /// A `!` line that ended: its output into the log, the view back at the bottom. True when one ended.
    pub(super) fn poll_shell(&mut self) -> bool {
        let Some(job) = self.shell.as_ref() else { return false };
        let ran = match job.done.try_recv() {
            Ok(ran) => ran,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Ran { ended: Ended::Failed("el comando terminó sin decir cómo".to_owned()), output: String::new(), cut: false },
        };
        let Some(job) = self.shell.take() else { return false };
        let _ = job.handle.join();
        self.show_ran(&job.line, &job.folder, ran);
        true
    }

    fn show_ran(&mut self, line: &str, folder: &Path, ran: Ran) {
        let mut body = if ran.output.trim().is_empty() { NOTHING.to_owned() } else { ran.output };
        if ran.cut {
            body = format!("{CUT}\n{body}");
        }
        if self.note.as_deref() == Some(STOPPING) {
            self.note = None;
        }
        self.log.push_bounded(Entry::Output { title: title(line, folder, &ran.ended), body }, OUTPUT_CHARS);
        self.rendered.take();
        self.scroll.set(0);
    }

    /// Quitting: a running `!` line is stopped and waited for at most `wait`; its output is still logged when it came.
    pub(super) fn stop_shell(&mut self, wait: Duration) {
        let Some(job) = self.shell.take() else { return };
        job.stop.store(true, Ordering::SeqCst);
        match job.done.recv_timeout(wait) {
            Err(RecvTimeoutError::Timeout) => {}
            Ok(ran) => {
                let _ = job.handle.join();
                self.show_ran(&job.line, &job.folder, ran);
            }
            Err(RecvTimeoutError::Disconnected) => drop(job.handle.join()),
        }
    }

    /// Tests only: `!` lines run with `runner` and give up after `timeout`.
    #[cfg(test)]
    pub(in crate::tui) fn with_shell(mut self, runner: Arc<dyn shell::Runner>, timeout: Duration) -> Self {
        self.shell_runner = runner;
        self.shell_timeout = timeout;
        self
    }
}
