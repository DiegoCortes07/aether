//! The side of the session: starts the worker, sends it requests and hears the user's signals.
use crate::worker::{message, send, Answer, Ask, Message, Request};
use crate::{Act, Desk, Fault, Frame, Hud, Look, Monitor, Outcome, Point, Signal, Window};
use std::any::Any;
use std::collections::HashMap;
use std::io::Write;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::Duration;

/// The hooks, the bar and the capture of a cold start.
const START: Duration = Duration::from_secs(8);
/// Longer than the longest act: starting a program, or 2,000 characters typed one by one.
const REPLY: Duration = Duration::from_secs(45);
const GOODBYE: Duration = Duration::from_millis(400);
const GONE: &str = "se cerró el proceso que controla el escritorio";

type Reply = (Result<Answer, String>, Vec<u8>);
type Waiting = Arc<Mutex<HashMap<u64, mpsc::SyncSender<Reply>>>>;

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> { of.lock().unwrap_or_else(|e| e.into_inner()) }

/// The real eyes and hands. Dropping it ends the worker and lets go of anything it held.
pub struct Worker {
    child: Mutex<Child>,
    input: Mutex<Option<ChildStdin>>,
    waiting: Waiting,
    next: AtomicU64,
    gone: Arc<AtomicBool>,
    /// Kills the worker when it is dropped, however this process ends.
    _job: Box<dyn Any + Send + Sync>,
}

impl Worker {
    /// `command` starts this program as the worker. `contain` puts the child in a job that dies with this process: until it
    /// has, the worker receives nothing. `signal` hears the user's hand and hotkeys, on a thread of its own.
    pub fn start(mut command: Command, contain: impl FnOnce(&Child) -> Option<Box<dyn Any + Send + Sync>>, signal: impl Fn(Signal) + Send + 'static) -> Result<Self, String> {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        let mut child = command.creation_flags(NO_WINDOW).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
            .spawn().map_err(|_| "no se pudo iniciar el control del escritorio".to_owned())?;
        let parts = contain(&child).zip(child.stdin.take()).zip(child.stdout.take());
        let Some(((job, input), mut output)) = parts else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("no se pudo aislar el control del escritorio".into());
        };
        let (waiting, gone) = (Waiting::default(), Arc::new(AtomicBool::new(false)));
        let (ready, started) = mpsc::sync_channel::<Result<(), String>>(1);
        let reader = {
            let (waiting, gone) = (waiting.clone(), gone.clone());
            move || {
                while let Some((message, picture)) = message(&mut output) {
                    match message {
                        Message::Ready => drop(ready.try_send(Ok(()))),
                        Message::Refused(why) => drop(ready.try_send(Err(why))),
                        Message::Reply { id, answer } => if let Some(to) = lock(&waiting).remove(&id) { let _ = to.try_send((answer, picture)); },
                        Message::Signal(heard) => signal(heard),
                    }
                }
                let ours = gone.swap(true, Ordering::SeqCst);
                lock(&waiting).clear();
                // Without the worker there are no hooks either: the user could no longer stop anything.
                if !ours { signal(Signal::Kill); }
            }
        };
        let worker = Self { child: Mutex::new(child), input: Mutex::new(Some(input)), waiting, next: AtomicU64::new(1), gone, _job: job };
        std::thread::Builder::new().name("desktop-events".into()).spawn(reader).map_err(|_| "no se pudo iniciar el control del escritorio".to_owned())?;
        // Only now: until it is contained the child must not do anything.
        worker.post(0, Ask::Hello(std::process::id())).map_err(|fault| fault.0)?;
        match started.recv_timeout(START) {
            Ok(Ok(())) => Ok(worker),
            Ok(Err(why)) => Err(why),
            Err(_) => Err("el control del escritorio no respondió al iniciarse".into()),
        }
    }

    fn post(&self, id: u64, ask: Ask) -> Result<(), Fault> {
        let json = serde_json::to_vec(&Request { id, ask }).map_err(|_| Fault(GONE.into()))?;
        let mut input = lock(&self.input);
        let pipe = input.as_mut().ok_or_else(|| Fault(GONE.into()))?;
        send(pipe, &json, None).map_err(|_| Fault(GONE.into()))
    }

    fn ask(&self, ask: Ask) -> Result<(Answer, Vec<u8>), Fault> {
        if self.gone.load(Ordering::SeqCst) { return Err(Fault(GONE.into())); }
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::sync_channel(1);
        lock(&self.waiting).insert(id, tx);
        // The reader may have ended between the check and the insert: then nobody would answer.
        if self.gone.load(Ordering::SeqCst) { lock(&self.waiting).remove(&id); return Err(Fault(GONE.into())); }
        if let Err(fault) = self.post(id, ask) { lock(&self.waiting).remove(&id); return Err(fault); }
        match rx.recv_timeout(REPLY) {
            Ok((Ok(answer), picture)) => Ok((answer, picture)),
            Ok((Err(why), _)) => Err(Fault(why)),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(Fault(GONE.into())),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // Stuck with keys perhaps held: it is not used again.
                self.end();
                Err(Fault("el control del escritorio dejó de responder; se cerró".into()))
            }
        }
    }

    /// A new task begins: the stop of the one before no longer counts.
    pub fn arm(&self) { let _ = self.post(0, Ask::Arm); }
    /// Ends the act under way, if there is one. What was already sent stays done.
    pub fn abandon(&self) { let _ = self.post(0, Ask::Abandon); }
    pub fn reviewing(&self, on: bool) { let _ = self.post(0, Ask::Reviewing(on)); }
    pub fn installed(&self, name: &str) -> bool { matches!(self.ask(Ask::Installed(name.into())), Ok((Answer::Yes(true), _))) }
    pub fn alive(&self) -> bool { !self.gone.load(Ordering::SeqCst) }

    /// Asks it to leave, then makes sure. Safe to call twice.
    pub fn end(&self) {
        self.gone.store(true, Ordering::SeqCst);
        let until = std::time::Instant::now() + GOODBYE;
        let mut closed = false;
        let mut child = lock(&self.child);
        while std::time::Instant::now() < until {
            // Closing the pipe is the goodbye: it lets go of the keys and leaves. Whoever has it now may be writing to a process
            // that no longer reads, and that write ends only with the process: it is not waited for.
            if !closed {
                if let Ok(mut input) = self.input.try_lock() { if let Some(mut input) = input.take() { let _ = input.flush(); } closed = true; }
            }
            if let Ok(Some(status)) = child.try_wait() {
                if !status.success() { crate::win::input::release_everything(); }
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = child.kill();
        let _ = child.wait();
        // Killed in the middle of an act: a Ctrl or a button may still be down.
        crate::win::input::release_everything();
    }
}

impl Drop for Worker {
    fn drop(&mut self) { self.end(); }
}

const ODD: &str = "el control del escritorio respondió otra cosa";

impl Desk for Worker {
    fn look(&self, ask: &Look) -> Result<Frame, Fault> {
        match self.ask(Ask::Look(*ask))? {
            (Answer::Frame { view, foreground, changed }, jpeg) => Ok(Frame { view, jpeg, foreground, changed }),
            _ => Err(Fault(ODD.into())),
        }
    }
    fn act(&self, act: &Act<Point>, layout: u64, approved: bool) -> Result<Outcome, Fault> {
        match self.ask(Ask::Act { act: act.clone(), layout, approved })? { (Answer::Outcome(outcome), _) => Ok(outcome), _ => Err(Fault(ODD.into())) }
    }
    fn wait_change(&self, ms: u32) -> Result<bool, Fault> {
        match self.ask(Ask::WaitChange(ms.min(10_000)))? { (Answer::Yes(changed), _) => Ok(changed), _ => Err(Fault(ODD.into())) }
    }
    fn windows(&self) -> Result<Vec<Window>, Fault> {
        match self.ask(Ask::Windows)? { (Answer::Windows(windows), _) => Ok(windows), _ => Err(Fault(ODD.into())) }
    }
    fn monitors(&self) -> Result<Vec<Monitor>, Fault> {
        match self.ask(Ask::Monitors)? { (Answer::Monitors(monitors), _) => Ok(monitors), _ => Err(Fault(ODD.into())) }
    }
    fn hud(&self, hud: &Hud) {
        // The keys that answer a question only mean that while it is on screen.
        self.reviewing(matches!(hud, Hud::Review(_)));
        let _ = self.post(0, Ask::Hud(hud.clone()));
    }
}
