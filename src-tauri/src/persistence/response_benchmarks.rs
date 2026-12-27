//! Response benchmarks: one row per answer, of AETHER's own chat or of an agent it watches, with who served it, how long it
//! took, how much it said and what it used. `/benchmarks` compares them by model, by agent and by provider.
//!
//! Counts, times and names only: no prompt, answer or key. What nobody reported is `NULL`, never 0. It is apart from
//! `usage_ledger` on purpose: that one feeds the budgets, call by call; this one describes whole answers and feeds nothing.
//!
//! An agent's answer goes from its prompt to the end of its turn, tools included, because that is what the person waits. It is
//! put together from the live events (`observe`) and what their adapter measured (`crate::measure`). A turn that was already
//! running when AETHER started has no known beginning, so it has no times.
//! Retention: the newest `MAX_ROWS` rows. `Memory::clear` keeps them, like the ledger; `delete_agent` takes that agent's.
use super::Memory;
use crate::assistant::{model_name, norm, pricing, usage::Usage};
use crate::measure::{AnswerShape, CallUsage, Measured};
use crate::model::{normalize_agent_id, Agent, AgentEvent, Kind, Status, TURN_ABORTED};
use rusqlite::{params, Connection};
use std::collections::{BTreeMap, HashMap};

const UNAVAILABLE: &str = "los benchmarks no están disponibles";
pub const MAX_ROWS: i64 = 50_000;
const MAX_TEXT_CHARS: usize = 512;
/// Turns followed at once; the one quiet for longest goes first.
const MAX_TURNS: usize = 512;
/// Calls one turn may add up. A longer one has no totals rather than wrong ones.
const MAX_CALLS: usize = 4_000;
/// What a program writes about a turn this long after its end still belongs to it: a hook ends a Claude Code turn before the
/// transcript's last line is read.
const LATE_MS: u64 = 5_000;
/// How long after a failure a program may try again and still be giving the same answer.
const RETRY_MS: u64 = 120_000;
/// Two prompts this close with nothing between them are one, reported twice.
const SAME_PROMPT_MS: u64 = 2_000;

pub(super) const TABLE: &str = "
CREATE TABLE IF NOT EXISTS response_benchmarks (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ended_ms INTEGER NOT NULL,
  origin TEXT NOT NULL CHECK(origin IN ('chat','agent')),
  program TEXT NOT NULL,
  engine TEXT,
  provider TEXT NOT NULL,
  model TEXT NOT NULL,
  effort TEXT,
  project_key TEXT,
  mission_id TEXT,
  session_id TEXT NOT NULL,
  actor TEXT,
  outcome TEXT NOT NULL CHECK(outcome IN ('ok','error','cancelled')),
  first_ms INTEGER,
  total_ms INTEGER,
  model_calls INTEGER,
  tool_calls INTEGER,
  input_tokens INTEGER,
  output_tokens INTEGER,
  cache_read_tokens INTEGER,
  cache_write_tokens INTEGER,
  cost_micro_usd INTEGER,
  cost_basis TEXT CHECK(cost_basis IN ('api','reported','list')),
  answer_chars INTEGER,
  answer_words INTEGER,
  answer_headings INTEGER,
  answer_list_items INTEGER,
  answer_code_blocks INTEGER,
  answer_tables INTEGER,
  dedupe_key TEXT NOT NULL UNIQUE,
  CHECK((cost_micro_usd IS NULL) = (cost_basis IS NULL))
);
CREATE INDEX IF NOT EXISTS response_benchmarks_by_time ON response_benchmarks(ended_ms);
";

/// Declares an enum stored as one word of a column.
macro_rules! word_enum {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $variant:ident = $word:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum $name { $($(#[$vdoc])* $variant),+ }
        impl $name {
            pub fn as_str(self) -> &'static str { match self { $(Self::$variant => $word),+ } }
            fn parse(word: &str) -> Option<Self> { match word { $($word => Some(Self::$variant),)+ _ => None } }
        }
    };
}

word_enum! {
    /// Whose answer it is. The two are never averaged together: a chat turn takes seconds and an agent's may take an hour.
    Origin { Chat = "chat", Agent = "agent" }
}
word_enum! { Outcome { Ok = "ok", Error = "error", Cancelled = "cancelled" } }
word_enum! {
    /// Where a cost comes from. Only `Api` was charged, to the user's own key.
    CostBasis {
        Api = "api",
        /// The program's own estimate.
        Reported = "reported",
        /// The public list price of the model.
        List = "list",
    }
}

/// One answer.
#[derive(Clone, Debug, PartialEq)]
pub struct ResponseRow {
    pub ended_ms: u64,
    pub origin: Origin,
    /// The program that produced it: `aether`, `claude-code`, `codex`, `gentle-shell`, `opencode`, `antigravity`, `deepseek`.
    pub program: String,
    /// The engine of the chat (`registry::EngineInfo::id`); an agent has none.
    pub engine: Option<String>,
    pub provider: String,
    /// As the program wrote it; empty when it did not say.
    pub model: String,
    pub effort: Option<String>,
    pub project_key: Option<String>,
    pub mission_id: Option<String>,
    pub session_id: String,
    /// The kind of sub-agent, when one answered.
    pub actor: Option<String>,
    pub outcome: Outcome,
    /// From the prompt to the first sign of an answer, and to its end. The chat's first sign is a first piece of text; an
    /// agent's is the first block its program wrote down, which every one of them does when the block is complete.
    pub first_ms: Option<u64>,
    pub total_ms: Option<u64>,
    pub model_calls: Option<u64>,
    pub tool_calls: Option<u64>,
    /// The whole prompt of every call, cached tokens included.
    pub input: Option<u64>,
    pub output: Option<u64>,
    pub cache_read: Option<u64>,
    pub cache_write: Option<u64>,
    pub cost: Option<(u64, CostBasis)>,
    pub answer: Option<AnswerShape>,
    pub dedupe_key: String,
}

/// Who serves a model, under one name however each program spells it.
pub fn provider_id(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "anthropic" | "anthropic-api" | "claude" | "claude-bridge" => "anthropic".into(),
        "openai" | "openai-api" | "openai-codex" | "codex" => "openai".into(),
        "google" | "gemini" | "agy" | "antigravity" => "google".into(),
        other => other.to_owned(),
    }
}

/// What a set of calls adds up to. A field one of them did not report has no sum: it would be short.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CallTotals {
    pub input: Option<u64>,
    pub output: Option<u64>,
    pub cache_read: Option<u64>,
    pub cache_write: Option<u64>,
    pub cost: Option<(u64, CostBasis)>,
}

impl CallTotals {
    /// Each call is what it used and what it cost; the least certain basis among them (`List`, then `Reported`) names the sum.
    pub fn of(calls: &[(Usage, Option<(u64, CostBasis)>)]) -> Self {
        if calls.is_empty() { return Self::default(); }
        let sum = |field: fn(&Usage) -> Option<u64>| calls.iter().map(|(usage, _)| field(usage)).try_fold(0u64, |a, b| a.checked_add(b?));
        Self {
            input: sum(|u| u.input), output: sum(|u| u.output), cache_read: sum(|u| u.cache_read), cache_write: sum(|u| u.cache_write),
            cost: calls.iter().map(|(_, cost)| *cost).try_fold((0u64, CostBasis::Api), |(sum, basis), c| c.and_then(|(n, b)| Some((sum.checked_add(n)?, basis.max(b))))),
        }
    }
}

/// The price of one call of an agent: what its program says, or its model's list price.
fn agent_cost(call: &CallUsage, model: &str) -> Option<(u64, CostBasis)> {
    if let Some(usd) = call.cost_usd { return Some(((usd * 1e6).round() as u64, CostBasis::Reported)); }
    pricing::list_cost_micro_usd(call.model.as_deref().unwrap_or(model), &call.usage, call.cache_write_1h.unwrap_or(0), true).map(|n| (n, CostBasis::List))
}

/// An answer being put together, and after its end what is needed to complete its row.
#[derive(Default)]
struct Turn {
    /// When its prompt was sent; `None` when AETHER did not see it.
    started: Option<u64>,
    last: u64,
    first: Option<u64>,
    /// The model gave something: text, reasoning, a tool call or a counted call.
    answered: bool,
    /// The last thing it told was a failure.
    failed: bool,
    program: &'static str,
    provider: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    project: Option<String>,
    actor: Option<String>,
    calls: Vec<CallUsage>,
    tools: u64,
    answer: Option<AnswerShape>,
    closed: Option<Closed>,
    /// Its row once written, named after the first event that seemed to end it.
    row: Option<i64>,
    stamp: Option<u64>,
    /// The answer before this one: its last words may be read after the next prompt.
    previous: Option<Box<Turn>>,
}

struct Closed { at: u64, total: Option<u64>, outcome: Outcome }

/// The answers in progress, by session and sub-agent (empty for the session itself).
#[derive(Default)]
pub(super) struct Turns(HashMap<(String, String), Turn>);

#[cfg(test)]
impl Turns {
    /// What closing AETHER does to the answers in progress.
    pub(super) fn forget_all(&mut self) { self.0.clear(); }
}

fn program_of(e: &AgentEvent) -> &'static str {
    if e.source.as_deref() == Some(crate::pi_session::SOURCE) { return "gentle-shell"; }
    match e.agent { Agent::Claude => "claude-code", Agent::Codex => "codex", Agent::Opencode => "opencode", Agent::Agy => "antigravity", Agent::Deepseek => "deepseek" }
}

/// The name Claude Code signs its own notices with (`<synthetic>`): no model wrote them.
fn is_notice(e: &AgentEvent) -> bool { e.model.as_deref().is_some_and(|m| m.starts_with('<')) }

/// When `e` happened. Antigravity stamps a step with the moment it began, so without a live reading its time is unknown.
fn seen_at(e: &AgentEvent) -> Option<u64> {
    e.measured.as_deref().and_then(|m| m.at).or_else(|| (program_of(e) != "antigravity").then_some(e.ts))
}

impl Turn {
    fn starting(e: &AgentEvent, started: Option<u64>) -> Self {
        let mut turn = Turn { started, last: e.ts, program: program_of(e), ..Turn::default() };
        turn.identify(e);
        turn
    }

    fn identify(&mut self, e: &AgentEvent) {
        self.last = self.last.max(e.ts);
        let keep = |slot: &mut Option<String>, new: &Option<String>| if new.as_deref().is_some_and(|n| !n.trim().is_empty()) { slot.clone_from(new); };
        if !is_notice(e) { keep(&mut self.model, &e.model); }
        keep(&mut self.effort, &e.effort);
        keep(&mut self.project, &e.project);
        keep(&mut self.actor, &e.actor);
    }

    /// Something its model gave. Once the turn is over only a time the program wrote down tells when.
    fn take_in(&mut self, m: &Measured, tool: bool) {
        self.absorb(m);
        self.answered = true;
        if tool { self.tools += 1; }
        if let (true, None, Some(started), Some(at)) = (self.closed.is_some(), self.first, self.started, m.at) { self.first = Some(at.saturating_sub(started)); }
    }

    fn absorb(&mut self, m: &Measured) {
        if m.answer.is_some() { self.answer = m.answer; }
        for call in &m.calls {
            // Left over from the turn before this one.
            if call.ts.zip(self.started).is_some_and(|(at, started)| at < started) { continue; }
            if call.provider.is_some() { self.provider.clone_from(&call.provider); }
            if call.model.is_some() { self.model.clone_from(&call.model); }
            match self.calls.iter().rposition(|c| c.key == call.key) {
                Some(known) => self.calls[known] = call.clone(),
                None if self.calls.len() <= MAX_CALLS => self.calls.push(call.clone()),
                None => {}
            }
            self.answered = true;
        }
    }

    /// Whether its program may still go on after the failure that ended it. Claude Code tells only the failure it gave up on.
    fn may_retry(&self) -> bool { self.failed && self.program == "gentle-shell" }

    /// How an answer that nobody said had ended is counted.
    fn unfinished(&self) -> Outcome { if self.failed { Outcome::Error } else { Outcome::Cancelled } }

    fn key(&self, session: &str, actor: &str) -> String { format!("agent|{session}|{actor}|{}", self.stamp.unwrap_or(self.last)) }

    fn row(&self, session: &str, actor: &str, closed: &Closed) -> ResponseRow {
        let model = self.model.clone().unwrap_or_default();
        let sums = if self.calls.len() > MAX_CALLS { CallTotals::default() }
            else { CallTotals::of(&self.calls.iter().map(|c| (c.usage, agent_cost(c, &model))).collect::<Vec<_>>()) };
        // The model's own provider prefix (`opencode-go/glm-5.4`), or the maker of the program.
        let provider = self.provider.clone().or_else(|| model.split_once('/').map(|(p, _)| p.to_owned())).unwrap_or_else(|| match self.program {
            "claude-code" => "anthropic".into(), "codex" => "openai".into(), "antigravity" => "google".into(), other => other.to_owned(),
        });
        // The end may be read before the words it closes: the first sign is never later than the end.
        let first = self.first.or(closed.total.filter(|_| self.answered && self.started.is_some())).map(|f| closed.total.map_or(f, |t| f.min(t)));
        ResponseRow {
            ended_ms: closed.at, origin: Origin::Agent, program: self.program.into(), engine: None, provider: provider_id(&provider), model,
            effort: self.effort.clone(), project_key: self.project.clone(), mission_id: None, session_id: session.to_owned(),
            actor: self.actor.clone(), outcome: closed.outcome, first_ms: first.filter(|_| closed.total.is_some()), total_ms: closed.total,
            model_calls: (!self.calls.is_empty()).then_some(self.calls.len() as u64), tool_calls: Some(self.tools),
            input: sums.input, output: sums.output, cache_read: sums.cache_read, cache_write: sums.cache_write, cost: sums.cost,
            answer: self.answer, dedupe_key: self.key(session, actor),
        }
    }
}

fn clamp(n: u64) -> i64 { i64::try_from(n).unwrap_or(i64::MAX) }
fn text_ok(s: &str) -> bool { s.chars().count() <= MAX_TEXT_CHARS && !s.chars().any(char::is_control) }

const COLUMNS: &str = "ended_ms, origin, program, engine, provider, model, effort, project_key, mission_id, session_id, actor, outcome, first_ms, total_ms, model_calls, tool_calls, \
    input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, cost_micro_usd, cost_basis, answer_chars, answer_words, answer_headings, answer_list_items, \
    answer_code_blocks, answer_tables, dedupe_key";

impl Memory {
    /// Adds one answer. `Ok(None)` when it was there already (the same record read again) or its session was deleted.
    pub fn benchmark_record(&self, row: &ResponseRow) -> Result<Option<i64>, String> { self.benchmark_write(row, None, MAX_ROWS) }

    /// Inserts `row`, or with `known` completes the one already written.
    pub(super) fn benchmark_write(&self, row: &ResponseRow, known: Option<i64>, keep: i64) -> Result<Option<i64>, String> {
        let names = [&row.program, &row.provider, &row.model, &row.session_id, &row.dedupe_key];
        let optional = [&row.engine, &row.effort, &row.project_key, &row.mission_id, &row.actor];
        if row.program.is_empty() || row.dedupe_key.is_empty() || !names.into_iter().chain(optional.into_iter().flatten()).all(|s| text_ok(s)) {
            return Err("respuesta no válida".to_owned());
        }
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|_| UNAVAILABLE.to_owned())?;
        let project = row.project_key.as_deref().map(norm).filter(|p| !p.is_empty());
        let mission = row.mission_id.clone().or_else(|| project.as_deref().and_then(|p| super::usage_ledger::mission_in(&super::missions::mission_trees(&tx), p)));
        let n = |v: Option<u64>| v.map(clamp);
        let shape = |field: fn(&AnswerShape) -> u64| row.answer.as_ref().map(|a| clamp(field(a)));
        let values = params![clamp(row.ended_ms), row.origin.as_str(), row.program, row.engine, row.provider, row.model, row.effort, project, mission,
            row.session_id, row.actor, row.outcome.as_str(), n(row.first_ms), n(row.total_ms), n(row.model_calls), n(row.tool_calls), n(row.input), n(row.output),
            n(row.cache_read), n(row.cache_write), n(row.cost.map(|c| c.0)), row.cost.map(|c| c.1.as_str()), shape(|a| a.chars), shape(|a| a.words),
            shape(|a| a.headings), shape(|a| a.list_items), shape(|a| a.code_blocks), shape(|a| a.tables), row.dedupe_key, known];
        let slots = (1..=29).map(|i| format!("?{i}")).collect::<Vec<_>>().join(",");
        let written = if known.is_some() {
            tx.execute(&format!("UPDATE response_benchmarks SET ({COLUMNS}) = ({slots}) WHERE id = ?30"), values)
        } else {
            tx.execute(&format!("INSERT OR IGNORE INTO response_benchmarks ({COLUMNS}) SELECT {slots} WHERE ?30 IS NULL \
                AND NOT EXISTS (SELECT 1 FROM hidden_agents WHERE session_id = ?10 AND deleted = 1)"), values)
        }.map_err(|_| UNAVAILABLE.to_owned())?;
        let id = if written == 0 { None } else { known.or_else(|| Some(tx.last_insert_rowid())) };
        if let (None, Some(id)) = (known, id) {
            if id > keep {
                let mut prune_stmt = tx.prepare_cached("DELETE FROM response_benchmarks WHERE id <= ?1").map_err(|_| UNAVAILABLE.to_owned())?;
                prune_stmt.execute([id - keep]).map_err(|_| UNAVAILABLE.to_owned())?;
            }
        }
        tx.commit().map_err(|_| UNAVAILABLE.to_owned())?;
        Ok(id)
    }

    /// The answers that ended at or after `since_ms`, oldest first.
    pub fn benchmark_rows(&self, since_ms: u64) -> Result<Vec<ResponseRow>, String> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let read = || -> rusqlite::Result<Vec<Option<ResponseRow>>> {
            let mut query = conn.prepare(&format!("SELECT {COLUMNS} FROM response_benchmarks WHERE ended_ms >= ?1 ORDER BY ended_ms, id"))?;
            let rows = query.query_map([clamp(since_ms)], |r| {
                let n = |at: usize| r.get::<_, Option<i64>>(at).map(|v| v.map(|v| v.max(0) as u64));
                let word = |at: usize| r.get::<_, Option<String>>(at).map(Option::unwrap_or_default);
                let (origin, outcome) = (Origin::parse(&word(1)?), Outcome::parse(&word(11)?));
                let (Some(origin), Some(outcome)) = (origin, outcome) else { return Ok(None) };
                let answer = match n(22)? {
                    None => None,
                    Some(chars) => Some(AnswerShape { chars, words: n(23)?.unwrap_or(0), headings: n(24)?.unwrap_or(0), list_items: n(25)?.unwrap_or(0),
                        code_blocks: n(26)?.unwrap_or(0), tables: n(27)?.unwrap_or(0) }),
                };
                Ok(Some(ResponseRow {
                    ended_ms: n(0)?.unwrap_or(0), origin, program: r.get(2)?, engine: r.get(3)?, provider: r.get(4)?, model: r.get(5)?, effort: r.get(6)?,
                    project_key: r.get(7)?, mission_id: r.get(8)?, session_id: r.get(9)?, actor: r.get(10)?, outcome, first_ms: n(12)?, total_ms: n(13)?,
                    model_calls: n(14)?, tool_calls: n(15)?, input: n(16)?, output: n(17)?, cache_read: n(18)?, cache_write: n(19)?,
                    cost: n(20)?.zip(CostBasis::parse(&word(21)?)), answer, dedupe_key: r.get(28)?,
                }))
            })?;
            rows.collect()
        };
        read().map(|rows| rows.into_iter().flatten().collect()).map_err(|_| UNAVAILABLE.to_owned())
    }

    /// Drops the answers of `session_id` still in progress (the agent was forgotten).
    pub(super) fn benchmark_forget(&self, session_id: &str) {
        self.turns.lock().unwrap_or_else(|e| e.into_inner()).0.retain(|(s, _), _| s != session_id);
    }

    /// Follows the answer `e` belongs to and writes it when it ends. `inference` marks one of AETHER's own model runs, which the
    /// chat measures itself. `false` when a row could not be written; it is lost, and the event path goes on.
    pub(super) fn benchmark_event(&self, e: &AgentEvent, inference: bool) -> bool {
        let actor = match e.kind {
            Kind::SubagentStart | Kind::SubagentEnd => match e.call_id.as_deref() { Some(id) => normalize_agent_id(id), None => return true },
            _ => e.actor_id.clone().unwrap_or_default(),
        };
        let key = (e.session_id.clone(), actor);
        let mut turns = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        let turns = &mut turns.0;
        if inference { turns.retain(|(s, _), _| *s != e.session_id); return true; }
        if !turns.contains_key(&key) && turns.len() >= MAX_TURNS {
            if let Some(quiet) = turns.iter().min_by_key(|(_, t)| t.last).map(|(k, _)| k.clone()) { turns.remove(&quiet); }
        }
        match e.kind {
            Kind::Prompt if e.measured.as_deref().is_some_and(|m| m.continues) => true,
            Kind::Prompt | Kind::SubagentStart => {
                let mut ok = true;
                let mut previous = turns.remove(&key);
                if let Some(mut old) = previous.take_if(|t| t.closed.is_none()) {
                    if !old.answered && old.started.is_some_and(|s| e.ts.saturating_sub(s) < SAME_PROMPT_MS) {
                        old.identify(e);
                        turns.insert(key, old);
                        return true;
                    }
                    // Nobody said it ended, so when it did is unknown.
                    let outcome = old.unfinished();
                    ok = self.benchmark_close(&mut old, &key, e.ts, None, outcome);
                    previous = Some(old);
                }
                let mut turn = Turn::starting(e, Some(e.measured.as_deref().and_then(|m| m.at).unwrap_or(e.ts)));
                turn.previous = previous.map(|old| Box::new(Turn { previous: None, ..old }));
                if e.kind == Kind::SubagentStart { turn.actor = e.tool.clone().or(turn.actor); }
                turns.insert(key, turn);
                ok
            }
            Kind::ModelCall | Kind::Message | Kind::Reasoning | Kind::ToolStart | Kind::Error => self.benchmark_feed(turns, key, e),
            Kind::TurnEnd | Kind::SubagentEnd => {
                let Some(turn) = turns.get_mut(&key).filter(|t| t.closed.is_none() || t.failed) else { return true };
                let measured = e.measured.as_deref();
                if let Some(m) = measured { turn.absorb(m); }
                // The end of a sub-agent is told by the event of its parent, whose model and folder are not its own.
                if e.kind == Kind::TurnEnd { turn.identify(e); }
                let outcome = if e.detail.as_deref() == Some(TURN_ABORTED) { Outcome::Cancelled }
                    else if turn.failed || e.status == Some(Status::Error) { Outcome::Error } else { Outcome::Ok };
                if let Some(first) = measured.and_then(|m| m.first_ms) { turn.first = Some(first); }
                let total = measured.and_then(|m| m.total_ms).or_else(|| Some(seen_at(e)?.saturating_sub(turn.started?)));
                self.benchmark_close(turn, &key, e.ts, total, outcome)
            }
            Kind::SessionEnd => {
                let mut ok = true;
                for (key, turn) in turns.iter_mut().filter(|((s, _), t)| *s == e.session_id && t.closed.is_none()) {
                    let outcome = turn.unfinished();
                    ok &= self.benchmark_close(turn, key, e.ts, None, outcome);
                }
                // They stay for what is read late: a one-shot run closes its session before its last words are read.
                ok
            }
            _ => true,
        }
    }

    fn benchmark_feed(&self, turns: &mut HashMap<(String, String), Turn>, key: (String, String), e: &AgentEvent) -> bool {
        let measured = e.measured.as_deref();
        // A call that only began is not an answer yet, and Antigravity reports the tools it asks for as messages.
        let tool = e.kind == Kind::ToolStart || (e.kind == Kind::Message && e.tool.is_some());
        let words = (tool || matches!(e.kind, Kind::Message | Kind::Reasoning)) && !is_notice(e);
        let output = words || measured.is_some_and(|m| !m.calls.is_empty());
        let failed = e.kind == Kind::Error || measured.is_some_and(|m| m.failed);
        if !output && !failed {
            if let Some(turn) = turns.get_mut(&key).filter(|t| t.closed.is_none()) { turn.identify(e); }
            return true;
        }
        let mut ok = true;
        if let (Some(turn), Some(m)) = (turns.get_mut(&key), measured) {
            if let Some(started) = turn.started {
                // Written before this turn's prompt and read after it: it belongs to the answer before, if AETHER saw that one.
                let whole = m.at.is_some_and(|at| at < started);
                let calls: Vec<CallUsage> = m.calls.iter().filter(|c| whole || c.ts.is_some_and(|at| at < started)).cloned().collect();
                if let Some(old) = turn.previous.as_deref_mut().filter(|_| (whole && words) || !calls.is_empty()) {
                    old.take_in(&Measured { calls, answer: m.answer.filter(|_| whole), at: m.at.filter(|_| whole), ..Measured::default() }, whole && tool);
                    ok = self.benchmark_save(old, &key);
                }
                if whole { return ok; }
            }
        }
        let over = |t: &Turn| t.closed.as_ref().is_some_and(|c| e.ts.saturating_sub(c.at) > if t.may_retry() { RETRY_MS } else { LATE_MS });
        if turns.get(&key).is_none_or(over) {
            // It went on by itself (a background task that finished) or was already running: its beginning is unknown.
            turns.insert(key.clone(), Turn::starting(e, None));
        }
        let Some(turn) = turns.get_mut(&key) else { return ok };
        turn.identify(e);
        let seen = seen_at(e);
        if output {
            if turn.may_retry() {
                // It tried again and the model answers now: the turn that seemed over goes on.
                turn.closed = None;
                if turn.row.is_none() { turn.row = self.benchmark_id(&turn.key(&key.0, &key.1)); }
            }
            if turn.closed.is_none() { turn.failed = false; }
            if let (true, None, Some(started), Some(at)) = (turn.closed.is_none(), turn.first, turn.started, seen) { turn.first = Some(at.saturating_sub(started)); }
            turn.take_in(measured.unwrap_or(&Measured::default()), tool);
        }
        if failed && (turn.closed.is_none() || turn.failed) {
            turn.failed = true;
            // A failed step of Antigravity is most often a tool: it goes on, and tells its own end.
            if turn.program != "antigravity" {
                let total = seen.zip(turn.started).map(|(at, started)| at.saturating_sub(started));
                return ok & self.benchmark_close(turn, &key, e.ts, total, Outcome::Error);
            }
        }
        ok & self.benchmark_save(turn, &key)
    }

    /// Ends `turn` and writes it.
    fn benchmark_close(&self, turn: &mut Turn, key: &(String, String), stamp: u64, total: Option<u64>, outcome: Outcome) -> bool {
        turn.stamp.get_or_insert(stamp);
        turn.closed = Some(Closed { at: stamp, total, outcome });
        self.benchmark_save(turn, key)
    }

    /// Writes `turn`, or completes its row, once it is over; unless its model never gave a sign and nothing failed: there is
    /// nothing to measure yet.
    fn benchmark_save(&self, turn: &mut Turn, (session, actor): &(String, String)) -> bool {
        let Some(closed) = turn.closed.as_ref().filter(|_| turn.answered || turn.failed) else { return true };
        let written = self.benchmark_write(&turn.row(session, actor, closed), turn.row, MAX_ROWS);
        let ok = written.is_ok();
        turn.row = turn.row.or(written.ok().flatten());
        ok
    }

    /// The row an answer already has, from an earlier reading of the same record.
    fn benchmark_id(&self, dedupe_key: &str) -> Option<i64> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.query_row("SELECT id FROM response_benchmarks WHERE dedupe_key = ?1", [dedupe_key], |r| r.get(0)).ok()
    }
}

/// What `/benchmarks` groups by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By { Model, Program, Provider }

/// The answers of one model, agent or provider, seen together. The figures are of the answers that ended well, per answer and
/// by the median, which one very long turn does not move; `None` is «nobody reported it».
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub origin: Origin,
    pub label: String,
    pub ok: u64,
    pub errors: u64,
    pub cancelled: u64,
    pub first_ms: Option<u64>,
    pub total_ms: Option<u64>,
    pub tools: Option<u64>,
    pub input: Option<u64>,
    pub output: Option<u64>,
    /// Share of the prompt tokens read from the cache, over the answers that say both.
    pub cache_percent: Option<u64>,
    pub cost_micro_usd: Option<u64>,
    /// Every cost counted was charged to the user's own key; otherwise it is an equivalence.
    pub charged: bool,
    pub words: Option<u64>,
    pub elements: Option<u64>,
}

/// The middle value, or the average of the two in the middle.
fn median(mut values: Vec<u64>) -> Option<u64> {
    values.sort_unstable();
    let half = values.len() / 2;
    match values.len() {
        0 => None,
        n if n % 2 == 1 => Some(values[half]),
        _ => Some(values[half - 1] + (values[half] - values[half - 1]) / 2),
    }
}

/// A model's name without who serves it nor its effort: `opencode-go/glm-5.4` and `Claude Opus 5.5 (High)`.
fn bare_model(model: &str) -> &str {
    let name = model.rsplit('/').next().unwrap_or(model);
    name.split(" (").next().unwrap_or(name).trim()
}

/// `rows` compared by `by`, the chat before the agents and in each the most used first. One model is one group however each
/// program spells it, under the spelling used most.
pub fn compare(rows: &[ResponseRow], by: By) -> Vec<Group> {
    let mut groups: BTreeMap<(Origin, String), Vec<&ResponseRow>> = BTreeMap::new();
    for row in rows {
        let key = match by {
            By::Model => model_name::parse(&row.model).map_or_else(|| row.model.to_lowercase(), |(n, _)| format!("{} {}.{}", n.line, n.version.0, n.version.1)),
            By::Program => row.program.clone(),
            By::Provider => row.provider.clone(),
        };
        groups.entry((row.origin, key)).or_default().push(row);
    }
    let mut out: Vec<Group> = groups.into_iter().map(|((origin, key), rows)| {
        let label = if by == By::Model {
            let mut spellings: BTreeMap<&str, u64> = BTreeMap::new();
            for row in &rows { *spellings.entry(bare_model(&row.model)).or_default() += 1; }
            spellings.into_iter().max_by_key(|(_, n)| *n).map(|(s, _)| s.to_owned()).unwrap_or_default()
        } else { key };
        let count = |outcome: Outcome| rows.iter().filter(|r| r.outcome == outcome).count() as u64;
        let good: Vec<&ResponseRow> = rows.iter().copied().filter(|r| r.outcome == Outcome::Ok).collect();
        let mid = |field: &dyn Fn(&ResponseRow) -> Option<u64>| median(good.iter().filter_map(|r| field(r)).collect());
        let (read, input) = good.iter().filter_map(|r| r.cache_read.zip(r.input)).filter(|(read, input)| read <= input)
            .fold((0u128, 0u128), |(a, b), (read, input)| (a + u128::from(read), b + u128::from(input)));
        Group {
            origin, label, ok: count(Outcome::Ok), errors: count(Outcome::Error), cancelled: count(Outcome::Cancelled),
            first_ms: mid(&|r| r.first_ms), total_ms: mid(&|r| r.total_ms), tools: mid(&|r| r.tool_calls), input: mid(&|r| r.input), output: mid(&|r| r.output),
            cache_percent: (input > 0).then(|| (read * 100 / input) as u64),
            cost_micro_usd: mid(&|r| r.cost.map(|c| c.0)),
            charged: good.iter().filter_map(|r| r.cost).all(|c| c.1 == CostBasis::Api),
            words: mid(&|r| r.answer.map(|a| a.words)), elements: mid(&|r| r.answer.map(|a| a.elements())),
        }
    }).collect();
    out.sort_by_key(|g| (g.origin, std::cmp::Reverse(g.ok + g.errors + g.cancelled)));
    out
}

pub(super) fn init(conn: &Connection) -> Result<(), String> { conn.execute_batch(TABLE).map_err(|e| e.to_string()) }
