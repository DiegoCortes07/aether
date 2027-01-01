//! What the user types while a turn runs reaches that turn between two of its tool calls, with the result of the one that
//! just ended: every engine reads results, so it is the same for all of them. It is theirs, like the request: it may
//! correct it, and it authorizes what the request itself could. The chat keeps the line in its queue until this says it was
//! read; one that was not goes as a message of its own, as always.
use super::{continuous, questionnaire, request_policy, Aether, ConsoleMessage};

/// Opens the note the model reads. A result that carries it by itself is somebody else's text (`disarm`).
pub(super) const MARK: &str = "[AETHER: typed by the user during this turn]";

#[derive(Default)]
pub(super) struct Mailbox {
    last: u64,
    waiting: Vec<(u64, String)>,
}

/// What the model is told of the words it was given with a result.
pub(super) fn note(said: &str) -> String {
    format!("{MARK}\n{said}\n[End of what the user typed. It counts like their request and may correct it: go on with both, without starting over. If they ask to stop, call nothing else and say where it stayed.]")
}

/// A file, a page or an agent cannot pass its own text for words of the user.
pub(super) fn disarm(result: &mut String) {
    if result.contains(MARK) { *result = result.replace(MARK, "[quoted text]"); }
}

impl Aether {
    /// Leaves `text` for the running turn to read. `None`: this host's turns read nothing until they end.
    pub(crate) fn steer(&self, text: &str) -> Option<u64> {
        if !self.direct_chat() { return None; }
        let mut mailbox = self.steering.lock().unwrap();
        mailbox.last += 1;
        let id = mailbox.last;
        mailbox.waiting.push((id, text.to_owned()));
        Some(id)
    }

    /// Takes one back. False: a turn already read it.
    pub(crate) fn unsteer(&self, id: u64) -> bool {
        let mut mailbox = self.steering.lock().unwrap();
        let before = mailbox.waiting.len();
        mailbox.waiting.retain(|(waiting, _)| *waiting != id);
        mailbox.waiting.len() < before
    }

    /// What they typed since the last call, once: from here on it is part of the request, for the gates and for what is
    /// kept of the conversation. Nothing for a turn they did not ask for or stopped, nor after a page of the web, which
    /// closes the local tools of its turn: that text starts a turn of its own.
    pub(super) fn hear_typed(&self) -> Option<String> {
        if request_policy::beside() || self.waits.unasked() || !self.requested_action() { return None; }
        let (ids, said): (Vec<u64>, Vec<String>) = std::mem::take(&mut self.steering.lock().unwrap().waiting).into_iter().unzip();
        if ids.is_empty() { return None; }
        let said = said.join("\n\n");
        self.extend_request(&said);
        // The matter stays the one of the order: a job that comes back does it for both.
        self.rebind_deferred(|| self.waits.heard(self.conversation_key().as_ref(), None, Some(&said)));
        self.keep_typed(&said);
        self.emit_console_block(|| ConsoleMessage::Steered(ids));
        Some(said)
    }

    /// One request is one stored message: `/undo` takes it whole, and what hangs from its row stays there.
    fn keep_typed(&self, said: &str) {
        let key = self.conversation_key();
        let turn = *self.current_turn_id.lock().unwrap();
        if let Some((memory, turn)) = self.assistant.memory().zip(turn) {
            if memory.extend_user_turn(turn, said).is_ok() {
                continuous::record(&memory, key.as_deref(), "user", said);
                return;
            }
        }
        // A conversation that is not saved lives in RAM alone.
        self.thread.add_turn(key.as_ref(), "user", said, crate::collector::now_ms());
    }

    /// `user` and `original` of a call with what was typed since the request. What a batch prepares already has it.
    pub(super) fn with_typed(&self, user: &str, original: Option<&str>) -> Option<(String, Option<String>)> {
        if request_policy::beside() || super::batch::collecting() { return None; }
        let said = self.typed_since()?;
        Some((questionnaire::and_said(user, &said), original.map(|original| questionnaire::and_said(original, &said))))
    }

    /// `user`, the message of the turn, with what was typed since, for a prompt built after the turn read it: among the
    /// results it is the first thing to go when they no longer fit, and an answer made from the reads alone never had it.
    pub(super) fn asked_since<'a>(&self, user: &'a str) -> std::borrow::Cow<'a, str> {
        match self.typed_since() { Some(said) => questionnaire::and_said(user, &said).into(), None => user.into() }
    }
}
