//! "While you were away": what happened since the window was last looked at, at most five rows, worst first.
//! `away_summary` is pure (the clock and every source are passed in); `AwayLog` is the in-memory source it reads.
//! The words are the window's job: this module only says facts (kind, agent, folder, counts) and what it could not see.
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::model::{AgentEvent, Kind};
use crate::monitor::{Alert, AlertKind, AlertState};
use crate::notify::{coverage, folder_name, quota_notices, Coverage, NoticeKind, Support, TurnTracker, FRESH_MS};
use crate::persistence::{Memory, SessionRecord};
use crate::usage::PlanUsage;

/// The most rows ever shown; the rest is only counted.
pub const MAX_ROWS: usize = 5;
/// Entries the log keeps; the oldest go first.
pub const MAX_LOG: usize = 200;

/// Worst first: the declaration order is the display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RowKind { Red, Blocked, Finished }

/// One thing worth telling, as the log remembers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub kind: RowKind,
    pub ts: u64,
    pub agent: String,
    pub project: Option<String>,
    pub subject: String,
    pub count: Option<u32>,
    pub session: Option<String>,
    pub resolved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: String,
    pub kind: RowKind,
    pub ts: u64,
    pub agent: String,
    pub folder: String,
    pub subject: String,
    pub count: Option<u32>,
    pub files: Option<u32>,
    pub turns: Option<u64>,
    pub resolved: bool,
    /// Rebuilt from what was stored, because the app was not watching when it happened.
    pub from_storage: bool,
}

/// Something this window cannot know for these agents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NotObserved {
    pub what: &'static str,
    pub agents: Vec<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AwaySummary {
    pub since: Option<u64>,
    pub now: u64,
    pub first_run: bool,
    pub observed: bool,
    pub partial: bool,
    pub observed_from: u64,
    pub rows: Vec<Row>,
    pub more: usize,
    pub not_observed: Vec<NotObserved>,
}

const MAX_SUBJECT: usize = 120;

fn clean_subject(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(MAX_SUBJECT).collect()
}

fn modified_files(r: &SessionRecord) -> u32 {
    r.touched_files.iter().filter(|f| f.kind == "modified").count() as u32
}

fn row_of(e: &Entry, sessions: &[SessionRecord]) -> Row {
    let record = (e.kind == RowKind::Finished).then(|| e.session.as_deref()).flatten().and_then(|id| sessions.iter().find(|r| r.session_id == id));
    Row {
        id: e.id.clone(),
        kind: e.kind,
        ts: e.ts,
        agent: e.agent.clone(),
        folder: folder_name(e.project.as_deref()),
        subject: clean_subject(&e.subject),
        count: e.count,
        files: record.map(modified_files),
        turns: record.map(|r| r.turn_count),
        resolved: e.resolved,
        from_storage: false,
    }
}

fn stored_row(r: &SessionRecord, closed_at: u64) -> Row {
    Row {
        id: format!("stored:{}", r.session_id),
        kind: RowKind::Finished,
        ts: closed_at,
        agent: r.agent.clone(),
        folder: folder_name(r.project.as_deref()),
        subject: String::new(),
        count: None,
        files: Some(modified_files(r)),
        turns: Some(r.turn_count),
        resolved: false,
        from_storage: true,
    }
}

fn not_observed(coverage: &[Coverage]) -> Vec<NotObserved> {
    let who = |missing: &dyn Fn(&Coverage) -> bool| coverage.iter().filter(|c| missing(c)).map(|c| c.label).collect::<Vec<_>>();
    [
        ("blocked", who(&|c| !c.blocked)),
        ("loops", who(&|c| c.loops != Support::Yes)),
        ("quota", who(&|c| !c.quota)),
    ]
    .into_iter()
    .filter(|(_, agents)| !agents.is_empty())
    .map(|(what, agents)| NotObserved { what, agents })
    .collect()
}

/// `since` is when the window was last looked at (`None` the very first time). `observed_from` is when this run
/// of the app began watching: anything before it can only come from `closed`, the sessions stored as closed.
pub fn away_summary(
    since: Option<u64>,
    now: u64,
    observed_from: u64,
    entries: &[Entry],
    sessions: &[SessionRecord],
    closed: &[SessionRecord],
    coverage: &[Coverage],
) -> AwaySummary {
    let mut summary = AwaySummary {
        since,
        now,
        first_run: since.is_none(),
        observed: false,
        partial: false,
        observed_from,
        rows: Vec::new(),
        more: 0,
        not_observed: not_observed(coverage),
    };
    let Some(since) = since else { return summary };
    summary.observed = now > since.max(observed_from);
    summary.partial = since < observed_from;

    let mut latest: HashMap<&str, &Entry> = HashMap::new();
    for e in entries.iter().filter(|e| e.ts > since && e.ts <= now) {
        if latest.get(e.id.as_str()).map_or(true, |old| e.ts > old.ts) {
            latest.insert(e.id.as_str(), e);
        }
    }
    let mut rows: Vec<Row> = latest.into_values().map(|e| row_of(e, sessions)).collect();
    if summary.partial {
        let known: HashSet<&str> = entries.iter().filter_map(|e| e.session.as_deref()).collect();
        rows.extend(closed.iter().filter(|r| r.parent_session_id.is_none() && !known.contains(r.session_id.as_str())).filter_map(|r| {
            let at = r.closed_at.filter(|c| *c > since && *c <= observed_from)?;
            Some(stored_row(r, at))
        }));
    }
    rows.sort_by(|a, b| a.kind.cmp(&b.kind).then(b.ts.cmp(&a.ts)).then_with(|| a.id.cmp(&b.id)));
    summary.more = rows.len().saturating_sub(MAX_ROWS);
    rows.truncate(MAX_ROWS);
    summary.rows = rows;
    summary
}

/// The summary for the window right now, composed from the last look, the log and what is stored.
/// Without a database there is no last look to compare with, so there is nothing to summarise.
pub fn current(memory: Option<&Memory>, log: &AwayLog, now: u64) -> AwaySummary {
    since_look(memory, log, memory.and_then(Memory::last_seen), now)
}

/// What the observer answers a client that asks what happened since its user last looked (`since`): the rows of
/// the summary, how many more there were, and whether part of that time nobody watched (`partial`). The words are
/// the client's (bandeja-riel-orbita S15).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AwayReport {
    pub rows: Vec<Row>,
    pub more: usize,
    pub partial: bool,
}

/// The report since `since`, from the log and what `memory` stored.
pub fn report(memory: Option<&Memory>, log: &AwayLog, since: u64, now: u64) -> AwayReport {
    let summary = since_look(memory, log, Some(since), now);
    AwayReport { rows: summary.rows, more: summary.more, partial: summary.partial }
}

fn since_look(memory: Option<&Memory>, log: &AwayLog, since: Option<u64>, now: u64) -> AwaySummary {
    let observed_from = log.started_ms();
    let entries = log.entries();
    let (sessions, closed) = match memory {
        Some(m) => {
            let sessions = entries.iter().filter_map(|e| e.session.as_deref()).filter_map(|id| m.session(id)).collect();
            // Only a run that started after the last look has a stretch nobody watched.
            let closed = since.filter(|s| *s < observed_from).map(|s| m.closed_roots_between(s, observed_from)).unwrap_or_default();
            (sessions, closed)
        }
        None => (Vec::new(), Vec::new()),
    };
    away_summary(since, now, observed_from, &entries, &sessions, &closed, &coverage())
}

#[derive(Default)]
struct Inner {
    entries: VecDeque<Entry>,
    tracker: TurnTracker,
}

impl Inner {
    fn push(&mut self, entry: Entry) {
        self.entries.push_back(entry);
        while self.entries.len() > MAX_LOG {
            self.entries.pop_front();
        }
    }
}

/// What happened since the app started, in memory only.
pub struct AwayLog {
    started_ms: u64,
    inner: Mutex<Inner>,
}

impl AwayLog {
    pub fn new(started_ms: u64) -> AwayLog { AwayLog { started_ms, inner: Mutex::new(Inner::default()) } }

    /// When this run began watching.
    pub fn started_ms(&self) -> u64 { self.started_ms }

    /// Blocks and loops are remembered, with their resolution; collisions and stalls are not part of the summary.
    pub fn on_alert(&self, alert: &Alert) {
        let kind = match alert.kind {
            AlertKind::UnattendedBlock => RowKind::Blocked,
            AlertKind::ExecutionLoop => RowKind::Red,
            _ => return,
        };
        let mut inner = self.inner.lock().unwrap();
        let existing = inner.entries.iter_mut().find(|e| e.id == alert.id);
        match (alert.state, existing) {
            (AlertState::Open, Some(e)) => {
                e.ts = alert.ts;
                e.count = alert.count;
                e.subject = alert.subject.clone();
                e.resolved = false;
            }
            (AlertState::Open, None) => inner.push(Entry {
                id: alert.id.clone(),
                kind,
                ts: alert.ts,
                agent: alert.agent.clone(),
                project: alert.project.clone(),
                subject: alert.subject.clone(),
                count: alert.count,
                session: None,
                resolved: false,
            }),
            (AlertState::Resolved, Some(e)) => e.resolved = true,
            (AlertState::Resolved, None) => {}
        }
    }

    /// A declaration or relevant question, by the same rule as the toast; and a root session that stopped with an error
    /// (`error:<session>`, its latest error as the subject).
    pub fn on_event(&self, e: &AgentEvent, now_ms: u64) {
        let mut inner = self.inner.lock().unwrap();
        let root = e.actor.is_none() && e.actor_id.is_none() && e.parent_session_id.is_none();
        if e.kind == Kind::Error && root && now_ms.saturating_sub(e.ts) <= FRESH_MS {
            let id = format!("error:{}", e.session_id);
            let subject = e.detail.clone().unwrap_or_default();
            match inner.entries.iter_mut().find(|entry| entry.id == id) {
                Some(entry) => {
                    entry.ts = e.ts;
                    entry.subject = subject;
                }
                None => inner.push(Entry {
                    id,
                    kind: RowKind::Red,
                    ts: e.ts,
                    agent: crate::notify::agent_key(e.agent).into(),
                    project: e.project.clone(),
                    subject,
                    count: None,
                    session: Some(e.session_id.clone()),
                    resolved: false,
                }),
            }
            return;
        }
        let Some(notice) = inner.tracker.observe(e, now_ms) else { return };
        inner.push(Entry {
            id: notice.id,
            kind: match notice.kind {
                NoticeKind::Blocked => RowKind::Blocked,
                NoticeKind::Finished => RowKind::Finished,
                NoticeKind::Red => RowKind::Red,
            },
            ts: e.ts,
            agent: notice.agent,
            project: e.project.clone(),
            subject: String::new(),
            count: None,
            session: Some(e.session_id.clone()),
            resolved: false,
        });
    }

    /// A quota window nearly spent, once per window.
    pub fn on_usage(&self, u: &PlanUsage, now_ms: u64) {
        let mut inner = self.inner.lock().unwrap();
        for notice in quota_notices(u, now_ms) {
            if inner.entries.iter().any(|e| e.id == notice.id) { continue; }
            inner.push(Entry {
                id: notice.id,
                kind: RowKind::Red,
                ts: now_ms,
                agent: notice.agent,
                project: None,
                subject: String::new(),
                count: None,
                session: None,
                resolved: false,
            });
        }
    }

    pub fn entries(&self) -> Vec<Entry> { self.inner.lock().unwrap().entries.iter().cloned().collect() }
}

#[cfg(test)]
mod tests;
