//! Lightweight local memory: what Radar remembers across restarts, in `radar_memory.db`.
//!
//! `observe` remembers metadata, never event prompts/replies/commands or terminal dumps. The separate
//! typed agent store saves bounded, masked tool facts, not conversation bodies or complete logs.
//! AETHER's own conversation is stored separately in `aether_turns` until cleared.
//! Live observation is best effort: a database failure must never stop the event path, so `observe`
//! swallows its own failures (counted by `write_failures`, kept pending and retried); explicit store operations return fixed errors.
use crate::assistant::{classify_file_tool, clean, fmt_utc, norm, short_session, split_detail_path};
#[cfg(test)]
use crate::assistant::INFERENCE_MARKER;
use crate::model::{AgentEvent, Kind, Status};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::sync::Mutex;

pub mod agent_digest;
#[cfg(test)]
mod agent_digest_tests;
pub mod autonomy;
#[cfg(test)]
mod autonomy_tests;
pub(crate) mod conversations;
pub(crate) mod chat_media;
pub(crate) mod conversation_memory;
pub(crate) mod goal_watches;
pub(crate) mod purposes;
mod chat_sessions;
pub(crate) use chat_sessions::ChatSessionCursor;
pub(crate) mod chat_events;
pub(crate) use chat_events::MemoryRow;
pub(crate) use chat_events::SynthesisRecord;
pub(crate) mod engine_failures;
#[allow(dead_code)] // Dispatch and the TUI will consume this in later slices.
pub(crate) mod autonomy_tools;
#[cfg(test)]
mod conversations_tests;
pub use conversations::ConversationRow;
pub(crate) mod agent_feed;
#[cfg(test)]
mod agent_feed_tests;
pub(crate) mod hidden;
#[cfg(test)]
mod hidden_tests;
pub use hidden::{DeleteReport, Hidden, HiddenAgent, read_hidden_ids};
pub(crate) mod ledger;
#[cfg(test)]
mod ledger_tests;
pub(crate) mod live_journal;
pub(crate) use live_journal::LiveStepOutcome;
#[cfg(test)]
mod live_tests;
pub(crate) mod missions;
#[cfg(test)]
mod missions_tests;
pub use missions::MissionBrief;
pub(crate) mod spend;
#[cfg(test)]
mod spend_tests;
pub use spend::{read_api_spend, ApiSpend};
pub(crate) mod pipelines;
#[cfg(test)]
mod pipelines_tests;
mod schedules;
pub(crate) mod orders;
#[cfg(test)]
mod orders_tests;
pub(crate) mod workbenches;
mod cloud;
#[cfg(test)]
mod workbenches_tests;
#[cfg(test)]
mod audit_transport_tests;
pub(crate) mod budgets;
#[cfg(test)]
mod budgets_tests;
pub(crate) mod usage_ledger;
#[cfg(test)]
mod usage_ledger_tests;
pub mod response_benchmarks;
#[cfg(test)]
mod response_benchmarks_tests;
pub(crate) mod verify_config;
#[cfg(test)]
mod verify_config_tests;
pub(crate) mod verify_receipts;
#[cfg(test)]
mod verify_receipts_tests;

pub const DB_FILE: &str = "radar_memory.db";
/// Bound the work of rebuilding a rolling summary, not the lifetime of its originals.
pub const CONVERSATION_SUMMARY_WINDOW: usize = 500;
/// Sessions tracked in memory at once; the least recently active one is flushed and dropped beyond this.
const MAX_TRACKED: usize = 400;
const MAX_FILES: usize = 50;
const MAX_DIFFICULTIES: usize = 20;
const MAX_LEARNINGS: usize = 8;
/// Recent sessions of a project scanned for files that keep being modified.
const LEARNING_WINDOW: usize = 50;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS project_memory (
  project_key TEXT PRIMARY KEY,
  summary TEXT NOT NULL,
  learnings TEXT NOT NULL,
  difficulties TEXT NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS session_records (
  session_id TEXT PRIMARY KEY,
  parent_session_id TEXT,
  agent TEXT NOT NULL,
  source TEXT NOT NULL,
  project TEXT,
  model TEXT,
  turn_count INTEGER NOT NULL,
  touched_files TEXT,
  status TEXT NOT NULL,
  started_at INTEGER NOT NULL,
  closed_at INTEGER
);
CREATE TABLE IF NOT EXISTS action_audit_log (
  id TEXT PRIMARY KEY,
  timestamp INTEGER NOT NULL,
  action_kind TEXT NOT NULL,
  target_session TEXT,
  payload TEXT NOT NULL,
  approved_by_user INTEGER NOT NULL,
  execution_status TEXT NOT NULL,
  transport TEXT NOT NULL DEFAULT 'envelope'
);
CREATE INDEX IF NOT EXISTS session_records_project ON session_records(project, started_at);
CREATE TABLE IF NOT EXISTS jarvis_settings (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
-- A user-approved, exact linked-worktree folder with read-only Git access; never a working root.
CREATE TABLE IF NOT EXISTS aether_worktree_reads (folder TEXT PRIMARY KEY, owner TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS aether_agent_notices (
    session_id TEXT NOT NULL, kind TEXT NOT NULL, episode INTEGER NOT NULL, ts INTEGER NOT NULL,
    PRIMARY KEY(session_id, kind, episode)
);
CREATE TABLE IF NOT EXISTS aether_turns (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ts INTEGER NOT NULL,
  role TEXT NOT NULL,
  text TEXT NOT NULL
);
-- Named conversations (the terminal client keeps tui), apart from the legacy aether_turns of the removed desktop app. Additive: aether_turns is not altered.
CREATE TABLE IF NOT EXISTS aether_conversation_turns (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  conversation TEXT NOT NULL,
  ts INTEGER NOT NULL,
  role TEXT NOT NULL,
  text TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS aether_conversation_turns_by_conversation ON aether_conversation_turns(conversation, id);
CREATE TABLE IF NOT EXISTS aether_chat_media (
  user_turn INTEGER NOT NULL,
  ordinal INTEGER NOT NULL,
  media_type TEXT NOT NULL,
  bytes BLOB NOT NULL,
  PRIMARY KEY(user_turn, ordinal)
);
CREATE TRIGGER IF NOT EXISTS aether_chat_media_forget AFTER DELETE ON aether_conversation_turns BEGIN
  DELETE FROM aether_chat_media WHERE user_turn = OLD.id;
END;
-- Metadata for committed exchanges, never a replacement for the visible rows.
CREATE TABLE IF NOT EXISTS aether_chat_events (
  user_turn INTEGER PRIMARY KEY,
  answer_turn INTEGER NOT NULL,
  scope INTEGER NOT NULL,
  requested TEXT NOT NULL,
  answered TEXT NOT NULL,
  effort TEXT,
  reads TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS aether_chat_events_answer ON aether_chat_events(answer_turn);
CREATE TRIGGER IF NOT EXISTS aether_chat_events_forget AFTER DELETE ON aether_conversation_turns BEGIN
  DELETE FROM aether_chat_events WHERE user_turn = OLD.id OR answer_turn = OLD.id;
END;
-- Extra data for a completed exchange. Old conversations need no backfill.
CREATE TABLE IF NOT EXISTS aether_session_records (
  user_turn INTEGER PRIMARY KEY,
  steps TEXT NOT NULL,
  input_tokens INTEGER
);
CREATE TRIGGER IF NOT EXISTS aether_session_records_forget AFTER DELETE ON aether_chat_events BEGIN
  DELETE FROM aether_session_records WHERE user_turn = OLD.user_turn;
END;
CREATE TABLE IF NOT EXISTS aether_compaction_state (
  conversation TEXT NOT NULL,
  scope INTEGER NOT NULL,
  through_turn INTEGER NOT NULL,
  summary TEXT NOT NULL,
  PRIMARY KEY(conversation, scope)
);
CREATE TRIGGER IF NOT EXISTS aether_compaction_forget AFTER DELETE ON aether_conversation_turns BEGIN
  DELETE FROM aether_compaction_state WHERE conversation = OLD.conversation;
END;
-- Verifiable memory: a derived work state and per-range syntheses. Both are disposable caches of the rows
-- they cite; deleting a covered row (undo, clear) deletes them, and a fork never copies them.
CREATE TABLE IF NOT EXISTS aether_work_state (
  conversation TEXT NOT NULL,
  scope INTEGER NOT NULL,
  schema_version INTEGER NOT NULL,
  through_turn INTEGER NOT NULL,
  state TEXT NOT NULL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY(conversation, scope)
);
CREATE TRIGGER IF NOT EXISTS aether_work_state_forget AFTER DELETE ON aether_conversation_turns BEGIN
  DELETE FROM aether_work_state WHERE conversation=OLD.conversation AND through_turn>=OLD.id;
END;
CREATE TABLE IF NOT EXISTS aether_memory_syntheses (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  conversation TEXT NOT NULL,
  scope INTEGER NOT NULL,
  schema_version INTEGER NOT NULL,
  first_turn INTEGER NOT NULL,
  last_turn INTEGER NOT NULL,
  kept_turn INTEGER NOT NULL,
  source_rows INTEGER NOT NULL,
  previous INTEGER,
  text TEXT NOT NULL,
  sources TEXT NOT NULL,
  mode TEXT NOT NULL,
  provider TEXT,
  model TEXT,
  input_tokens INTEGER,
  output_tokens INTEGER,
  elapsed_ms INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL,
  discard_reason TEXT,
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS aether_memory_syntheses_by_chat ON aether_memory_syntheses(conversation, scope, last_turn);
CREATE TRIGGER IF NOT EXISTS aether_memory_syntheses_forget AFTER DELETE ON aether_conversation_turns BEGIN
  DELETE FROM aether_memory_syntheses WHERE conversation=OLD.conversation AND last_turn>=OLD.id;
END;
CREATE TABLE IF NOT EXISTS aether_turn_tools (
  turn_id INTEGER NOT NULL,
  ts INTEGER NOT NULL,
  kind TEXT NOT NULL,
  tool TEXT NOT NULL,
  ok INTEGER NOT NULL,
  summary TEXT NOT NULL CHECK(length(CAST(summary AS BLOB)) <= 32),
  detail TEXT NOT NULL CHECK(length(CAST(detail AS BLOB)) <= 240)
);
CREATE INDEX IF NOT EXISTS aether_turn_tools_by_turn ON aether_turn_tools(turn_id);
CREATE TRIGGER IF NOT EXISTS aether_turn_tools_remove_after_turn
AFTER DELETE ON aether_conversation_turns BEGIN
  DELETE FROM aether_turn_tools WHERE turn_id = OLD.id;
END;
-- What the terminal client knows of its conversations besides their turns: a title and two dates. Additive: a
-- conversation with turns and no row here (the tui of earlier builds) is listed from its turns alone.
CREATE TABLE IF NOT EXISTS aether_conversations (
  conversation TEXT PRIMARY KEY,
  title TEXT,
  created_at INTEGER NOT NULL,
  opened_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS aether_chat_branches (
  child TEXT PRIMARY KEY,
  parent TEXT NOT NULL,
  through_turn INTEGER,
  message_number INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS aether_chat_branch_parent ON aether_chat_branches(parent);
CREATE TRIGGER IF NOT EXISTS aether_branch_forget AFTER DELETE ON aether_conversations BEGIN
  DELETE FROM aether_chat_branches WHERE child=OLD.conversation OR parent=OLD.conversation;
END;
-- Bounded local summary and user-pinned facts outlive turn pruning and compaction.
CREATE TABLE IF NOT EXISTS aether_conversation_memory (
  conversation TEXT PRIMARY KEY,
  summary TEXT NOT NULL DEFAULT '',
  pins TEXT NOT NULL DEFAULT '',
  updated_at INTEGER NOT NULL DEFAULT 0
);
-- A cursor into the provider's own transcript, not another copy of its messages.
CREATE TABLE IF NOT EXISTS aether_chat_sessions (
  conversation TEXT NOT NULL,
  provider TEXT NOT NULL,
  scope INTEGER NOT NULL,
  session_id TEXT NOT NULL,
  through_turn INTEGER NOT NULL,
  PRIMARY KEY(conversation, provider),
  UNIQUE(provider, session_id)
);
CREATE TABLE IF NOT EXISTS aether_roots (
  path TEXT PRIMARY KEY,
  added_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS aether_launch_folders (
  path TEXT PRIMARY KEY,
  added_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS aether_mission_briefs (
  mission_id TEXT PRIMARY KEY,
  created_at INTEGER NOT NULL,
  slug TEXT NOT NULL,
  branch TEXT NOT NULL,
  worktree TEXT NOT NULL,
  objective TEXT NOT NULL,
  why TEXT
);
CREATE TABLE IF NOT EXISTS aether_mission_stages (
  mission_id TEXT PRIMARY KEY,
  created_at INTEGER NOT NULL,
  hosted_id TEXT NOT NULL,
  program TEXT NOT NULL,
  host_started_at INTEGER,
  phase TEXT NOT NULL,
  observed_at INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS aether_forget_mission_stage AFTER DELETE ON aether_mission_briefs
BEGIN
  DELETE FROM aether_mission_stages WHERE mission_id = OLD.mission_id;
END;
CREATE TABLE IF NOT EXISTS aether_mission_comparisons (
  comparison_id TEXT PRIMARY KEY,
  mission_a TEXT NOT NULL,
  mission_b TEXT NOT NULL,
  model_a TEXT NOT NULL,
  model_b TEXT NOT NULL,
  acceptance TEXT NOT NULL,
  base TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS aether_mission_comparisons_recent ON aether_mission_comparisons(created_at DESC, comparison_id DESC);
CREATE TABLE IF NOT EXISTS decision_ledger (
  reference TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  ts INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS agent_digest (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  source INTEGER NOT NULL,
  session_id TEXT NOT NULL,
  actor_id TEXT NOT NULL,
  call_id TEXT,
  sequence INTEGER NOT NULL,
  timestamp_ms INTEGER NOT NULL,
  command_head TEXT,
  exit_code INTEGER,
  summary TEXT NOT NULL,
  error_excerpt TEXT NOT NULL,
  files_modified TEXT NOT NULL,
  confidence INTEGER NOT NULL,
  UNIQUE(source, session_id, actor_id, sequence)
);
CREATE INDEX IF NOT EXISTS agent_digest_recent ON agent_digest(timestamp_ms DESC, id DESC);
CREATE INDEX IF NOT EXISTS agent_digest_session_recent ON agent_digest(session_id, timestamp_ms DESC, id DESC);
CREATE TABLE IF NOT EXISTS verify_receipts (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  created_ms INTEGER NOT NULL,
  session_id TEXT NOT NULL,
  agent TEXT NOT NULL,
  project TEXT NOT NULL,
  head TEXT,
  fingerprint TEXT NOT NULL,
  command TEXT NOT NULL,
  verdict TEXT NOT NULL,
  exit_code INTEGER,
  duration_ms INTEGER NOT NULL,
  test_count INTEGER,
  integrity TEXT NOT NULL,
  excerpt TEXT NOT NULL,
  source_kind TEXT NOT NULL,
  source_ref TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS verify_receipts_recent ON verify_receipts(created_ms DESC, id DESC);
CREATE INDEX IF NOT EXISTS verify_receipts_project ON verify_receipts(project);
CREATE TABLE IF NOT EXISTS verify_projects (
  project_key TEXT PRIMARY KEY,
  command TEXT NOT NULL,
  enabled INTEGER NOT NULL,
  confirmed_ms INTEGER NOT NULL,
  updated_ms INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS project_autonomy_overrides (
  project_key TEXT PRIMARY KEY,
  profile TEXT NOT NULL,
  flags_json TEXT NOT NULL,
  updated_ms INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS hidden_agents (
  session_id TEXT PRIMARY KEY,
  hidden_at INTEGER NOT NULL,
  deleted INTEGER NOT NULL DEFAULT 0
);
-- A local notification request, not an autonomous action or a transcript marker.
CREATE TABLE IF NOT EXISTS aether_goal_watches (
  user_turn INTEGER PRIMARY KEY,
  conversation TEXT NOT NULL,
  session_id TEXT NOT NULL,
  source TEXT NOT NULL,
  tag TEXT NOT NULL,
  after_ms INTEGER NOT NULL,
  alerted INTEGER NOT NULL DEFAULT 0,
  purpose_root INTEGER,
  UNIQUE(conversation, tag)
);
CREATE TRIGGER IF NOT EXISTS aether_goal_forget AFTER DELETE ON aether_conversation_turns BEGIN
  DELETE FROM aether_goal_watches WHERE user_turn = OLD.id;
END;
CREATE TRIGGER IF NOT EXISTS aether_goal_hide AFTER INSERT ON hidden_agents BEGIN
  DELETE FROM aether_goal_watches WHERE session_id = NEW.session_id
    OR substr(session_id, -length(NEW.session_id) - 1) = ':' || NEW.session_id;
END;
-- Separate from transcripts, model summaries and action grants. A saved
-- first-person user turn owns the goal. Every derived part has its own source.
CREATE TABLE IF NOT EXISTS aether_purposes (
  root INTEGER PRIMARY KEY,
  family TEXT NOT NULL,
  project TEXT,
  restricted INTEGER NOT NULL,
  title TEXT NOT NULL,
  touched INTEGER NOT NULL,
  revision INTEGER NOT NULL,
  kind TEXT NOT NULL DEFAULT 'goal',
  status TEXT NOT NULL DEFAULT 'active',
  epistemic TEXT NOT NULL DEFAULT 'user_direct',
  parent_root INTEGER,
  superseded_by INTEGER,
  wake_at INTEGER
);
CREATE INDEX IF NOT EXISTS aether_purposes_recency ON aether_purposes(family, touched DESC, root DESC);
CREATE TABLE IF NOT EXISTS aether_purpose_parts (
  root INTEGER NOT NULL,
  slot TEXT NOT NULL,
  user_turn INTEGER NOT NULL,
  observed INTEGER NOT NULL,
  body TEXT NOT NULL,
  session_id TEXT,
  PRIMARY KEY(root, slot)
);
CREATE INDEX IF NOT EXISTS aether_parts_turn ON aether_purpose_parts(user_turn);
CREATE TABLE IF NOT EXISTS aether_purpose_entries (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  root INTEGER NOT NULL,
  entry_type TEXT NOT NULL CHECK(entry_type IN (
    'goal_step','decision','preference','constraint','correction',
    'commitment','semantic','procedural','blocker','progress','hypothesis'
  )),
  epistemic TEXT NOT NULL CHECK(epistemic IN (
    'user_direct','user_confirmed','user_preference','hypothesis',
    'assistant_suggestion','agent_claim','observed_evidence','verified_receipt'
  )),
  status TEXT NOT NULL DEFAULT 'active' CHECK(status IN (
    'active','superseded','lifted','completed','abandoned','dismissed'
  )),
  summary TEXT NOT NULL,
  rationale TEXT,
  discarded_alternatives TEXT,
  source_turn INTEGER NOT NULL,
  changed_by_turn INTEGER,
  supersedes_entry INTEGER,
  due_at INTEGER,
  session_id TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS aether_purpose_entries_root
  ON aether_purpose_entries(root, status, updated_at DESC);
CREATE INDEX IF NOT EXISTS aether_purpose_entries_turn
  ON aether_purpose_entries(source_turn);
CREATE INDEX IF NOT EXISTS aether_purpose_entries_due
  ON aether_purpose_entries(due_at) WHERE due_at IS NOT NULL AND status='active';
CREATE TABLE IF NOT EXISTS aether_purpose_deps (
  root INTEGER NOT NULL,
  depends_on INTEGER NOT NULL,
  relation TEXT NOT NULL CHECK(relation IN ('blocks','requires','related')),
  source_turn INTEGER NOT NULL,
  PRIMARY KEY(root, depends_on),
  CHECK(root <> depends_on)
);
CREATE TABLE IF NOT EXISTS aether_purpose_focus (
  conversation TEXT PRIMARY KEY,
  user_turn INTEGER NOT NULL,
  root INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS aether_purpose_exclusions (conversation TEXT PRIMARY KEY);
-- Transcript and projection are different things. Keep visible history and
-- explicit exports intact even after a user retracts a contribution.
CREATE TABLE IF NOT EXISTS aether_context_withheld (turn_id INTEGER PRIMARY KEY);
CREATE TABLE IF NOT EXISTS aether_context_origins (
  root INTEGER NOT NULL,
  turn_id INTEGER NOT NULL,
  PRIMARY KEY(root, turn_id)
);
CREATE INDEX IF NOT EXISTS aether_context_by_turn ON aether_context_origins(turn_id);
CREATE VIEW IF NOT EXISTS aether_context_turns AS
  SELECT t.* FROM aether_conversation_turns t
  WHERE NOT EXISTS (SELECT 1 FROM aether_context_withheld w WHERE w.turn_id=t.id)
    AND NOT EXISTS (SELECT 1 FROM aether_purpose_exclusions x WHERE x.conversation=t.conversation);
CREATE TRIGGER IF NOT EXISTS aether_context_drop AFTER DELETE ON aether_conversation_turns BEGIN
  DELETE FROM aether_context_withheld WHERE turn_id=OLD.id;
  DELETE FROM aether_context_origins WHERE turn_id=OLD.id OR root=OLD.id;
END;
CREATE TRIGGER IF NOT EXISTS aether_purpose_drop AFTER DELETE ON aether_purposes BEGIN
  DELETE FROM aether_purpose_parts WHERE root=OLD.root;
  DELETE FROM aether_purpose_focus WHERE root=OLD.root;
END;
CREATE TRIGGER IF NOT EXISTS aether_purpose_drop_v2 AFTER DELETE ON aether_purposes BEGIN
  DELETE FROM aether_purpose_entries WHERE root=OLD.root;
  DELETE FROM aether_purpose_deps WHERE root=OLD.root OR depends_on=OLD.root;
END;
CREATE TABLE IF NOT EXISTS aether_followup_claims (
  claim_key TEXT PRIMARY KEY,
  family TEXT NOT NULL,
  purpose_root INTEGER,
  watch_turn INTEGER,
  tier TEXT NOT NULL CHECK(tier IN ('silent','informative','relevant','blocking','critical')),
  state TEXT NOT NULL CHECK(state IN ('deferred','delivered','suppressed')),
  event_ts INTEGER NOT NULL,
  claimed_ms INTEGER NOT NULL,
  chat TEXT,
  summary TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS aether_followup_family_state
  ON aether_followup_claims(family, state, event_ts DESC);
CREATE TRIGGER IF NOT EXISTS aether_followup_purpose_drop AFTER DELETE ON aether_purposes BEGIN
  DELETE FROM aether_followup_claims WHERE purpose_root = OLD.root;
  DELETE FROM aether_goal_watches WHERE purpose_root = OLD.root;
END;
CREATE TRIGGER IF NOT EXISTS aether_followup_watch_drop AFTER DELETE ON aether_goal_watches BEGIN
  DELETE FROM aether_followup_claims WHERE watch_turn = OLD.user_turn;
END;
CREATE TRIGGER IF NOT EXISTS aether_purpose_forget AFTER DELETE ON aether_conversation_turns BEGIN
  DELETE FROM aether_purposes WHERE root=OLD.id;
  UPDATE aether_purposes SET revision=revision+1 WHERE root IN
    (SELECT root FROM aether_purpose_parts WHERE user_turn=OLD.id);
  DELETE FROM aether_purpose_parts WHERE user_turn=OLD.id;
  DELETE FROM aether_purpose_focus WHERE user_turn=OLD.id;
END;
CREATE TRIGGER IF NOT EXISTS aether_purpose_forget_v2 AFTER DELETE ON aether_conversation_turns BEGIN
  UPDATE aether_purposes SET revision=revision+1 WHERE root IN (
    SELECT root FROM aether_purpose_entries WHERE source_turn=OLD.id OR changed_by_turn=OLD.id
    UNION
    SELECT root FROM aether_purpose_deps WHERE source_turn=OLD.id
  );
  DELETE FROM aether_purpose_entries WHERE source_turn=OLD.id;
  UPDATE aether_purpose_entries SET status='active', changed_by_turn=NULL WHERE changed_by_turn=OLD.id;
  DELETE FROM aether_purpose_deps WHERE source_turn=OLD.id;
END;
CREATE TRIGGER IF NOT EXISTS aether_purpose_hide AFTER INSERT ON hidden_agents BEGIN
  UPDATE aether_purposes SET revision=revision+1 WHERE root IN
    (SELECT root FROM aether_purpose_parts WHERE session_id=NEW.session_id
     OR substr(session_id, -length(NEW.session_id)-1)=':' || NEW.session_id);
  DELETE FROM aether_purpose_parts WHERE session_id=NEW.session_id
     OR substr(session_id, -length(NEW.session_id)-1)=':' || NEW.session_id;
END;
CREATE TRIGGER IF NOT EXISTS aether_purpose_hide_v2 AFTER INSERT ON hidden_agents BEGIN
  UPDATE aether_purposes SET revision=revision+1 WHERE root IN
    (SELECT root FROM aether_purpose_entries WHERE session_id=NEW.session_id
     OR substr(session_id, -length(NEW.session_id)-1)=':' || NEW.session_id);
  DELETE FROM aether_purpose_entries WHERE session_id=NEW.session_id
     OR substr(session_id, -length(NEW.session_id)-1)=':' || NEW.session_id;
END;
CREATE TABLE IF NOT EXISTS agent_feed_cursor (
  source INTEGER NOT NULL,
  session_id TEXT NOT NULL,
  actor_id TEXT NOT NULL DEFAULT '',
  next_line INTEGER NOT NULL,
  reader_cursor TEXT NOT NULL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY(source, session_id, actor_id)
);
CREATE TABLE IF NOT EXISTS api_spend (
  day TEXT NOT NULL,
  provider TEXT NOT NULL,
  model TEXT NOT NULL,
  calls INTEGER NOT NULL,
  unpriced INTEGER NOT NULL,
  micro_usd INTEGER NOT NULL,
  PRIMARY KEY(day, provider, model)
);
";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Difficulty {
    pub ts: u64,
    pub agent: String,
    /// Last eight characters of the session id, as the assistant context prints them.
    pub session: String,
    pub tool: String,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMemory {
    pub project_key: String,
    pub summary: String,
    pub learnings: Vec<String>,
    pub difficulties: Vec<Difficulty>,
    pub updated_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTouch { pub path: String, pub kind: String, #[serde(default, skip_serializing_if = "Option::is_none")] pub delta: Option<String> }

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRecord {
    pub session_id: String,
    pub parent_session_id: Option<String>,
    pub agent: String,
    pub source: String,
    pub project: Option<String>,
    pub model: Option<String>,
    pub turn_count: u64,
    pub touched_files: Vec<FileTouch>,
    pub status: String,
    pub started_at: u64,
    pub closed_at: Option<u64>,
}

/// What Jarvis may do on its own. Everything is off until the user turns it on, and `enabled` is the
/// Which engine AETHER uses: "auto" (ready DeepSeek, else AGY), "claude", "openai", "deepseek" or "agy";
/// and whether it may make one fallback attempt. Claude/OpenAI are saved choices, not enabled providers. The same stored row may also carry
/// `models` (the model chosen per engine with `/model`, additive and optional): it is not a field here, it is read and written by
/// `Memory::engine_models` / `set_engine_model`, so an old row loads as before and a bad `models` can never reset the engine.
/// The same goes for `efforts` (the reasoning effort chosen per engine with `/effort`; AGY never has one, its effort is its model id):
/// `Memory::engine_efforts` / `set_engine_effort`.
/// Not part of the autonomy switches: it does not let AETHER
/// do anything new, it only chooses who answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EngineSettings {
    pub engine: String,
    pub fallback: bool,
}

impl Default for EngineSettings {
    fn default() -> Self { Self { engine: "auto".into(), fallback: true } }
}

impl EngineSettings {
    pub fn is_valid(&self) -> bool {
        crate::assistant::registry::get(&self.engine).is_some()
    }
}

/// Whether AETHER stays resident in the background: closing the window hides it to the tray instead of quitting
/// (`close_to_tray`), and whether it starts with the user's login (`autostart`, off until the user asks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ResidencySettings {
    pub close_to_tray: bool,
    pub autostart: bool,
}

impl Default for ResidencySettings {
    fn default() -> Self { Self { close_to_tray: true, autostart: false } }
}

/// Native notifications: the master switch (`enabled`) and how many toasts may show per hour (`per_hour`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NotifySettings {
    pub enabled: bool,
    pub per_hour: u32,
}

impl Default for NotifySettings {
    fn default() -> Self { Self { enabled: true, per_hour: 6 } }
}

impl NotifySettings {
    /// `per_hour` clamped to 1..=60; `enabled` is kept.
    pub fn sanitized(self) -> Self { Self { per_hour: self.per_hour.clamp(1, 60), ..self } }
}

/// master switch: with it off, none of the others has any effect.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AutonomySettings {
    pub enabled: bool,
    /// Level 1: may look things up (read-only) while answering.
    pub investigate: bool,
    /// Level 2: analyses monitor alerts on its own.
    pub proactive: bool,
    /// Level 3: simple messages to agents run without a click.
    pub auto_message: bool,
    /// Level 3: starting an agent runs without a click.
    pub auto_spawn: bool,
    /// Level 3: stopping a terminal runs without a click.
    pub auto_kill: bool,
    /// AETHER creates a new project folder (README, git) inside a working root without asking.
    pub auto_create: bool,
    /// Bounded micro edits in-place (Phase 0+; off by default, toggled via /edits).
    pub edits: bool,
    /// Reserved for pipeline gates that run the project's checks on their own (C4); nothing reads it yet.
    pub auto_verify: bool,
}

impl AutonomySettings {
    /// What is really allowed: everything is off while the master switch is.
    pub fn effective(self) -> Self { if self.enabled { self } else { Self::default() } }
}

/// One line of the conversation with AETHER (what the user and AETHER said; never terminal dumps).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AetherTurn {
    pub id: i64,
    pub ts: u64,
    /// "user" or "aether".
    pub role: String,
    pub text: String,
}

/// One decision about a supervised action. `payload` is what the user was shown (credentials masked).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    pub id: String,
    pub timestamp: u64,
    pub action_kind: String,
    pub target_session: Option<String>,
    pub payload: String,
    pub approved_by_user: bool,
    pub execution_status: String,
}

#[derive(Default, Clone)]
struct Acc {
    parent: Option<String>,
    agent: String,
    source: Option<String>,
    project: Option<String>,
    model: Option<String>,
    turns: u64,
    started: u64,
    last: u64,
    files: Vec<FileTouch>,
    /// (tool, last failure ts, failures)
    errors: Vec<(String, u64, u32)>,
    /// One of Radar's own assistant runs: never remembered.
    inference: bool,
}

pub struct Memory {
    /// Dedicated WAL read-only connection for file-backed stores (`None` for `:memory:` stores),
    /// keeping hot read queries off the write mutex (`observe`, `FeedWorker`, flushes).
    /// Declared BEFORE `conn` so it always closes before `conn` (allowing SQLite WAL checkpoint on close).
    read_conn: Option<Mutex<Connection>>,
    conn: Mutex<Connection>,
    /// The single startup-recovery owner for this connection. The OS lock is
    /// scoped to this Memory handle, not a process-global path cache.
    pub(crate) pipeline_recovery: Mutex<PipelineRecovery>,
    acc: Mutex<HashMap<String, Acc>>,
    /// Session writes that failed (status, closed_at, ts), retried at the next flush point; at most one per tracked session.
    pending: Mutex<HashMap<String, (&'static str, Option<u64>, u64)>>,
    failures: AtomicU64,
    /// Token rows of agent events waiting for the next flush point (`usage_ledger.rs`).
    usage: Mutex<usage_ledger::UsageBuf>,
    /// The agents' answers in progress (`response_benchmarks.rs`).
    turns: Mutex<response_benchmarks::Turns>,
    /// Hidden and deleted sessions (`hidden.rs`); shared with the event store once attached.
    hidden: Mutex<Hidden>,
    /// Cached global autonomy switches and per-project overrides (`autonomy.rs`), validated against SQLite's generation.
    autonomy_cache: Mutex<autonomy::AutonomyCache>,
    /// Exact row-count and oldest-timestamp bounds for `agent_digest` pruning (`agent_digest.rs`).
    digest_prune: Mutex<agent_digest::DigestPruneState>,
}

impl Drop for Memory {
    fn drop(&mut self) {
        // Close the read-only WAL handle first so `conn` is the last handle in this process
        // and can checkpoint/truncate WAL frames cleanly into the main database file on close.
        self.read_conn.take();
        let conn = self.conn.get_mut().unwrap_or_else(|e| e.into_inner());
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    }
}

pub(crate) enum PipelineRecovery {
    Unclaimed,
    Owner { _file: std::fs::File },
    NotOwner,
}

/// Monotonic change token for this connection: `(data_version, total_changes)`.
/// `data_version` bumps on commits from other connections; `total_changes` bumps on writes through this one.
pub(super) fn db_generation(conn: &Connection) -> rusqlite::Result<(i64, i64)> {
    let mut dv_stmt = conn.prepare_cached("PRAGMA data_version")?;
    let data_version: i64 = dv_stmt.query_row([], |r| r.get(0))?;
    let mut tc_stmt = conn.prepare_cached("SELECT total_changes()")?;
    let total_changes: i64 = tc_stmt.query_row([], |r| r.get(0))?;
    Ok((data_version, total_changes))
}

/// A privacy clear is complete only when SQLite reports that the WAL was fully truncated.
/// `execute_batch` discards the pragma's busy result, so read and validate its status explicitly.
pub(super) fn checkpoint_wal_truncate(conn: &Connection) -> Result<(), String> {
    let (busy, log_frames, checkpointed): (i64, i64, i64) = conn
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .map_err(|_| "Database erasure could not be confirmed".to_owned())?;
    if busy != 0 || (log_frames >= 0 && (log_frames != 0 || checkpointed != 0)) {
        return Err("Database erasure could not be confirmed while the WAL is busy".to_owned());
    }
    Ok(())
}

fn agent_name(e: &AgentEvent) -> String {
    serde_json::to_value(e.agent).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

fn merge_files(old: Vec<FileTouch>, new: &[FileTouch]) -> Vec<FileTouch> {
    let mut out = old;
    for n in new {
        match out.iter_mut().find(|o| o.path == n.path) {
            Some(o) => {
                if n.kind == "modified" { o.kind = "modified".into(); }
                if n.delta.is_some() { o.delta = n.delta.clone(); }
            }
            None => out.push(n.clone()),
        }
    }
    // Modified files are the useful ones: keep them first when the list has to be cut.
    out.sort_by_key(|f| f.kind != "modified");
    out.truncate(MAX_FILES);
    out
}

/// Reads the database at `path` read-only for a client that must not wait for it (the terminal's UI tick), under one
/// shared lock. It creates nothing: an absent or unreadable file reads as `T::default()`. `None` while a writer holds
/// the database, so the caller keeps what it last read instead of stalling a frame.
pub(crate) fn read_without_waiting<T: Default>(path: &Path, read: impl FnOnce(&Connection) -> T) -> Option<T> {
    use rusqlite::{ErrorCode, OpenFlags};
    let Ok(conn) = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX) else { return Some(T::default()) };
    if conn.busy_timeout(std::time::Duration::ZERO).is_err() || conn.execute_batch("BEGIN").is_err() { return Some(T::default()); }
    // The first read takes the shared lock and keeps it until COMMIT: a writer cannot lock the database before `read`.
    let value = match conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(())) {
        Ok(()) => Some(read(&conn)),
        Err(rusqlite::Error::SqliteFailure(e, _)) if matches!(e.code, ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => None,
        Err(_) => Some(T::default()),
    };
    let _ = conn.execute_batch("COMMIT");
    value
}

/// How a supervised action reached the engine: the native MCP bridge or the JSON envelope.
const TRANSPORTS: [&str; 2] = ["mcp", "envelope"];

thread_local!(static TRANSPORT: std::cell::Cell<&'static str> = const { std::cell::Cell::new("envelope") });

/// The transport rows written on this thread read right now (`envelope` outside any scope).
pub(crate) fn current_transport() -> &'static str { TRANSPORT.with(|t| t.get()) }

/// Restores the previous transport of this thread when dropped (also on a panic).
pub(crate) struct TransportScope { previous: &'static str }
impl Drop for TransportScope {
    fn drop(&mut self) { TRANSPORT.with(|t| t.set(self.previous)); }
}

/// Until the guard drops, the rows `audit_insert` writes on this thread read `transport` (`mcp` or `envelope`); every other
/// thread, and this one outside the scope, keeps `envelope`. A name that is not a transport leaves the thread as it was.
pub(crate) fn transport_scope(transport: &'static str) -> TransportScope {
    let previous = TRANSPORT.with(|t| t.get());
    if TRANSPORTS.contains(&transport) { TRANSPORT.with(|t| t.set(transport)); }
    TransportScope { previous }
}

/// Adds `action_audit_log.transport` to a database created before it existed. Additive only: it never drops or rewrites a row
/// (old rows read `envelope` through the default), does nothing when the column is there, and a failure goes back to the open path.
fn migrate_audit_transport(conn: &Connection) -> Result<(), String> {
    if audit_has_transport(conn)? { return Ok(()); }
    add_transport_column(conn)
}

fn audit_has_transport(conn: &Connection) -> Result<bool, String> {
    let has: i64 = conn
        .query_row("SELECT COUNT(*) FROM pragma_table_info('action_audit_log') WHERE name = 'transport'", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    Ok(has > 0)
}

/// The `ALTER` itself. Two processes can open an old database at once (the app, `aether-tui`, the observer), both see no
/// column and race to add it; the loser fails with "duplicate column name" although the database is exactly what it wanted.
/// So a failure is an error only when the column is still missing afterwards.
fn add_transport_column(conn: &Connection) -> Result<(), String> {
    match conn.execute_batch("ALTER TABLE action_audit_log ADD COLUMN transport TEXT NOT NULL DEFAULT 'envelope'") {
        Ok(()) => Ok(()),
        Err(e) => if audit_has_transport(conn).unwrap_or(false) { Ok(()) } else { Err(e.to_string()) },
    }
}

fn purposes_has_column(conn: &Connection, col: &str) -> Result<bool, String> {
    let has: i64 = conn
        .query_row("SELECT COUNT(*) FROM pragma_table_info('aether_purposes') WHERE name = ?1", [col], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    Ok(has > 0)
}

fn add_purposes_column(conn: &Connection, col: &str, ddl: &str) -> Result<(), String> {
    if purposes_has_column(conn, col)? { return Ok(()); }
    match conn.execute_batch(ddl) {
        Ok(()) => Ok(()),
        Err(e) => if purposes_has_column(conn, col).unwrap_or(false) { Ok(()) } else { Err(e.to_string()) },
    }
}

/// Additive migration for v2 operational memory columns (`kind`, `status`, `epistemic`,
/// `parent_root`, `superseded_by`, `wake_at`), index, and idempotent backfill from v1 rows.
fn migrate_purposes_v2(conn: &Connection) -> Result<(), String> {
    let needs_backfill = !purposes_has_column(conn, "kind")?;
    for (col, ddl) in [
        ("kind", "ALTER TABLE aether_purposes ADD COLUMN kind TEXT NOT NULL DEFAULT 'goal'"),
        ("status", "ALTER TABLE aether_purposes ADD COLUMN status TEXT NOT NULL DEFAULT 'active'"),
        ("epistemic", "ALTER TABLE aether_purposes ADD COLUMN epistemic TEXT NOT NULL DEFAULT 'user_direct'"),
        ("parent_root", "ALTER TABLE aether_purposes ADD COLUMN parent_root INTEGER"),
        ("superseded_by", "ALTER TABLE aether_purposes ADD COLUMN superseded_by INTEGER"),
        ("wake_at", "ALTER TABLE aether_purposes ADD COLUMN wake_at INTEGER"),
    ] {
        add_purposes_column(conn, col, ddl)?;
    }
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS aether_purposes_status_touched
           ON aether_purposes(family, status, touched DESC, root DESC);",
    ).map_err(|e| e.to_string())?;
    if needs_backfill {
        conn.execute_batch(
            "UPDATE aether_purposes
               SET kind = 'standalone'
             WHERE title = '' AND kind = 'goal';
             UPDATE aether_purposes
               SET wake_at = (
                 SELECT CAST(p.body AS INTEGER)
                 FROM aether_purpose_parts p
                 WHERE p.root = aether_purposes.root
                   AND p.slot = 'after'
                   AND p.body <> ''
                   AND p.body NOT GLOB '*[^0-9]*'
               )
             WHERE wake_at IS NULL
               AND EXISTS (
                 SELECT 1 FROM aether_purpose_parts p
                 WHERE p.root = aether_purposes.root
                   AND p.slot = 'after'
                   AND p.body <> ''
                   AND p.body NOT GLOB '*[^0-9]*'
               );
             UPDATE aether_purposes
               SET status = CASE
                 WHEN EXISTS (SELECT 1 FROM aether_purpose_parts s WHERE s.root = aether_purposes.root AND s.slot = 'state' AND s.body = 'done') THEN 'completed'
                 WHEN EXISTS (SELECT 1 FROM aether_purpose_parts s WHERE s.root = aether_purposes.root AND s.slot = 'state' AND s.body = 'cancelled') THEN 'abandoned'
                 WHEN EXISTS (SELECT 1 FROM aether_purpose_parts s WHERE s.root = aether_purposes.root AND s.slot = 'state' AND s.body IN ('paused', 'tomorrow')) THEN 'paused'
                 WHEN EXISTS (SELECT 1 FROM aether_purpose_parts b WHERE b.root = aether_purposes.root AND b.slot = 'block') THEN 'blocked'
                 ELSE status
               END
             WHERE status = 'active';",
        ).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn goal_watches_has_purpose_root(conn: &Connection) -> Result<bool, String> {
    let has: i64 = conn
        .query_row("SELECT COUNT(*) FROM pragma_table_info('aether_goal_watches') WHERE name = 'purpose_root'", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    Ok(has > 0)
}

/// Additive migration adding `aether_goal_watches.purpose_root` for watch/purpose lifecycle unification.
fn migrate_followup_v1(conn: &Connection) -> Result<(), String> {
    if goal_watches_has_purpose_root(conn)? { return Ok(()); }
    match conn.execute_batch("ALTER TABLE aether_goal_watches ADD COLUMN purpose_root INTEGER") {
        Ok(()) => Ok(()),
        Err(e) => if goal_watches_has_purpose_root(conn).unwrap_or(false) { Ok(()) } else { Err(e.to_string()) },
    }
}

impl Memory {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(dir) = path.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())?; }
        Self::with_path(Connection::open(path).map_err(|e| e.to_string())?, true, Some(path))
    }

    /// How many session writes failed since opening (busy beyond the timeout or any database error). Monotonic.
    pub fn write_failures(&self) -> u64 { self.failures.load(Ordering::Relaxed) }

    pub fn open_in_memory() -> Result<Self, String> {
        Self::with(
            Connection::open_in_memory().map_err(|e| e.to_string())?,
            false,
        )
    }

    /// Acquires the dedicated WAL read-only connection when file-backed, falling back to the primary
    /// connection for `:memory:` databases. Never acquire `self.conn` while holding this guard.
    pub(super) fn read_lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, String> {
        let mutex = self.read_conn.as_ref().unwrap_or(&self.conn);
        mutex.lock().map_err(|_| "database read lock unavailable".to_owned())
    }

    fn with(conn: Connection, file_backed: bool) -> Result<Self, String> {
        Self::with_path(conn, file_backed, None)
    }

    fn with_path(conn: Connection, file_backed: bool, path: Option<&Path>) -> Result<Self, String> {
        // Deleted rows are overwritten, so "clear" really removes what was stored.
        // Set busy_timeout first so concurrent openers wait cleanly while negotiating WAL.
        conn.execute_batch(
            "PRAGMA busy_timeout = 2000; PRAGMA secure_delete = ON; PRAGMA temp_store = MEMORY; PRAGMA cache_size = -16384;",
        ).map_err(|e| e.to_string())?;
        if file_backed {
            // WAL + synchronous=NORMAL removes per-commit fsync stalls while remaining crash-safe
            // and allowing concurrent readers (TUI / observer) without blocking writers.
            conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")
                .map_err(|e| e.to_string())?;
        }
        conn.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
        conn.execute_batch(engine_failures::SCHEMA).map_err(|e| e.to_string())?;
        migrate_audit_transport(&conn)?;
        migrate_purposes_v2(&conn)?;
        migrate_followup_v1(&conn)?;
        live_journal::init(&conn)?;
        usage_ledger::init(&conn)?;
        response_benchmarks::init(&conn)?;
        conn.execute_batch(budgets::TABLE)
            .map_err(|e| e.to_string())?;
        conn.execute_batch(pipelines::TABLE)
            .map_err(|e| e.to_string())?;
        conn.execute_batch(schedules::TABLE)
            .map_err(|e| e.to_string())?;
        conn.execute_batch(orders::TABLE)
            .map_err(|e| e.to_string())?;
        conn.execute_batch(workbenches::TABLE)
            .map_err(|e| e.to_string())?;
        conn.execute_batch(cloud::TABLE)
            .map_err(|e| e.to_string())?;
        let read_conn = path.and_then(open_read_only_conn).map(Mutex::new);
        let this = Self {
            conn: Mutex::new(conn),
            read_conn,
            pipeline_recovery: Mutex::new(PipelineRecovery::Unclaimed),
            acc: Mutex::new(HashMap::new()),
            pending: Mutex::new(HashMap::new()),
            failures: AtomicU64::new(0),
            usage: Mutex::new(Default::default()),
            turns: Mutex::new(Default::default()),
            hidden: Mutex::new(Hidden::default()),
            autonomy_cache: Mutex::new(Default::default()),
            digest_prune: Mutex::new(Default::default()),
        };
        // Until a store is attached the memory keeps its own set, so the flags still work and persist.
        let own = Hidden::default();
        this.attach_hidden(&own);
        Ok(this)
    }

    /// Feeds one live event. Cheap until a turn or a session ends, which writes that session's record.
    pub fn observe(&self, e: &AgentEvent) {
        // A deleted agent is forgotten for good: its live events must not rebuild what was removed.
        if self.hidden.lock().unwrap().is_deleted(&e.session_id) { return; }
        // Token counts are buffered for the usage ledger (idempotent by call identity); a failure is counted and never stops the event path.
        let mut usage_ok = self.usage_from_event(e);
        let inference;
        let jobs: Vec<(String, Acc, &'static str, Option<u64>, u64)> = {
            let mut map = self.acc.lock().unwrap();
            if !map.contains_key(&e.session_id) && map.len() >= MAX_TRACKED {
                if let Some(oldest) = map.iter().min_by_key(|(_, a)| a.last).map(|(k, _)| k.clone()) { map.remove(&oldest); }
            }
            let inherited = e.parent_session_id.as_deref().and_then(|p| map.get(p)).and_then(|a| a.project.clone());
            let acc = map.entry(e.session_id.clone()).or_insert_with(|| Acc { agent: agent_name(e), started: e.ts, last: e.ts, ..Acc::default() });
            acc.started = acc.started.min(e.ts);
            acc.last = acc.last.max(e.ts);
            if e.parent_session_id.is_some() { acc.parent = e.parent_session_id.clone(); }
            if e.source.is_some() { acc.source = e.source.clone(); }
            if e.model.is_some() { acc.model = e.model.clone(); }
            if let Some(p) = e.project.as_deref().filter(|p| !p.trim().is_empty()) { acc.project = Some(norm(p)); }
            else if acc.project.is_none() { acc.project = inherited; }
            if crate::assistant::is_own_inference_event(e) {
                acc.inference = true;
            }
            inference = acc.inference;
            if let (Some(tool), Some(detail)) = (e.tool.as_deref(), e.detail.as_deref()) {
                if let (Some(kind), Some((path, delta))) = (classify_file_tool(tool), split_detail_path(detail)) {
                    let touch = FileTouch { path: clean(path, 260), kind: kind.into(), delta: delta.map(|d| clean(d, 24)) };
                    acc.files = merge_files(std::mem::take(&mut acc.files), &[touch]);
                }
            }
            if e.kind == Kind::Error || (e.kind == Kind::ToolEnd && e.status == Some(Status::Error)) {
                let tool = clean(e.tool.as_deref().unwrap_or("error"), 40);
                match acc.errors.iter_mut().find(|(t, _, _)| *t == tool) {
                    Some(entry) => { entry.1 = e.ts; entry.2 += 1; }
                    None => acc.errors.push((tool, e.ts, 1)),
                }
            }
            let closing = match e.kind {
                Kind::TurnEnd => { acc.turns += 1; Some(("idle", None)) }
                Kind::SessionEnd => Some(("closed", Some(e.ts))),
                _ => None,
            };
            let due = closing.filter(|_| !acc.inference).map(|(status, closed)| (e.session_id.clone(), status, closed, e.ts));
            // Evicted sessions can no longer be rebuilt, so their pending write goes with them (the documented limit).
            let mut pending = self.pending.lock().unwrap();
            pending.retain(|id, _| map.contains_key(id));
            match due {
                Some((id, status, closed, ts)) => {
                    pending.insert(id.clone(), (status, closed, ts));
                    // Every flush point also retries what earlier flushes could not write, this session first.
                    let mut jobs: Vec<_> = pending.iter().filter(|(p, _)| **p != id).filter_map(|(id, &(status, closed, ts))| map.get(id).map(|a| (id.clone(), a.clone(), status, closed, ts))).collect();
                    jobs.insert(0, (id.clone(), map[&id].clone(), status, closed, ts));
                    jobs
                }
                None => Vec::new(),
            }
        };
        for (id, acc, status, closed, ts) in jobs {
            match self.flush(&id, &acc, status, closed, ts) {
                Ok(()) => { self.pending.lock().unwrap().remove(&id); }
                // The lock is held by someone else: the rest would wait out the timeout too, so stop here.
                Err(_) => { self.failures.fetch_add(1, Ordering::Relaxed); break; }
            }
        }
        // The same flush points write the buffered token rows, in one transaction.
        if matches!(e.kind, Kind::TurnEnd | Kind::SessionEnd) { usage_ok &= self.usage_flush(); }
        usage_ok &= self.benchmark_event(e, inference);
        if !usage_ok { self.failures.fetch_add(1, Ordering::Relaxed); }
    }

    fn flush(&self, id: &str, acc: &Acc, status: &str, closed_at: Option<u64>, now: u64) -> rusqlite::Result<()> {
        let mut conn = self.conn.lock().unwrap();
        // IMMEDIATE: the busy handler only runs when the write lock is taken up front, not on a read-to-write upgrade.
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let old: Option<SessionRecord> = {
            let mut stmt = tx.prepare_cached(
                "SELECT parent_session_id, agent, source, project, model, turn_count, touched_files, status, started_at, closed_at FROM session_records WHERE session_id = ?1",
            )?;
            stmt.query_row([id], |r| Ok(record_from(id, r)))
                .optional()?
                .transpose()?
        };
        let new_files = acc.files.clone();
        let rec = SessionRecord {
            session_id: id.to_owned(),
            parent_session_id: acc.parent.clone().or(old.as_ref().and_then(|o| o.parent_session_id.clone())),
            agent: if acc.agent.is_empty() { old.as_ref().map(|o| o.agent.clone()).unwrap_or_default() } else { acc.agent.clone() },
            source: acc.source.clone().or(old.as_ref().map(|o| o.source.clone())).unwrap_or_else(|| "native".into()),
            project: acc.project.clone().or(old.as_ref().and_then(|o| o.project.clone())),
            model: acc.model.clone().or(old.as_ref().and_then(|o| o.model.clone())),
            // After a restart only part of the history may replay: never move the count backwards.
            turn_count: acc.turns.max(old.as_ref().map_or(0, |o| o.turn_count)),
            touched_files: merge_files(old.as_ref().map(|o| o.touched_files.clone()).unwrap_or_default(), &new_files),
            status: status.to_owned(),
            started_at: acc.started.min(old.as_ref().map_or(u64::MAX, |o| o.started_at)),
            closed_at: if status == "closed" { closed_at.or(old.as_ref().and_then(|o| o.closed_at)) } else { None },
        };
        // Another process may have deleted this session since it was tracked here: its flag wins.
        let deleted: bool = {
            let mut stmt = tx.prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM hidden_agents WHERE session_id = ?1 AND deleted = 1)",
            )?;
            stmt.query_row([&rec.session_id], |r| r.get(0))?
        };
        if deleted {
            return Ok(());
        }
        {
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO session_records (session_id, parent_session_id, agent, source, project, model, turn_count, touched_files, status, started_at, closed_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            )?;
            stmt.execute(params![
                rec.session_id,
                rec.parent_session_id,
                rec.agent,
                rec.source,
                rec.project,
                rec.model,
                rec.turn_count as i64,
                serde_json::to_string(&rec.touched_files).unwrap_or_else(|_| "[]".into()),
                rec.status,
                rec.started_at as i64,
                rec.closed_at.map(|v| v as i64),
            ])?;
        }
        if let Some(project) = rec.project.as_deref() {
            let learnings_dirty = match &old {
                Some(o)
                    if o.project.as_deref() == Some(project) && o.started_at == rec.started_at =>
                {
                    !same_modified_files(&o.touched_files, &rec.touched_files)
                }
                _ => true,
            };
            refresh_project(&tx, project, &rec, &acc.errors, now, learnings_dirty)?;
        }
        tx.commit()
    }

    pub fn project(&self, key: &str) -> Option<ProjectMemory> {
        let Ok(conn) = self.read_lock() else { return None };
        load_project(&conn, &norm(key))
    }

    /// The most recently updated projects, newest first.
    pub fn top_projects(&self, n: usize) -> Vec<ProjectMemory> {
        let Ok(conn) = self.read_lock() else { return vec![] };
        let Ok(mut stmt) = conn.prepare_cached(
            "SELECT project_key, summary, learnings, difficulties, updated_at FROM project_memory ORDER BY updated_at DESC, project_key LIMIT ?1",
        ) else { return vec![] };
        stmt.query_map([n as i64], |r| {
            let (learnings, difficulties): (String, String) = (r.get(2)?, r.get(3)?);
            Ok(ProjectMemory {
                project_key: r.get(0)?,
                summary: r.get(1)?,
                learnings: serde_json::from_str(&learnings).unwrap_or_default(),
                difficulties: serde_json::from_str(&difficulties).unwrap_or_default(),
                updated_at: r.get::<_, i64>(4)? as u64,
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    /// Forgets one project: deletes exactly its `project_memory` row and reports whether one was removed.
    ///
    /// Only the derived summary goes. `session_records` (which sessions ran, their agents, projects and touched
    /// paths) and `aether_turns` (the conversation) are different data and are never touched here, so this is not
    /// a wipe and cannot delete conversation text. Session counts and learnings can be rebuilt from
    /// `session_records` when future observed activity arrives, but the stored tool-failure list only lives in this
    /// row and is not recovered: forgetting hides what Radar remembered rather than erasing what it observed.
    pub fn forget_project(&self, key: &str) -> Result<bool, String> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM project_memory WHERE project_key = ?1", [norm(key)])
            .map(|removed| removed > 0)
            .map_err(|e| e.to_string())
    }

    pub fn session(&self, id: &str) -> Option<SessionRecord> {
        self.session_result(id).ok().flatten()
    }

    /// Distinguishes an absent session from an unreadable store; callers can fail closed.
    pub(crate) fn session_result(&self, id: &str) -> Result<Option<SessionRecord>, String> {
        let conn = self.read_lock().map_err(|_| "session lookup unavailable".to_owned())?;
        conn.query_row(
            "SELECT parent_session_id, agent, source, project, model, turn_count, touched_files, status, started_at, closed_at FROM session_records WHERE session_id = ?1",
            [id],
            |r| Ok(record_from(id, r)),
        ).optional().map_err(|_| "session lookup unavailable".to_owned())?
            .transpose().map_err(|_| "session lookup unavailable".to_owned())
    }

    /// The saved autonomy switches (all off when nothing was ever saved or the stored value is unreadable).
    pub fn settings(&self) -> AutonomySettings {
        let conn = self.conn.lock().unwrap();
        self.global_autonomy_in(&conn).unwrap_or_default()
    }

    /// Saves the switches and logs the change in the audit log, in one step: no log, no change.
    pub fn set_settings(&self, s: &AutonomySettings, now: u64) -> Result<(), String> {
        let json = serde_json::to_string(s).map_err(|e| e.to_string())?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,'autonomy_settings',NULL,?3,1,'ok')",
            params![uuid::Uuid::new_v4().to_string(), now as i64, json],
        ).map_err(|e| e.to_string())?;
        tx.execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('autonomy', ?1)", [&json]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        self.autonomy_cache_invalidate();
        Ok(())
    }

    /// Who reads an image for a model that cannot see it (`/vision`); the default when nothing was saved or it is unreadable.
    pub(crate) fn image_reader(&self) -> crate::assistant::image_reader::Choice {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT value FROM jarvis_settings WHERE key = 'image_reader'", [], |r| r.get::<_, String>(0))
            .optional().ok().flatten()
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default()
    }

    /// Optional lightweight direct-API/local triage helper (`/triage`); defaults to `Off`.
    pub(crate) fn triage_model(&self) -> crate::aether::purpose::triage::TriageChoice {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT value FROM jarvis_settings WHERE key = 'triage_model'", [], |r| r.get::<_, String>(0))
            .optional().ok().flatten()
            .and_then(|v| serde_json::from_str::<crate::aether::purpose::triage::TriageChoice>(&v).ok())
            .filter(|c| c.validate().is_ok())
            .unwrap_or_default()
    }

    /// Saves `/triage` choice and audits the change atomically in `action_audit_log`.
    pub(crate) fn set_triage_model(&self, choice: &crate::aether::purpose::triage::TriageChoice, now: u64) -> Result<(), String> {
        choice.validate()?;
        let json = serde_json::to_string(choice).map_err(|e| e.to_string())?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,'triage_model',NULL,?3,1,'ok')",
            params![uuid::Uuid::new_v4().to_string(), now as i64, json],
        ).map_err(|e| e.to_string())?;
        tx.execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('triage_model', ?1)", [&json]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// Saves it, audited in the same step like every other setting.
    pub(crate) fn set_image_reader(&self, choice: &crate::assistant::image_reader::Choice, now: u64) -> Result<(), String> {
        let json = serde_json::to_string(choice).map_err(|e| e.to_string())?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,'image_reader',NULL,?3,1,'ok')",
            params![uuid::Uuid::new_v4().to_string(), now as i64, json],
        ).map_err(|e| e.to_string())?;
        tx.execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('image_reader', ?1)", [&json]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// Opt-in flag for pure-Rust TUI visual inspection (`/vision ui on|off`, default `false`).
    pub(crate) fn ui_visual_inspect(&self) -> bool {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT value FROM jarvis_settings WHERE key = 'ui_visual_inspect'", [], |r| r.get::<_, String>(0))
            .optional().ok().flatten()
            .and_then(|v| serde_json::from_str::<bool>(&v).ok())
            .unwrap_or(false)
    }

    /// Persists `/vision ui on|off`, audited in `action_audit_log`.
    pub(crate) fn set_ui_visual_inspect(&self, on: bool, now: u64) -> Result<(), String> {
        let json = serde_json::to_string(&on).map_err(|e| e.to_string())?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,'ui_visual_inspect',NULL,?3,1,'ok')",
            params![uuid::Uuid::new_v4().to_string(), now as i64, json],
        ).map_err(|e| e.to_string())?;
        tx.execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('ui_visual_inspect', ?1)", [&json]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// The model that looks at the screen when Aether controls the desktop (`/computer motor`); `None` when nothing was saved.
    pub(crate) fn desktop_motor(&self) -> Option<String> {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT value FROM jarvis_settings WHERE key = 'desktop_motor'", [], |r| r.get::<_, String>(0)).optional().ok().flatten()
    }

    /// Saves it, audited in the same step like every other setting.
    pub(crate) fn set_desktop_motor(&self, motor: &str, now: u64) -> Result<(), String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,'desktop_motor',NULL,?3,1,'ok')",
            params![uuid::Uuid::new_v4().to_string(), now as i64, motor],
        ).map_err(|e| e.to_string())?;
        tx.execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('desktop_motor', ?1)", [motor]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// The saved engine choice (the default when nothing was saved or the stored value is unreadable or unknown).
    /// The row may also carry `models` (T3); it is read apart (`engine_models`), so a bad one can never reset this.
    pub fn engine_settings(&self) -> EngineSettings {
        let conn = self.conn.lock().unwrap();
        parse_engine_row(stored_engine_row(&conn).as_deref()).settings
    }

    /// The model saved for each engine (`/model`), only the entries that are one of that engine's models: an entry that is
    /// not (a name that left the table, a wrong type) is dropped alone, and the rest of the row is untouched.
    pub fn engine_models(&self) -> std::collections::BTreeMap<String, String> {
        let conn = self.conn.lock().unwrap();
        parse_engine_row(stored_engine_row(&conn).as_deref()).models
    }

    /// The reasoning effort saved for each engine (`/effort`), only the entries the engine's effective model (the saved one, else
    /// its default) accepts, spelled as the table spells them: a bad entry is dropped alone. AGY never has one.
    pub fn engine_efforts(&self) -> std::collections::BTreeMap<String, String> {
        let conn = self.conn.lock().unwrap();
        parse_engine_row(stored_engine_row(&conn).as_deref()).efforts
    }

    /// Saves the engine choice and logs it in the audit log, in one step. An unknown engine changes nothing.
    /// The saved models stay: this writes the engine and the fallback, never the model choices.
    pub fn set_engine_settings(&self, s: &EngineSettings, now: u64) -> Result<(), String> {
        if !s.is_valid() { return Err("Motor desconocido".into()); }
        let mut conn = self.conn.lock().unwrap();
        // Read-modify-write: take the write lock up front so another process waits on the busy timeout instead of failing.
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let mut row = parse_engine_row(stored_engine_row(&tx).as_deref());
        row.settings = s.clone();
        write_engine_row(&tx, &row, now)?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// Saves the model of one engine next to the engine choice, audited like it, in one step. The engine and the fallback
    /// are kept as they are. A model that is not one of the engine's (and an engine without models, `auto` included)
    /// changes nothing; so does choosing the model already saved.
    pub fn set_engine_model(&self, engine: &str, model: &str, now: u64) -> Result<(), String> {
        if !crate::assistant::models::has_models(engine) { return Err("Motor desconocido".into()); }
        if !crate::assistant::models::is_valid(engine, model) { return Err("Modelo desconocido".into()); }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let mut row = parse_engine_row(stored_engine_row(&tx).as_deref());
        if row.models.get(engine).map(String::as_str) == Some(model) { return Ok(()); }
        row.models.insert(engine.to_owned(), model.to_owned());
        row.revalidate_efforts();
        write_engine_row(&tx, &row, now)?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// Saves the engine AND that engine's model in one write (the `/model` picker, T9): one IMMEDIATE transaction, one audit row
    /// with the whole stored row, the fallback and the other engines' models kept. The engine must have models (`auto` does not: it
    /// is saved with `set_engine_settings`) and the model must be one of its own. A refusal changes nothing. Unlike
    /// `set_engine_model`, choosing the values already saved still writes (and audits) the choice of provider.
    pub fn set_engine_and_model(&self, engine: &str, model: &str, now: u64) -> Result<(), String> {
        if !crate::assistant::models::has_models(engine) { return Err("Motor desconocido".into()); }
        if !crate::assistant::models::is_valid(engine, model) { return Err("Modelo desconocido".into()); }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let mut row = parse_engine_row(stored_engine_row(&tx).as_deref());
        row.settings.engine = engine.to_owned();
        row.models.insert(engine.to_owned(), model.to_owned());
        row.revalidate_efforts();
        write_engine_row(&tx, &row, now)?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// Forgets the model saved for one engine (`/model default`), so the provider's own default applies again: audited like
    /// `set_engine_model`, one atomic write, engine and fallback kept. Nothing saved for it writes nothing.
    pub fn clear_engine_model(&self, engine: &str, now: u64) -> Result<(), String> {
        if !crate::assistant::models::has_models(engine) { return Err("Motor desconocido".into()); }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let mut row = parse_engine_row(stored_engine_row(&tx).as_deref());
        if row.models.remove(engine).is_none() { return Ok(()); }
        row.revalidate_efforts();
        write_engine_row(&tx, &row, now)?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// Saves the reasoning effort of one engine (`/effort`), audited like the model: one IMMEDIATE transaction, one audit row with the
    /// whole stored row. The effort must be one of the engine's effective model's (the saved one, else its default); it is stored as
    /// the table spells it. An engine without models (`auto` included), AGY (its effort is its model id), an effort the model lacks,
    /// and choosing the effort already saved change nothing.
    pub fn set_engine_effort(&self, engine: &str, effort: &str, now: u64) -> Result<(), String> {
        use crate::assistant::models;
        if !models::has_models(engine) { return Err("Motor desconocido".into()); }
        if models::effort_is_in_model(engine) { return Err("El esfuerzo de ese proveedor va en el modelo".into()); }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let mut row = parse_engine_row(stored_engine_row(&tx).as_deref());
        let level = row.effort_for(engine, effort).ok_or("Esfuerzo desconocido")?;
        if row.efforts.get(engine).map(String::as_str) == Some(level) { return Ok(()); }
        row.efforts.insert(engine.to_owned(), level.to_owned());
        write_engine_row(&tx, &row, now)?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// Forgets the effort saved for one engine (`/effort default`), so the provider's own default applies again: audited like
    /// `set_engine_effort`, one atomic write. Nothing saved for it writes nothing.
    pub fn clear_engine_effort(&self, engine: &str, now: u64) -> Result<(), String> {
        if !crate::assistant::models::has_models(engine) { return Err("Motor desconocido".into()); }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let mut row = parse_engine_row(stored_engine_row(&tx).as_deref());
        if row.efforts.remove(engine).is_none() { return Ok(()); }
        write_engine_row(&tx, &row, now)?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// The saved residency choice (the default when nothing was saved or the stored value is unreadable).
    pub fn residency_settings(&self) -> ResidencySettings {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT value FROM jarvis_settings WHERE key = 'residency'", [], |r| r.get::<_, String>(0))
            .optional().ok().flatten()
            .and_then(|v| serde_json::from_str::<ResidencySettings>(&v).ok())
            .unwrap_or_default()
    }

    /// Saves the residency choice and logs it in the audit log, in one step.
    pub fn set_residency_settings(&self, s: &ResidencySettings, now: u64) -> Result<(), String> {
        let json = serde_json::to_string(s).map_err(|e| e.to_string())?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,'residency_settings',NULL,?3,1,'ok')",
            params![uuid::Uuid::new_v4().to_string(), now as i64, json],
        ).map_err(|e| e.to_string())?;
        tx.execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('residency', ?1)", [&json]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// The saved notification choice (the default when nothing was saved or the stored value is unreadable).
    pub fn notify_settings(&self) -> NotifySettings {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT value FROM jarvis_settings WHERE key = 'notify'", [], |r| r.get::<_, String>(0))
            .optional().ok().flatten()
            .and_then(|v| serde_json::from_str::<NotifySettings>(&v).ok())
            .unwrap_or_default()
            .sanitized()
    }

    /// Saves the sanitized notification choice and logs it in the audit log, in one step.
    pub fn set_notify_settings(&self, s: &NotifySettings, now: u64) -> Result<(), String> {
        let json = serde_json::to_string(&s.sanitized()).map_err(|e| e.to_string())?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,'notify_settings',NULL,?3,1,'ok')",
            params![uuid::Uuid::new_v4().to_string(), now as i64, json],
        ).map_err(|e| e.to_string())?;
        tx.execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('notify', ?1)", [&json]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// Whether the optional AI synthesis of earlier rows may spend a provider call (`active`); off when missing or unreadable.
    pub fn memory_synthesis_enabled(&self) -> bool {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT value FROM jarvis_settings WHERE key = 'memory_synthesis'", [], |r| r.get::<_, String>(0))
            .optional().ok().flatten().is_some_and(|v| v == "active")
    }

    /// Turns the optional AI synthesis on (`active`) or off.
    pub fn set_memory_synthesis(&self, on: bool) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('memory_synthesis', ?1)", [if on { "active" } else { "off" }])
            .map(|_| ()).map_err(|e| e.to_string())
    }

    /// When the window was last looked at; `None` if it never was (or the stored value is unreadable).
    pub fn last_seen(&self) -> Option<u64> {
        let conn = self.conn.lock().unwrap();
        read_last_seen(&conn)
    }

    /// Whether the first-run offer of `/setup` was already shown (`jarvis_settings` key `'setup_offer_shown'`).
    pub fn setup_offer_shown(&self) -> bool {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT 1 FROM jarvis_settings WHERE key = 'setup_offer_shown'", [], |_| Ok(())).optional().ok().flatten().is_some()
    }

    /// Takes the one-time first-run offer: true for the first caller only, even across processes.
    pub fn claim_setup_offer(&self, now: u64) -> bool {
        let conn = self.conn.lock().unwrap();
        conn.execute("INSERT OR IGNORE INTO jarvis_settings (key, value) VALUES ('setup_offer_shown', ?1)", [now.to_string()]).is_ok_and(|changed| changed == 1)
    }

    /// Records a look at the window. It only moves forward and is not a decision, so it is not audited.
    pub fn set_last_seen(&self, now: u64) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        if read_last_seen(&conn).is_some_and(|seen| seen >= now) {
            return Ok(());
        }
        conn.execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('away_last_seen', ?1)", [now.to_string()]).map(|_| ()).map_err(|e| e.to_string())
    }

    /// Remembered Gentle Shell profiles stored in `radar_memory.db` (`jarvis_settings` key `'gentle_profiles'`).
    pub fn remembered_gentle_profiles(&self) -> Vec<crate::terminal::gentle_profiles::ProfileInfo> {
        let conn = self.conn.lock().unwrap();
        read_gentle_profiles_row(&conn).profiles
    }

    /// Remembers Gentle Shell profiles in `radar_memory.db`, merging with any previously remembered profiles by canonical name.
    pub fn remember_gentle_profiles(&self, profiles: &[crate::terminal::gentle_profiles::ProfileInfo]) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        let mut stored = read_gentle_profiles_row(&conn);
        for p in profiles {
            let canonical = crate::terminal::gentle_profiles::canonical_name(&p.name);
            if crate::terminal::gentle_profiles::validate_name(canonical).is_err() {
                continue;
            }
            let normalized = crate::terminal::gentle_profiles::ProfileInfo {
                name: canonical.to_owned(),
                orchestrator_model: p.orchestrator_model.as_deref().map(crate::terminal::gentle_profiles::canonical_model),
                orchestrator_thinking: p.orchestrator_thinking.clone(),
                worker_model: p.worker_model.as_deref().map(crate::terminal::gentle_profiles::canonical_model),
                active: p.active,
            };
            if let Some(existing) = stored.profiles.iter_mut().find(|e| e.name == normalized.name) {
                *existing = normalized;
            } else {
                stored.profiles.push(normalized);
            }
        }
        stored.profiles.sort_by(|a, b| a.name.cmp(&b.name));
        let json = serde_json::to_string(&stored).map_err(|e| e.to_string())?;
        conn.execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('gentle_profiles', ?1)", [&json])
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Seeds and remembers AETHER's built-in multi-provider Gemini profiles (`gemini-anthropic-mix`, `gemini-openai-mix`,
    /// `gemini-deepseek-mix`, `gemini-only`) in `radar_memory.db`.
    pub fn seed_gentle_profiles(&self) -> Result<Vec<crate::terminal::gentle_profiles::ProfileInfo>, String> {
        self.remember_gentle_profiles(&crate::terminal::gentle_profiles::preset_profiles())?;
        Ok(self.remembered_gentle_profiles())
    }

    /// The last Gentle Shell profile explicitly selected in AETHER, if remembered and valid.
    pub fn selected_gentle_profile(&self) -> Option<String> {
        let conn = self.conn.lock().unwrap();
        let row = read_gentle_profiles_row(&conn);
        let selected = row.selected?;
        row.profiles.iter().any(|p| p.name == selected).then_some(selected)
    }

    /// Remembers the selected Gentle Shell profile in `radar_memory.db`.
    pub fn set_selected_gentle_profile(&self, profile: Option<&str>) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        let mut stored = read_gentle_profiles_row(&conn);
        stored.selected = match profile {
            Some(raw) if !raw.trim().is_empty() => {
                let canonical = crate::terminal::gentle_profiles::canonical_name(raw);
                crate::terminal::gentle_profiles::validate_name(canonical)
                    .map_err(|_| format!("Invalid Gentle Shell profile name: {raw}"))?;
                Some(canonical.to_owned())
            }
            _ => None,
        };
        let json = serde_json::to_string(&stored).map_err(|e| e.to_string())?;
        conn.execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('gentle_profiles', ?1)", [&json])
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Root sessions stored as closed after `after_ms` and up to `until_ms`, newest first, at most 50.
    pub fn closed_roots_between(&self, after_ms: u64, until_ms: u64) -> Vec<SessionRecord> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare(
            "SELECT parent_session_id, agent, source, project, model, turn_count, touched_files, status, started_at, closed_at, session_id FROM session_records \
             WHERE parent_session_id IS NULL AND status = 'closed' AND closed_at > ?1 AND closed_at <= ?2 ORDER BY closed_at DESC, session_id LIMIT 50",
        ) else { return Vec::new() };
        let rows = stmt.query_map([after_ms as i64, until_ms as i64], |r| {
            let id: String = r.get(10)?;
            record_from(&id, r)
        });
        rows.map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// Records the decision about a supervised action before anything runs. A failure here must stop the action.
    pub fn audit_insert(&self, e: &AuditEntry) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status, transport) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![e.id, e.timestamp as i64, e.action_kind, e.target_session, e.payload, i64::from(e.approved_by_user), e.execution_status, TRANSPORT.with(|t| t.get())],
        ).map(|_| ()).map_err(|e| e.to_string())
    }

    /// Sets how the row's action arrived: exactly `mcp` or `envelope`; anything else is refused and the row stays as it was.
    pub fn audit_set_transport(&self, id: &str, transport: &str) -> Result<(), String> {
        if !TRANSPORTS.contains(&transport) { return Err(format!("transport inválido: {transport:?}")); }
        let conn = self.conn.lock().unwrap();
        match conn.execute("UPDATE action_audit_log SET transport = ?2 WHERE id = ?1", params![id, transport]) {
            Ok(1) => Ok(()),
            Ok(_) => Err("audit entry not found".into()),
            Err(e) => Err(e.to_string()),
        }
    }

    /// The transport of one row, `None` when there is no such row.
    pub fn audit_transport(&self, id: &str) -> Result<Option<String>, String> {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT transport FROM action_audit_log WHERE id = ?1", [id], |r| r.get(0)).optional().map_err(|e| e.to_string())
    }

    /// One row per MCP bridge session: engine, model and a fingerprint of the turn token (never the token), transport `mcp`. Returns the row id.
    pub fn audit_bridge_session(&self, engine: &str, model: &str, turn_token: &str, now: u64) -> Result<String, String> {
        let id = uuid::Uuid::new_v4().to_string();
        let payload = serde_json::json!({"engine": engine, "model": model, "turn": crate::assistant::fnv_hex(turn_token)}).to_string();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status, transport) VALUES (?1,?2,'mcp_bridge_session',NULL,?3,1,'ok','mcp')",
            params![id, now as i64, payload],
        ).map_err(|e| e.to_string())?;
        Ok(id)
    }

    /// Like `audit_list`, with each row's transport. Newest first.
    pub fn audit_list_with_transport(&self, limit: usize) -> Vec<(AuditEntry, String)> {
        let Ok(conn) = self.read_lock() else { return vec![] };
        let Ok(mut stmt) = conn.prepare("SELECT id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status, transport FROM action_audit_log ORDER BY timestamp DESC, id LIMIT ?1") else { return vec![] };
        stmt.query_map([limit as i64], |r| Ok((AuditEntry {
            id: r.get(0)?, timestamp: r.get::<_, i64>(1)? as u64, action_kind: r.get(2)?, target_session: r.get(3)?,
            payload: r.get(4)?, approved_by_user: r.get::<_, i64>(5)? != 0, execution_status: r.get(6)?,
        }, r.get(7)?))).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// Keep the approved scope and the outcome of this job in its own audit row.
    /// A generated chat message is never evidence that Git succeeded.
    pub(crate) fn finish_agent_integration(&self, id: &str, ok: bool, report: &str) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        match conn.execute(
            "UPDATE action_audit_log SET execution_status = ?2, payload = json_object('plan', payload, 'report', ?3)
             WHERE id = ?1 AND action_kind = 'aether_agent_integration' AND execution_status = 'pending' AND approved_by_user = 1",
            params![id, if ok { "ok" } else { "failed" }, report],
        ) {
            Ok(1) => Ok(()),
            _ => Err("no se pudo guardar el resultado de la integración".into()),
        }
    }

    pub(crate) fn last_agent_integration(&self, chat: &str) -> Option<String> {
        let conn = self.conn.lock().unwrap();
        let payload: String = conn.query_row(
            "SELECT payload FROM action_audit_log WHERE action_kind = 'aether_agent_integration'
             AND target_session = ?1 AND approved_by_user = 1 ORDER BY rowid DESC LIMIT 1",
            [chat], |row| row.get(0),
        ).optional().ok()??;
        let outcome = serde_json::from_str::<serde_json::Value>(&payload).ok();
        Some(outcome.as_ref().and_then(|v| v.get("report")?.as_str()).unwrap_or(
            "No hay un resultado final confirmado para la última integración de agentes de este chat."
        ).to_owned())
    }

    pub fn audit_update_status(&self, id: &str, status: &str) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        match conn.execute("UPDATE action_audit_log SET execution_status = ?2 WHERE id = ?1", params![id, status]) {
            Ok(1) => Ok(()),
            Ok(_) => Err("audit entry not found".into()),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Newest first.
    pub fn audit_list(&self, limit: usize) -> Vec<AuditEntry> {
        let Ok(conn) = self.read_lock() else { return vec![] };
        let Ok(mut stmt) = conn.prepare("SELECT id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status FROM action_audit_log ORDER BY timestamp DESC, id LIMIT ?1") else { return vec![] };
        stmt.query_map([limit as i64], |r| Ok(AuditEntry {
            id: r.get(0)?, timestamp: r.get::<_, i64>(1)? as u64, action_kind: r.get(2)?, target_session: r.get(3)?,
            payload: r.get(4)?, approved_by_user: r.get::<_, i64>(5)? != 0, execution_status: r.get(6)?,
        })).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// Approved, successful integration audit rows in `(after, now]` for evidence verification.
    pub(crate) fn integration_audit_rows(&self, after: u64, now: u64) -> Vec<AuditEntry> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status
             FROM action_audit_log
             WHERE approved_by_user = 1 AND execution_status = 'ok'
               AND action_kind IN ('aether_merge_mission', 'aether_worktrees_integrate', 'aether_agent_integration')
               AND timestamp > ?1 AND timestamp <= ?2
             ORDER BY timestamp DESC, id DESC LIMIT 32",
        ) else { return Vec::new() };
        stmt.query_map(params![after as i64, now as i64], |r| Ok(AuditEntry {
            id: r.get(0)?,
            timestamp: r.get::<_, i64>(1)? as u64,
            action_kind: r.get(2)?,
            target_session: r.get(3)?,
            payload: r.get(4)?,
            approved_by_user: r.get::<_, i64>(5)? != 0,
            execution_status: r.get(6)?,
        })).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    // ---- AETHER: conversation and working roots ---------------------------------------------------

    pub fn aether_add_turn(&self, role: &str, text: &str, ts: u64) -> Result<(), String> {
        self.insert_desktop_turn(role, text, ts).map(|_| ())
    }

    /// Capture this insert under the same lock, not the newest row in a later read.
    pub(crate) fn insert_desktop_turn(&self, role: &str, text: &str, ts: u64) -> Result<i64, String> {
        Self::insert_legacy_turn(&self.conn.lock().unwrap(), role, text, ts)
    }

    fn insert_legacy_turn(conn: &Connection, role: &str, text: &str, ts: u64) -> Result<i64, String> {
        conn.execute("INSERT INTO aether_turns (ts, role, text) VALUES (?1, ?2, ?3)", params![ts as i64, role, text]).map_err(|e| e.to_string())?;
        // Only the latest lines are kept; while rowid <= 500, no row can be pruned.
        let last_id = conn.last_insert_rowid();
        if last_id > 500 {
            conn.execute("DELETE FROM aether_turns WHERE id <= ?1", [last_id - 500])
                .map(|_| ())
                .map_err(|e| e.to_string())?;
        }
        Ok(last_id)
    }

    /// The last `n` lines of the conversation, oldest first.
    pub fn aether_turns(&self, n: usize) -> Vec<AetherTurn> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare("SELECT id, ts, role, text FROM (SELECT id, ts, role, text FROM aether_turns ORDER BY id DESC LIMIT ?1) ORDER BY id ASC") else { return vec![] };
        stmt.query_map([n as i64], |r| Ok(AetherTurn { id: r.get(0)?, ts: r.get::<_, i64>(1)? as u64, role: r.get(2)?, text: r.get(3)? }))
            .map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// Strict, bounded page for model reads of the unnamed desktop chat.
    /// The UI's best-effort aether_turns() cannot distinguish errors from
    /// exhaustion. Mask after dropping the database lock, before matching.
    pub(crate) fn legacy_context_page(&self, before: i64, n: usize) -> rusqlite::Result<Vec<AetherTurn>> {
        let mut turns = {
            let conn = self.conn.lock().unwrap();
            let mut stmt = conn.prepare("SELECT id, ts, role, text FROM aether_turns WHERE id < ?1 ORDER BY id DESC LIMIT ?2")?;
            let rows = stmt.query_map(params![before, i64::try_from(n).unwrap_or(i64::MAX)], |row| Ok(AetherTurn {
                id: row.get(0)?, ts: row.get::<_, i64>(1)? as u64, role: row.get(2)?, text: row.get(3)?,
            }))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        turns.reverse();
        for turn in &mut turns { turn.text = crate::assistant::redact(&turn.text); }
        Ok(turns)
    }

    pub fn aether_clear_turns(&self) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        let _ro = self.read_conn.as_ref().map(|r| r.lock().unwrap_or_else(|e| e.into_inner()));
        conn.execute_batch("DELETE FROM aether_turns; DELETE FROM aether_conversation_memory WHERE conversation = 'legacy'; DELETE FROM aether_engine_failures WHERE conversation = ''; VACUUM;").map_err(|e| e.to_string())?;
        checkpoint_wal_truncate(&conn)
    }

    /// Named chats keep authorized originals until undo/forget, independently of the prompt window.
    pub fn conversation_add_turn(&self, conversation: &str, role: &str, text: &str, ts: u64) -> Result<(), String> {
        self.insert_chat_turn(conversation, role, text, ts).map(|_| ())
    }

    /// Return this particular insert, not the last user line at the time of a second lookup.
    pub(crate) fn insert_chat_turn(&self, conversation: &str, role: &str, text: &str, ts: u64) -> Result<i64, String> {
        Self::insert_named_turn(&self.conn.lock().unwrap(), conversation, role, text, ts)
    }

    /// Adds to a stored message of the user what they typed while its turn ran.
    pub(crate) fn extend_user_turn(&self, id: i64, said: &str) -> Result<(), String> {
        let changed = self.conn.lock().unwrap()
            .execute("UPDATE aether_conversation_turns SET text = text || ?2 WHERE id = ?1 AND role = 'user'",
                params![id, format!("\n\n{}", crate::assistant::redact(said))]).map_err(|e| e.to_string())?;
        if changed == 1 { Ok(()) } else { Err("no such message".into()) }
    }

    fn insert_named_turn(conn: &Connection, conversation: &str, role: &str, text: &str, ts: u64) -> Result<i64, String> {
        let text = crate::assistant::redact(text);
        conn.execute("INSERT INTO aether_conversation_turns (conversation, ts, role, text) VALUES (?1, ?2, ?3, ?4)",
            params![conversation, ts as i64, role, text]).map_err(|e| e.to_string())?;
        Ok(conn.last_insert_rowid())
    }

    /// Claim this session episode and write its message together. Two windows (or a
    /// restart) cannot post the same alert twice, and a failed write loses no alert.
    pub(crate) fn add_agent_notice(&self, conversation: Option<&str>, id: &str, kind: &str, episode: u64, text: &str, now: u64) -> Result<bool, String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO aether_agent_notices (session_id, kind, episode, ts) VALUES (?1, ?2, ?3, ?4)",
            params![id, kind, episode as i64, now as i64],
        ).map_err(|e| e.to_string())?;
        if inserted == 0 { return Ok(false); }
        match conversation {
            Some(key) => { Self::insert_named_turn(&tx, key, "aether", text, now)?; }
            None => { Self::insert_legacy_turn(&tx, "aether", text, now)?; }
        }
        let expire = now.saturating_sub(2 * crate::assistant::LIVE_WINDOW_MS);
        tx.execute("DELETE FROM aether_agent_notices WHERE ts < ?1", [expire as i64]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(true)
    }

    /// The last `n` lines of a named conversation, oldest first.
    pub fn conversation_turns(&self, conversation: &str, n: usize) -> Vec<AetherTurn> {
        self.conversation_before(conversation, i64::MAX, n)
    }

    /// Keyset pagination: global ids have gaps; never infer a chat id from an adjacent row.
    pub(crate) fn conversation_before(&self, conversation: &str, before: i64, n: usize) -> Vec<AetherTurn> {
        self.conversation_page(conversation, before, n).unwrap_or_default()
    }

    /// Exact recall must distinguish an exhausted archive from a failed read.
    pub(crate) fn conversation_page(&self, conversation: &str, before: i64, n: usize) -> rusqlite::Result<Vec<AetherTurn>> {
        self.turn_page(conversation, before, n, false)
    }

    /// Projected turns only (excludes withheld exchanges and excluded chats), preserving read errors.
    pub(crate) fn context_page(&self, conversation: &str, before: i64, n: usize) -> rusqlite::Result<Vec<AetherTurn>> {
        self.turn_page(conversation, before, n, true)
    }

    pub(crate) fn context_turns(&self, conversation: &str, before: i64, n: usize) -> Vec<AetherTurn> {
        self.turn_page(conversation, before, n, true).unwrap_or_default()
    }

    fn turn_page(&self, conversation: &str, before: i64, n: usize, projected: bool) -> rusqlite::Result<Vec<AetherTurn>> {
        let conn = self.read_conn.as_ref().unwrap_or(&self.conn).lock().unwrap();
        let source = if projected { "aether_context_turns" } else { "aether_conversation_turns" };
        let mut stmt = conn.prepare(&format!("SELECT id, ts, role, text FROM (SELECT id, ts, role, text FROM {source} WHERE conversation = ?1 AND id < ?3 ORDER BY id DESC LIMIT ?2) ORDER BY id ASC"))?;
        let rows = stmt.query_map(params![conversation, i64::try_from(n).unwrap_or(i64::MAX), before], |r| Ok(AetherTurn { id: r.get(0)?, ts: r.get::<_, i64>(1)? as u64, role: r.get(2)?, text: r.get(3)? }))?;
        rows.collect()
    }

    /// Clears one conversation only. No VACUUM: it would rewrite a database other processes share, and
    /// `secure_delete` already overwrites the deleted rows.
    pub fn conversation_clear_turns(&self, conversation: &str) -> Result<(), String> {
        let mut conn = self.conn.lock().unwrap();
        let _ro = self.read_conn.as_ref().map(|r| r.lock().unwrap_or_else(|e| e.into_inner()));
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        purposes::retire_turns(&tx, conversation, None)?;
        for sql in [
            "DELETE FROM aether_chat_sessions WHERE conversation = ?1",
            "DELETE FROM aether_engine_failures WHERE conversation = ?1",
            "DELETE FROM aether_conversation_turns WHERE conversation = ?1",
            "DELETE FROM aether_conversation_memory WHERE conversation = ?1",
            "DELETE FROM aether_compaction_state WHERE conversation = ?1",
            "DELETE FROM aether_work_state WHERE conversation = ?1",
            "DELETE FROM aether_memory_syntheses WHERE conversation = ?1",
        ] {
            tx.execute(sql, [conversation]).map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        checkpoint_wal_truncate(&conn)
    }

    /// Folders where AETHER may create things without asking again, oldest first.
    pub fn aether_roots(&self) -> Vec<String> {
        let Ok(conn) = self.read_lock() else { return vec![] };
        let Ok(mut stmt) = conn.prepare("SELECT path FROM aether_roots ORDER BY added_at, path") else { return vec![] };
        stmt.query_map([], |r| r.get(0)).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// Adds a working root and writes the audit row in the same step: widening what AETHER may touch is never silent.
    pub fn aether_add_root(&self, path: &str, now: u64) -> Result<(), String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,'aether_root_add',NULL,?3,1,'ok')",
            params![uuid::Uuid::new_v4().to_string(), now as i64, path],
        ).map_err(|e| e.to_string())?;
        tx.execute("INSERT OR IGNORE INTO aether_roots (path, added_at) VALUES (?1, ?2)", params![path, now as i64]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// One durable read-only grant for this exact linked-worktree path; an existing folder cannot silently change owners.
    pub(crate) fn aether_add_worktree_read(&self, folder: &str, owner: &str) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute("INSERT OR IGNORE INTO aether_worktree_reads (folder, owner) VALUES (?1, ?2)", params![folder, owner]).map_err(|e| e.to_string())?;
        let stored: String = conn.query_row("SELECT owner FROM aether_worktree_reads WHERE folder = ?1", [folder], |r| r.get(0)).map_err(|e| e.to_string())?;
        if stored == owner { Ok(()) } else { Err("esa carpeta ya tiene un permiso para otro repositorio; no lo cambié".into()) }
    }

    pub(crate) fn aether_worktree_read_owner(&self, folder: &str) -> Option<String> {
        self.conn.lock().unwrap().query_row("SELECT owner FROM aether_worktree_reads WHERE folder = ?1", [folder], |r| r.get(0)).ok()
    }

    /// Removes a saved working root and writes the audit row in the same step, like `aether_add_root`: narrowing what AETHER
    /// may touch is recorded too. `path` is the saved spelling. A root that is not saved is refused and nothing is written.
    pub fn aether_remove_root(&self, path: &str, now: u64) -> Result<(), String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        if tx.execute("DELETE FROM aether_roots WHERE path = ?1", [path]).map_err(|e| e.to_string())? == 0 {
            return Err("esa carpeta no está entre las raíces guardadas".into());
        }
        tx.execute(
            "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,'aether_root_remove',NULL,?3,1,'ok')",
            params![uuid::Uuid::new_v4().to_string(), now as i64, path],
        ).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// Folders outside the working roots where the user already said yes to starting an agent, oldest first
    /// (`assistant::actions::folders`). Only the folder itself counts, never what lies below it.
    pub fn aether_launch_folders(&self) -> Vec<String> {
        let Ok(conn) = self.read_lock() else { return vec![] };
        let Ok(mut stmt) = conn.prepare("SELECT path FROM aether_launch_folders ORDER BY added_at, path") else { return vec![] };
        stmt.query_map([], |r| r.get(0)).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// Saves an approved launch folder with its audit row in the same step, like a root. `Ok(false)`: it was saved
    /// already, and nothing (no second audit row) is written.
    pub fn aether_add_launch_folder(&self, path: &str, now: u64) -> Result<bool, String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let added = tx.execute("INSERT OR IGNORE INTO aether_launch_folders (path, added_at) VALUES (?1, ?2)", params![path, now as i64]).map_err(|e| e.to_string())? == 1;
        if added {
            tx.execute(
                "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,'aether_launch_folder_add',NULL,?3,1,'ok')",
                params![uuid::Uuid::new_v4().to_string(), now as i64, path],
            ).map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(added)
    }

    /// Revokes an approved launch folder (`path` exactly as saved), audited in the same step. `Ok(false)`: it was not
    /// saved, and nothing is written.
    pub fn aether_remove_launch_folder(&self, path: &str, now: u64) -> Result<bool, String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let removed = tx.execute("DELETE FROM aether_launch_folders WHERE path = ?1", params![path]).map_err(|e| e.to_string())? == 1;
        if removed {
            tx.execute(
                "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,'aether_launch_folder_remove',NULL,?3,1,'ok')",
                params![uuid::Uuid::new_v4().to_string(), now as i64, path],
            ).map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(removed)
    }

    /// Wipes derived tool evidence, project/session memory, AETHER turns (the legacy `aether_turns` and every named conversation), the
    /// recorded missions, live counters, and live test runs and notes.
    /// The audit log of supervised actions is a record of what the user authorized: it is never wiped here. Neither are
    /// `usage_ledger`, `response_benchmarks` and `budgets`: accounting, measurements and the user's caps survive a memory
    /// reset (like `api_spend`); one agent's rows go only with `delete_agent`.
    pub fn clear(&self) -> Result<(), String> {
        self.acc.lock().unwrap().clear();
        let mut conn = self.conn.lock().unwrap();
        let _ro = self.read_conn.as_ref().map(|r| r.lock().unwrap_or_else(|e| e.into_inner()));
        live_journal::clear(&mut conn)?;
        conn.execute_batch("DELETE FROM project_memory; DELETE FROM session_records; DELETE FROM aether_turns; DELETE FROM aether_chat_sessions; DELETE FROM aether_engine_failures; DELETE FROM aether_conversation_turns; DELETE FROM aether_conversations; DELETE FROM aether_conversation_memory; DELETE FROM aether_compaction_state; DELETE FROM aether_work_state; DELETE FROM aether_memory_syntheses; DELETE FROM aether_followup_claims; DELETE FROM aether_purpose_exclusions; DELETE FROM aether_purpose_focus; DELETE FROM aether_purpose_entries; DELETE FROM aether_purpose_deps; DELETE FROM aether_purpose_parts; DELETE FROM aether_purposes; DELETE FROM aether_context_origins; DELETE FROM aether_context_withheld; DELETE FROM aether_goal_watches; DELETE FROM aether_agent_notices; DELETE FROM agent_digest; DELETE FROM agent_feed_cursor; DELETE FROM decision_ledger; DELETE FROM verify_receipts; DELETE FROM aether_mission_comparisons; DELETE FROM aether_mission_briefs; VACUUM;").map_err(|e| e.to_string())?;
        self.digest_prune_invalidate();
        checkpoint_wal_truncate(&conn)
    }
}

/// Opens a dedicated read-only WAL connection for file-backed stores. Returns `None` on failure so
/// callers transparently fall back to the primary connection.
fn open_read_only_conn(path: &Path) -> Option<Connection> {
    use rusqlite::OpenFlags;
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    conn.execute_batch(
        "PRAGMA busy_timeout = 2000; PRAGMA query_only = ON; PRAGMA temp_store = MEMORY; PRAGMA cache_size = -8192;",
    )
    .ok()?;
    Some(conn)
}

/// The stored `engine` row of `jarvis_settings`, if any.
fn stored_engine_row(conn: &Connection) -> Option<String> {
    conn.query_row("SELECT value FROM jarvis_settings WHERE key = 'engine'", [], |r| r.get::<_, String>(0)).optional().ok().flatten()
}

/// The stored engine row, read: the choice of engine and fallback, the model of each engine and the effort of each.
struct EngineRow {
    settings: EngineSettings,
    models: std::collections::BTreeMap<String, String>,
    efforts: std::collections::BTreeMap<String, String>,
}

impl EngineRow {
    /// The table's spelling of `typed` when the effective model of `engine` (the saved one, else its default) accepts it as an effort.
    /// AGY never has a separate effort: it is part of its model id.
    fn effort_for(&self, engine: &str, typed: &str) -> Option<&'static str> {
        use crate::assistant::models;
        if models::effort_is_in_model(engine) { return None; }
        let model = self.models.get(engine).map(String::as_str).or_else(|| models::default_model(engine))?;
        models::find_effort(engine, model, typed)
    }

    /// Keeps only the efforts the effective model of their engine accepts (after a model change), each in the table's spelling.
    fn revalidate_efforts(&mut self) {
        let kept = self.efforts.iter().filter_map(|(engine, level)| Some((engine.clone(), self.effort_for(engine, level)?.to_owned()))).collect();
        self.efforts = kept;
    }
}

/// Reads the engine row field by field: the engine and the fallback exactly as before T3 (an unreadable or unknown row is the
/// default), the models and the efforts one entry at a time, so a bad `models` or `efforts` value costs only itself.
fn parse_engine_row(row: Option<&str>) -> EngineRow {
    let Some(row) = row else { return EngineRow { settings: Default::default(), models: Default::default(), efforts: Default::default() } };
    let settings = serde_json::from_str::<EngineSettings>(row).ok().filter(EngineSettings::is_valid).unwrap_or_default();
    let value = serde_json::from_str::<serde_json::Value>(row).ok();
    let entries = |key: &str| value.as_ref().and_then(|v| v.get(key)?.as_object().cloned()).unwrap_or_default();
    let models = entries("models").into_iter().filter_map(|(engine, model)| {
        let model = model.as_str()?.to_owned();
        crate::assistant::models::is_valid(&engine, &model).then_some((engine, model))
    }).collect();
    let mut parsed = EngineRow { settings, models, efforts: entries("efforts").into_iter().filter_map(|(engine, level)| Some((engine, level.as_str()?.to_owned()))).collect() };
    parsed.revalidate_efforts();
    parsed
}

/// The audit row and the stored row of one engine change, inside the caller's transaction.
fn write_engine_row(tx: &rusqlite::Transaction, row: &EngineRow, now: u64) -> Result<(), String> {
    #[derive(Serialize)]
    struct Row<'a> {
        engine: &'a str,
        fallback: bool,
        #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
        models: &'a std::collections::BTreeMap<String, String>,
        #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
        efforts: &'a std::collections::BTreeMap<String, String>,
    }
    let json = serde_json::to_string(&Row { engine: &row.settings.engine, fallback: row.settings.fallback, models: &row.models, efforts: &row.efforts }).map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,'engine_settings',NULL,?3,1,'ok')",
        params![uuid::Uuid::new_v4().to_string(), now as i64, json],
    ).map_err(|e| e.to_string())?;
    tx.execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('engine', ?1)", [&json]).map_err(|e| e.to_string())?;
    Ok(())
}

fn read_last_seen(conn: &Connection) -> Option<u64> {
    conn.query_row("SELECT value FROM jarvis_settings WHERE key = 'away_last_seen'", [], |r| r.get::<_, String>(0))
        .optional().ok().flatten()
        .and_then(|v| v.parse::<u64>().ok())
}

fn record_from(id: &str, r: &rusqlite::Row) -> rusqlite::Result<SessionRecord> {
    let files: Option<String> = r.get(6)?;
    Ok(SessionRecord {
        session_id: id.to_owned(),
        parent_session_id: r.get(0)?,
        agent: r.get(1)?,
        source: r.get(2)?,
        project: r.get(3)?,
        model: r.get(4)?,
        turn_count: r.get::<_, i64>(5)? as u64,
        touched_files: files.and_then(|f| serde_json::from_str(&f).ok()).unwrap_or_default(),
        status: r.get(7)?,
        started_at: r.get::<_, i64>(8)? as u64,
        closed_at: r.get::<_, Option<i64>>(9)?.map(|v| v as u64),
    })
}

fn load_project(conn: &Connection, key: &str) -> Option<ProjectMemory> {
    conn.query_row("SELECT summary, learnings, difficulties, updated_at FROM project_memory WHERE project_key = ?1", [key], |r| {
        let (learnings, difficulties): (String, String) = (r.get(1)?, r.get(2)?);
        Ok(ProjectMemory {
            project_key: key.to_owned(),
            summary: r.get(0)?,
            learnings: serde_json::from_str(&learnings).unwrap_or_default(),
            difficulties: serde_json::from_str(&difficulties).unwrap_or_default(),
            updated_at: r.get::<_, i64>(3)? as u64,
        })
    }).optional().ok().flatten()
}

fn same_modified_files(a: &[FileTouch], b: &[FileTouch]) -> bool {
    let mut am: Vec<&str> = a
        .iter()
        .filter(|f| f.kind == "modified")
        .map(|f| f.path.as_str())
        .collect();
    let mut bm: Vec<&str> = b
        .iter()
        .filter(|f| f.kind == "modified")
        .map(|f| f.path.as_str())
        .collect();
    if am.len() != bm.len() {
        return false;
    }
    am.sort_unstable();
    bm.sort_unstable();
    am == bm
}

fn load_project_raw(conn: &Connection, key: &str) -> Option<(String, String, String, u64)> {
    let mut stmt = conn
        .prepare_cached("SELECT summary, learnings, difficulties, updated_at FROM project_memory WHERE project_key = ?1")
        .ok()?;
    stmt.query_row([key], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? as u64))
    })
    .optional()
    .ok()
    .flatten()
}

/// Rebuilds the project's summary, learnings and difficulties from its session records.
/// Reuses persisted learnings and difficulties JSON directly when neither modified files nor tool errors changed.
fn refresh_project(
    tx: &rusqlite::Transaction,
    project: &str,
    rec: &SessionRecord,
    errors: &[(String, u64, u32)],
    now: u64,
    learnings_dirty: bool,
) -> rusqlite::Result<()> {
    let (sessions, turns): (i64, i64) = {
        let mut stmt = tx.prepare_cached(
            "SELECT COUNT(*), COALESCE(SUM(turn_count), 0) FROM session_records WHERE project = ?1",
        )?;
        stmt.query_row([project], |r| Ok((r.get(0)?, r.get(1)?)))?
    };
    let agents: Vec<String> = {
        let mut stmt = tx.prepare_cached(
            "SELECT DISTINCT agent FROM session_records WHERE project = ?1 ORDER BY agent",
        )?;
        let rows = stmt.query_map([project], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let old = load_project_raw(tx, project);
    let updated_at = now.max(old.as_ref().map_or(0, |o| o.3));

    let difficulties_json = match (&old, errors.is_empty()) {
        (Some((_, _, old_diff, _)), true) => old_diff.clone(),
        _ => {
            let mut difficulties: Vec<Difficulty> = old
                .as_ref()
                .and_then(|(_, _, raw, _)| serde_json::from_str(raw).ok())
                .unwrap_or_default();
            let short = short_session(&rec.session_id);
            for (tool, ts, count) in errors {
                difficulties.retain(|d| !(d.session == short && d.tool == *tool));
                difficulties.push(Difficulty {
                    ts: *ts,
                    agent: rec.agent.clone(),
                    session: short.clone(),
                    tool: tool.clone(),
                    count: *count,
                });
            }
            difficulties.sort_by(|a, b| {
                b.ts.cmp(&a.ts)
                    .then_with(|| a.session.cmp(&b.session))
                    .then_with(|| a.tool.cmp(&b.tool))
            });
            difficulties.truncate(MAX_DIFFICULTIES);
            serde_json::to_string(&difficulties).unwrap_or_else(|_| "[]".into())
        }
    };

    let learnings_json = match (&old, learnings_dirty) {
        (Some((_, old_learnings, _, _)), false) => old_learnings.clone(),
        _ => {
            // Files modified in several different recent sessions: where this project keeps getting touched.
            let mut hot: HashMap<String, usize> = HashMap::new();
            {
                let mut stmt = tx.prepare_cached("SELECT touched_files FROM session_records WHERE project = ?1 ORDER BY started_at DESC LIMIT ?2")?;
                let rows = stmt.query_map(params![project, LEARNING_WINDOW as i64], |r| {
                    r.get::<_, Option<String>>(0)
                })?;
                for blob in rows.flatten().flatten() {
                    let files: Vec<FileTouch> = serde_json::from_str(&blob).unwrap_or_default();
                    for f in files.iter().filter(|f| f.kind == "modified") {
                        *hot.entry(f.path.clone()).or_insert(0) += 1;
                    }
                }
            }
            let mut hot: Vec<(String, usize)> = hot.into_iter().filter(|(_, n)| *n >= 2).collect();
            hot.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let learnings: Vec<String> = hot
                .into_iter()
                .take(MAX_LEARNINGS)
                .map(|(p, n)| format!("{p} was modified in {n} different sessions"))
                .collect();
            serde_json::to_string(&learnings).unwrap_or_else(|_| "[]".into())
        }
    };

    let summary = format!(
        "{sessions} sessions recorded, {turns} turns; agents: {}; last activity {}",
        agents.join(", "),
        fmt_utc(updated_at)
    );
    if old.as_ref().is_some_and(|(s, l, d, u)| {
        *s == summary && *l == learnings_json && *d == difficulties_json && *u == updated_at
    }) {
        return Ok(());
    }
    let mut stmt = tx.prepare_cached(
        "INSERT OR REPLACE INTO project_memory (project_key, summary, learnings, difficulties, updated_at) VALUES (?1,?2,?3,?4,?5)",
    )?;
    stmt.execute(params![
        project,
        summary,
        learnings_json,
        difficulties_json,
        updated_at as i64
    ])?;
    Ok(())
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod engine_tests;

/// Scoped forget: only the derived project summary row may go. Kept beside the code it guards because the
/// rest of the memory tests live in `tests.rs`.
#[cfg(test)]
mod forget_tests {
    use super::*;
    use crate::model::Agent;

    fn event(session: &str, project: &str, kind: Kind, ts: u64) -> AgentEvent {
        let mut e = AgentEvent::new(Agent::Claude, session, ts, kind);
        e.project = Some(project.to_owned());
        e
    }

    fn remember(m: &Memory, session: &str, project: &str) {
        m.observe(&event(session, project, Kind::Prompt, 10));
        m.observe(&event(session, project, Kind::TurnEnd, 20));
    }

    fn count(m: &Memory, table: &str) -> i64 {
        m.conn.lock().unwrap().query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn forgetting_one_project_removes_only_its_summary() {
        let m = Memory::open_in_memory().unwrap();
        remember(&m, "sess-alpha", "C:/w/Alpha");
        remember(&m, "sess-beta", "C:/w/Beta");
        m.aether_add_turn("user", "hola", 30).unwrap();
        assert_eq!((count(&m, "project_memory"), count(&m, "session_records"), count(&m, "aether_turns")), (2, 2, 1));

        assert!(m.forget_project("C:/w/Alpha").unwrap());

        assert!(m.project("C:/w/Alpha").is_none(), "the forgotten project is gone");
        let kept = m.project("C:/w/Beta").expect("the other project is untouched");
        assert!(kept.summary.starts_with("1 sessions recorded, 1 turns; agents: claude"), "{}", kept.summary);
        assert_eq!((count(&m, "project_memory"), count(&m, "session_records"), count(&m, "aether_turns")), (1, 2, 1),
            "only the summary row goes: session records and the AETHER conversation are different data");
        assert!(m.session("sess-alpha").is_some(), "session metadata is not memory of a project and is not dropped here");
        assert_eq!(m.aether_turns(10).len(), 1);
    }

    #[test]
    fn forgetting_a_project_nothing_knows_about_removes_nothing() {
        let m = Memory::open_in_memory().unwrap();
        assert!(!m.forget_project("C:/w/Nope").unwrap(), "nothing stored means nothing removed");
        remember(&m, "sess-alpha", "C:/w/Alpha");
        assert!(!m.forget_project("C:/w/Nope").unwrap());
        assert!(m.project("C:/w/Alpha").is_some());
    }

    #[test]
    fn forgetting_accepts_the_same_path_spellings_the_rest_of_memory_uses() {
        let m = Memory::open_in_memory().unwrap();
        remember(&m, "sess-alpha", "C:/w/Alpha");
        let variant = if cfg!(windows) { "c:\\w\\alpha\\" } else { "C:/w/Alpha/" };
        assert!(m.forget_project(variant).unwrap(), "a Windows path and its case/slash variant name the same project");
        assert!(m.project("C:/w/Alpha").is_none());
    }

    #[test]
    fn forgetting_one_project_never_touches_the_audit_log_or_the_saved_settings() {
        let m = Memory::open_in_memory().unwrap();
        remember(&m, "sess-alpha", "C:/w/Alpha");
        m.set_settings(&AutonomySettings::default(), 40).unwrap();
        let before = (count(&m, "action_audit_log"), count(&m, "jarvis_settings"));
        assert_eq!(before, (1, 1));
        assert!(m.forget_project("C:/w/Alpha").unwrap());
        assert_eq!((count(&m, "action_audit_log"), count(&m, "jarvis_settings")), before,
            "the audit log records what the user authorized and is never a memory target");
        assert_eq!(m.audit_list(10).len(), 1);
    }

    #[test]
    fn a_forget_key_that_matches_nothing_removes_nothing_even_when_it_looks_like_sql() {
        let m = Memory::open_in_memory().unwrap();
        remember(&m, "sess-alpha", "C:/w/Alpha");
        for key in ["C:/w/Nope", "' OR 1=1 --", "'; DROP TABLE project_memory; --", "%", "_"] {
            assert!(!m.forget_project(key).unwrap(), "{key} matches nothing");
            assert_eq!(count(&m, "project_memory"), 1, "{key} removes nothing");
        }
        assert!(m.project("C:/w/Alpha").is_some());
    }

    #[test]
    fn gentle_shell_profiles_and_selected_profile_persist_across_reopen() {
        let dir = std::env::temp_dir().join(format!("radar-gentle-mem-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("radar_memory.db");
        {
            let m = Memory::open(&db).unwrap();
            assert!(m.remembered_gentle_profiles().is_empty());
            let seeded = m.seed_gentle_profiles().unwrap();
            let names: Vec<&str> = seeded.iter().map(|p| p.name.as_str()).collect();
            assert_eq!(names, ["gemini-anthropic-mix", "gemini-deepseek-mix", "gemini-only", "gemini-openai-mix", "opencode-go-deepseek-flash"]);
            m.set_selected_gentle_profile(Some("claude+gemini")).unwrap();
            assert_eq!(m.selected_gentle_profile().as_deref(), Some("gemini-anthropic-mix"));
        }
        {
            let reopened = Memory::open(&db).unwrap();
            let remembered = reopened.remembered_gentle_profiles();
            let names: Vec<&str> = remembered.iter().map(|p| p.name.as_str()).collect();
            assert_eq!(names, ["gemini-anthropic-mix", "gemini-deepseek-mix", "gemini-only", "gemini-openai-mix", "opencode-go-deepseek-flash"]);
            assert_eq!(reopened.selected_gentle_profile().as_deref(), Some("gemini-anthropic-mix"));
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct GentleProfilesRow {
    #[serde(default)]
    selected: Option<String>,
    #[serde(default)]
    profiles: Vec<crate::terminal::gentle_profiles::ProfileInfo>,
}

fn read_gentle_profiles_row(conn: &Connection) -> GentleProfilesRow {
    let raw = conn
        .query_row("SELECT value FROM jarvis_settings WHERE key = 'gentle_profiles'", [], |r| r.get::<_, String>(0))
        .optional()
        .ok()
        .flatten();
    let Some(mut row) = raw.and_then(|v| serde_json::from_str::<GentleProfilesRow>(&v).ok()) else {
        return GentleProfilesRow::default();
    };
    row.profiles.retain(|p| crate::terminal::gentle_profiles::validate_name(crate::terminal::gentle_profiles::canonical_name(&p.name)).is_ok());
    for p in &mut row.profiles {
        p.name = crate::terminal::gentle_profiles::canonical_name(&p.name).to_owned();
        p.orchestrator_model = p.orchestrator_model.as_deref().map(crate::terminal::gentle_profiles::canonical_model);
        p.worker_model = p.worker_model.as_deref().map(crate::terminal::gentle_profiles::canonical_model);
    }
    row.profiles.sort_by(|a, b| a.name.cmp(&b.name));
    row.profiles.dedup_by(|a, b| a.name == b.name);
    row.selected = row
        .selected
        .as_deref()
        .map(crate::terminal::gentle_profiles::canonical_name)
        .filter(|s| crate::terminal::gentle_profiles::validate_name(s).is_ok())
        .map(str::to_owned);
    row
}

#[cfg(test)]
mod worktree_read_tests {
    use super::*;

    #[test]
    fn linked_worktree_read_grant_is_exact_and_survives_reopen_without_changing_roots() {
        let dir = std::env::temp_dir().join(format!("aether-worktree-read-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("radar_memory.db");
        {
            let m = Memory::open(&db).unwrap();
            m.aether_add_worktree_read("C:/repo-worktrees/one", "C:/repo").unwrap();
            assert_eq!(m.aether_worktree_read_owner("C:/repo-worktrees/one").as_deref(), Some("C:/repo"));
            assert_eq!(m.aether_worktree_read_owner("C:/repo-worktrees/one/child"), None);
            assert!(m.aether_add_worktree_read("C:/repo-worktrees/one", "C:/other").is_err());
        }
        let reopened = Memory::open(&db).unwrap();
        assert_eq!(reopened.aether_worktree_read_owner("C:/repo-worktrees/one").as_deref(), Some("C:/repo"));
        assert!(reopened.aether_roots().is_empty());
        drop(reopened);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod perf_tests {
    use super::autonomy::{Preset, Scope};
    use super::*;
    use crate::model::Agent;

    #[test]
    fn file_backed_memory_enables_wal_and_tuned_pragmas_with_secure_delete() {
        let dir = std::env::temp_dir().join(format!("aether-wal-pragma-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join(DB_FILE);
        {
            let m = Memory::open(&db).unwrap();
            let conn = m.conn.lock().unwrap();
            let journal: String = conn
                .query_row("PRAGMA journal_mode", [], |r| r.get(0))
                .unwrap();
            let sync_mode: i64 = conn
                .query_row("PRAGMA synchronous", [], |r| r.get(0))
                .unwrap();
            let secure_del: i64 = conn
                .query_row("PRAGMA secure_delete", [], |r| r.get(0))
                .unwrap();
            let temp_store: i64 = conn
                .query_row("PRAGMA temp_store", [], |r| r.get(0))
                .unwrap();
            let cache_size: i64 = conn
                .query_row("PRAGMA cache_size", [], |r| r.get(0))
                .unwrap();
            assert_eq!(journal.to_ascii_lowercase(), "wal");
            assert_eq!(sync_mode, 1, "synchronous = NORMAL");
            assert_eq!(secure_del, 1, "secure_delete must stay ON");
            assert_eq!(temp_store, 2, "temp_store = MEMORY");
            assert_eq!(cache_size, -16384, "cache_size = -16384");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn autonomy_cache_reuses_reads_and_invalidates_on_local_and_external_mutations() {
        let dir =
            std::env::temp_dir().join(format!("aether-autonomy-cache-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join(DB_FILE);
        let proj = r"C:\work\cached-proj";
        {
            let m = Memory::open(&db).unwrap();
            let on = AutonomySettings {
                enabled: true,
                ..Default::default()
            };
            let dev = Preset::Dev.flags();
            m.set_autonomy(&Scope::Global, on, "test", 1).unwrap();
            m.set_autonomy(&Scope::Project(proj.into()), dev, "test", 2)
                .unwrap();

            // First reads populate both global and overrides slots.
            assert_eq!(m.effective_autonomy_for(Some(proj)), dev);
            let loads_after_warm = m.autonomy_db_loads();
            assert!(loads_after_warm >= 2);

            // Repeated reads must hit the cache with zero additional DB loads.
            for _ in 0..8 {
                assert_eq!(m.effective_autonomy_for(Some(proj)), dev);
                assert_eq!(
                    m.effective_autonomy_for(Some(r"C:\work\cached-proj\src")),
                    dev
                );
                assert_eq!(m.effective_autonomy_for(None), on);
                assert_eq!(m.settings(), on);
                assert_eq!(m.autonomy_overrides().unwrap().len(), 1);
            }
            assert_eq!(
                m.autonomy_db_loads(),
                loads_after_warm,
                "repeated reads must hit cache"
            );

            // Local mutation through Memory invalidates immediately.
            let strict = AutonomySettings::default();
            m.set_autonomy(&Scope::Project(proj.into()), strict, "test", 3)
                .unwrap();
            assert_eq!(m.effective_autonomy_for(Some(proj)), strict);
            assert!(m.autonomy_db_loads() > loads_after_warm);

            // External connection mutation invalidates via PRAGMA data_version.
            let other = Memory::open(&db).unwrap();
            other.autonomy_emergency_stop(4).unwrap();
            assert_eq!(m.settings().enabled, false);
            assert_eq!(
                m.effective_autonomy_for(Some(proj)),
                AutonomySettings::default()
            );
            assert!(m.autonomy_overrides().unwrap().is_empty());
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn flush_reuses_learnings_when_modified_files_unchanged_and_rebuilds_when_new_file_touched() {
        let m = Memory::open_in_memory().unwrap();
        let make = |sid: &str, kind: Kind, ts: u64, tool: Option<&str>, detail: Option<&str>| {
            let mut e = AgentEvent::new(Agent::Claude, sid, ts, kind);
            e.project = Some("C:/w/PerfProj".into());
            e.tool = tool.map(str::to_owned);
            e.detail = detail.map(str::to_owned);
            e
        };
        m.observe(&make(
            "s1",
            Kind::ToolStart,
            10,
            Some("Edit"),
            Some("src/core.rs"),
        ));
        m.observe(&make("s1", Kind::TurnEnd, 20, None, None));
        m.observe(&make("s1", Kind::TurnEnd, 30, None, None));
        let p = m.project("C:/w/PerfProj").unwrap();
        assert!(
            p.summary
                .starts_with("1 sessions recorded, 2 turns; agents: claude"),
            "{}",
            p.summary
        );
        assert!(p.learnings.is_empty());

        m.observe(&make(
            "s2",
            Kind::ToolStart,
            40,
            Some("Edit"),
            Some("src/core.rs"),
        ));
        m.observe(&make("s2", Kind::TurnEnd, 50, None, None));
        let p = m.project("C:/w/PerfProj").unwrap();
        assert!(
            p.summary
                .starts_with("2 sessions recorded, 3 turns; agents: claude"),
            "{}",
            p.summary
        );
        assert_eq!(
            p.learnings,
            vec!["src/core.rs was modified in 2 different sessions".to_owned()]
        );
    }

    #[test]
    fn agent_digest_session_recent_index_and_wal_read_conn_avoid_write_lock_stalls() {
        let dir = std::env::temp_dir().join(format!("aether-wal-ro-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join(DB_FILE);
        {
            let m = Memory::open(&db).unwrap();
            assert!(m.read_conn.is_some(), "file-backed Memory must open a dedicated WAL read_conn");
            assert!(Memory::open_in_memory().unwrap().read_conn.is_none(), ":memory: must fall back to self.conn");

            // Confirm additive composite index exists and is used by session-scoped digest reads.
            let has_idx: i64 = m.read_lock().unwrap()
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'agent_digest_session_recent'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(has_idx, 1, "agent_digest_session_recent index must exist");
            let plan: String = m.read_lock().unwrap()
                .query_row(
                    "EXPLAIN QUERY PLAN SELECT id FROM agent_digest WHERE session_id = ?1 ORDER BY timestamp_ms DESC, id DESC LIMIT ?2",
                    params!["s1", 50i64],
                    |r| r.get(3),
                )
                .unwrap();
            assert!(plan.contains("agent_digest_session_recent"), "query plan must use composite index: {plan}");

            // Seed data and prove read queries do NOT block while the writer mutex (`self.conn`) is held.
            let mut e = AgentEvent::new(Agent::Claude, "sess-concurrent", 100, Kind::TurnEnd);
            e.project = Some("C:/w/ReadConnProj".into());
            m.observe(&e);

            let _writer_guard = m.conn.lock().unwrap();
            let sess = m.session("sess-concurrent").expect("read_conn reads while conn is locked");
            assert_eq!(sess.session_id, "sess-concurrent");
            let proj = m.project("C:/w/ReadConnProj").expect("project read via read_conn while conn is locked");
            assert!(proj.summary.contains("1 sessions recorded"));
            let _ = m.agent_digest_status_batch(&["sess-concurrent"]);
            drop(_writer_guard);

            // Privacy clear (VACUUM + WAL truncate) still succeeds cleanly with read_conn present.
            m.clear().unwrap();
            assert!(m.session("sess-concurrent").is_none());
            assert!(m.agent_digest_status_batch(&["sess-concurrent"]).is_empty());
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
