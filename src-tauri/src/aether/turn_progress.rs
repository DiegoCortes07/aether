//! The provider, bridge and watchdog share the same inactivity window. Do not
//! renew it on a poll, a retry timer, stderr noise or an untrusted keep-alive.
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(crate) const IDLE_TIMEOUT: Duration = Duration::from_secs(90);
// Leave time for process teardown, sending the tool error and one model decision.
pub(super) const TOOL_TIMEOUT: Duration = Duration::from_secs(75);

#[derive(Clone, Debug)]
pub(crate) struct IdleClock {
    limit: Duration,
    last: Arc<Mutex<Instant>>,
}

// The legacy Provider trait is shared with non-chat calls. Bind the clock
// only across a synchronous envelope attempt. HTTP workers take a clone
// explicitly; independent requests keep their original fixed timeouts.
thread_local! {
    static ENVELOPE: std::cell::RefCell<Option<IdleClock>> = const { std::cell::RefCell::new(None) };
}

impl From<Duration> for IdleClock {
    fn from(limit: Duration) -> Self {
        Self { limit, last: Arc::new(Mutex::new(Instant::now())) }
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

    pub(crate) fn limit(&self) -> Duration { self.limit }

    pub(crate) fn pulse(&self) {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        // A late event cannot revive an already expired turn.
        if last.elapsed() < self.limit { *last = Instant::now(); }
    }

    pub(crate) fn remaining(&self) -> Duration {
        self.limit.saturating_sub(self.last.lock().unwrap_or_else(|e| e.into_inner()).elapsed())
    }

    pub(crate) fn expired(&self) -> bool { self.remaining().is_zero() }

    pub(super) fn begin_tool(&self) -> ToolActivity<'_> {
        self.pulse();
        ToolActivity(self)
    }
}

/// Early returns and failed tools are completed tool exchanges too.
pub(super) struct ToolActivity<'a>(&'a IdleClock);
impl Drop for ToolActivity<'_> {
    fn drop(&mut self) { self.0.pulse(); }
}

/// Only text from the provider's visible-text channel. In particular this is
/// not the raw envelope, a tool argument, a reasoning block or stderr.
#[derive(Clone, Default)]
pub(super) struct Draft {
    text: String,
    clipped: bool,
}

impl Draft {
    pub(super) fn append_interrupted(&mut self, visible: Draft) {
        self.push(&visible.text);
        self.clipped |= visible.clipped;
    }

    /// The final provider frame may repeat the entire visible stream or carry
    /// its own synthesis. Do not duplicate streamed text on either path.
    pub(super) fn conclude(&mut self, summary: &str) {
        let summary = summary.trim();
        if summary.is_empty() || self.text.contains(summary) { return; }
        if summary.contains(self.text.trim()) { self.text.clear(); }
        if !self.is_empty() { self.push("\n\n"); }
        self.push(summary);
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

    pub(super) fn is_empty(&self) -> bool { self.text.trim().is_empty() }

    fn render(&self, room: usize) -> String {
        let clean = super::protocol::final_answer(&self.text);
        let clean = super::response::sanitize_answer(&clean);
        if !self.clipped && clean.len() <= room { return clean; }
        let notice = "\n[Avance recortado: el final supera el límite de la respuesta.]";
        let end = clean.floor_char_boundary(room.saturating_sub(notice.len()).min(clean.len()));
        format!("{}{notice}", &clean[..end])
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Brake { Stop, Idle, Checkpoint, Loop, Disconnect }

pub(super) const WARNING: &str = "[AETHER: No new evidence in three repetitions; change approach or synthesize what is verified.]";
pub(super) const CLOSE: &str = "[AETHER: No more tools. Give the user one summary of verified results, pending work and sources. Do not claim unfinished actions.]";

/// A call that returns new evidence breaks the cycle, even with identical
/// arguments. The ring contains only fingerprints, never content or secrets.
#[derive(Default)]
pub(super) struct Progress {
    recent: Vec<(u64, u64)>,
    warned: Option<u64>,
    pub(super) closing: Option<Brake>,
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

impl Progress {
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
        self.warned = None;
        // Refusal diagnostics, elapsed times and retry counters can vary even
        // when the same command keeps failing.
        let failure = failed || text.starts_with("refused: ") || text.starts_with("not run:");
        let outcome = if failure { 0 } else { fingerprint(text) };
        if self.recent.len() == 12 { self.recent.remove(0); }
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
}

impl super::Aether {
    /// A local last step. No more provider calls or tools after Esc or a stall.
    /// Reserve space for the verified source ledger and outstanding plan even
    /// if a draft alone could fill the entire final-answer window.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn interrupt_turn(&self, reason: Brake, draft: &Draft, pending: &[String],
        sources: &super::response::Sources, omitted: bool, shortened: bool, save: bool,
    ) -> String {
        let (opening, limit) = match reason {
            Brake::Stop => ("Me detuve.", "cancelado"),
            Brake::Idle => ("Me quedé sin tiempo antes de concluir.", "tiempo agotado por inactividad"),
            Brake::Checkpoint => ("Llegué al límite de pasos antes de concluir.", "límite de pasos"),
            Brake::Loop => ("Me detuve porque las llamadas se repetían sin progreso.", "bucle"),
            Brake::Disconnect => ("Se interrumpió la conexión antes de concluir.", "conexión interrumpida"),
        };
        let progress = !draft.is_empty() || !sources.is_empty() || !pending.is_empty()
            || matches!(reason, Brake::Loop | Brake::Checkpoint);
        let mut head = self.stop_notice(sources, opening, limit);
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
