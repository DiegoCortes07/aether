//! The queue between the engine and the chat console: bounded, and it never blocks the engine thread.
//!
//! The engine sends from its own thread while the panel drains a few messages per tick, so a plain channel grows
//! without bound when the engine is faster. Past `CONSOLE_QUEUE_CAP` the oldest *progress* message is discarded and
//! counted; the panel reports the count (`Receiver::take_omitted`). Content and final messages are never discarded.

use super::{AetherEvent, ConsoleMessage};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::TryRecvError;
use std::sync::{Arc, Mutex, PoisonError};

/// Messages the queue holds before it starts discarding progress. Only progress counts against it: when every queued
/// message is content, the queue goes over the cap rather than lose one.
pub(crate) const CONSOLE_QUEUE_CAP: usize = 2_000;

/// Pure progress that a later event supersedes: engine step, state, sign, live tool and its parts. Everything else (answers,
/// `SayDelta` chunks, results, errors, questions, tasks, counters, diffs, checks) carries content and is kept.
fn is_progress(message: &ConsoleMessage) -> bool {
    if let ConsoleMessage::Activity { update, .. } = message { return update.duration.is_none(); }
    matches!(message, ConsoleMessage::EngineStep(_) | ConsoleMessage::Writing | ConsoleMessage::Heard(_) | ConsoleMessage::Stage { .. } | ConsoleMessage::JobLines { .. })
        || matches!(message, ConsoleMessage::Event(e) if matches!(e.event, AetherEvent::State { .. } | AetherEvent::ToolStart { .. }))
}

#[derive(Default)]
struct Queue {
    messages: VecDeque<ConsoleMessage>,
    omitted: usize,
}

struct Shared {
    queue: Mutex<Queue>,
    closed: AtomicBool,
}

/// The receiver was dropped.
#[derive(Debug)]
pub(crate) struct Closed;

#[derive(Clone)]
pub(crate) struct Sender(Arc<Shared>);
pub(crate) struct Receiver(Arc<Shared>);

pub(crate) fn channel() -> (Sender, Receiver) {
    let shared = Arc::new(Shared { queue: Mutex::new(Queue::default()), closed: AtomicBool::new(false) });
    (Sender(shared.clone()), Receiver(shared))
}

impl Sender {
    /// Queues `message` at the back; never blocks. A full queue first discards its oldest progress message.
    pub(crate) fn send(&self, message: ConsoleMessage) -> Result<(), Closed> {
        if self.0.closed.load(Ordering::Acquire) { return Err(Closed); }
        let mut queue = self.0.queue.lock().unwrap_or_else(PoisonError::into_inner);
        if queue.messages.len() >= CONSOLE_QUEUE_CAP && is_progress(&message) {
            if let Some(oldest) = queue.messages.iter().position(is_progress) {
                queue.messages.remove(oldest);
                queue.omitted += 1;
            }
        }
        queue.messages.push_back(message);
        Ok(())
    }
}

impl Receiver {
    pub(crate) fn try_recv(&self) -> Result<ConsoleMessage, TryRecvError> {
        self.0.queue.lock().unwrap_or_else(PoisonError::into_inner).messages.pop_front().ok_or(TryRecvError::Empty)
    }

    pub(crate) fn try_iter(&self) -> impl Iterator<Item = ConsoleMessage> + '_ {
        std::iter::from_fn(|| self.try_recv().ok())
    }

    /// The messages discarded since the last call, which resets the count.
    pub(crate) fn take_omitted(&self) -> usize {
        std::mem::take(&mut self.0.queue.lock().unwrap_or_else(PoisonError::into_inner).omitted)
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize { self.0.queue.lock().unwrap_or_else(PoisonError::into_inner).messages.len() }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.0.closed.store(true, Ordering::Release);
        self.0.queue.lock().unwrap_or_else(PoisonError::into_inner).messages.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aether::ConsoleEvent;

    fn event(event: AetherEvent) -> ConsoleMessage {
        ConsoleMessage::Event(ConsoleEvent { event, emitted_at: std::time::Instant::now(), argument: None, call: None, duration_ms: None })
    }
    fn tool(n: usize) -> ConsoleMessage { event(AetherEvent::ToolStart { tool: format!("t{n}"), summary: String::new() }) }
    fn say(text: &str) -> ConsoleMessage { event(AetherEvent::Say { text: text.into(), is_final: false }) }
    fn name(message: &ConsoleMessage) -> String {
        match message {
            ConsoleMessage::Event(ConsoleEvent { event: AetherEvent::ToolStart { tool, .. }, .. }) => tool.clone(),
            ConsoleMessage::Event(ConsoleEvent { event: AetherEvent::Say { text, .. }, .. }) => text.clone(),
            ConsoleMessage::Event(ConsoleEvent { event: AetherEvent::Tool { tool, .. }, .. }) => format!("result {tool}"),
            _ => "other".into(),
        }
    }

    #[test]
    fn flooding_progress_keeps_the_cap_the_newest_and_counts_the_rest() {
        let (tx, rx) = channel();
        for n in 0..CONSOLE_QUEUE_CAP + 50 { tx.send(tool(n)).unwrap(); }
        assert_eq!(rx.len(), CONSOLE_QUEUE_CAP);
        assert_eq!(rx.take_omitted(), 50);
        assert_eq!(rx.take_omitted(), 0);
        let names: Vec<String> = rx.try_iter().map(|m| name(&m)).collect();
        assert_eq!(names.first().unwrap(), "t50");
        assert_eq!(names.last().unwrap(), &format!("t{}", CONSOLE_QUEUE_CAP + 49));
    }

    #[test]
    fn content_and_final_events_are_delivered_in_order_among_a_flood() {
        let (tx, rx) = channel();
        let mut expected = Vec::new();
        for n in 0..CONSOLE_QUEUE_CAP * 2 {
            if n % 500 == 0 {
                let text = format!("say{n}");
                tx.send(say(&text)).unwrap();
                expected.push(text);
                tx.send(event(AetherEvent::Tool { tool: format!("r{n}"), ok: false, summary: "error".into() })).unwrap();
                expected.push(format!("result r{n}"));
            }
            tx.send(tool(n)).unwrap();
        }
        let kept: Vec<String> = rx.try_iter().map(|m| name(&m)).filter(|n| !n.starts_with('t')).collect();
        assert_eq!(kept, expected);
    }

    #[test]
    fn a_queue_full_of_content_goes_over_the_cap_instead_of_dropping() {
        let (tx, rx) = channel();
        for n in 0..CONSOLE_QUEUE_CAP + 10 { tx.send(say(&n.to_string())).unwrap(); }
        assert_eq!((rx.len(), rx.take_omitted()), (CONSOLE_QUEUE_CAP + 10, 0));
    }

    #[test]
    fn sending_to_a_dropped_receiver_fails() {
        let (tx, rx) = channel();
        drop(rx);
        assert!(tx.send(say("x")).is_err());
    }
}
