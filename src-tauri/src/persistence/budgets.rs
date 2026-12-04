//! Budgets (C3): spending caps by scope, and the pure evaluator that says how close a scope is to its cap.
//!
//! Scopes: `global_daily_usd`, `project_daily_usd` (per project folder), `mission_max_usd` and `mission_max_tokens`
//! (per mission id). Every set or clear is audited in the same transaction as the write: no log, no change.
//!
//! «Daily» is the rolling last 24 hours before `now`, not the local calendar day: it needs no time zone and a cap
//! never resets by itself at an arbitrary midnight. A mission's caps cover everything the mission ever used.
//! USD caps count only priced rows, so when some rows are unpriced the figure is a lower bound (`lower_bound`);
//! token caps count tokens (input + output; cached input is part of input, never added twice).
// No production caller until the launch gate (T2) and `/budget` (T3); the tests exercise every item.
#![allow(dead_code)]
use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use super::usage_ledger::{LedgerScope, Totals};
use super::Memory;

pub const INVALID_BUDGET: &str = "tope no válido: usa una cantidad positiva y un proyecto o misión reconocible";
const UNAVAILABLE: &str = "los topes no están disponibles";
/// Caps stored at once; changing an existing one is always allowed.
pub const MAX_BUDGETS: i64 = 500;
const MAX_KEY_CHARS: usize = 512;
const MAX_USD: f64 = 1_000_000.0;
const MAX_TOKENS: f64 = 1.0e12;
/// Rolling window of the «daily» caps.
pub const DAY_MS: u64 = 86_400_000;

pub(super) const TABLE: &str = "
CREATE TABLE IF NOT EXISTS budgets (
  kind TEXT NOT NULL CHECK(kind IN ('global_daily_usd','project_daily_usd','mission_max_usd','mission_max_tokens')),
  scope_key TEXT NOT NULL,
  cap REAL NOT NULL CHECK(cap > 0),
  updated_ms INTEGER NOT NULL,
  PRIMARY KEY (kind, scope_key)
);
";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetKind { GlobalDailyUsd, ProjectDailyUsd, MissionMaxUsd, MissionMaxTokens }

impl BudgetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GlobalDailyUsd => "global_daily_usd", Self::ProjectDailyUsd => "project_daily_usd",
            Self::MissionMaxUsd => "mission_max_usd", Self::MissionMaxTokens => "mission_max_tokens",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        [Self::GlobalDailyUsd, Self::ProjectDailyUsd, Self::MissionMaxUsd, Self::MissionMaxTokens].into_iter().find(|k| k.as_str() == word.trim())
    }

    fn is_tokens(self) -> bool { self == Self::MissionMaxTokens }
    fn is_global(self) -> bool { self == Self::GlobalDailyUsd }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Level { Ok, Warning, Exceeded }

/// A cap and where it stands. `spent` is USD for USD caps and tokens for token caps; `None` when nothing priced was
/// used yet (so there is no figure, which is not zero).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetCheck {
    pub kind: BudgetKind,
    pub scope_key: String,
    pub cap: f64,
    pub spent: Option<f64>,
    pub level: Level,
    /// A USD cap whose scope has rows with no price: the real spend is at least `spent`, perhaps more.
    pub lower_bound: bool,
}

/// One stored cap.
#[derive(Clone, Debug, PartialEq)]
pub struct Budget { pub kind: BudgetKind, pub scope_key: String, pub cap: f64, pub updated_ms: u64 }

/// Whole millionths, so 80 % of a cap is compared exactly and not through float rounding.
fn micro(v: f64) -> u128 { (v * 1_000_000.0).round().max(0.0) as u128 }

/// Pure: where `totals` stand against `cap` (80 % and above warns, 100 % and above is exceeded).
pub fn evaluate(kind: BudgetKind, scope_key: &str, cap: f64, totals: &Totals) -> BudgetCheck {
    let spent = if kind.is_tokens() { Some((totals.input + totals.output) as f64) } else { totals.usd_known };
    let level = match spent {
        None => Level::Ok,
        Some(s) => {
            let (spent, cap) = if kind.is_tokens() { (s as u128 * 1_000_000, micro(cap)) } else { (micro(s), micro(cap)) };
            if spent >= cap { Level::Exceeded } else if spent * 100 >= cap * 80 { Level::Warning } else { Level::Ok }
        }
    };
    BudgetCheck { kind, scope_key: scope_key.to_owned(), cap, spent, level, lower_bound: !kind.is_tokens() && totals.unpriced_rows > 0 }
}

fn scope_key_of(kind: BudgetKind, key: Option<&str>) -> Result<String, String> {
    if kind.is_global() { return if key.is_none() { Ok(String::new()) } else { Err(INVALID_BUDGET.to_owned()) }; }
    let key = key.map(str::trim).filter(|k| !k.is_empty() && k.chars().count() <= MAX_KEY_CHARS && !k.chars().any(char::is_control))
        .ok_or_else(|| INVALID_BUDGET.to_owned())?;
    Ok(if kind == BudgetKind::ProjectDailyUsd { crate::assistant::norm(key) } else { key.to_owned() })
}

fn valid_cap(kind: BudgetKind, cap: f64) -> bool {
    cap.is_finite() && cap > 0.0 && cap <= if kind.is_tokens() { MAX_TOKENS } else { MAX_USD } && (!kind.is_tokens() || cap.fract() == 0.0)
}

fn kind_of(s: &str) -> rusqlite::Result<BudgetKind> { BudgetKind::parse(s).ok_or(rusqlite::Error::InvalidQuery) }

impl Memory {
    /// Sets (or replaces) a cap, audited in the same step. A refused input changes nothing, audit included.
    pub fn budget_set(&self, kind: BudgetKind, key: Option<&str>, cap: f64, origin: &str, now_ms: u64) -> Result<(), String> {
        let scope_key = scope_key_of(kind, key)?;
        if !valid_cap(kind, cap) { return Err(INVALID_BUDGET.to_owned()); }
        let unavailable = |_| UNAVAILABLE.to_owned();
        let mut conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        let tx = conn.transaction().map_err(unavailable)?;
        let before: Option<f64> = tx.query_row("SELECT cap FROM budgets WHERE kind = ?1 AND scope_key = ?2", params![kind.as_str(), scope_key], |r| r.get(0))
            .optional().map_err(unavailable)?;
        if before.is_none() {
            let count: i64 = tx.query_row("SELECT COUNT(*) FROM budgets", [], |r| r.get(0)).map_err(unavailable)?;
            if count >= MAX_BUDGETS { return Err(INVALID_BUDGET.to_owned()); }
        }
        let payload = serde_json::json!({ "kind": kind.as_str(), "scope": scope_key, "origin": origin, "before": before, "after": cap });
        // Audit first: if the log cannot be written the transaction is dropped and nothing changes.
        tx.execute(
            "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,'budget_set',NULL,?3,1,'ok')",
            params![uuid::Uuid::new_v4().to_string(), now_ms as i64, super::agent_digest::store_redact(&payload.to_string())],
        ).map_err(unavailable)?;
        tx.execute(
            "INSERT INTO budgets (kind, scope_key, cap, updated_ms) VALUES (?1,?2,?3,?4) \
             ON CONFLICT(kind, scope_key) DO UPDATE SET cap = excluded.cap, updated_ms = excluded.updated_ms",
            params![kind.as_str(), scope_key, cap, now_ms as i64],
        ).map_err(unavailable)?;
        tx.commit().map_err(unavailable)
    }

    /// Removes a cap, audited in the same step. `Ok(false)` when there was none: nothing is written, nothing audited.
    pub fn budget_clear(&self, kind: BudgetKind, key: Option<&str>, origin: &str, now_ms: u64) -> Result<bool, String> {
        let scope_key = scope_key_of(kind, key)?;
        let unavailable = |_| UNAVAILABLE.to_owned();
        let mut conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        let tx = conn.transaction().map_err(unavailable)?;
        let before: Option<f64> = tx.query_row("SELECT cap FROM budgets WHERE kind = ?1 AND scope_key = ?2", params![kind.as_str(), scope_key], |r| r.get(0))
            .optional().map_err(unavailable)?;
        let Some(before) = before else { return Ok(false) };
        let payload = serde_json::json!({ "kind": kind.as_str(), "scope": scope_key, "origin": origin, "before": before, "after": null });
        tx.execute(
            "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,'budget_clear',NULL,?3,1,'ok')",
            params![uuid::Uuid::new_v4().to_string(), now_ms as i64, super::agent_digest::store_redact(&payload.to_string())],
        ).map_err(unavailable)?;
        tx.execute("DELETE FROM budgets WHERE kind = ?1 AND scope_key = ?2", params![kind.as_str(), scope_key]).map_err(unavailable)?;
        tx.commit().map_err(unavailable)?;
        Ok(true)
    }

    /// Every stored cap, sorted by kind and scope.
    pub fn budget_list(&self) -> Result<Vec<Budget>, String> {
        let conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        let mut stmt = conn.prepare("SELECT kind, scope_key, cap, updated_ms FROM budgets ORDER BY kind, scope_key LIMIT ?1").map_err(|_| UNAVAILABLE.to_owned())?;
        let rows = stmt.query_map([MAX_BUDGETS], |r| Ok(Budget { kind: kind_of(&r.get::<_, String>(0)?)?, scope_key: r.get(1)?, cap: r.get(2)?, updated_ms: r.get::<_, i64>(3)?.max(0) as u64 }))
            .map_err(|_| UNAVAILABLE.to_owned())?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|_| UNAVAILABLE.to_owned())
    }

    /// The caps that apply to a launch in `project` / `mission` (the global one always), each against what its scope
    /// used: the last 24 h before `now_ms` for daily caps, everything for a mission's. Scopes without a cap are absent.
    pub fn budget_status(&self, project: Option<&str>, mission: Option<&str>, now_ms: u64) -> Result<Vec<BudgetCheck>, String> {
        let day_start = now_ms.saturating_sub(DAY_MS);
        let project = project.map(|p| crate::assistant::norm(p.trim())).filter(|p| !p.is_empty());
        let mission = mission.map(str::trim).filter(|m| !m.is_empty());
        let mut out = Vec::new();
        for b in self.budget_list()? {
            let scope = match b.kind {
                BudgetKind::GlobalDailyUsd => Some((LedgerScope::Global, day_start)),
                BudgetKind::ProjectDailyUsd => project.as_deref().filter(|p| *p == b.scope_key).map(|p| (LedgerScope::Project(p.to_owned()), day_start)),
                BudgetKind::MissionMaxUsd | BudgetKind::MissionMaxTokens => mission.filter(|m| *m == b.scope_key).map(|m| (LedgerScope::Mission(m.to_owned()), 0)),
            };
            if let Some((scope, since)) = scope { out.push(evaluate(b.kind, &b.scope_key, b.cap, &self.usage_totals(&scope, since)?)); }
        }
        Ok(out)
    }
}

/// What a launch has to know about the caps that apply to it: the sentence to show when one is reached, and the
/// notes that never block (a warning, a cost that is unknown). Empty when no cap says anything.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gate {
    /// `Some` when some cap is at 100 % or more: automatic launches ask instead, with this reason and how to adjust.
    pub exceeded: Option<String>,
    /// The 80 % warning and the «sin datos» note, ready to append to a reply or card.
    pub notes: Option<String>,
}

fn usd(v: f64) -> String { format!("US${v:.2}") }

/// A cap suggestion for the hint: twice the cap, without a useless decimal tail.
fn doubled(cap: f64) -> String {
    let v = format!("{:.2}", cap * 2.0);
    v.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn scope_words(c: &BudgetCheck, project: &str) -> String {
    match c.kind {
        BudgetKind::GlobalDailyUsd => "global".to_owned(),
        BudgetKind::ProjectDailyUsd => format!("proyecto {project}"),
        BudgetKind::MissionMaxUsd | BudgetKind::MissionMaxTokens => format!("misión {}", c.scope_key),
    }
}

/// «gastó US$2.51 de US$2.50 hoy (últimas 24 h)» / «usó 1200 de 1000 tokens en total».
fn used_words(c: &BudgetCheck) -> String {
    let spent = c.spent.unwrap_or(0.0);
    match c.kind {
        BudgetKind::GlobalDailyUsd | BudgetKind::ProjectDailyUsd =>
            format!("gastó {}{} de {} hoy (últimas 24 h)", if c.lower_bound { "al menos " } else { "" }, usd(spent), usd(c.cap)),
        BudgetKind::MissionMaxUsd => format!("gastó {}{} de {} en total", if c.lower_bound { "al menos " } else { "" }, usd(spent), usd(c.cap)),
        BudgetKind::MissionMaxTokens => format!("usó {} de {} tokens en total", spent as u64, c.cap as u64),
    }
}

fn hint(c: &BudgetCheck) -> String {
    match c.kind {
        BudgetKind::GlobalDailyUsd => format!("/budget set global {}", doubled(c.cap)),
        BudgetKind::ProjectDailyUsd => format!("/budget set project {}", doubled(c.cap)),
        BudgetKind::MissionMaxUsd => format!("/budget set mission {}", doubled(c.cap)),
        BudgetKind::MissionMaxTokens => format!("/budget set mission-tokens {}", (c.cap * 2.0) as u64),
    }
}

/// Pure: the gate for a launch given the checks that apply (`budget_status`). `project` names the project in words.
/// `ask_again` adds «o confirma esta vez», for launches that are about to ask; a launch the user typed already decided.
pub fn gate(checks: &[BudgetCheck], project: &str, ask_again: bool) -> Gate {
    let over: Vec<&BudgetCheck> = checks.iter().filter(|c| c.level == Level::Exceeded).collect();
    let exceeded = (!over.is_empty()).then(|| {
        let what = over.iter().map(|c| format!("{} {}", scope_words(c, project), used_words(c))).collect::<Vec<_>>().join("; ");
        let how = over.iter().map(|c| hint(c)).collect::<Vec<_>>().join(" o ");
        format!("Presupuesto agotado: {what}. Ajusta con {how}{}.", if ask_again { " o confirma esta vez" } else { "" })
    });
    let mut notes = Vec::new();
    let warned: Vec<String> = checks.iter().filter(|c| c.level == Level::Warning)
        .map(|c| format!("{} {}", scope_words(c, project), used_words(c))).collect();
    if !warned.is_empty() { notes.push(format!("Aviso de presupuesto (80 % o más): {}.", warned.join("; "))); }
    let blind: Vec<String> = checks.iter().filter(|c| !c.kind.is_tokens() && c.spent.is_none() && c.lower_bound).map(|c| scope_words(c, project)).collect();
    if !blind.is_empty() { notes.push(format!("Presupuesto en USD sin datos de costo ({}): el gasto real no se conoce; solo se cuentan los tokens.", blind.join(", "))); }
    Gate { exceeded, notes: (!notes.is_empty()).then(|| notes.join(" ")) }
}

/// Pure: the one compact line AETHER's World carries, only when some cap is at Warning or Exceeded (`None` otherwise,
/// so a World without caps, or with all of them Ok, stays byte for byte as it was).
pub fn world_line(checks: &[BudgetCheck]) -> Option<String> {
    let parts: Vec<String> = checks.iter().filter(|c| c.level != Level::Ok).map(|c| {
        let scope = match c.kind {
            BudgetKind::GlobalDailyUsd => "global".to_owned(),
            BudgetKind::ProjectDailyUsd => format!("proyecto {}", c.scope_key.rsplit('/').next().unwrap_or(&c.scope_key)),
            BudgetKind::MissionMaxUsd | BudgetKind::MissionMaxTokens => format!("misión {}", c.scope_key),
        };
        let spent = c.spent.unwrap_or(0.0);
        let pct = if c.cap > 0.0 { (spent / c.cap * 100.0).floor() as u64 } else { 0 };
        let what = if c.kind.is_tokens() { format!("{} de {} tokens", spent as u64, c.cap as u64) } else { format!("{} de {}", usd(spent), usd(c.cap)) };
        format!("{scope} {} ({pct} %, {what})", if c.level == Level::Exceeded { "agotado" } else { "al 80 % o más" })
    }).collect();
    (!parts.is_empty()).then(|| format!("Presupuesto: {}. Lanzamientos automáticos se frenan al agotarse.\n", parts.join("; ")))
}

impl Memory {
    /// Every cap, each against its own scope, now. For the World line: no launch target is needed.
    pub fn budget_overview(&self, now_ms: u64) -> Result<Vec<BudgetCheck>, String> {
        let day_start = now_ms.saturating_sub(DAY_MS);
        let mut out = Vec::new();
        for b in self.budget_list()? {
            let (scope, since) = match b.kind {
                BudgetKind::GlobalDailyUsd => (LedgerScope::Global, day_start),
                BudgetKind::ProjectDailyUsd => (LedgerScope::Project(b.scope_key.clone()), day_start),
                BudgetKind::MissionMaxUsd | BudgetKind::MissionMaxTokens => (LedgerScope::Mission(b.scope_key.clone()), 0),
            };
            out.push(evaluate(b.kind, &b.scope_key, b.cap, &self.usage_totals(&scope, since)?));
        }
        Ok(out)
    }
}
