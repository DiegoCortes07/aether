//! The provider, bridge and watchdog share the same inactivity window. Do not
//! renew it on a poll, a retry timer, stderr noise or an untrusted keep-alive.
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use super::TurnStopReason;

pub(crate) const IDLE_TIMEOUT: Duration = Duration::from_secs(90);
// Leave time for process teardown, sending the tool error and one model decision.
pub(crate) const TOOL_TIMEOUT: Duration = Duration::from_secs(75);
const REFUSAL_SILENCE_TIMEOUT: Duration = Duration::from_secs(30);

/// Only a visible reply can extend a refused launch's short correction window.
/// A tool already running may still succeed or ask for confirmation. Its result
/// must be known before the watchdog can close the turn.
#[derive(Default)]
pub(super) struct DispatchWait {
    since: Option<Instant>,
    in_tool: usize,
    pub(super) closed: Option<Brake>,
}

impl DispatchWait {
    pub(super) fn mission_result(&mut self, refused: bool, now: Instant) {
        if !refused {
            self.since = None;
        } else if self.since.is_some() {
            self.closed = Some(Brake::RepeatedRefusal);
        } else {
            self.since = Some(now);
        }
    }

    /// An immutable user-input refusal cannot be fixed by retrying the tool in this turn:
    /// clear any pending refusal-silence deadline without tripping `Brake::RepeatedRefusal`.
    pub(super) fn note_non_retryable(&mut self) {
        self.since = None;
    }

    pub(super) fn should_stop(&mut self, now: Instant) -> bool {
        if self.in_tool == 0 && self.closed.is_none() && self.since.is_some_and(|last| now.saturating_duration_since(last) >= REFUSAL_SILENCE_TIMEOUT) {
            self.closed = Some(Brake::RefusalSilence);
        }
        self.closed.is_some()
    }

    pub(super) fn allow_text(&mut self, text: &str, now: Instant) -> bool {
        if self.should_stop(now) { return false; }
        if self.since.is_some() && !text.trim().is_empty() { self.since = Some(now); }
        true
    }

    pub(super) fn begin_tool(&mut self, now: Instant) -> bool {
        if self.should_stop(now) { return false; }
        self.in_tool += 1;
        true
    }

    pub(super) fn end_tool(&mut self, now: Instant) -> bool {
        self.in_tool = self.in_tool.saturating_sub(1);
        self.should_stop(now)
    }
}

/// How long an acting call waits for the rest of its message: until nothing is heard of it for this long, and never
/// longer than the cap. Keep well above test pauses (150ms) while avoiding multi-second stalls on single actions.
const MESSAGE_QUIET: Duration = Duration::from_millis(800);
const MESSAGE_CAP: Duration = Duration::from_secs(15);
/// The same for the calls that still arrive once a question is on screen.
const SIBLING_QUIET: Duration = Duration::from_millis(700);
const SIBLING_CAP: Duration = Duration::from_secs(20);
const MESSAGE_POLL: Duration = Duration::from_millis(50);

/// The message the model is writing, as its provider reports it. Claude Code runs a call as soon as it is written, while
/// the model still writes the next ones: the question of the first call ended the turn and the rest of the message was
/// lost. A provider that reports nothing leaves this closed, and none of its calls ever waits.
#[derive(Debug, Default)]
pub(crate) struct MessageCalls {
    state: Mutex<MessageState>,
    changed: Condvar,
}

#[derive(Debug, Default)]
struct MessageState {
    /// Which message of the turn it is.
    serial: usize,
    open: bool,
    /// AETHER's calls in this message, and how many of them the bridge already got.
    written: usize,
    received: usize,
    heard: Option<Instant>,
}

impl MessageState {
    fn quiet_for(&self, limit: Duration) -> bool { self.heard.is_none_or(|at| at.elapsed() >= limit) }
}

impl MessageCalls {
    fn update(&self, change: impl FnOnce(&mut MessageState)) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        change(&mut state);
        state.heard = Some(Instant::now());
        self.changed.notify_all();
    }

    pub(crate) fn began(&self) { self.update(|s| *s = MessageState { serial: s.serial + 1, open: true, ..Default::default() }); }
    pub(crate) fn called(&self) { self.update(|s| s.written += 1); }
    pub(crate) fn heard(&self) { self.update(|_| {}); }
    pub(crate) fn ended(&self) { self.update(|s| s.open = false); }
    /// A provider that reads the whole message before it runs any of its calls.
    pub(crate) fn complete(&self, calls: usize) { self.update(|s| *s = MessageState { serial: s.serial + 1, written: calls, ..Default::default() }); }
    pub(crate) fn received(&self) { self.update(|s| s.received += 1); }
    /// Whether the provider says which calls each message holds.
    pub(crate) fn reported(&self) -> bool { self.current().is_some() }
    /// The message that the calls arriving now belong to, when the provider says so.
    pub(crate) fn current(&self) -> Option<usize> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        (state.written > 0).then_some(state.serial)
    }

    /// Whether the provider already declared more calls in the current message than the bridge has received.
    pub(crate) fn has_pending_siblings(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.received < state.written
    }

    /// Holds an acting call until the model ended its message, so the question it raises finds the other calls written
    /// before the user can answer it. `stopped` ends the wait at once.
    pub(crate) fn wait_end(&self, stopped: impl Fn() -> bool) {
        let started = Instant::now();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while state.open && !state.quiet_for(MESSAGE_QUIET) && started.elapsed() < MESSAGE_CAP && !stopped() {
            state = self.changed.wait_timeout(state, MESSAGE_POLL).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Whether calls of the message that asked can still arrive, `asked` being when its question was made.
    pub(crate) fn more_to_come(&self, asked: Instant) -> bool {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // Making the question can take seconds of its own (a mission checks its repository), which are nobody's silence.
        let last = state.heard.map_or(asked, |heard| heard.max(asked));
        (state.open || state.received < state.written) && last.elapsed() < SIBLING_QUIET && asked.elapsed() < SIBLING_CAP
    }
}

const STOP_RUNNING: u8 = 0;
const STOP_ASKED: u8 = 1;
const STOP_HARD: u8 = 2;

#[derive(Debug)]
struct ClockState {
    origin: Instant,
    limit: Duration,
    limit_ns: u64,
    /// Elapsed nanoseconds since `origin` of the latest renewal (monotonic, never decreases).
    last_ns: AtomicU64,
    /// `0` before the model's first sign; otherwise `elapsed_ns + 1` since `origin`.
    heard_ns_plus_one: AtomicU64,
    /// The provider ended its turn: nobody reads what a call of it still answers.
    over: AtomicBool,
    /// Latching stop state: `STOP_RUNNING` (0) -> `STOP_ASKED` (1) on clean `ToolOutcome::Ask`,
    /// or irreversibly -> `STOP_HARD` (2) on user Esc, idle timeout, console loss, or refusal brake.
    stop_mode: AtomicU8,
    /// Set by the CLI runner only after its turn-boundary cancel/interrupt drain completed cleanly,
    /// gating whether `native_turn` may persist the session cursor on `ToolOutcome::Ask`.
    asked_drained: AtomicBool,
}

#[derive(Clone, Debug)]
pub(crate) struct IdleClock {
    state: Arc<ClockState>,
    /// Travels with the clock: the provider that renews it is the one that knows where a message starts and ends.
    pub(crate) message: Arc<MessageCalls>,
}

// The legacy Provider trait is shared with non-chat calls. Bind the clock
// only across a synchronous envelope attempt. HTTP workers take a clone
// explicitly; independent requests keep their original fixed timeouts.
thread_local! {
    static ENVELOPE: std::cell::RefCell<Option<IdleClock>> = const { std::cell::RefCell::new(None) };
    /// The clock of the turn whose tool runs on this thread.
    static WORKING: std::cell::RefCell<Option<IdleClock>> = const { std::cell::RefCell::new(None) };
}

/// The tool of this thread waits for something that it started: to its turn that is work, not silence. False when that
/// turn is over, and nobody reads the answer any more.
pub(super) fn still_working() -> bool {
    WORKING.with_borrow(|clock| clock.as_ref().is_none_or(|clock| { clock.renew(); !clock.state.over.load(Ordering::SeqCst) }))
}

impl From<Duration> for IdleClock {
    fn from(limit: Duration) -> Self {
        let limit_ns = limit.as_nanos().min((u64::MAX - 1) as u128) as u64;
        Self {
            state: Arc::new(ClockState {
                origin: Instant::now(),
                limit,
                limit_ns,
                last_ns: AtomicU64::new(0),
                heard_ns_plus_one: AtomicU64::new(0),
                over: AtomicBool::new(false),
                stop_mode: AtomicU8::new(STOP_RUNNING),
                asked_drained: AtomicBool::new(false),
            }),
            message: Arc::default(),
        }
    }
}

impl IdleClock {
    pub(crate) fn in_envelope<T>(&self, run: impl FnOnce() -> T) -> T {
        struct Restore(Option<IdleClock>);
        impl Drop for Restore {
            fn drop(&mut self) { ENVELOPE.replace(self.0.take()); }
        }
        let _restore = Restore(ENVELOPE.replace(Some(self.clone())));
        run()
    }

    pub(crate) fn envelope() -> Option<Self> {
        ENVELOPE.with(|slot| slot.borrow().clone())
    }

    pub(crate) fn limit(&self) -> Duration { self.state.limit }

    fn now_ns(&self) -> u64 {
        Instant::now()
            .saturating_duration_since(self.state.origin)
            .as_nanos()
            .min((u64::MAX - 1) as u128) as u64
    }

    fn renew_at(&self, now: u64) {
        let mut cur = self.state.last_ns.load(Ordering::Acquire);
        loop {
            // A late event cannot revive an already expired turn.
            if now.saturating_sub(cur) >= self.state.limit_ns { return; }
            if now <= cur { return; }
            match self.state.last_ns.compare_exchange_weak(cur, now, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return,
                Err(observed) => cur = observed,
            }
        }
    }

    /// The model gave a sign of working on the turn.
    pub(crate) fn pulse(&self) {
        let now = self.now_ns();
        self.renew_at(now);
        self.state.heard_ns_plus_one.fetch_max(now.saturating_add(1), Ordering::AcqRel);
    }

    /// The last sign the model gave; `None` before the first one.
    pub(crate) fn heard(&self) -> Option<Instant> {
        let raw = self.state.heard_ns_plus_one.load(Ordering::Acquire);
        (raw != 0).then(|| self.state.origin + Duration::from_nanos(raw - 1))
    }

    /// The turn goes on, by a step of AETHER or of the program that carries it: it says nothing of the model.
    pub(crate) fn renew(&self) {
        self.renew_at(self.now_ns());
    }

    pub(crate) fn remaining(&self) -> Duration {
        let last_ns = self.state.last_ns.load(Ordering::Acquire);
        let elapsed_since_origin = Instant::now().saturating_duration_since(self.state.origin);
        let elapsed_since_last = elapsed_since_origin.saturating_sub(Duration::from_nanos(last_ns));
        self.state.limit.saturating_sub(elapsed_since_last)
    }

    pub(crate) fn expired(&self) -> bool { self.remaining().is_zero() }

    /// The provider ended its turn. Some leave a call of theirs halfway when they do.
    pub(crate) fn end(&self) { self.state.over.store(true, Ordering::SeqCst); }

    /// Marks that `cancel` is a clean stop for a user-facing `Ask` (confirmation card / launch picker).
    /// Uses `compare_exchange(STOP_RUNNING, STOP_ASKED)` so an irreversible `STOP_HARD` can never be overwritten.
    pub(crate) fn mark_asked_stop(&self) -> bool {
        self.state.stop_mode.compare_exchange(STOP_RUNNING, STOP_ASKED, Ordering::SeqCst, Ordering::SeqCst).is_ok()
    }

    /// Irreversibly latches a hard stop (user Esc, timeout, console loss, refusal brake, or loop stop),
    /// superseding any `STOP_ASKED` and preventing any racing `mark_asked_stop` from taking effect.
    pub(crate) fn mark_hard_stop(&self) {
        self.state.stop_mode.store(STOP_HARD, Ordering::SeqCst);
    }

    /// Whether `cancel` was raised cleanly for a user-facing `Ask` and has not been superseded by a hard stop.
    pub(crate) fn is_asked_stop(&self) -> bool {
        self.state.stop_mode.load(Ordering::SeqCst) == STOP_ASKED
    }

    /// Records that the CLI runner cleanly drained its interrupted turn boundary after `Ask`.
    pub(crate) fn mark_asked_drained(&self) {
        self.state.asked_drained.store(true, Ordering::SeqCst);
    }

    /// Whether the CLI runner confirmed a clean turn-boundary drain after `Ask`.
    pub(crate) fn is_asked_drained(&self) -> bool {
        self.state.asked_drained.load(Ordering::SeqCst)
    }

    #[cfg(test)]
    fn last(&self) -> Instant {
        self.state.origin + Duration::from_nanos(self.state.last_ns.load(Ordering::Acquire))
    }

    pub(super) fn begin_tool(&self) -> ToolActivity<'_> {
        self.renew();
        ToolActivity(self, WORKING.replace(Some(self.clone())))
    }
}

/// Early returns and failed tools are completed tool exchanges too. It keeps the clock that this thread had before.
pub(super) struct ToolActivity<'a>(&'a IdleClock, Option<IdleClock>);
impl Drop for ToolActivity<'_> {
    fn drop(&mut self) {
        WORKING.replace(self.1.take());
        self.0.renew();
    }
}

/// Only text from the provider's visible-text channel. In particular this is
/// not the raw envelope, a tool argument, a reasoning block or stderr.
#[derive(Clone, Default)]
pub(super) struct Draft {
    text: String,
    conclusion: String,
    clipped: bool,
    closed_for_question: bool,
}

impl Draft {
    /// Called under the draft lock. A question can only close the stream
    /// before this whole delta or after it has reached the chat.
    pub(super) fn stream(&mut self, text: &str, emit: impl FnOnce()) {
        if self.closed_for_question { return; }
        self.push(text);
        emit();
    }

    pub(super) fn append_interrupted(&mut self, visible: Draft) {
        self.push(&visible.text);
        self.clipped |= visible.clipped;
    }

    /// Keep the validated synthesis independently of the streaming buffer:
    /// even an already-streamed conclusion may be beyond the final render cut.
    pub(super) fn conclude(&mut self, summary: &str) {
        let summary = summary.trim();
        if summary.is_empty() { return; }
        if summary.contains(self.text.trim()) { self.text.clear(); }
        self.conclusion = super::response::sanitize_answer(&super::protocol::final_answer(summary));
    }

    pub(super) fn push(&mut self, text: &str) {
        let room = crate::assistant::Limits::default().output_bytes.saturating_sub(self.text.len());
        let end = text.floor_char_boundary(text.len().min(room));
        self.text.push_str(&text[..end]);
        self.clipped |= end < text.len();
    }

    pub(super) fn published(&mut self, text: &str) {
        if self.text.ends_with(text) { self.text.truncate(self.text.len() - text.len()); }
    }

    pub(super) fn is_empty(&self) -> bool { self.text.trim().is_empty() && self.conclusion.is_empty() }

    /// What the model wrote so far, as an answer would show it.
    pub(super) fn words(&self) -> String { super::response::sanitize_answer(&super::protocol::final_answer(&self.text)) }

    fn render(&self, room: usize) -> String {
        fn prefix(text: &str, room: usize) -> &str {
            &text[..text.floor_char_boundary(room.min(text.len()))]
        }

        let clean = super::response::sanitize_answer(&super::protocol::final_answer(&self.text));
        let conclusion = self.conclusion.as_str();
        let streamed = !conclusion.is_empty() && clean.contains(conclusion);
        let separator = if clean.is_empty() || conclusion.is_empty() || streamed { "" } else { "\n\n" };
        let added = if streamed { "" } else { conclusion };
        if !self.clipped && clean.len() + separator.len() + added.len() <= room {
            return format!("{clean}{separator}{added}");
        }

        // Prefer the synthesis. Put the omission marker where progress was
        // dropped, not after a complete answer. Don't splice streamed prose.
        const CUT: &str = "\n[Avance recortado]\n\n";
        if !conclusion.is_empty() && conclusion.len() + CUT.len() <= room {
            let before = clean.split_once(conclusion).map_or(clean.as_str(), |(before, _)| before);
            let progress = prefix(before, room - CUT.len() - conclusion.len()).trim_end();
            return format!("{progress}{CUT}{conclusion}");
        }
        let text = if conclusion.is_empty() { clean.as_str() } else { conclusion };
        let notice = "\n[Avance recortado: el final supera el límite de la respuesta.]";
        let notice = if room < notice.len() { prefix("\n[Avance recortado]", room) } else { notice };
        format!("{}{notice}", prefix(text, room - notice.len()))
    }
}

/// The same filter for a streamed preview and the validated speech of a tool call.
pub(crate) fn answer_before_question(text: &str) -> Option<String> {
    let text = super::response::sanitize_answer(&super::protocol::final_answer(text));
    super::backlog::is_substantive_pre_ask_answer(&text).then_some(text)
}

/// The dispatcher shows the picker/card *inside* the tool, before it returns
/// Ask. Only that call may close its visible answer; a refused or successful
/// tool must not turn an intermediate draft into a claim of completion.
pub(super) enum BeforeAsk {
    Stream(Arc<Mutex<Draft>>),
    Speech(String),
    Published(String),
}

thread_local! {
    static BEFORE_ASK: std::cell::Cell<Option<BeforeAsk>> = const { std::cell::Cell::new(None) };
}

impl BeforeAsk {
    /// As with the call hint, keep this on the synchronous dispatch thread.
    /// Restore the outer scope even if the tool unwinds.
    pub(super) fn during<T>(source: Option<Self>, dispatch: impl FnOnce() -> T) -> (T, Option<String>) {
        struct Restore(Option<BeforeAsk>);
        impl Drop for Restore {
            fn drop(&mut self) { BEFORE_ASK.set(self.0.take()); }
        }
        let _restore = Restore(BEFORE_ASK.replace(source));
        let result = dispatch();
        let published = match BEFORE_ASK.take() {
            Some(Self::Published(text)) => Some(text),
            _ => None,
        };
        (result, published)
    }

    pub(super) fn publish(aether: &super::Aether) {
        let text = match BEFORE_ASK.take() {
            Some(Self::Stream(draft)) => {
                let mut draft = draft.lock().unwrap_or_else(|e| e.into_inner());
                // Stop accepting deltas before releasing the lock. The final
                // Say itself may call out to a sink and must not hold it.
                draft.closed_for_question = true;
                draft.render(crate::assistant::Limits::default().output_bytes)
            }
            Some(Self::Speech(text)) => text,
            other => {
                BEFORE_ASK.set(other);
                return;
            }
        };
        if !super::backlog::is_substantive_pre_ask_answer(&text) { return; }
        aether.publish_turn_say(text.clone(), true, true);
        BEFORE_ASK.set(Some(Self::Published(text)));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Brake { Stop, Idle, Checkpoint, Loop, Disconnect, RefusalSilence, RepeatedRefusal }

impl Brake {
    /// Only user cancellation, inactivity timeout, or step-limit checkpoints may suggest resuming a file read.
    pub(super) fn allows_file_continuation(&self) -> bool {
        match self {
            Self::Stop | Self::Idle | Self::Checkpoint => true,
            Self::Loop | Self::Disconnect | Self::RefusalSilence | Self::RepeatedRefusal => false,
        }
    }
}

pub(super) const WARNING: &str = "[AETHER: No new evidence in three repetitions; change approach or synthesize what is verified.]";
pub(super) const REPEAT_FAILURE_WARNING: &str = "[AETHER: This tool failed twice for the same reason; do NOT retry with guessed syntax. Report the failure and ask or explain clearly.]";
pub(super) const CLOSE: &str = "[AETHER: No more tools. Give the user one summary of verified results, pending work and sources. Do not claim unfinished actions.]";

/// A call that returns new evidence breaks the cycle, even with identical
/// arguments. The ring contains only fingerprints, never content or secrets.
#[derive(Default)]
pub(super) struct Progress {
    recent: Vec<(u64, u64)>,
    warned: Option<u64>,
    pub(super) closing: Option<Brake>,
    /// What the calls brought, and how many were made since the last one that brought something new.
    found: std::collections::HashSet<(u64, u64)>,
    stale: usize,
    /// Consecutive failures/refusals of the same mutating/action tool `(tool_name, failure_bucket, count)`,
    /// catching retry loops where the model tweaks command arguments slightly on every attempt.
    consecutive_failure: Option<(String, &'static str, usize)>,
}

fn fingerprint(value: impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn action(name: &str, args: &serde_json::Value) -> u64 {
    fingerprint((name, args.to_string()))
}

pub(super) fn outcome_fingerprint(text: &str, failed: bool) -> u64 {
    // Refusal diagnostics, elapsed times and retry counters can vary even when the same command keeps failing.
    if failed || text.starts_with("refused: ") || text.starts_with("not run:") { 0 } else { fingerprint(text) }
}

/// How many calls a cycle is looked for in, and how many without anything new leave a turn without fresh evidence.
const WINDOW: usize = 12;

impl Progress {
    /// Whether the last calls still brought something.
    pub(super) fn fresh(&self) -> bool { !self.found.is_empty() && self.stale < WINDOW }

    /// Warn first. Only trying to start the same cycle again suppresses
    /// dispatch; a different approach is allowed and gets a fresh window.
    pub(super) fn allow(&mut self, next: u64) -> bool {
        if let Some(expected) = self.warned.take() {
            if next == expected { self.closing = Some(Brake::Loop); }
            self.recent.clear();
        }
        self.closing.is_none()
    }

    pub(super) fn observe(&mut self, action: u64, text: &str, failed: bool) -> bool {
        self.observe_fingerprint(action, outcome_fingerprint(text, failed))
    }

    pub(super) fn observe_fingerprint(&mut self, action: u64, outcome: u64) -> bool {
        self.warned = None;
        self.stale = if outcome != 0 && self.found.insert((action, outcome)) { 0 } else { self.stale + 1 };
        if self.recent.len() == WINDOW { self.recent.remove(0); }
        self.recent.push((action, outcome));
        let n = self.recent.len();
        for period in 1..=n / 3 {
            if self.recent[n - 3 * period..n - period] == self.recent[n - 2 * period..] {
                self.warned = Some(self.recent[n - period].0);
                return true;
            }
        }
        false
    }

    /// Coarse classification of a failure or local refusal so retries with tweaked arguments
    /// (e.g. `run_operation` syntax/flag guesses) still group into the same failure bucket.
    pub(super) fn failure_bucket(text: &str) -> &'static str {
        let trimmed = text.trim_start();
        if let Some(rest) = trimmed.strip_prefix("refused: ") {
            if rest.starts_with("[arguments]") { return "arguments"; }
            if rest.starts_with("[permission]") { return "permission"; }
            if rest.starts_with("[access]") { return "access"; }
            if rest.starts_with("[state]") { return "state"; }
            if rest.starts_with("[safety]") { return "safety"; }
            return "refused";
        }
        if trimmed.starts_with(r#"{"state":"refused""#) { return "refused"; }
        "failed"
    }

    /// Tracks consecutive failures/refusals of a mutating/command tool even across changed arguments.
    /// Returns:
    /// - `None` on success (clears streak) or first failure,
    /// - `Some(false)` on the 2nd consecutive failure in the same `(tool, bucket)` (injects warning),
    /// - `Some(true)` on the 3rd consecutive failure of the same tool (trips `Brake::Loop`).
    pub(super) fn observe_action_failure(&mut self, tool: &str, text: &str, is_failure: bool) -> Option<bool> {
        if !is_failure {
            self.consecutive_failure = None;
            return None;
        }
        let bucket = Self::failure_bucket(text);
        match self.consecutive_failure.as_mut() {
            Some((prev_tool, prev_bucket, count)) if prev_tool == tool => {
                *count += 1;
                let same_bucket = *prev_bucket == bucket;
                *prev_bucket = bucket;
                if *count >= 3 {
                    self.closing = Some(Brake::Loop);
                    return Some(true);
                }
                same_bucket.then_some(false)
            }
            _ => {
                self.consecutive_failure = Some((tool.to_owned(), bucket, 1));
                None
            }
        }
    }
}

#[cfg(test)]
mod clock_tests {
    use super::*;

    #[test]
    fn each_message_that_calls_something_has_its_own_number() {
        let message = MessageCalls::default();
        assert_eq!(message.current(), None, "the provider says nothing");
        message.began();
        assert_eq!(message.current(), None, "nothing was called yet");
        message.called();
        message.ended();
        assert_eq!(message.current(), Some(1));
        message.began();
        message.called();
        assert_eq!(message.current(), Some(2));
        message.complete(2);
        assert_eq!((message.current(), message.reported()), (Some(3), true));
    }

    #[test]
    fn a_step_of_aether_renews_the_clock_and_only_the_model_gives_signs() {
        let idle = IdleClock::from(Duration::from_secs(90));
        let began = idle.last();
        std::thread::sleep(Duration::from_millis(20));
        idle.renew();
        assert!(idle.last() > began && idle.heard().is_none());
        drop(idle.begin_tool());
        assert!(idle.heard().is_none(), "what AETHER answered a call is no sign either");
        let before = Instant::now();
        idle.clone().pulse();
        assert!(idle.last() >= before && idle.heard().is_some_and(|at| at >= before), "one clock, whoever holds it");
    }

    #[test]
    fn a_tool_that_waits_for_what_it_started_renews_the_clock_of_its_own_turn() {
        let renewed = |clock: &IdleClock| {
            let before = clock.last();
            std::thread::sleep(Duration::from_millis(20));
            still_working();
            clock.last() > before
        };
        let (turn, inner) = (IdleClock::from(Duration::from_secs(90)), IdleClock::from(Duration::from_secs(90)));
        assert!(!renewed(&turn), "no tool runs on this thread");
        let tool = turn.begin_tool();
        assert!(renewed(&turn) && turn.heard().is_none(), "work of AETHER, no sign of the model");
        inner.end();
        assert!(still_working(), "another turn is over, not this one");
        let other = inner.begin_tool();
        assert!(renewed(&inner) && !renewed(&turn));
        assert!(!still_working(), "nobody reads what a tool of that turn answers");
        drop(other);
        assert!(renewed(&turn) && !renewed(&inner));
        std::thread::scope(|scope| { scope.spawn(|| assert!(!renewed(&turn), "nor does any other thread")); });
        drop(tool);
        assert!(!renewed(&turn) && still_working(), "what runs for no turn has who reads it");
    }

    #[test]
    fn idle_clock_cannot_be_revived_after_expiry_and_zero_limit_starts_expired() {
        let zero = IdleClock::from(Duration::ZERO);
        assert!(zero.expired());
        assert_eq!(zero.remaining(), Duration::ZERO);
        zero.renew();
        assert!(zero.expired());

        let short = IdleClock::from(Duration::from_millis(30));
        assert!(!short.expired());
        std::thread::sleep(Duration::from_millis(50));
        assert!(short.expired());
        let expired_last = short.last();
        short.renew();
        short.pulse();
        assert!(short.expired(), "a late renew or pulse must never revive an expired clock");
        assert_eq!(short.last(), expired_last);
    }

    #[test]
    fn idle_clock_stays_monotonic_under_concurrent_renew_and_pulse() {
        let idle = IdleClock::from(Duration::from_secs(30));
        std::thread::scope(|scope| {
            for _ in 0..4 {
                let clock = idle.clone();
                scope.spawn(move || {
                    let mut prev_last = clock.last();
                    let mut prev_heard = clock.heard();
                    for i in 0..200 {
                        if i % 2 == 0 { clock.pulse(); } else { clock.renew(); }
                        let cur_last = clock.last();
                        let cur_heard = clock.heard();
                        assert!(cur_last >= prev_last, "last timestamp regressed");
                        if let (Some(a), Some(b)) = (prev_heard, cur_heard) {
                            assert!(b >= a, "heard timestamp regressed");
                        }
                        prev_last = cur_last;
                        prev_heard = cur_heard;
                    }
                });
            }
        });
        assert!(!idle.expired());
        assert!(idle.heard().is_some());
    }

    #[test]
    fn idle_clock_asked_stop_flag_marks_and_clears_for_hard_cancel() {
        let idle = IdleClock::from(Duration::from_secs(30));
        assert!(!idle.is_asked_stop());
        assert!(!idle.is_asked_drained());
        assert!(idle.mark_asked_stop());
        assert!(idle.is_asked_stop());
        assert!(idle.clone().is_asked_stop(), "shared across clones");
        idle.mark_asked_drained();
        assert!(idle.is_asked_drained());
        idle.mark_hard_stop();
        assert!(!idle.is_asked_stop(), "hard stop supersedes asked_stop");
        assert!(!idle.mark_asked_stop(), "hard stop is irreversible against racing mark_asked_stop");
        assert!(!idle.is_asked_stop());
    }
}

#[cfg(test)]
mod refusal_tests {
    use super::*;

    #[test]
    fn native_mission_only_visible_progress_renews_the_refusal_deadline() {
        let start = Instant::now();
        let mut wait = DispatchWait::default();
        wait.mission_result(true, start);
        assert!(wait.allow_text("En revisión", start + Duration::from_secs(29)));
        assert!(wait.allow_text(" \n", start + Duration::from_secs(58)));
        assert!(wait.should_stop(start + Duration::from_secs(59)));
        assert!(matches!(wait.closed, Some(Brake::RefusalSilence)));
        assert!(!wait.allow_text("late", start + Duration::from_secs(60)));
        assert!(!wait.begin_tool(start + Duration::from_secs(60)));
    }

    #[test]
    fn native_mission_refusal_waits_for_an_in_flight_tool_and_accepts_a_real_correction() {
        let start = Instant::now();
        let later = start + REFUSAL_SILENCE_TIMEOUT * 2;
        for corrected in [false, true] {
            let mut wait = DispatchWait::default();
            wait.mission_result(true, start);
            assert!(wait.begin_tool(start));
            assert!(!wait.should_stop(later));
            if corrected { wait.mission_result(false, later); }
            assert_eq!(wait.end_tool(later), !corrected);
            if corrected {
                wait.mission_result(true, later);
                assert!(!wait.should_stop(later));
            }
        }
    }

    #[test]
    fn nested_concurrent_tools_keep_dispatch_wait_open_until_the_last_one_finishes() {
        let start = Instant::now();
        let later = start + REFUSAL_SILENCE_TIMEOUT * 2;
        let mut wait = DispatchWait::default();
        wait.mission_result(true, start);
        assert!(wait.begin_tool(start));
        assert!(wait.begin_tool(start));
        assert!(!wait.end_tool(later), "one tool is still in flight");
        assert!(!wait.should_stop(later));
        assert!(wait.end_tool(later), "last tool ended past refusal silence deadline");
        assert!(matches!(wait.closed, Some(Brake::RefusalSilence)));
    }

    #[test]
    fn brake_allows_file_continuation_only_for_interruption_and_limits() {
        assert!(Brake::Stop.allows_file_continuation());
        assert!(Brake::Idle.allows_file_continuation());
        assert!(Brake::Checkpoint.allows_file_continuation());
        assert!(!Brake::Loop.allows_file_continuation());
        assert!(!Brake::Disconnect.allows_file_continuation());
        assert!(!Brake::RefusalSilence.allows_file_continuation());
        assert!(!Brake::RepeatedRefusal.allows_file_continuation());
    }

    #[test]
    fn dispatch_wait_note_non_retryable_clears_silence_without_tripping_repeated_refusal() {
        let start = Instant::now();
        let later = start + REFUSAL_SILENCE_TIMEOUT * 2;

        // Repeated non-retryable refusals never trip RepeatedRefusal or RefusalSilence.
        let mut fresh = DispatchWait::default();
        fresh.note_non_retryable();
        fresh.note_non_retryable();
        assert_eq!(fresh.since, None);
        assert_eq!(fresh.closed, None);
        assert!(!fresh.should_stop(later));
        assert_eq!(fresh.closed, None);

        // A non-retryable refusal after a retryable one clears the silence timer without closing.
        let mut wait = DispatchWait::default();
        wait.mission_result(true, start);
        assert!(wait.since.is_some());
        wait.note_non_retryable();
        assert_eq!(wait.since, None);
        assert_eq!(wait.closed, None);
        assert!(!wait.should_stop(later));
        assert_eq!(wait.closed, None);

        // A subsequent retryable refusal starts a fresh single-refusal window rather than immediately closing.
        wait.mission_result(true, later);
        assert!(wait.since.is_some());
        assert_eq!(wait.closed, None);
    }

    #[test]
    fn progress_action_failure_warns_on_second_and_closes_loop_on_third_across_changed_args() {
        let mut progress = Progress::default();
        // 1st failure: no warning yet.
        assert_eq!(progress.observe_action_failure("run_operation", "refused: [arguments] bad flag", true), None);
        assert_eq!(progress.closing, None);
        // 2nd consecutive failure in same bucket (even with different args): warns.
        assert_eq!(progress.observe_action_failure("run_operation", "refused: [arguments] other flag", true), Some(false));
        assert_eq!(progress.closing, None);
        // A successful call resets the consecutive failure streak cleanly.
        assert_eq!(progress.observe_action_failure("run_operation", "terminó bien en 12ms", false), None);
        assert_eq!(progress.observe_action_failure("run_operation", "terminó con código 1 en 10ms", true), None);
        assert_eq!(progress.observe_action_failure("run_operation", "terminó con código 2 en 11ms", true), Some(false));
        // 3rd consecutive failure of the same tool trips Brake::Loop.
        assert_eq!(progress.observe_action_failure("run_operation", "terminó con código 127 en 9ms", true), Some(true));
        assert_eq!(progress.closing, Some(Brake::Loop));
    }
}

impl super::Aether {
    /// A local last step. No more provider calls or tools after Esc or a stall.
    /// Reserve space for the verified source ledger and outstanding plan even
    /// if a draft alone could fill the entire final-answer window.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn interrupt_turn(&self, reason: Brake, draft: &Draft, pending: &[String],
        sources: &super::response::Sources, omitted: bool, shortened: bool, save: bool,
    ) -> String {
        let (cause, opening, limit) = match reason {
            Brake::Stop => (TurnStopReason::Cancelled, "Me detuve.", "cancelado"),
            Brake::Idle => (TurnStopReason::Idle, "Me quedé sin tiempo antes de concluir.", "tiempo agotado por inactividad"),
            Brake::Checkpoint => (TurnStopReason::StepLimit, "Llegué al límite de pasos antes de concluir.", "límite de pasos"),
            Brake::Loop => (TurnStopReason::RepeatedCalls, "Me detuve porque las llamadas se repetían sin progreso.", "bucle"),
            Brake::Disconnect => (TurnStopReason::Disconnected, "Se interrumpió la conexión antes de concluir.", "conexión interrumpida"),
            Brake::RefusalSilence => (TurnStopReason::DispatchSilence, "El despacho fue rechazado y pasaron 30 segundos sin respuesta del motor.", "despacho sin respuesta"),
            Brake::RepeatedRefusal => (TurnStopReason::RepeatedRefusal, "El despacho fue rechazado dos veces. No volví a intentarlo.", "dos rechazos de despacho"),
        };
        self.report_turn_stop(cause);
        let progress = !draft.is_empty() || !sources.is_empty() || !pending.is_empty()
            || matches!(reason, Brake::Loop | Brake::Checkpoint | Brake::RefusalSilence | Brake::RepeatedRefusal);
        let mut head = self.stop_notice_for(sources, opening, limit, reason.allows_file_continuation());
        let mut tail = String::new();
        if progress {
            if !draft.is_empty() {
                head.push_str(if matches!(reason, Brake::Checkpoint | Brake::Loop) {
                    "\n\n### Avance\n"
                } else {
                    "\n\n### Avance parcial (sin confirmar)\n"
                });
            }
            tail.push_str("\n\n### Pendiente");
            if pending.is_empty() { tail.push_str("\n- Completar y verificar la respuesta."); }
            for label in pending { tail.push_str(&format!("\n- {}", super::clean(label, 240))); }
            if reason == Brake::Checkpoint { tail.push_str("\n\n¿Quieres que continúe?"); }
            tail.push_str(&sources.finish("", omitted, shortened));
        }
        let room = crate::assistant::Limits::default().output_bytes.saturating_sub(head.len() + tail.len());
        let text = super::protocol::final_answer(&format!("{head}{}{tail}", draft.render(room)));
        self.clear_offered_options();
        self.publish_tasks(Vec::new());
        self.state("hablando");
        self.publish_turn_say(text.clone(), true, save);
        if progress { self.thread.portable.preserve_progress(); }
        text
    }
}
