//! Persistent provider cursors are only for the terminal's named, saved chats.
//! The bridge, confirmation policy, metering and cancellation remain per turn.
use super::{native_turn::NativeSession, Aether};
use crate::persistence::Memory;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, OnceLock};
use std::borrow::Cow;

pub(super) struct ChatBinding {
    pub lease: super::lease::Lease<()>,
    memory: Arc<Memory>,
    conversation: String,
    provider: String,
    slot: String,
    scope: i64,
    turn: i64,
    /// Where what the session has not seen ends (`take_chat_session_delta`).
    before: i64,
    /// The exact claim is kept only so a caller that proves no provider dispatch occurred can put it back.
    claimed_cursor: Option<crate::persistence::ChatSessionCursor>,
    pub session: Arc<NativeSession>,
}

impl Aether {
    /// Single source of truth for session-stable capability flags shared by native
    /// system rules (`native_branch`) and provider cursor scoping (`chat_binding`).
    pub(super) fn rule_capabilities(&self) -> super::native_tools::RuleCapabilities {
        let read_only = self.read_only_host();
        let (cloud, worktrees, missions_ext, hidden_mgmt) = self.domain_capabilities();
        super::native_tools::RuleCapabilities {
            read_only,
            engram: self.memory_client.lock().unwrap_or_else(|e| e.into_inner()).is_some(),
            web: !read_only
                && !crate::offline::enabled()
                && crate::web_research::settings::load().mode != crate::web_research::settings::Mode::Local,
            purposes: self.thread.portable.has_purpose_access(),
            ui: self.ui_bridge.is_active(),
            cloud,
            worktrees,
            missions_ext,
            hidden_mgmt,
        }
    }

    /// Scope the provider cursor more narrowly than the visible conversation:
    /// a different project, model, profile or policy must not inherit hidden context.
    pub(super) fn chat_binding(
        &self, provider: &str, model: &str, profile: Option<&str>,
    ) -> Option<ChatBinding> {
        self.chat_binding_for(provider, model, profile, self.rule_capabilities(), None, None, 0)
    }

    #[cfg(test)]
    fn chat_binding_with_caps(
        &self,
        provider: &str,
        model: &str,
        profile: Option<&str>,
        caps: super::native_tools::RuleCapabilities,
    ) -> Option<ChatBinding> {
        self.chat_binding_for(provider, model, profile, caps, None, None, 0)
    }

    /// Compute the deterministic `(conversation, memory, turn, before, scope, slot, meter_scope)`
    /// envelope for a chat binding, factoring in capability flags, optional canonical console folder
    /// + console rules hash, and any session-stable hoisted extra system content (such as AGY's
    /// stable inline tool schemas; callers must exclude per-turn volatile/domain-intent tools from
    /// `extra_system_hash` so cursors remain resumable across turns).
    fn binding_envelope(
        &self,
        provider: &str,
        model: &str,
        profile: Option<&str>,
        caps: super::native_tools::RuleCapabilities,
        console_folder: Option<&std::path::Path>,
        console_rules_hash: Option<u64>,
        extra_system_hash: u64,
    ) -> Option<(String, Arc<Memory>, i64, i64, i64, String, u64)> {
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
            caps.slot_tag(),
            self.turn_edits_frozen(),
            shared_rules_hash(),
            console_folder.map(|p| p.to_string_lossy().into_owned())).hash(&mut fingerprint);
        // A model switch keeps other compatible cursors. A changed authority or console
        // folder invalidates every parked variant, isolating console and plain turns strictly.
        let scope = fingerprint.finish() as i64;
        // Include a deterministic hash of the active engine's capability-gated rules (or console
        // rules) and any hoisted system schemas in the slot fingerprint so any rule/schema change
        // forces a fresh CLI thread instead of reusing a stale one, while keeping `scope` identical
        // across providers so parked cross-provider cursors survive switches.
        let rules_hash = console_rules_hash.unwrap_or_else(|| engine_rules_hash(provider, caps));
        let (slot, mut fingerprint) = slot_for(
            fingerprint,
            provider,
            model,
            rules_hash,
            console_folder.is_some(),
            extra_system_hash,
        );
        // A turn nobody wrote has no line of its own: the session is given all that was said since it last answered.
        let before = self.waits.boundary().unwrap_or(turn);
        conversation.hash(&mut fingerprint);
        let meter_scope = fingerprint.finish();
        Some((conversation, memory, turn, before, scope, slot, meter_scope))
    }

    pub(super) fn chat_binding_for(
        &self,
        provider: &str,
        model: &str,
        profile: Option<&str>,
        caps: super::native_tools::RuleCapabilities,
        console_folder: Option<&std::path::Path>,
        console_rules_hash: Option<u64>,
        extra_system_hash: u64,
    ) -> Option<ChatBinding> {
        let (conversation, memory, turn, before, scope, slot, meter_scope) = self.binding_envelope(
            provider, model, profile, caps, console_folder, console_rules_hash, extra_system_hash,
        )?;
        let previous = memory.take_chat_session_delta(
            &conversation, &slot, scope, turn, before, crate::aether::MAX_HISTORY_TURNS,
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
                let _ = memory.restore_chat_session_cursor(&conversation, &slot, scope, turn, before, cursor);
            }
            return None;
        };
        let mut session = NativeSession::new(resume);
        session.console_resumable = console_folder.is_some();
        session.meter_scope = meter_scope;
        Some(ChatBinding {
            lease,
            memory, conversation, provider: provider.to_owned(), slot, scope, turn, before, claimed_cursor,
            session: Arc::new(session),
        })
    }

    /// Re-binds an already-observed provider session cursor for a same-turn continuation
    /// (`Again::Steps`, `Again::Search`, `Again::Promise`, `Again::Stretch`) without consuming or deleting the
    /// persisted cursor row in SQLite.
    pub(super) fn chat_binding_continuation(
        &self,
        provider: &str,
        model: &str,
        profile: Option<&str>,
        caps: super::native_tools::RuleCapabilities,
        console_folder: Option<&std::path::Path>,
        console_rules_hash: Option<u64>,
        extra_system_hash: u64,
        resume_id: &str,
    ) -> Option<ChatBinding> {
        if !valid_for(provider, resume_id) { return None; }
        let (conversation, memory, turn, before, scope, slot, meter_scope) = self.binding_envelope(
            provider, model, profile, caps, console_folder, console_rules_hash, extra_system_hash,
        )?;
        let lease = self.thread.leases.checkout(
            super::lease::Key { chat: conversation.clone(), provider: slot.clone(), scope },
            Some(resume_id),
            std::time::Instant::now(),
        )?;
        let mut session = NativeSession::new(Some(resume_id.to_owned()));
        session.console_resumable = console_folder.is_some();
        session.meter_scope = meter_scope;
        Some(ChatBinding {
            lease,
            memory, conversation, provider: provider.to_owned(), slot, scope, turn, before, claimed_cursor: None,
            session: Arc::new(session),
        })
    }
}

/// Deterministic 64-bit FNV-1a hash so rule and schema fingerprints stay stable across builds.
pub(super) fn hash_text(text: &str) -> u64 {
    fnv1a_64(text.as_bytes())
}

/// Deterministic 64-bit FNV-1a hash so rule fingerprints stay stable across builds.
fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn shared_rules_hash() -> u64 {
    static HASH: OnceLock<u64> = OnceLock::new();
    *HASH.get_or_init(|| {
        let mut hash = fnv1a_64(crate::assistant::INFERENCE_MARKER.as_bytes());
        hash ^= u64::from(b'\n');
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        for &byte in super::RULES.as_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    })
}

fn engine_rules_hash(provider: &str, caps: super::native_tools::RuleCapabilities) -> u64 {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static CACHE: OnceLock<Mutex<HashMap<(usize, String), u64>>> = OnceLock::new();
    let engine_idx = match provider {
        "claude" => 0,
        "agy" => 1,
        "opencode" => 2,
        "openai" => 3,
        _ => 4,
    };
    let key = (engine_idx, caps.slot_tag());
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(&hash) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return hash;
    }
    let computed = fnv1a_64(super::native_tools::turn_rules_for_capabilities(provider, caps).as_bytes());
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(key, computed);
    computed
}

fn slot_for(
    mut fingerprint: DefaultHasher,
    provider: &str,
    model: &str,
    rules_hash: u64,
    console: bool,
    extra_system_hash: u64,
) -> (String, DefaultHasher) {
    model.hash(&mut fingerprint);
    rules_hash.hash(&mut fingerprint);
    if console { "console".hash(&mut fingerprint); }
    if extra_system_hash != 0 { extra_system_hash.hash(&mut fingerprint); }
    // A session saved while OpenCode spoke the JSON envelope holds envelope replies: it is never continued natively.
    if provider == "opencode" { "acp".hash(&mut fingerprint); }
    let slot = format!("{provider}:{:016x}", fingerprint.finish());
    (slot, fingerprint)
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
                &self.conversation, &self.slot, self.scope, self.turn, self.before, cursor,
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
        // A CLI in a user-granted directory may only persist a cursor when the binding
        // was explicitly scoped to that canonical console folder and console rules.
        if self.session.console.is_some() && !self.session.console_resumable { return; }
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

    #[test]
    fn rules_fingerprint_changes_invalidate_cached_provider_slot() {
        let base_rules = crate::aether::native_tools::turn_rules_str("openai");
        let h1 = super::fnv1a_64(base_rules.as_bytes());
        let h2 = super::fnv1a_64(base_rules.as_bytes());
        assert_eq!(h1, h2, "FNV-1a rule hash must be deterministic");
        assert_eq!(h1, super::engine_rules_hash("openai", crate::aether::native_tools::RuleCapabilities::all()));

        let mut modified = base_rules.to_owned();
        modified.push('!');
        let h_changed = super::fnv1a_64(modified.as_bytes());
        assert_ne!(h1, h_changed, "any rule edit must change the fingerprint");

        let mut base_fp = std::hash::DefaultHasher::new();
        std::hash::Hash::hash(&42u64, &mut base_fp);
        let (slot_a, _) = super::slot_for(base_fp.clone(), "openai", "gpt-5.4", h1, false, 0);
        let (slot_b, _) = super::slot_for(base_fp.clone(), "openai", "gpt-5.4", h1, false, 0);
        let (slot_changed, _) = super::slot_for(base_fp, "openai", "gpt-5.4", h_changed, false, 0);
        assert_eq!(slot_a, slot_b);
        assert_ne!(slot_a, slot_changed, "changed turn_rules_str must produce a distinct slot");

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
            fn name(&self) -> &'static str { "openai" }
            fn model(&self) -> String { "gpt-5.4".into() }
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

        let t1 = memory.insert_chat_turn("tui", "user", "hola", 10).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t1);
        let current = aether.chat_binding("openai", "gpt-5.4", None).unwrap();
        let scope = current.scope;
        let current_slot = current.slot.clone();
        drop(current);
        memory.insert_chat_turn("tui", "aether", "respuesta", 11).unwrap();

        let stale_slot = format!("openai:{:016x}", h_changed);
        assert_ne!(stale_slot, current_slot);
        let stale_id = uuid::Uuid::new_v4().to_string();
        assert!(memory.save_chat_session("tui", &stale_slot, scope, t1, &stale_id).unwrap());

        let t2 = memory.insert_chat_turn("tui", "user", "sigue", 20).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t2);
        let next = aether.chat_binding("openai", "gpt-5.4", None).unwrap();
        assert!(next.session.resume.is_none(), "stale rules slot must force a fresh CLI thread");
    }

    #[test]
    fn engine_rules_hash_tracks_capability_gated_rules_deterministically() {
        use crate::aether::native_tools::{turn_rules_for_capabilities, RuleCapabilities};

        for provider in ["claude", "openai", "agy", "opencode", "other"] {
            for bits in 0..32usize {
                let caps = RuleCapabilities {
                    read_only: (bits & 1) != 0,
                    engram: (bits & 2) != 0,
                    web: (bits & 4) != 0,
                    purposes: (bits & 8) != 0,
                    ui: (bits & 16) != 0,
                    ..RuleCapabilities::all()
                };
                let expected = super::fnv1a_64(turn_rules_for_capabilities(provider, caps).as_bytes());
                assert_eq!(super::engine_rules_hash(provider, caps), expected, "{provider} {caps:?}");
                assert_eq!(super::engine_rules_hash(provider, caps), expected, "{provider} {caps:?} memoized");
            }
        }

        let base = RuleCapabilities::all();
        for provider in ["openai", "agy"] {
            let base_hash = super::engine_rules_hash(provider, base);
            for (label, flipped) in [
                ("plan", RuleCapabilities { read_only: !base.read_only, ..base }),
                ("engram", RuleCapabilities { engram: !base.engram, ..base }),
                ("web", RuleCapabilities { web: !base.web, ..base }),
                ("purposes", RuleCapabilities { purposes: !base.purposes, ..base }),
                ("ui", RuleCapabilities { ui: !base.ui, ..base }),
            ] {
                assert_ne!(
                    super::engine_rules_hash(provider, flipped),
                    base_hash,
                    "flipping {label} must change engine_rules_hash for {provider}",
                );
            }
        }
    }

    #[test]
    fn rule_capabilities_keep_cursor_when_unchanged_and_invalidate_codex_and_agy_when_any_capability_flips() {
        use crate::aether::native_tools::RuleCapabilities;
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

        let base = RuleCapabilities::all();
        let cases = [
            ("openai", "gpt-5.4", uuid::Uuid::new_v4().to_string()),
            ("agy", "gemini-3-pro", "agy-session-caps-1".to_owned()),
        ];

        for (provider, model, session_id) in cases {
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

            let mut ts = 10u64;
            let t1 = memory.insert_chat_turn("tui", "user", "turn 1", ts).unwrap();
            ts += 1;
            *aether.current_turn_id.lock().unwrap() = Some(t1);
            let mut b1 = aether.chat_binding_with_caps(provider, model, None, base).unwrap();
            let base_scope = b1.scope;
            let base_slot = b1.slot.clone();
            assert!(b1.session.resume.is_none());
            b1.dispatch();
            b1.session.observe(&session_id);
            memory.insert_chat_turn("tui", "aether", "reply 1", ts).unwrap();
            ts += 1;
            b1.completed();
            drop(b1);

            // Same RuleCapabilities keeps exact same scope and slot and resumes cleanly.
            let t2 = memory.insert_chat_turn("tui", "user", "turn 2", ts).unwrap();
            ts += 1;
            *aether.current_turn_id.lock().unwrap() = Some(t2);
            let b2 = aether.chat_binding_with_caps(provider, model, None, base).unwrap();
            assert_eq!(b2.scope, base_scope, "{provider}: identical caps must keep scope");
            assert_eq!(b2.slot, base_slot, "{provider}: identical caps must keep slot");
            assert_eq!(b2.session.resume.as_deref(), Some(session_id.as_str()), "{provider}: identical caps must resume");
            drop(b2);
            memory.insert_chat_turn("tui", "aether", "reply 2", ts).unwrap();
            ts += 1;

            // Flipping each capability independently changes scope and slot and invalidates the stale cursor.
            for (label, flipped) in [
                ("plan", RuleCapabilities { read_only: !base.read_only, ..base }),
                ("engram", RuleCapabilities { engram: !base.engram, ..base }),
                ("web", RuleCapabilities { web: !base.web, ..base }),
                ("purposes", RuleCapabilities { purposes: !base.purposes, ..base }),
                ("ui", RuleCapabilities { ui: !base.ui, ..base }),
                ("cloud", RuleCapabilities { cloud: !base.cloud, ..base }),
                ("worktrees", RuleCapabilities { worktrees: !base.worktrees, ..base }),
                ("missions_ext", RuleCapabilities { missions_ext: !base.missions_ext, ..base }),
                ("hidden_mgmt", RuleCapabilities { hidden_mgmt: !base.hidden_mgmt, ..base }),
            ] {
                let t_seed = memory.insert_chat_turn("tui", "user", &format!("seed {label}"), ts).unwrap();
                ts += 1;
                *aether.current_turn_id.lock().unwrap() = Some(t_seed);
                let mut b_seed = aether.chat_binding_with_caps(provider, model, None, base).unwrap();
                assert_eq!(b_seed.scope, base_scope);
                assert_eq!(b_seed.slot, base_slot);
                b_seed.dispatch();
                b_seed.session.observe(&session_id);
                memory.insert_chat_turn("tui", "aether", &format!("seeded {label}"), ts).unwrap();
                ts += 1;
                b_seed.completed();
                drop(b_seed);

                let t_flip = memory.insert_chat_turn("tui", "user", &format!("flip {label}"), ts).unwrap();
                ts += 1;
                *aether.current_turn_id.lock().unwrap() = Some(t_flip);
                let b_flip = aether.chat_binding_with_caps(provider, model, None, flipped).unwrap();
                assert_ne!(b_flip.scope, base_scope, "{provider}: flipping {label} must change scope");
                assert_ne!(b_flip.slot, base_slot, "{provider}: flipping {label} must change slot");
                assert!(b_flip.session.resume.is_none(), "{provider}: flipping {label} must invalidate stale cursor");
                drop(b_flip);
                memory.insert_chat_turn("tui", "aether", &format!("flipped {label}"), ts).unwrap();
                ts += 1;
            }
        }
    }

    #[test]
    fn rule_capabilities_helper_drives_live_chat_binding_invalidation() {
        use crate::aether::portable;
        use crate::aether::visible_context::UiSnapshot;
        use crate::aether::workspace::SystemRunner;
        use crate::aether::{Aether, AetherEvent};
        use crate::assistant::{Assistant, AssistantError, Limits, Provider, ProviderReply};
        use crate::engram::{Context, Failure, MemoryClient, Page};
        use crate::monitor::Monitor;
        use crate::persistence::{purposes::Scope as PurposeScope, Memory};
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

        struct DummyMemory;
        impl MemoryClient for DummyMemory {
            fn search(&self, _: &str, _: &str, _: usize) -> Result<Page, Failure> { Err(Failure::NotFound) }
            fn context(&self, _: &str) -> Result<Context, Failure> { Err(Failure::NotFound) }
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

        let initial = aether.rule_capabilities();
        assert!(!initial.read_only && !initial.engram && !initial.purposes && !initial.ui);
        assert_eq!(initial.web, !crate::offline::enabled());

        let agy_id = "agy-live-1".to_owned();
        let codex_id = uuid::Uuid::new_v4().to_string();

        // Save initial cursors for both AGY and Codex under default capabilities.
        let t1 = memory.insert_chat_turn("tui", "user", "t1", 10).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t1);
        let mut b_agy = aether.chat_binding("agy", "gemini-3-pro", None).unwrap();
        let initial_scope = b_agy.scope;
        let initial_agy_slot = b_agy.slot.clone();
        b_agy.dispatch();
        b_agy.session.observe(&agy_id);
        memory.insert_chat_turn("tui", "aether", "r1", 11).unwrap();
        b_agy.completed();
        drop(b_agy);

        let t2 = memory.insert_chat_turn("tui", "user", "t2", 20).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t2);
        let mut b_codex = aether.chat_binding("openai", "gpt-5.4", None).unwrap();
        assert_eq!(b_codex.scope, initial_scope);
        b_codex.dispatch();
        b_codex.session.observe(&codex_id);
        memory.insert_chat_turn("tui", "aether", "r2", 21).unwrap();
        b_codex.completed();
        drop(b_codex);

        // Unchanged capabilities resume AGY cleanly.
        let t3 = memory.insert_chat_turn("tui", "user", "t3", 30).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t3);
        let mut b_same = aether.chat_binding("agy", "gemini-3-pro", None).unwrap();
        assert_eq!(b_same.scope, initial_scope);
        assert_eq!(b_same.slot, initial_agy_slot);
        assert_eq!(b_same.session.resume.as_deref(), Some(agy_id.as_str()));
        b_same.dispatch();
        b_same.session.observe(&agy_id);
        memory.insert_chat_turn("tui", "aether", "r3", 31).unwrap();
        b_same.completed();
        drop(b_same);

        // 1) Toggle Engram on -> invalidates AGY cursor and updates scope & slot.
        aether.set_memory_client(Arc::new(DummyMemory));
        assert!(aether.rule_capabilities().engram);
        let t4 = memory.insert_chat_turn("tui", "user", "t4", 40).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t4);
        let mut b_engram = aether.chat_binding("agy", "gemini-3-pro", None).unwrap();
        assert_ne!(b_engram.scope, initial_scope);
        assert_ne!(b_engram.slot, initial_agy_slot);
        assert!(b_engram.session.resume.is_none());
        let engram_scope = b_engram.scope;
        let engram_slot = b_engram.slot.clone();
        b_engram.dispatch();
        b_engram.session.observe("agy-live-2");
        memory.insert_chat_turn("tui", "aether", "r4", 41).unwrap();
        b_engram.completed();
        drop(b_engram);

        // 2) Toggle UI bridge on -> invalidates cursor.
        aether.ui_bridge.publish(UiSnapshot::default());
        assert!(aether.rule_capabilities().ui);
        let t5 = memory.insert_chat_turn("tui", "user", "t5", 50).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t5);
        let mut b_ui = aether.chat_binding("agy", "gemini-3-pro", None).unwrap();
        assert_ne!(b_ui.scope, engram_scope);
        assert_ne!(b_ui.slot, engram_slot);
        assert!(b_ui.session.resume.is_none());
        let ui_scope = b_ui.scope;
        let ui_slot = b_ui.slot.clone();
        b_ui.dispatch();
        b_ui.session.observe("agy-live-3");
        memory.insert_chat_turn("tui", "aether", "r5", 51).unwrap();
        b_ui.completed();
        drop(b_ui);

        // 3) Toggle Purposes on -> invalidates AGY cursor (same provider, new scope & slot).
        let t6 = memory.insert_chat_turn("tui", "user", "t6", 60).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t6);
        let chat_name = "tui".to_owned();
        let _turn = aether.thread.portable.begin(
            Some(&chat_name),
            portable::Scope { roots: vec![], read_only: false, permissions: Default::default() },
            &aether.assistant.engine_snapshot(),
            false,
            false,
            Some(&memory),
            None,
        );
        aether.thread.portable.offer_purposes(
            &PurposeScope { family: "tui".into(), chat: "tui".into(), project: None, overview: true },
            t6,
        );
        assert!(aether.rule_capabilities().purposes);
        let b_purposes_agy = aether.chat_binding("agy", "gemini-3-pro", None).unwrap();
        assert_ne!(b_purposes_agy.scope, ui_scope);
        assert_ne!(b_purposes_agy.slot, ui_slot);
        assert!(b_purposes_agy.session.resume.is_none());
        let purposes_scope = b_purposes_agy.scope;
        drop(b_purposes_agy);

        // Save a Codex cursor under the active `purposes` scope, then verify Read-only access invalidates it.
        let mut b_purposes_codex = aether.chat_binding("openai", "gpt-5.4", None).unwrap();
        assert_eq!(b_purposes_codex.scope, purposes_scope);
        let purposes_codex_slot = b_purposes_codex.slot.clone();
        b_purposes_codex.dispatch();
        b_purposes_codex.session.observe(&codex_id);
        memory.insert_chat_turn("tui", "aether", "r6", 61).unwrap();
        b_purposes_codex.completed();
        drop(b_purposes_codex);

        // 4) Toggle Read-only access on -> disables web too and invalidates Codex cursor.
        aether.restrict_fixture(true);
        let plan_caps = aether.rule_capabilities();
        assert!(plan_caps.read_only && !plan_caps.web);
        let t7 = memory.insert_chat_turn("tui", "user", "t7", 70).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t7);
        let b_plan = aether.chat_binding("openai", "gpt-5.4", None).unwrap();
        assert_ne!(b_plan.scope, purposes_scope);
        assert_ne!(b_plan.slot, purposes_codex_slot);
        assert!(b_plan.session.resume.is_none());
        drop(b_plan);
    }

    #[test]
    fn console_scoped_binding_resumes_same_folder_and_isolates_other_folders_and_plain_turns() {
        use crate::aether::native_console::Access;
        use crate::aether::native_tools::RuleCapabilities;
        use crate::aether::workspace::SystemRunner;
        use crate::aether::{Aether, AetherEvent};
        use crate::assistant::{Assistant, AssistantError, Limits, Provider, ProviderReply};
        use crate::monitor::Monitor;
        use crate::persistence::Memory;
        use crate::store::EventStore;
        use std::path::Path;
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

        let caps = RuleCapabilities::all();
        let folder_a = Path::new("C:/repos/alpha");
        let folder_b = Path::new("C:/repos/beta");
        let rules_a = super::hash_text("console rules alpha");
        let rules_b = super::hash_text("console rules beta");
        let sid_a = uuid::Uuid::new_v4().to_string();

        // Turn 1 in console folder A saves its scoped cursor.
        let t1 = memory.insert_chat_turn("tui", "user", "t1", 10).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t1);
        let mut b1 = aether.chat_binding_for("claude", "claude-sonnet-5-5", None, caps, Some(folder_a), Some(rules_a), 0).unwrap();
        assert!(b1.session.console_resumable);
        assert!(b1.session.resume.is_none());
        Arc::get_mut(&mut b1.session).unwrap().console = Some(Access::fixture(folder_a.to_path_buf(), true));
        b1.dispatch();
        b1.session.observe(&sid_a);
        memory.insert_chat_turn("tui", "aether", "r1", 11).unwrap();
        b1.completed();
        drop(b1);

        // Turn 2 in same console folder A resumes the saved cursor.
        let t2 = memory.insert_chat_turn("tui", "user", "t2", 20).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t2);
        let mut b2 = aether.chat_binding_for("claude", "claude-sonnet-5-5", None, caps, Some(folder_a), Some(rules_a), 0).unwrap();
        assert_eq!(b2.session.resume.as_deref(), Some(sid_a.as_str()));
        b2.dispatch();
        b2.session.observe(&sid_a);
        memory.insert_chat_turn("tui", "aether", "r2", 21).unwrap();
        b2.completed();
        drop(b2);

        // Turn 3 in console folder B must NOT inherit folder A's cursor.
        let t3 = memory.insert_chat_turn("tui", "user", "t3", 30).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t3);
        let b3 = aether.chat_binding_for("claude", "claude-sonnet-5-5", None, caps, Some(folder_b), Some(rules_b), 0).unwrap();
        assert!(b3.session.resume.is_none(), "different console folder must invalidate prior cursor");
        drop(b3);

        // Re-seed folder A and verify a plain (non-console) turn never inherits it.
        let t4 = memory.insert_chat_turn("tui", "user", "t4", 40).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t4);
        let mut b4 = aether.chat_binding_for("claude", "claude-sonnet-5-5", None, caps, Some(folder_a), Some(rules_a), 0).unwrap();
        b4.dispatch();
        b4.session.observe(&sid_a);
        memory.insert_chat_turn("tui", "aether", "r4", 41).unwrap();
        b4.completed();
        drop(b4);

        let t5 = memory.insert_chat_turn("tui", "user", "t5", 50).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t5);
        let b5 = aether.chat_binding_for("claude", "claude-sonnet-5-5", None, caps, None, None, 0).unwrap();
        assert!(!b5.session.console_resumable);
        assert!(b5.session.resume.is_none(), "plain non-console turn must never reuse console cursor");
        drop(b5);

        // Extra system hash (hoisted AGY schemas) invalidates cursor when schemas change.
        let agy_id = "agy-hoist-session-1";
        let t6 = memory.insert_chat_turn("tui", "user", "t6", 60).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t6);
        let mut b6 = aether.chat_binding_for("agy", "gemini-4-hydrogen-medium", None, caps, None, None, super::hash_text("schemas-v1")).unwrap();
        b6.dispatch();
        b6.session.observe(agy_id);
        memory.insert_chat_turn("tui", "aether", "r6", 61).unwrap();
        b6.completed();
        drop(b6);

        let t7 = memory.insert_chat_turn("tui", "user", "t7", 70).unwrap();
        *aether.current_turn_id.lock().unwrap() = Some(t7);
        let b7 = aether.chat_binding_for("agy", "gemini-4-hydrogen-medium", None, caps, None, None, super::hash_text("schemas-v2")).unwrap();
        assert!(b7.session.resume.is_none(), "changed extra_system_hash must invalidate AGY cursor");
        drop(b7);
    }

}
