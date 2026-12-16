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

impl From<Duration> for IdleClock {
    fn from(limit: Duration) -> Self {
        Self { limit, last: Arc::new(Mutex::new(Instant::now())) }
    }
}

impl IdleClock {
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
#[derive(Default)]
pub(super) struct Draft {
    text: String,
    clipped: bool,
}

impl Draft {
    pub(super) fn append_interrupted(&mut self, visible: Draft) {
        self.push(&visible.text);
        self.clipped |= visible.clipped;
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
pub(super) enum Brake { Stop, Idle, Checkpoint, Disconnect }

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
            Brake::Disconnect => ("Se interrumpió la conexión antes de concluir.", "conexión interrumpida"),
        };
        let progress = !draft.is_empty() || !sources.is_empty() || !pending.is_empty();
        let mut head = self.stop_notice(sources, opening, limit);
        let mut tail = String::new();
        if progress {
            if !draft.is_empty() { head.push_str("\n\n### Avance parcial (sin confirmar)\n"); }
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
