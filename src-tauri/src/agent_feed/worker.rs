//! Low-priority background thread over the pure scheduling pass in [`super::schedule`].
//!
//! One thread per process, started once during app setup and joined through the existing
//! `NativeWorkers` shutdown path. The thread adds only a clock, sleeping and a coverage snapshot:
//! every pass is a plain `Scheduler::tick` call, so all feeding rules stay in testable pure code.
//!
//! Invariants: no Memory lock is held while sleeping or while a reader runs (each insert/cursor
//! write locks briefly inside `feed_once`), the stop flag is observed within one `idle_slice`, and
//! nothing here reports to the UI. Coverage is the only observable, and it is never inferred:
//! it is the scheduler's own per-stream verdict. No start-up work blocks on the first pass.
use super::pi::PiSource;
use super::schedule::{ReaderFactory, Scheduler, SessionLister, Source, StreamKey, TickOptions};
use super::{Coverage, NativeReader, PageReader, UNSUPPORTED_SOURCE};
use crate::native_transcript::NativeTranscriptStore;
use crate::persistence::agent_digest::AgentDigestPolicy;
use crate::persistence::Memory;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Timing knobs live here instead of in settings/UI on purpose: the feed is a derived, masked,
/// bounded store that is cleared with local memory, so it needs no user-facing switch.
/// The worker reports fixed texts only; it never echoes a reader, lister or store error string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkerConfig {
    /// Quiet period after process start so the feed never competes with the window opening.
    pub initial_delay: Duration,
    /// Wait between two scheduling passes.
    pub interval: Duration,
    /// Longest uninterrupted sleep: the stop flag is re-checked at least this often.
    pub idle_slice: Duration,
    /// Per-pass bounds (sessions looked at, pages per stream).
    pub options: TickOptions,
}
impl Default for WorkerConfig {
    fn default() -> Self {
        Self {
            initial_delay: Duration::from_secs(30),
            interval: Duration::from_secs(60),
            idle_slice: Duration::from_millis(500),
            options: TickOptions::default(),
        }
    }
}

/// The running feed. `coverage` holds the snapshot of the last completed pass, so a later
/// read-only status tool can describe what was seen without re-reading any source.
pub type CoverageSnapshot = Arc<Mutex<Vec<(StreamKey, Coverage)>>>;

pub struct FeedWorker {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    coverage: CoverageSnapshot,
}
impl FeedWorker {
    /// Shared last-known coverage only; does not expose or restart the reader/thread.
    pub fn coverage_snapshot(&self) -> CoverageSnapshot { self.coverage.clone() }

    /// Asks the thread to finish. Safe to call repeatedly and from any thread.
    pub fn stop(&self) { self.stop.store(true, Ordering::SeqCst); }

    /// Signals and waits. A second call, or a call after the thread already ended, finds no handle
    /// and returns immediately; a panicking thread is not re-panicked here.
    pub fn stop_and_join(&mut self) {
        self.stop();
        if let Some(handle) = self.handle.take() { let _ = handle.join(); }
    }

    /// Last published snapshot, or an empty list before the first pass completed. A poisoned lock
    /// yields an empty list instead of a panic: the worker must never panic the caller.
    pub fn coverage(&self) -> Vec<(StreamKey, Coverage)> {
        self.coverage.lock().map(|snapshot| snapshot.clone()).unwrap_or_default()
    }
}
impl Drop for FeedWorker {
    /// Never joins: blocking an owner that drops this on a UI thread would stall shutdown.
    /// The owner that wants determinism calls `stop_and_join`; otherwise the thread detaches and
    /// still exits within one `idle_slice` because the flag is set here.
    fn drop(&mut self) { self.stop(); }
}

/// The real path's sources: the sanctioned filtered store over its default roots, used both to
/// list retained sessions and to read them, plus the Pi and fixed-GET OpenCode retained readers.
/// Unsupported sources receive a reader that only refuses.
#[derive(Clone)]
pub struct NativeSources {
    store: Arc<NativeTranscriptStore>,
    claude: OwnedNativeReader,
    codex: OwnedNativeReader,
    agy: OwnedNativeReader,
    pi: PiSource,
    opencode: super::opencode::OpenCodeSource,
    unsupported: UnsupportedReader,
}
impl NativeSources {
    pub fn default_roots() -> Self {
        // The feed's own stores keep what they filtered and walked (`feed_scoped`); no other caller shares them.
        let pi = PiSource::new(Arc::new(crate::pi_transcript::TranscriptStore::default_roots().feed_scoped()));
        Self::with_all_stores(Arc::new(NativeTranscriptStore::default_roots().feed_scoped()), pi,
            super::opencode::OpenCodeSource::new(Arc::new(crate::opencode_transcript::OpenCodeTranscriptStore::default())))
    }
    /// Injectable form, so tests use temp roots instead of the user's home.
    pub fn with_stores(store: Arc<NativeTranscriptStore>, pi: PiSource) -> Self {
        // Preserve isolated callers: this constructor never invokes a real OpenCode CLI implicitly.
        Self::with_all_stores(store, pi, super::opencode::OpenCodeSource::new(Arc::new(
            crate::opencode_transcript::OpenCodeTranscriptStore::with_get(|_| Err("OpenCode store not supplied".into())))))
    }
    /// Injectable registration of all retained stores, without mutating process-global settings.
    pub fn with_all_stores(store: Arc<NativeTranscriptStore>, pi: PiSource,
        opencode: super::opencode::OpenCodeSource) -> Self {
        Self {
            claude: OwnedNativeReader { store: store.clone(), source: Source::Claude },
            codex: OwnedNativeReader { store: store.clone(), source: Source::Codex },
            agy: OwnedNativeReader { store: store.clone(), source: Source::Agy },
            store,
            pi,
            opencode,
            unsupported: UnsupportedReader,
        }
    }
    /// The reader's own source name; anything else is unsupported and never listed.
    fn name(source: Source) -> Option<&'static str> {
        match source { Source::Claude => Some("claude"), Source::Codex => Some("codex"), Source::Agy => Some("agy"), _ => None }
    }
}
impl SessionLister for NativeSources {
    fn list(&self, source: Source, cursor: Option<Value>, limit: usize) -> Result<Value, String> {
        if source == Source::Pi { return self.pi.list(source, cursor, limit); }
        if source == Source::OpenCode { return self.opencode.list(source, cursor, limit); }
        let name = Self::name(source).ok_or_else(|| super::UNSUPPORTED_SOURCE.to_owned())?;
        self.store.list(name, cursor, limit)
    }
}
impl ReaderFactory for NativeSources {
    fn reader(&self, source: Source) -> &dyn PageReader {
        // Every source is explicit: nothing can fall back to another harness's reader.
        match source {
            Source::Claude => &self.claude,
            Source::Codex => &self.codex,
            Source::Pi => &self.pi,
            Source::OpenCode => &self.opencode,
            Source::Agy => &self.agy,
            Source::Terminal | Source::Unknown => &self.unsupported,
        }
    }
}

/// The reader for a source the feed cannot read: always the fixed unsupported text, no store touched.
#[derive(Clone)]
struct UnsupportedReader;
impl PageReader for UnsupportedReader {
    fn read(&self, _session_id: &str, _actor_id: Option<&str>, _cursor: Option<Value>, _page_chars: usize) -> Result<Value, String> {
        Err(UNSUPPORTED_SOURCE.into())
    }
}

/// `NativeReader` borrows its store, and a factory must hand out a reader that outlives the call,
/// so the real path holds the store behind an `Arc` and reuses `NativeReader`'s line-realignment
/// adapter on each read (no second copy of that logic).
#[derive(Clone)]
struct OwnedNativeReader {
    store: Arc<NativeTranscriptStore>,
    source: Source,
}
impl PageReader for OwnedNativeReader {
    fn read(&self, session_id: &str, actor_id: Option<&str>, cursor: Option<Value>, page_chars: usize) -> Result<Value, String> {
        NativeReader { store: &self.store, source: self.source }.read(session_id, actor_id, cursor, page_chars)
    }
}

/// Starts the real feed over the default native roots and the app's own clock. The returned value
/// owns the thread: dropping it without `stop_and_join` detaches a thread that exits on its own.
pub fn spawn(memory: Arc<Memory>) -> FeedWorker {
    let sources = NativeSources::default_roots();
    spawn_with(
        memory, sources.clone(), sources,
        Arc::new(crate::collector::now_ms), WorkerConfig::default(),
    )
}

/// Injectable form: the tests supply fakes and a fixed clock, the real path supplies the native
/// sources and `now_ms`. `now_fn` keeps one clock source instead of a wall clock hidden in the loop.
pub fn spawn_with<L, R>(
    memory: Arc<Memory>, lister: L, readers: R,
    now_fn: Arc<dyn Fn() -> u64 + Send + Sync>, config: WorkerConfig,
) -> FeedWorker
where
    L: SessionLister + Send + 'static,
    R: ReaderFactory + Send + 'static,
{
    let stop = Arc::new(AtomicBool::new(false));
    let coverage = Arc::new(Mutex::new(Vec::new()));
    let thread_stop = stop.clone();
    let thread_coverage = coverage.clone();
    let handle = std::thread::spawn(move || {
        let mut scheduler = Scheduler::new();
        let policy = AgentDigestPolicy::default();
        // Between two fed streams the pass yields one idle slice; the flag is re-checked inside it.
        let pause = || { sleep_sliced(&thread_stop, config.idle_slice, config.idle_slice); };
        if !sleep_sliced(&thread_stop, config.initial_delay, config.idle_slice) { return; }
        loop {
            // A reader or lister that panics must not take the process down: the pass ends, the
            // snapshot is published as it stands, and the thread stops instead of spinning.
            let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                scheduler.tick(
                    &memory, &lister, &readers, now_fn(), policy, &config.options,
                    &thread_stop, &pause,
                )
            })).is_err();
            publish(&thread_coverage, &scheduler);
            if failed || thread_stop.load(Ordering::SeqCst) { return; }
            if !sleep_sliced(&thread_stop, config.interval, config.idle_slice) { return; }
        }
    });
    FeedWorker { stop, handle: Some(handle), coverage }
}

/// Replaces the snapshot with the scheduler's current verdict list. A poisoned lock is left alone
/// (the reader then keeps the last healthy snapshot) rather than panicking the worker.
fn publish(snapshot: &Mutex<Vec<(StreamKey, Coverage)>>, scheduler: &Scheduler) {
    if let Ok(mut guard) = snapshot.lock() { *guard = scheduler.coverage(); }
}

/// Sleeps up to `total` in `slice` steps, returning `false` as soon as `stop` is set and `true`
/// when the whole interval elapsed. A zero slice still checks the flag once per millisecond, so no
/// configuration can turn this into a busy loop. No lock of any kind is held while sleeping.
fn sleep_sliced(stop: &AtomicBool, total: Duration, slice: Duration) -> bool {
    let step = if slice.is_zero() { Duration::from_millis(1) } else { slice };
    // `Instant + Duration` panics on overflow; no pass should wait longer than a year anyway.
    let deadline = Instant::now() + total.min(Duration::from_secs(365 * 24 * 60 * 60));
    loop {
        if stop.load(Ordering::SeqCst) { return false; }
        let now = Instant::now();
        if now >= deadline { return true; }
        std::thread::sleep(step.min(deadline - now));
    }
}
