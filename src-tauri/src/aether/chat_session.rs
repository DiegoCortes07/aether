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
    /// The exact claim is kept only so a caller that proves no provider dispatch occurred can put it back.
    claimed_cursor: Option<crate::persistence::ChatSessionCursor>,
    pub session: Arc<NativeSession>,
}

impl Aether {
    /// Scope the provider cursor more narrowly than the visible conversation:
    /// a different project, model, profile or policy must not inherit hidden context.
    pub(super) fn chat_binding(
        &self, provider: &str, model: &str, profile: Option<&str>,
    ) -> Option<ChatBinding> {
        if !matches!(provider, "openai" | "claude" | "agy" | "opencode") { return None; }
        let conversation = self.conversation_key()?;
        let memory = self.assistant.memory()?;
        if memory.purposes_excluded(&conversation) || !scoped_memory(std::env::var_os("AETHER_NATIVE_CHAT_MEMORY").as_deref()) {
            self.thread.leases.invalidate();
            let _ = memory.drop_chat_sessions(&conversation);
            return None;
        }
        let key = Some(&conversation);
        // Private API turns and pins stay in RAM. Never let a CLI session serialize
        // them as part of its bootstrap prompt, even after the visible window moves.
        if !self.thread.turns(key).is_empty() || !self.thread.volatile_memory(key).is_empty() { return None; }
        let turn = (*self.current_turn_id.lock().unwrap())?;
        let destination = self.thread.destination(key).map(|d| d.worktree);
        // A cache key, not an authorization token. Do not store paths or prompt data.
        let mut fingerprint = DefaultHasher::new();
        // Chat eligibility already excludes volatile and attached inputs. Include
        // every effective permission, not just the edit bit. A changed contract
        // fails closed on the first resume without rewriting the stored schema.
        let permissions = memory.settings().effective();
        // Panel focus is visualization, not provider authority. Scope comes from actual
        // permissions/roots, target workspace and cwd, never the currently selected card.
        (permissions.enabled, permissions.investigate, permissions.proactive,
            permissions.auto_message, permissions.auto_spawn, permissions.auto_kill,
            permissions.auto_create, permissions.auto_verify, self.roots()).hash(&mut fingerprint);
        (profile, destination, std::env::current_dir().ok()?,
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
        let claimed_cursor = previous.filter(|cursor| valid_for(provider, &cursor.session_id));
        let resume = claimed_cursor.as_ref().map(|cursor| cursor.session_id.clone());
        // Metering is per conversation as well as per binding. Do not change the
        // persisted scope above or include a conversation ID in measurements.
        let lease = self.thread.leases.checkout(
            super::lease::Key { chat: conversation.clone(), provider: slot.clone(), scope },
            claimed_cursor.as_ref().filter(|c| c.delta.is_empty()).map(|c| c.session_id.as_str()),
            std::time::Instant::now(),
        );
        let Some(lease) = lease else {
            // Claiming the cursor precedes lease acquisition. A miss proves no provider request
            // can have happened in this turn; restore only the exact still-current claim.
            if let Some(cursor) = &claimed_cursor {
                let _ = memory.restore_chat_session_cursor(&conversation, &slot, scope, turn, cursor);
            }
            return None;
        };
        let mut session = NativeSession::new(resume);
        conversation.hash(&mut fingerprint);
        session.meter_scope = fingerprint.finish();
        Some(ChatBinding {
            lease,
            memory, conversation, provider: provider.to_owned(), slot, scope, turn, claimed_cursor,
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

impl Drop for ChatBinding {
    // A failed local preflight (including a missing relay) never reached the provider.
    // After dispatch, only a clean completion can install a new boundary.
    fn drop(&mut self) {
        if std::thread::panicking() { return; }
        if let Some(cursor) = &self.claimed_cursor {
            let _ = self.memory.restore_chat_session_cursor(
                &self.conversation, &self.slot, self.scope, self.turn, cursor,
            );
        }
    }
}

impl ChatBinding {
    pub(super) fn dispatch(&mut self) {
        self.claimed_cursor = None;
    }

    fn delta(&self) -> &[(String, String)] {
        self.claimed_cursor.as_ref().map_or(&[], |c| c.delta.as_slice())
    }

    /// Build a caught-up handoff without replaying the session's existing transcript.
    /// A mismatch returns the original bounded handoff unchanged.
    pub(super) fn history_with_delta<'a>(&self, history: &'a [(String, String)]) -> Cow<'a, [(String, String)]> {
        if self.session.resume.is_none() || matches!(self.provider.as_str(), "agy" | "opencode") {
            return Cow::Borrowed(history);
        }
        Self::verified_history_delta(history, self.delta())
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
        (self.session.resume.is_some() && matches!(self.provider.as_str(), "agy" | "opencode")).then(|| Self::verified_history_delta(history, self.delta()))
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

    #[test]
    fn cross_provider_switches_keep_separate_cursors_and_catch_up_via_exact_delta() {
        use crate::aether::workspace::SystemRunner;
        use crate::aether::{Aether, AetherEvent};
        use crate::assistant::{Assistant, AssistantError, Limits, Provider, ProviderReply};
        use crate::monitor::Monitor;
        use crate::persistence::Memory;
        use crate::store::EventStore;
        use std::sync::{atomic::AtomicBool, Arc};
        use std::time::Duration;

        struct Stub;
        impl Provider for Stub {
            fn name(&self) -> &'static str { "claude" }
            fn model(&self) -> String { "claude-opus-4-6".into() }
            fn readiness(&self) -> Result<(), String> { Ok(()) }
            fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> { unreachable!() }
        }

        let memory = Arc::new(Memory::open_in_memory().unwrap());
        let assistant = Arc::new(Assistant::new(Arc::new(EventStore::new(8)), Arc::new(Stub), None, Limits::default()));
        assistant.set_memory(memory.clone());
        let aether = Aether::with(
            assistant,
            Arc::new(Monitor::new(Arc::new(|_| {}))),
            Arc::new(|_: &AetherEvent| {}),
            Arc::new(SystemRunner),
            Duration::from_secs(1),
        );
        aether.bind_conversation("tui");

        let claude_id = uuid::Uuid::new_v4().to_string();
        let codex_id = uuid::Uuid::new_v4().to_string();
        let agy_id = "agy-session-42".to_owned();
        let opencode_id = "ses_opencode_99".to_owned();

        // Turn 1 on Claude: obtain binding, dispatch, observe session id, save reply, complete.
        let t1 = memory.insert_chat_turn("tui", "user", "Objetivo VM en GCP", 10).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t1);
        let mut b_claude = aether.chat_binding("claude", "claude-opus-4-6", None).unwrap();
        let shared_scope = b_claude.scope;
        assert!(b_claude.session.resume.is_none());
        b_claude.dispatch();
        b_claude.session.observe(&claude_id);
        memory.insert_chat_turn("tui", "aether", "Claude anotó la VM.", 11).unwrap();
        b_claude.completed();
        drop(b_claude);

        // Turn 2 on Codex (openai): distinct slot, same scope, does NOT erase Claude's parked cursor.
        let t2 = memory.insert_chat_turn("tui", "user", "Switch a Codex", 20).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t2);
        let mut b_codex = aether.chat_binding("openai", "gpt-5.4", None).unwrap();
        assert_eq!(b_codex.scope, shared_scope);
        assert!(b_codex.session.resume.is_none());
        b_codex.dispatch();
        b_codex.session.observe(&codex_id);
        memory.insert_chat_turn("tui", "aether", "Codex respondió.", 21).unwrap();
        b_codex.completed();
        drop(b_codex);

        // Turn 3 on AGY and Turn 4 on OpenCode: each keeps its own cursor under the same scope.
        let t3 = memory.insert_chat_turn("tui", "user", "Switch a AGY", 30).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t3);
        let mut b_agy = aether.chat_binding("agy", "gemini-3-pro", None).unwrap();
        assert_eq!(b_agy.scope, shared_scope);
        b_agy.dispatch();
        b_agy.session.observe(&agy_id);
        memory.insert_chat_turn("tui", "aether", "AGY respondió.", 31).unwrap();
        b_agy.completed();
        drop(b_agy);

        let t4 = memory.insert_chat_turn("tui", "user", "Switch a OpenCode", 40).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t4);
        let mut b_oc = aether.chat_binding("opencode", "kimi-k2.5", None).unwrap();
        assert_eq!(b_oc.scope, shared_scope);
        b_oc.dispatch();
        b_oc.session.observe(&opencode_id);
        memory.insert_chat_turn("tui", "aether", "OpenCode respondió.", 41).unwrap();
        b_oc.completed();
        drop(b_oc);

        // Turn 5 back on Claude: resumes Claude's original cursor AND receives the exact 6-row delta from Codex/AGY/OpenCode!
        let t5 = memory.insert_chat_turn("tui", "user", "De vuelta a Claude", 50).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t5);
        let b_back = aether.chat_binding("claude", "claude-opus-4-6", None).unwrap();
        assert_eq!(b_back.scope, shared_scope);
        assert_eq!(b_back.session.resume.as_deref(), Some(claude_id.as_str()));
        assert_eq!(b_back.delta().len(), 6, "Claude must receive all 3 intervening provider exchanges as ordered delta");
        assert_eq!(b_back.delta()[0], ("user".into(), "Switch a Codex".into()));
        assert_eq!(b_back.delta()[5], ("aether".into(), "OpenCode respondió.".into()));
        drop(b_back);
    }

}
