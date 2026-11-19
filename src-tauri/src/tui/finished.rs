//! Which root sessions just finished a task. A session on the radar is a root when it has no parent; its task is done when
//! its state goes from working (a turn, a tool, a permission wait) to «idle», which `assistant::session_rows` reads only
//! from a `turn.end` event. Sub-agents never count, and a session seen for the first time only seeds the tracker, so what
//! was already finished when the TUI opened is not news. The mark (a check beside the name on the radar) stays for
//! `MARK_MS` or until the session works again; the news (`take`) is said once, in the chat.

use super::radar::RadarRow;
use std::collections::HashMap;

#[cfg(test)]
mod tests;

/// How long a finished session keeps its mark on the radar.
pub(super) const MARK_MS: u64 = 120_000;

/// A root session that finished, as the chat says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct News {
    pub(super) agent: String,
    pub(super) source: Option<String>,
    pub(super) project: Option<String>,
}

#[derive(Default)]
pub(super) struct Tracker {
    /// The state of every root session the last time it was seen.
    seen: HashMap<String, &'static str>,
    /// When each session still marked finished did.
    marks: HashMap<String, u64>,
    fresh: Vec<News>,
}

fn working(state: &str) -> bool {
    matches!(state, "working" | "running-tool" | "waiting-permission")
}

impl Tracker {
    /// Reads the radar as it is now. A hosted terminal (`host-*` states) says nothing about a task, so it is skipped.
    pub(super) fn observe(&mut self, rows: &[RadarRow], now: u64) {
        let mut present = std::collections::HashSet::new();
        for row in rows.iter().filter(|r| r.depth == 0 && !r.state.starts_with("host-")) {
            present.insert(row.id.as_str());
            let before = self.seen.insert(row.id.clone(), row.state);
            if row.state == "idle" && before.is_some_and(working) {
                self.marks.insert(row.id.clone(), now);
                self.fresh.push(News { agent: row.agent.clone(), source: row.source.clone(), project: row.project.clone() });
            } else if row.state != "idle" {
                self.marks.remove(&row.id);
            }
        }
        self.seen.retain(|id, _| present.contains(id.as_str()));
        self.marks.retain(|id, at| present.contains(id.as_str()) && now.saturating_sub(*at) < MARK_MS);
    }

    /// Whether `id` finished a task and has not worked since (nor outlived the mark).
    pub(super) fn marked(&self, id: &str) -> bool {
        self.marks.contains_key(id)
    }

    /// The sessions that finished since the last call, oldest first.
    pub(super) fn take(&mut self) -> Vec<News> {
        std::mem::take(&mut self.fresh)
    }
}
