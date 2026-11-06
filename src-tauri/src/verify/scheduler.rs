//! Runs the verification jobs one at a time: the turns that stayed quiet (and the manual requests) become jobs, each job
//! goes through the pipeline, and its receipt is stored and announced. A session that resumes while its job runs aborts it.
// No production caller until the wiring unit; the tests exercise every item.
#![allow(dead_code)]
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::baseline::Baseline;
use super::config::Config;
use super::worker::{Done, Job, Previous};
use super::Verify;
use crate::model::{Agent, AgentEvent, Kind};
use crate::persistence::verify_receipts::ReceiptInput;

/// Jobs waiting at once; a burst beyond this is dropped.
pub const MAX_QUEUED: usize = 16;

/// How often the thread looks at `stopped` while it waits for the next tick.
const SLICE: Duration = Duration::from_millis(10);

/// What turns a job into a `Done`. Production builds the worker's `Env` and calls `run_job`.
pub trait Pipeline: Send + Sync {
    fn run(&self, job: &Job, before: Option<Baseline>, previous: Option<Previous>, stop: &AtomicBool) -> Done;
}

/// Where receipts live. Production: `Memory`.
pub trait Store: Send + Sync {
    /// The project's last receipt that can tell an unchanged tree (a passed or failed one, never an unavailable one).
    fn previous(&self, project: &str) -> Option<Previous>;
    fn insert(&self, receipt: &ReceiptInput, now_ms: u64) -> Result<i64, String>;
}

/// Told after a receipt was stored: its id and content.
pub type OnReceipt = Arc<dyn Fn(i64, &ReceiptInput) + Send + Sync>;

/// How a job ended, as the screen needs to tell it.
#[derive(Clone, Debug, PartialEq)]
pub enum Finish {
    /// A receipt was stored (its id) and announced.
    Receipt(i64),
    /// The pipeline found nothing to check.
    Skipped,
    /// A resumed session or `stop` discarded the job.
    Aborted,
    /// The pipeline, the store or the insert failed.
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Started,
    Finished(Finish),
}

/// One step in the life of a job: it started, or it ended.
#[derive(Clone, Debug, PartialEq)]
pub struct StateEvent {
    pub session_id: String,
    pub project: String,
    pub phase: Phase,
}

/// Told when a job starts and when it ends; never called with a scheduler lock held.
pub type OnState = Arc<dyn Fn(&StateEvent) + Send + Sync>;

/// A lock that survives a panic of whoever held it; the guarded values are left consistent.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) }

/// A job waiting for its turn; the command is read again when it runs.
struct Queued {
    session_id: String,
    agent: Agent,
    project: String,
    force: bool,
    /// The end of the verified turn; 0 for a manual run.
    turn_end_ts: u64,
}

/// The job inside the pipeline; `stop` is the flag the pipeline watches.
struct Running {
    session_id: String,
    project: String,
    stop: Arc<AtomicBool>,
    turn_end_ts: u64,
}

#[derive(Default)]
struct Inner {
    queue: VecDeque<Queued>,
    running: Option<Running>,
}

/// Releases the `stepping` flag when the step ends, even by a panic.
struct SteppingGuard<'a>(&'a AtomicBool);

impl Drop for SteppingGuard<'_> {
    fn drop(&mut self) { self.0.store(false, Ordering::SeqCst); }
}

pub struct Scheduler {
    verify: Arc<Verify>,
    config: Arc<Config>,
    pipeline: Arc<dyn Pipeline>,
    store: Arc<dyn Store>,
    on_receipt: OnReceipt,
    on_state: Mutex<Option<OnState>>,
    inner: Mutex<Inner>,
    stepping: AtomicBool,
    stopped: AtomicBool,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Scheduler {
    pub fn new(verify: Arc<Verify>, config: Arc<Config>, pipeline: Arc<dyn Pipeline>, store: Arc<dyn Store>, on_receipt: OnReceipt) -> Arc<Scheduler> {
        Arc::new(Scheduler {
            verify,
            config,
            pipeline,
            store,
            on_receipt,
            on_state: Mutex::new(None),
            inner: Mutex::new(Inner::default()),
            stepping: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            thread: Mutex::new(None),
        })
    }

    /// One job per session: a newer one replaces the older in place; a new session beyond `MAX_QUEUED` is dropped.
    fn enqueue(&self, job: Queued) {
        let mut inner = lock(&self.inner);
        if let Some(slot) = inner.queue.iter_mut().find(|q| q.session_id == job.session_id) {
            *slot = job;
        } else if inner.queue.len() < MAX_QUEUED {
            inner.queue.push_back(job);
        }
    }

    /// Queues what is due and runs the queue, one job at a time; returns how many jobs ran.
    pub fn step(&self, now_ms: u64) -> usize {
        if self.stopped.load(Ordering::SeqCst) {
            return 0;
        }
        if self.stepping.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return 0;
        }
        let _guard = SteppingGuard(&self.stepping);
        let mut ran = 0;
        loop {
            for fire in self.verify.due(now_ms) {
                if self.config.command_for(&fire.project).is_some() {
                    self.enqueue(Queued { session_id: fire.session_id, agent: fire.agent, project: fire.project, force: false, turn_end_ts: fire.turn_end_ts });
                }
            }
            if self.stopped.load(Ordering::SeqCst) {
                break;
            }
            // Popped and marked running in one critical section, so a resumed session never misses its job.
            let (job, stop) = {
                let mut inner = lock(&self.inner);
                let Some(job) = inner.queue.pop_front() else { break };
                let stop = Arc::new(AtomicBool::new(self.stopped.load(Ordering::SeqCst)));
                inner.running = Some(Running { session_id: job.session_id.clone(), project: job.project.clone(), stop: stop.clone(), turn_end_ts: job.turn_end_ts });
                (job, stop)
            };
            let Some(command) = self.config.command_for(&job.project) else {
                lock(&self.inner).running = None; // disabled meanwhile: dropped, not counted
                continue;
            };
            let (session_id, project) = (job.session_id.clone(), job.project.clone());
            self.emit(StateEvent { session_id: session_id.clone(), project: project.clone(), phase: Phase::Started });
            // Everything that calls out may panic: it costs this job, never the scheduler (and `running` is always cleared).
            let guarded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let previous = self.store.previous(&job.project);
                let before = self.verify.baseline(&job.session_id);
                let work = Job { session_id: job.session_id, agent: job.agent, project: job.project, command, force: job.force };
                self.pipeline.run(&work, before, previous, &stop)
            }));
            let done = guarded;
            lock(&self.inner).running = None;
            ran += 1;
            let finish = if stop.load(Ordering::SeqCst) {
                Finish::Aborted // by a resumed session or by `stop`: the receipt is discarded
            } else {
                match done {
                    Ok(Done::Receipt(receipt)) => {
                        let stored = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.store.insert(&receipt, now_ms)));
                        match stored {
                            Ok(Ok(id)) => {
                                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (self.on_receipt)(id, &receipt)));
                                Finish::Receipt(id)
                            }
                            _ => Finish::Failed,
                        }
                    }
                    Ok(Done::Skipped(_)) => Finish::Skipped,
                    Err(_) => Finish::Failed,
                }
            };
            self.emit(StateEvent { session_id, project, phase: Phase::Finished(finish) });
        }
        ran
    }

    /// A root session that does anything but end a turn aborts its running job and drops its queued one.
    pub fn on_event(&self, e: &AgentEvent) {
        // The same events, and the same "after the turn end" rule, with which the trigger cancels a pending fire: the
        // trailing events of the very turn being verified (a message, a tool result, the session closing) resume nothing.
        let root = e.actor.is_none() && e.actor_id.is_none() && e.parent_session_id.is_none();
        let resumes = matches!(e.kind, Kind::Prompt | Kind::ToolStart | Kind::SubagentStart | Kind::PermissionRequest);
        if !resumes || !root {
            return;
        }
        let mut inner = lock(&self.inner);
        if let Some(running) = inner.running.as_ref().filter(|r| r.session_id == e.session_id && e.ts > r.turn_end_ts) {
            running.stop.store(true, Ordering::SeqCst);
        }
        inner.queue.retain(|q| !(q.session_id == e.session_id && e.ts > q.turn_end_ts));
    }

    /// A manual run. Only for a project the user enabled.
    pub fn request(&self, session_id: &str, agent: Agent, project: &str, force: bool) -> Result<(), String> {
        if self.config.command_for(project).is_none() {
            return Err("La verificación no está activada para este proyecto.".into());
        }
        self.enqueue(Queued { session_id: session_id.into(), agent, project: project.into(), force, turn_end_ts: 0 });
        Ok(())
    }

    /// Sets the callback told when a job starts and ends.
    pub fn set_on_state(&self, cb: OnState) { *lock(&self.on_state) = Some(cb); }

    /// Tells the callback; it is cloned out so no lock is held while it runs, and a panic in it costs nothing.
    fn emit(&self, ev: StateEvent) {
        let cb = lock(&self.on_state).clone();
        if let Some(cb) = cb {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cb(&ev)));
        }
    }

    /// The (session, project) being verified now.
    pub fn running_job(&self) -> Option<(String, String)> {
        lock(&self.inner).running.as_ref().map(|r| (r.session_id.clone(), r.project.clone()))
    }

    /// The session being verified now.
    pub fn running(&self) -> Option<String> { lock(&self.inner).running.as_ref().map(|r| r.session_id.clone()) }

    /// Spawns the one thread that calls `step` every `tick` until `stop`.
    pub fn start(self: &Arc<Self>, tick: Duration) {
        let mut slot = lock(&self.thread);
        if slot.is_some() || self.stopped.load(Ordering::SeqCst) {
            return;
        }
        let this = self.clone();
        *slot = Some(std::thread::spawn(move || {
            while !this.stopped.load(Ordering::SeqCst) {
                this.step(crate::collector::now_ms());
                let until = Instant::now() + tick;
                while !this.stopped.load(Ordering::SeqCst) {
                    let left = until.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    std::thread::sleep(left.min(SLICE));
                }
            }
        }));
    }

    /// Stops the thread and the running job and waits for it. Safe to call twice and without `start`.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        if let Some(running) = lock(&self.inner).running.as_ref() {
            running.stop.store(true, Ordering::SeqCst);
        }
        let handle = lock(&self.thread).take();
        if let Some(handle) = handle {
            if handle.thread().id() != std::thread::current().id() {
                let _ = handle.join();
            }
        }
    }
}
