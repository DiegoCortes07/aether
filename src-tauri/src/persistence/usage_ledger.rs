//! Usage ledger (C3): one row per model call or per session reading that carried token counts, attributed to a
//! project and, when the folder belongs to a launched mission, to that mission. Counts and money only: no prompt,
//! answer or key. Writes are idempotent by a caller-supplied `dedupe_key`, so re-reading a JSONL adds nothing.
//!
//! Money is `NULL` when no verified price exists (never an invented 0): totals sum only the priced rows and say how
//! many rows were left out, so «costo: sin datos» and «al menos X» are both expressible.
//! Retention: the newest `MAX_ROWS` rows are kept; older ones go in the same step as the insert that overflows.
// No production reader until the `/budget` command and the launch gate land (T2, T3); the tests exercise every item.
#![allow(dead_code)]
use rusqlite::{params, Connection};

use super::Memory;
use crate::assistant::usage::Usage;

pub const INVALID_ROW: &str = "fila de uso no válida";
const UNAVAILABLE: &str = "el registro de uso no está disponible";
/// Rows kept (newest first). At ~100 bytes a row this bounds the table near 5 MB.
pub const MAX_ROWS: i64 = 50_000;
const MAX_TEXT_CHARS: usize = 512;

const TABLE: &str = "
CREATE TABLE IF NOT EXISTS usage_ledger (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ts_ms INTEGER NOT NULL,
  source TEXT NOT NULL CHECK(source IN ('aether_chat','claude','codex','opencode','agy','gentle_shell')),
  project_key TEXT,
  mission_id TEXT,
  session_id TEXT NOT NULL,
  provider TEXT NOT NULL,
  model TEXT NOT NULL,
  input_tokens INTEGER NOT NULL,
  cached_input_tokens INTEGER NOT NULL,
  output_tokens INTEGER NOT NULL,
  estimated_usd REAL,
  pricing_source TEXT NOT NULL CHECK(pricing_source IN ('provider_reported','local_table','unknown')),
  dedupe_key TEXT NOT NULL UNIQUE,
  CHECK((estimated_usd IS NULL) = (pricing_source = 'unknown'))
);
CREATE INDEX IF NOT EXISTS usage_ledger_by_project ON usage_ledger(project_key, ts_ms);
CREATE INDEX IF NOT EXISTS usage_ledger_by_mission ON usage_ledger(mission_id, ts_ms);
";

/// Idempotent: safe to run on every open.
pub(super) fn init(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(TABLE).map_err(|e| e.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source { AetherChat, Claude, Codex, Opencode, Agy, GentleShell }

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AetherChat => "aether_chat", Self::Claude => "claude", Self::Codex => "codex",
            Self::Opencode => "opencode", Self::Agy => "agy", Self::GentleShell => "gentle_shell",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PricingSource { ProviderReported, LocalTable, Unknown }

impl PricingSource {
    pub fn as_str(self) -> &'static str {
        match self { Self::ProviderReported => "provider_reported", Self::LocalTable => "local_table", Self::Unknown => "unknown" }
    }
}

/// One ledger row as written. `estimated_usd` is `Some` exactly when `pricing_source` is not `Unknown`.
#[derive(Clone, Debug, PartialEq)]
pub struct UsageRow {
    pub ts_ms: u64,
    pub source: Source,
    /// Folder (stored `assistant::norm`-alized); `None` when the layer that wrote it did not know the project.
    pub project_key: Option<String>,
    pub mission_id: Option<String>,
    pub session_id: String,
    pub provider: String,
    pub model: String,
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub output_tokens: u64,
    pub estimated_usd: Option<f64>,
    pub pricing_source: PricingSource,
    pub dedupe_key: String,
}

impl UsageRow {
    /// A direct API call of AETHER. The call layer knows neither project nor mission, so both stay `None`; the price
    /// comes from the local table and is `NULL` + `unknown` when the model or a count is missing. The key is fresh:
    /// every call is its own event, there is no file to re-read.
    pub fn from_api_call(provider: &str, model: &str, ts_ms: u64, usage: &Usage) -> Self {
        let usd = crate::assistant::pricing::cost_micro_usd(provider, model, usage).map(|micro| micro as f64 / 1_000_000.0);
        Self {
            ts_ms, source: Source::AetherChat, project_key: None, mission_id: None,
            session_id: "aether".to_owned(), provider: provider.to_owned(), model: model.to_owned(),
            input_tokens: usage.input.unwrap_or(0), cached_input_tokens: usage.cache_read.unwrap_or(0),
            output_tokens: usage.output.unwrap_or(0), estimated_usd: usd,
            pricing_source: if usd.is_some() { PricingSource::LocalTable } else { PricingSource::Unknown },
            dedupe_key: format!("aether_chat|{}", uuid::Uuid::new_v4()),
        }
    }
}

/// Which rows a total covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LedgerScope { Global, Project(String), Mission(String) }

/// What a scope used since an instant. `usd_known` sums only priced rows and is `None` when no row is priced.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Totals {
    pub input: u64,
    pub cached: u64,
    pub output: u64,
    pub usd_known: Option<f64>,
    pub unpriced_rows: u64,
    pub rows: u64,
}

fn clamp(n: u64) -> i64 { i64::try_from(n).unwrap_or(i64::MAX) }

fn text_ok(s: &str) -> bool { !s.is_empty() && s.chars().count() <= MAX_TEXT_CHARS && !s.chars().any(char::is_control) }

impl Memory {
    /// Adds one row. `Ok(true)` when inserted, `Ok(false)` when its `dedupe_key` was already there (nothing changes).
    pub fn usage_record(&self, row: &UsageRow) -> Result<bool, String> {
        self.usage_record_capped(row, MAX_ROWS)
    }

    pub(super) fn usage_record_capped(&self, row: &UsageRow, keep: i64) -> Result<bool, String> {
        let priced = row.estimated_usd.is_some();
        let money_ok = row.estimated_usd.map_or(true, |v| v.is_finite() && v >= 0.0);
        let optional_ok = |v: &Option<String>| v.as_deref().map_or(true, text_ok);
        if !text_ok(&row.session_id) || !text_ok(&row.dedupe_key) || !text_ok(&row.provider) || row.model.chars().count() > MAX_TEXT_CHARS
            || row.model.chars().any(char::is_control) || !optional_ok(&row.project_key) || !optional_ok(&row.mission_id)
            || !money_ok || priced == (row.pricing_source == PricingSource::Unknown) {
            return Err(INVALID_ROW.to_owned());
        }
        let project = row.project_key.as_deref().map(crate::assistant::norm);
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn.transaction().map_err(|_| UNAVAILABLE.to_owned())?;
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO usage_ledger (ts_ms, source, project_key, mission_id, session_id, provider, model, input_tokens, cached_input_tokens, output_tokens, estimated_usd, pricing_source, dedupe_key) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
            params![clamp(row.ts_ms), row.source.as_str(), project, row.mission_id, row.session_id, row.provider, row.model,
                clamp(row.input_tokens), clamp(row.cached_input_tokens), clamp(row.output_tokens), row.estimated_usd,
                row.pricing_source.as_str(), row.dedupe_key],
        ).map_err(|_| UNAVAILABLE.to_owned())?;
        if inserted == 1 {
            // Ids only grow, so «the newest `keep`» is every id above the last one minus `keep`.
            tx.execute("DELETE FROM usage_ledger WHERE id <= last_insert_rowid() - ?1", [keep]).map_err(|_| UNAVAILABLE.to_owned())?;
        }
        tx.commit().map_err(|_| UNAVAILABLE.to_owned())?;
        Ok(inserted == 1)
    }

    /// Totals of `scope` for rows at or after `since_ms`.
    pub fn usage_totals(&self, scope: &LedgerScope, since_ms: u64) -> Result<Totals, String> {
        let (filter, key): (&str, Option<String>) = match scope {
            LedgerScope::Global => ("?2 IS NULL", None),
            LedgerScope::Project(p) => ("project_key = ?2", Some(crate::assistant::norm(p.trim()))),
            LedgerScope::Mission(m) => ("mission_id = ?2", Some(m.trim().to_owned())),
        };
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.query_row(
            &format!("SELECT COUNT(*), COALESCE(SUM(input_tokens),0), COALESCE(SUM(cached_input_tokens),0), COALESCE(SUM(output_tokens),0), \
                COUNT(estimated_usd), SUM(estimated_usd) FROM usage_ledger WHERE ts_ms >= ?1 AND {filter}"),
            params![clamp(since_ms), key],
            |r| {
                let n = |i: usize| r.get::<_, i64>(i).map(|v| v.max(0) as u64);
                let (rows, priced) = (n(0)?, n(4)?);
                Ok(Totals { rows, input: n(1)?, cached: n(2)?, output: n(3)?,
                    usd_known: if priced > 0 { r.get::<_, Option<f64>>(5)? } else { None }, unpriced_rows: rows - priced })
            },
        ).map_err(|_| UNAVAILABLE.to_owned())
    }

    /// The newest mission whose worktree is `folder` or contains it (both `norm`-alized).
    pub fn mission_for_folder(&self, folder: &str) -> Option<String> {
        let folder = crate::assistant::norm(folder.trim());
        if folder.is_empty() { return None; }
        self.mission_briefs().into_iter().find(|b| {
            let tree = crate::assistant::norm(b.worktree.trim());
            !tree.is_empty() && (folder == tree || folder.strip_prefix(&tree).is_some_and(|rest| rest.starts_with('/')))
        }).map(|b| b.id)
    }

    /// Records the tokens an agent event carries, if any. Best effort like `observe`: `false` on a database failure.
    /// The event id is a fresh UUID at every read, so the key is derived from what identifies the call itself:
    /// session, time, kind, call id, model and the three counts. Re-reading the same JSONL therefore adds no row.
    pub(super) fn usage_from_event(&self, e: &crate::model::AgentEvent) -> bool {
        use crate::model::Agent;
        let Some(t) = e.tokens.as_ref().filter(|t| t.input.is_some() || t.output.is_some() || t.cached.is_some()) else { return true };
        let provider = serde_json::to_value(e.agent).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
        let source = if e.source.as_deref() == Some("gentle-shell") { Source::GentleShell } else {
            match e.agent {
                Agent::Claude => Source::Claude, Agent::Codex => Source::Codex, Agent::Opencode => Source::Opencode, Agent::Agy => Source::Agy,
                // DeepSeek writes its own priced spend; a row here would count it twice.
                Agent::Deepseek => return true,
            }
        };
        let project = e.project.as_deref().filter(|p| !p.trim().is_empty()).map(crate::assistant::norm);
        let mission = project.as_deref().and_then(|p| self.mission_for_folder(p));
        let model = e.model.clone().unwrap_or_default();
        let (input, output, cached) = (t.input.unwrap_or(0), t.output.unwrap_or(0), t.cached.unwrap_or(0));
        let row = UsageRow {
            ts_ms: e.ts, source, project_key: project, mission_id: mission, session_id: e.session_id.clone(),
            provider, model: model.clone(), input_tokens: input, cached_input_tokens: cached, output_tokens: output,
            // Subscription CLIs have no verified per-token price.
            estimated_usd: None, pricing_source: PricingSource::Unknown,
            dedupe_key: format!("{}|{}|{}|{:?}|{}|{}|{}|{}|{}", source.as_str(), e.session_id, e.ts, e.kind,
                e.call_id.as_deref().unwrap_or(""), model, input, output, cached),
        };
        self.usage_record(&row).is_ok()
    }
}
