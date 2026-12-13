//! Persistent provider cursors are only for the terminal's named, saved chats.
//! The bridge, confirmation policy, metering and cancellation remain per turn.
use super::{native_turn::NativeSession, Aether};
use crate::persistence::Memory;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

pub(super) struct ChatBinding {
    pub lease: super::lease::Lease<()>,
    memory: Arc<Memory>,
    conversation: String,
    provider: String,
    scope: i64,
    turn: i64,
    caught_up: bool,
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
        let key = Some(&conversation);
        // Direct-API turns and pins stay in RAM. Never let a CLI session serialize
        // them as part of its bootstrap prompt, even after the visible window moves.
        if !self.thread.turns(key).is_empty() || !self.thread.volatile_memory(key).is_empty() { return None; }
        let memory = self.assistant.memory()?;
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
        (model, profile, selected, project, destination, std::env::current_dir().ok()?,
            self.plan.load(std::sync::atomic::Ordering::SeqCst), self.turn_edits_frozen()).hash(&mut fingerprint);
        let scope = fingerprint.finish() as i64;
        let previous = memory.take_chat_session(&conversation, provider, scope, turn).ok()?;
        let (resume, caught_up) = match previous {
            Some((id, current)) if valid_for(provider, &id) => (Some(id), current),
            _ => (None, false),
        };
        // Metering is per conversation as well as per binding. Do not change the
        // persisted scope above or include a conversation ID in measurements.
        let lease = self.thread.leases.checkout(
            super::lease::Key { chat: conversation.clone(), provider: provider.to_owned(), scope },
            resume.as_deref().filter(|_| caught_up), std::time::Instant::now(),
        )?;
        let mut session = NativeSession::new(resume);
        conversation.hash(&mut fingerprint);
        session.meter_scope = fingerprint.finish();
        Some(ChatBinding {
            lease,
            memory, conversation, provider: provider.to_owned(), scope, turn, caught_up,
            session: Arc::new(session),
        })
    }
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
    /// Re-send only current facts and summary on consecutive turns. A new session
    /// or a gap (other engines, direct commands) needs the normal handoff as well.
    pub(super) fn history<'a>(&self, history: &'a [(String, String)]) -> &'a [(String, String)] {
        // ACP can reject session/load before the prompt; AGY may then use this
        // same request to start fresh, so keep the bounded handoff available.
        if !self.caught_up || matches!(self.provider.as_str(), "agy" | "opencode") { return history; }
        Self::memory_only(history)
    }

    pub(super) fn after_replay<'a>(&self, history: &'a [(String, String)]) -> Option<&'a [(String, String)]> {
        (self.caught_up && self.provider == "agy").then(|| Self::memory_only(history))
    }

    fn memory_only(history: &[(String, String)]) -> &[(String, String)] {
        &history[..history.iter().take_while(|(role, _)| matches!(role.as_str(), "recall" | "memory")).count()]
    }

    pub(super) fn completed(&self) {
        if let Some(id) = self.session.observed().filter(|id| valid_for(&self.provider, id)) {
            // Caching is best effort; a failed save only costs the next turn its cursor.
            let _ = self.memory.save_chat_session(&self.conversation, &self.provider, self.scope, self.turn, &id);
        }
    }
}
