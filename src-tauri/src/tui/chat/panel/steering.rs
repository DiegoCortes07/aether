//! What the user types while a turn runs is offered to that turn, which reads it between two of its tool calls
//! (`aether/steering.rs`). Its line waits in the queue until then, and goes as a message of its own when the turn ends first.
use super::{Engine, Entry, Panel, Queued};
use crate::aether::protocol::{parse_answer, Answer};

/// A longer one is a request by itself: it waits for its turn, whole.
const MAX_CHARS: usize = 2_000;

impl Panel {
    /// Offers a line that is only words, and only after all the ones before it: they are read in the order they were
    /// typed. What answers a question, a command, a `!` line, one with images, a spoken one and one about what is on
    /// screen or under another row wait as they always did. So does one with something pasted or quoted in it: the turn
    /// takes what it reads here as typed.
    pub(super) fn offer(&self, engine: &dyn Engine, message: &Queued) -> Option<u64> {
        let turn = self.turn.as_ref()?;
        let text = message.text.as_str();
        let words = !message.voice && message.images.is_empty() && message.choice.is_none() && message.view.is_none() && message.written.is_none()
            && !text.starts_with(['/', '!']) && parse_answer(text) == Answer::Other && text.chars().count() <= MAX_CHARS;
        let free = !self.cancelling && !self.halting() && !self.question_waits() && self.form.is_none()
            && turn.session == message.session && self.queue.iter().all(|queued| queued.offered.is_some());
        (words && free).then(|| engine.steer(text)).flatten()
    }

    /// The turn read these lines: they leave the queue and are part of the conversation now.
    pub(super) fn was_read(&mut self, ids: &[u64]) -> bool {
        let (read, left): (Vec<_>, Vec<_>) = self.queue.drain(..).partition(|queued| queued.offered.is_some_and(|id| ids.contains(&id)));
        self.queue = left.into();
        if read.is_empty() { return false; }
        for queued in read {
            if let Some(origin) = queued.prompt_save { let _ = origin.set(false); }
            self.log.push(Entry::User(super::super::Sent::at(&queued.text, crate::collector::now_ms())));
        }
        self.log.push(Entry::Notice("Leído en este turno.".into()));
        self.rendered.take();
        true
    }

    /// The turn is over, or what waits is not sent: nothing stays offered. One that was read meanwhile says so.
    pub(super) fn withdraw_offers(&mut self) {
        let Some(engine) = self.engine.clone() else { return };
        let read: Vec<u64> = self.queue.iter().filter_map(|queued| queued.offered).filter(|id| !engine.unsteer(*id)).collect();
        self.was_read(&read);
        for queued in &mut self.queue { queued.offered = None; }
    }
}
