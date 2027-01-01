//! What runs beside the turn, on a thread of its own: the commands that do not wait for it (`/stop`, `/interrupt`,
//! `/send`, `/agents`), the answer to the card one of them left, and «para todo». Like a `!` line (`bang.rs`) it is no
//! turn: nothing is queued behind it, except behind a «para todo», which would stop what came next as well.
use super::{Engine, Entry, Finished, Panel, NOT_STARTED};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;

pub(super) struct Job {
    /// It is the stop of everything.
    halts: bool,
    done: Receiver<Result<Finished, String>>,
}

impl Panel {
    /// Runs `work` beside whatever the chat is doing. False when its thread could not start (said in the log).
    pub(super) fn run_aside(&mut self, engine: Arc<dyn Engine>, halts: bool, work: impl FnOnce(&dyn Engine) -> Result<Finished, String> + Send + 'static) -> bool {
        let (tx, done) = channel();
        let started = thread::Builder::new().name("aether-aside".into()).spawn(move || { let _ = tx.send(work(&*engine)); });
        if started.is_err() {
            self.log.push(Entry::Error(NOT_STARTED.into()));
            self.rendered.take();
            return false;
        }
        self.asides.push(Job { halts, done });
        true
    }

    /// A «para todo» is still stopping things: what would start now waits for it.
    pub(super) fn halting(&self) -> bool { self.asides.iter().any(|job| job.halts) }

    /// Shows what the ones that ended left. True when one did.
    pub(super) fn poll_asides(&mut self) -> bool {
        let mut ended = Vec::new();
        self.asides.retain(|job| match job.done.try_recv() {
            Err(TryRecvError::Empty) => true,
            Ok(result) => { ended.push(result); false }
            Err(TryRecvError::Disconnected) => { ended.push(Err(super::DIED.into())); false }
        });
        let changed = !ended.is_empty();
        for result in ended {
            match result {
                Ok(Finished { output, request, note, .. }) => {
                    if let Some((title, body)) = output { self.log.push(Entry::Output { title, body }); }
                    self.requests.extend(request);
                    if note.is_some() { self.note = note; }
                }
                Err(why) => self.log.push(Entry::Error(why)),
            }
        }
        changed
    }

    /// «Para todo» (`line`, the words as typed) or `/autonomy stop` (`None`): the turn is cut at once, as Ctrl+X does,
    /// and the rest beside it. What waited in the queue is not sent either.
    pub(super) fn stop_everything(&mut self, line: Option<&str>) {
        let Some(engine) = self.engine.clone() else { return };
        let turn = self.turn.is_some();
        let note = self.note.take();
        if let Some(line) = line { self.show_desktop_words(line, false); }
        self.escape();
        // `/autonomy stop` already said what it saved.
        if line.is_none() { self.note = note; }
        self.kill_shell();
        if !self.queue.is_empty() {
            let waiting = self.queue.len();
            self.queue.clear();
            self.log.push(Entry::Notice(format!("Mensajes en cola que ya no envío: {waiting}. Con ↑ los recuperas.")));
        }
        self.rendered.take();
        self.run_aside(engine, true, move |engine| Ok(Finished { output: engine.stop_everything(turn).map(|said| ("Parar todo".into(), said)), ..Finished::default() }));
    }
}
