//! Persistent provider cursors are only for the terminal's named, saved chats.
//! The bridge, confirmation policy, metering and cancellation remain per turn.
use super::{native_turn::NativeSession, Aether};
use crate::persistence::Memory;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::borrow::Cow;

pub(super) struct ChatBinding {
    pub lease: super::lease::Lease<()>,
    memory: Arc<Memory>,
    conversation: String,
    provider: String,
    slot: String,
    scope: i64,
    turn: i64,
    delta: Vec<(String, String)>,
    pub session: Arc<NativeSession>,
}

impl Aether {
    /// Scope the provider cursor more narrowly than the visible conversation:
    /// a different project, model, profile or policy must not inherit hidden context.
    pub(super) fn chat_binding(
        &self, provider: &str, model: &str, profile: Option<&str>, selected: Option<&str>,
        terminals: &[crate::terminal::protocol::SessionInfo],
    ) -> Option<ChatBinding> {
        if !matches!(provider, "openai" | "claude" | "agy" | "opencode") { return None; }
        let conversation = self.conversation_key()?;
        let memory = self.assistant.memory()?;
        if !scoped_memory(std::env::var_os("AETHER_NATIVE_CHAT_MEMORY").as_deref()) {
            self.thread.leases.invalidate();
            let _ = memory.drop_chat_sessions(&conversation);
            return None;
        }
        let key = Some(&conversation);
        // Private API turns and pins stay in RAM. Never let a CLI session serialize
        // them as part of its bootstrap prompt, even after the visible window moves.
        if !self.thread.turns(key).is_empty() || !self.thread.volatile_memory(key).is_empty() { return None; }
        let turn = (*self.current_turn_id.lock().unwrap())?;
        let project = selected.and_then(|row| self.console_project_folder(row, terminals));
        let destination = self.thread.destination(key).map(|d| d.worktree);
        // A cache key, not an authorization token. Do not store paths or prompt data.
        let mut fingerprint = DefaultHasher::new();
        // Chat eligibility already excludes volatile and attached inputs. Include
        // every effective permission, not just the edit bit. A changed contract
        // fails closed on the first resume without rewriting the stored schema.
        let permissions = memory.settings().effective();
        (permissions.enabled, permissions.investigate, permissions.proactive,
            permissions.auto_message, permissions.auto_spawn, permissions.auto_kill,
            permissions.auto_create, permissions.auto_verify, self.roots()).hash(&mut fingerprint);
        (profile, selected, project, destination, std::env::current_dir().ok()?,
            self.plan.load(std::sync::atomic::Ordering::SeqCst), self.turn_edits_frozen()).hash(&mut fingerprint);
        // A model switch keeps other compatible cursors. A changed authority
        // invalidates every parked variant, including a model we just left.
        let scope = fingerprint.finish() as i64;
        model.hash(&mut fingerprint);
        // A session saved while OpenCode spoke the JSON envelope holds envelope replies: it is never continued natively.
        if provider == "opencode" { "acp".hash(&mut fingerprint); }
        let slot = format!("{provider}:{:016x}", fingerprint.finish());
        let previous = memory.take_chat_session_delta(
            &conversation, &slot, scope, turn, crate::aether::MAX_HISTORY_TURNS,
        ).ok()?;
        let (resume, delta) = match previous {
            Some(cursor) if valid_for(provider, &cursor.session_id) =>
                (Some(cursor.session_id), cursor.delta),
            _ => (None, Vec::new()),
        };
        // Metering is per conversation as well as per binding. Do not change the
        // persisted scope above or include a conversation ID in measurements.
        let lease = self.thread.leases.checkout(
            super::lease::Key { chat: conversation.clone(), provider: slot.clone(), scope },
            resume.as_deref().filter(|_| delta.is_empty()), std::time::Instant::now(),
        )?;
        let mut session = NativeSession::new(resume);
        conversation.hash(&mut fingerprint);
        session.meter_scope = fingerprint.finish();
        Some(ChatBinding {
            lease,
            memory, conversation, provider: provider.to_owned(), slot, scope, turn, delta,
            session: Arc::new(session),
        })
    }
}

fn scoped_memory(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none_or(|v| v == "scoped")
}

fn valid_for(provider: &str, id: &str) -> bool {
    NativeSession::valid(id) && match provider {
        "claude" | "openai" => id.len() == 36 && uuid::Uuid::parse_str(id).is_ok(),
        "opencode" => id.starts_with("ses_"),
        "agy" => true,
        _ => false,
    }
}

impl ChatBinding {
    /// Build a caught-up handoff without replaying the session's existing transcript.
    /// A mismatch returns the original bounded handoff unchanged.
    pub(super) fn history_with_delta<'a>(&self, history: &'a [(String, String)]) -> Cow<'a, [(String, String)]> {
        if self.session.resume.is_none() || matches!(self.provider.as_str(), "agy" | "opencode") {
            return Cow::Borrowed(history);
        }
        Self::verified_history_delta(history, &self.delta)
    }

    fn verified_history_delta<'a>(history: &'a [(String, String)], delta: &[(String, String)]) -> Cow<'a, [(String, String)]> {
        let prefix = Self::memory_only(history).len();
        let conversation = &history[prefix..];
        if delta.is_empty() { return Cow::Borrowed(&history[..prefix]); }
        if conversation.len() < delta.len()
            || conversation[conversation.len() - delta.len()..] != delta[..]
        {
            return Cow::Borrowed(history);
        }
        let delta_start = history.len() - delta.len();
        if delta_start == prefix { return Cow::Borrowed(history); }
        let mut result = history[..prefix].to_vec();
        result.extend_from_slice(&history[delta_start..]);
        Cow::Owned(result)
    }

    pub(super) fn after_replay<'a>(&self, history: &'a [(String, String)]) -> Option<Cow<'a, [(String, String)]>> {
        (self.session.resume.is_some() && matches!(self.provider.as_str(), "agy" | "opencode")).then(|| Self::verified_history_delta(history, &self.delta))
    }

    fn memory_only(history: &[(String, String)]) -> &[(String, String)] {
        &history[..history.iter().take_while(|(role, _)| matches!(role.as_str(), "recall" | "memory")).count()]
    }

    pub(super) fn completed(&self) {
        if let Some(id) = self.session.observed().filter(|id| valid_for(&self.provider, id)) {
            // Caching is best effort; a failed save only costs the next turn its cursor.
            let _ = self.memory.save_chat_session(&self.conversation, &self.slot, self.scope, self.turn, &id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ChatBinding;

    #[test]
    fn native_session_memory_is_scoped_by_default_and_unknown_modes_fail_closed() {
        assert!(super::scoped_memory(None));
        assert!(super::scoped_memory(Some("scoped".as_ref())));
        assert!(!super::scoped_memory(Some("off".as_ref())));
        assert!(!super::scoped_memory(Some("global".as_ref())));
    }

    #[test]
    fn native_session_catch_up_keeps_facts_and_only_an_exact_ordered_delta_suffix() {
        let history = vec![
            ("recall".into(), "remember this".into()),
            ("memory".into(), "current safeguards".into()),
            ("user".into(), "already in A".into()),
            ("assistant".into(), "already answered".into()),
            ("user".into(), "message from B".into()),
            ("assistant".into(), "answer from B".into()),
        ];
        let delta = history[4..].to_vec();
        assert_eq!(&*ChatBinding::verified_history_delta(&history, &delta), &history[..2].iter().chain(history[4..].iter()).cloned().collect::<Vec<_>>());
        let mut reordered = delta.clone();
        reordered.swap(0, 1);
        assert_eq!(&*ChatBinding::verified_history_delta(&history, &reordered), &history,
            "a mismatch gets the full bounded handoff, never a partial or reordered suffix");
        assert_eq!(&*ChatBinding::verified_history_delta(&history, &[]), &history[..2],
            "recall and volatile safety facts survive an empty delta");
    }
}
