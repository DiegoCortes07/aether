//! Small derived records, never an index of conversation bodies. The originating
//! turn (not the provider, summary or API key) owns a purpose. Deleting a turn
//! revokes its contributions. Every write compares the revision read before it.
use super::{params, Memory};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

#[cfg(test)]
mod tests;
mod projection;
pub(super) use projection::retire_turns;
pub(super) fn display_notice(conn: &Connection, chat: &str, text: &str, now: u64) -> Result<(), String> {
    projection::display(conn, chat, text, now)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum View {
    #[default]
    All,
    Pending,
    Closed,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct PageQuery {
    pub view: View,
    pub before_id: i64,
    pub cursor: Option<(u64, i64)>,
    pub id: i64,
}

const CHANGED: &str = "The saved purpose changed or is not available";
const MAX_ITEMS: i64 = 192;
pub(crate) const MAX_ACTIVE_ENTRIES_PER_PURPOSE: i64 = 64;
pub(crate) const MAX_ACTIVE_PURPOSES_PER_FAMILY: i64 = 256;
pub(crate) const CLOSED_STATUSES: &[&str] = &["completed", "abandoned", "superseded", "lifted"];
const PURPOSE_STATUSES: &[&str] = &["active", "paused", "blocked", "completed", "abandoned", "superseded", "lifted"];
const ENTRY_STATUSES: &[&str] = &["active", "superseded", "lifted", "completed", "abandoned", "dismissed"];
const ENTRY_TYPES: &[&str] = &[
    "goal_step", "decision", "preference", "constraint", "correction",
    "commitment", "semantic", "procedural", "blocker", "progress", "hypothesis",
];
const EPISTEMIC_TIERS: &[&str] = &[
    "user_direct", "user_confirmed", "user_preference", "hypothesis",
    "assistant_suggestion", "agent_claim", "observed_evidence", "verified_receipt",
];
const DEP_RELATIONS: &[&str] = &["blocks", "requires", "related"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DiscardedAlternative {
    pub option: String,
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PurposeEntry {
    pub id: i64,
    pub root: i64,
    pub entry_type: String,
    pub epistemic: String,
    pub status: String,
    pub summary: String,
    pub rationale: Option<String>,
    pub discarded_alternatives: Vec<DiscardedAlternative>,
    pub source_turn: i64,
    pub changed_by_turn: Option<i64>,
    pub supersedes_entry: Option<i64>,
    pub due_at: Option<u64>,
    pub session_id: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PurposeDep {
    pub root: i64,
    pub depends_on: i64,
    pub relation: String,
    pub source_turn: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecordOutcome {
    pub purpose_id: i64,
    pub entry_id: Option<i64>,
    pub status: String,
    pub revision: i64,
    pub retired: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct UpsertGoalInput {
    pub id: Option<i64>,
    pub title: Option<String>,
    pub epistemic: Option<String>,
    pub status: Option<String>,
    pub parent_root: Option<i64>,
    pub wake_at: Option<u64>,
}

#[derive(Clone, Debug)]
pub(crate) struct AddEntryInput {
    pub purpose_id: Option<i64>,
    pub entry_type: String,
    pub epistemic: String,
    pub summary: String,
    pub rationale: Option<String>,
    pub discarded_alternatives: Vec<DiscardedAlternative>,
    pub due_at: Option<u64>,
    pub session_id: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct SupersedeEntryInput {
    pub purpose_id: Option<i64>,
    pub supersedes_id: i64,
    pub entry_type: Option<String>,
    pub epistemic: String,
    pub summary: String,
    pub rationale: Option<String>,
    pub discarded_alternatives: Vec<DiscardedAlternative>,
    pub due_at: Option<u64>,
}

#[derive(Clone, Debug)]
pub(crate) struct SetStatusInput {
    pub purpose_id: Option<i64>,
    pub entry_id: Option<i64>,
    pub status: String,
    pub wake_at: Option<u64>,
}

#[derive(Clone, Debug)]
pub(crate) struct LinkDepInput {
    pub root: i64,
    pub depends_on: i64,
    pub relation: String,
}

#[derive(Clone)]
pub(crate) struct Scope {
    pub family: String,
    pub chat: String,
    pub project: Option<String>,
    /// Only a direct user query may list non-restricted projects together.
    pub overview: bool,
}

impl Scope {
    fn valid(&self) -> bool {
        !self.family.is_empty() && (self.chat == self.family
            || self.chat.strip_prefix(&self.family).is_some_and(|tail| tail.starts_with('-')))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Part {
    pub turn: i64,
    pub at: u64,
    pub body: String,
    pub session: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Purpose {
    pub id: i64,
    pub owner: String,
    pub project: Option<String>,
    pub restricted: bool,
    /// Empty for an independent decision; these never appear as open work.
    pub title: String,
    pub kind: String,
    pub status: String,
    pub epistemic: String,
    pub parent_root: Option<i64>,
    pub superseded_by: Option<i64>,
    pub wake_at: Option<u64>,
    pub started: u64,
    pub touched: u64,
    pub parts: BTreeMap<String, Part>,
    pub entries: Vec<PurposeEntry>,
    pub deps: Vec<PurposeDep>,
    pub forget: bool,
    pub forget_entries: Vec<i64>,
    revision: i64,
}

impl Purpose {
    pub(crate) fn new(scope: &Scope, id: i64, started: u64, title: String) -> Self {
        let kind = if title.is_empty() { "standalone" } else { "goal" }.to_string();
        Self {
            id,
            owner: scope.chat.clone(),
            project: scope.project.clone(),
            restricted: false,
            title,
            kind,
            status: "active".into(),
            epistemic: "user_direct".into(),
            parent_root: None,
            superseded_by: None,
            wake_at: None,
            started,
            touched: started,
            parts: BTreeMap::new(),
            entries: Vec::new(),
            deps: Vec::new(),
            forget: false,
            forget_entries: Vec::new(),
            revision: 0,
        }
    }

    #[allow(dead_code)]
    pub(crate) fn revision(&self) -> i64 { self.revision }

    pub(crate) fn put(&mut self, slot: &str, turn: i64, at: u64, body: impl Into<String>) {
        let body = body.into();
        self.touched = self.touched.max(at);
        match slot {
            "state" => match body.as_str() {
                "done" => { self.status = "completed".into(); self.wake_at = None; }
                "cancelled" => { self.status = "abandoned".into(); self.wake_at = None; }
                "paused" => { self.status = "paused".into(); self.wake_at = None; }
                "tomorrow" => { self.status = "paused".into(); }
                "active" => { self.status = "active".into(); self.wake_at = None; }
                _ => {}
            },
            "after" => { self.wake_at = body.parse::<u64>().ok(); }
            "block" if self.status == "active" => { self.status = "blocked".into(); }
            "unblocked" if self.status == "blocked" => { self.status = "active".into(); }
            _ => {}
        }
        self.parts.insert(slot.to_string(), Part { turn, at, body, session: None });
    }

    pub(crate) fn get(&self, slot: &str) -> Option<&str> {
        self.parts.get(slot).map(|p| p.body.as_str())
    }
}

pub(crate) struct Book {
    pub focus: Option<i64>,
    pub items: Vec<Purpose>,
    pub more: bool,
}

fn user_turn(conn: &Connection, chat: &str, turn: i64) -> Result<(), String> {
    let found: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM aether_conversation_turns WHERE id=?1 AND conversation=?2 AND role='user')",
        params![turn, chat], |r| r.get(0),
    ).map_err(|e| e.to_string())?;
    if found { Ok(()) } else { Err(CHANGED.into()) }
}

fn excluded(conn: &Connection, chat: &str) -> Result<bool, String> {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM aether_purpose_exclusions WHERE conversation=?1)",
        [chat], |r| r.get(0)).map_err(|e| e.to_string())
}

// A project-only request without an identified project narrows to the source
// chat, never to some other ambient or uniquely discoverable worktree.
const VISIBLE: &str = "p.family=?1 AND (
   (p.project IS NULL AND ((p.restricted=1 AND t.conversation=?2)
      OR (p.restricted=0 AND (?3 IS NULL OR t.conversation=?2))))
   OR p.project=?3
   OR (?3 IS NULL AND p.restricted=0 AND (?4=1 OR t.conversation=?2 OR
       p.root=(SELECT root FROM aether_purpose_focus WHERE conversation=?2)))
) AND NOT EXISTS (SELECT 1 FROM aether_purpose_exclusions WHERE conversation=t.conversation)";

impl Memory {
    /// A civil day, not a fixed 24-hour duration across clock changes.
    pub(crate) fn purpose_tomorrow(&self, now: u64) -> Option<u64> {
        self.conn.lock().unwrap().query_row(
            "SELECT strftime('%s',?1/1000,'unixepoch','localtime','start of day','+1 day','utc')*1000",
            [now as i64], |r| r.get::<_, i64>(0)).ok().and_then(|v| u64::try_from(v).ok()).filter(|v| *v > now)
    }

    pub(crate) fn purposes_excluded(&self, chat: &str) -> bool {
        excluded(&self.conn.lock().unwrap(), chat).unwrap_or(true)
    }

    /// Invalidate projected data, not the user's transcript. Re-enabling is
    /// deliberately forward-only: no automatic mining of older messages.
    pub(crate) fn exclude_purposes(&self, scope: &Scope, turn: i64, exclude: bool) -> Result<(), String> {
        if !scope.valid() { return Err(CHANGED.into()); }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        user_turn(&tx, &scope.chat, turn)?;
        if exclude == excluded(&tx, &scope.chat)? { return Ok(()); }
        projection::exclude(&tx, &scope.chat)?;
        if exclude {
            for sql in [
                "INSERT OR IGNORE INTO aether_purpose_exclusions VALUES (?1)",
                "DELETE FROM aether_purpose_focus WHERE conversation=?1",
                "DELETE FROM aether_goal_watches WHERE conversation=?1",
                "DELETE FROM aether_purposes WHERE root IN (SELECT id FROM aether_conversation_turns WHERE conversation=?1)",
                "UPDATE aether_purposes SET revision=revision+1 WHERE root IN (
                   SELECT root FROM aether_purpose_parts WHERE user_turn IN (SELECT id FROM aether_conversation_turns WHERE conversation=?1)
                   UNION
                   SELECT root FROM aether_purpose_entries WHERE source_turn IN (SELECT id FROM aether_conversation_turns WHERE conversation=?1)
                      OR changed_by_turn IN (SELECT id FROM aether_conversation_turns WHERE conversation=?1)
                   UNION
                   SELECT root FROM aether_purpose_deps WHERE source_turn IN (SELECT id FROM aether_conversation_turns WHERE conversation=?1)
                 )",
                "DELETE FROM aether_purpose_parts WHERE user_turn IN (SELECT id FROM aether_conversation_turns WHERE conversation=?1)",
                "DELETE FROM aether_purpose_entries WHERE source_turn IN (SELECT id FROM aether_conversation_turns WHERE conversation=?1)",
                "UPDATE aether_purpose_entries SET status='active', changed_by_turn=NULL
                 WHERE changed_by_turn IN (SELECT id FROM aether_conversation_turns WHERE conversation=?1)",
                "DELETE FROM aether_purpose_deps WHERE source_turn IN (SELECT id FROM aether_conversation_turns WHERE conversation=?1)",
            ] { tx.execute(sql, [&scope.chat]).map_err(|e| e.to_string())?; }
        } else {
            tx.execute("DELETE FROM aether_purpose_exclusions WHERE conversation=?1", [&scope.chat]).map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    pub(crate) fn purpose_book(&self, scope: &Scope) -> Result<Option<Book>, String> {
        self.load_purposes(scope, None)
    }

    /// Loads `restricted=1` purposes owned directly by `chat` in `family` so autonomous follow-up
    /// can still notify the owner chat without exposing them to any other chat or project.
    pub(crate) fn purpose_owner_restricted(&self, family: &str, chat: &str) -> Result<Vec<Purpose>, String> {
        let conn = self.conn.lock().unwrap();
        if excluded(&conn, chat)? { return Ok(Vec::new()); }
        let mut stmt = conn.prepare(
            "SELECT DISTINCT p.project FROM aether_purposes p
             JOIN aether_conversation_turns t ON t.id=p.root
             WHERE p.family=?1 AND t.conversation=?2 AND p.restricted=1 AND p.project IS NOT NULL",
        ).map_err(|e| e.to_string())?;
        let projects: Vec<String> = stmt.query_map(params![family, chat], |r| r.get(0))
            .map_err(|e| e.to_string())?
            .collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())?;
        drop(stmt);
        drop(conn);
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for proj in projects {
            let scope = Scope {
                family: family.to_owned(),
                chat: chat.to_owned(),
                project: Some(proj),
                overview: false,
            };
            if let Ok(Some(book)) = self.purpose_book(&scope) {
                for item in book.items {
                    if item.restricted && item.owner == chat && seen.insert(item.id) {
                        out.push(item);
                    }
                }
            }
        }
        Ok(out)
    }

    /// Keyset pages have no recency ceiling. Reading by id is still a
    /// scoped lookup, never a shortcut through the original chat.
    pub(crate) fn purpose_page(&self, scope: &Scope, query: PageQuery) -> Result<Option<Book>, String> {
        self.load_purposes(scope, Some(query))
    }

    fn load_purposes(&self, scope: &Scope, page: Option<PageQuery>) -> Result<Option<Book>, String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        if !scope.valid() || excluded(&tx, &scope.chat)? { return Ok(None); }
        let focus = tx.query_row("SELECT root FROM aether_purpose_focus WHERE conversation=?1",
            [&scope.chat], |r| r.get::<_, i64>(0)).optional().map_err(|e| e.to_string())?;
        let (limit, view_sql, filter_sql, order, p1, p2) = match page {
            None => (MAX_ITEMS, "", "AND (?6=0 AND ?7=0)", "p.touched DESC, p.root DESC", 0i64, 0i64),
            Some(q) if q.id != 0 => (32, "", "AND p.root=?6 AND ?7=0", "p.root DESC", q.id, 0i64),
            Some(q) => {
                let view_sql = match q.view {
                    View::All => "",
                    View::Pending => "AND p.title<>'' AND p.status NOT IN ('completed','abandoned','superseded','lifted') AND NOT EXISTS (SELECT 1 FROM aether_purpose_parts s WHERE s.root=p.root AND s.slot='state' AND s.body IN ('done','cancelled'))",
                    View::Closed => "AND (p.status IN ('completed','abandoned','superseded','lifted') OR EXISTS (SELECT 1 FROM aether_purpose_parts s WHERE s.root=p.root AND s.slot='state' AND s.body IN ('done','cancelled')))",
                };
                if q.before_id != 0 {
                    (32, view_sql, "AND p.root<?6 AND ?7=0", "p.root DESC", q.before_id, 0i64)
                } else if let Some((touched, root)) = q.cursor {
                    (32, view_sql, "AND (p.touched<?6 OR (p.touched=?6 AND p.root<?7))", "p.touched DESC, p.root DESC", touched as i64, root)
                } else {
                    (32, view_sql, "AND (?6=0 AND ?7=0)", "p.touched DESC, p.root DESC", 0i64, 0i64)
                }
            }
        };
        let query = format!(
            "WITH recent AS (SELECT p.*, t.conversation, t.ts FROM aether_purposes p
             JOIN aether_conversation_turns t ON t.id=p.root WHERE {VISIBLE}
               {view_sql} {filter_sql}
             ORDER BY {order} LIMIT ?5)
             SELECT p.root,p.conversation,p.project,p.restricted,p.title,p.ts,p.touched,p.revision,
                    p.kind,p.status,p.epistemic,p.parent_root,p.superseded_by,p.wake_at,
                    n.slot,n.user_turn,n.observed,n.body,n.session_id
             FROM recent p LEFT JOIN aether_purpose_parts n ON n.root=p.root
             ORDER BY {order}");
        let mut items: Vec<Purpose> = Vec::new();
        let mut more = false;
        {
            let mut stmt = tx.prepare(&query).map_err(|e| e.to_string())?;
            let mut rows = stmt.query(params![scope.family, scope.chat, scope.project, scope.overview, limit+1, p1, p2])
                .map_err(|e| e.to_string())?;
            while let Some(r) = rows.next().map_err(|e| e.to_string())? {
                let id = r.get::<_, i64>(0).map_err(|e| e.to_string())?;
                if items.last().is_none_or(|last| last.id != id) {
                    if items.len() >= limit as usize { more = true; break; }
                    let row = || -> rusqlite::Result<Purpose> {
                        Ok(Purpose {
                            id,
                            owner: r.get(1)?,
                            project: r.get(2)?,
                            restricted: r.get(3)?,
                            title: r.get(4)?,
                            started: r.get::<_, i64>(5)? as u64,
                            touched: r.get::<_, i64>(6)? as u64,
                            revision: r.get(7)?,
                            kind: r.get(8)?,
                            status: r.get(9)?,
                            epistemic: r.get(10)?,
                            parent_root: r.get(11)?,
                            superseded_by: r.get(12)?,
                            wake_at: r.get::<_, Option<i64>>(13)?.and_then(|v| u64::try_from(v).ok()),
                            parts: BTreeMap::new(),
                            entries: Vec::new(),
                            deps: Vec::new(),
                            forget: false,
                            forget_entries: Vec::new(),
                        })
                    };
                    items.push(row().map_err(|e| e.to_string())?);
                }
                if let Some(slot) = r.get::<_, Option<String>>(14).map_err(|e| e.to_string())? {
                    let part = || -> rusqlite::Result<Part> {
                        Ok(Part { turn: r.get(15)?, at: r.get::<_, i64>(16)? as u64, body: r.get(17)?, session: r.get(18)? })
                    };
                    items.last_mut().unwrap().parts.insert(slot, part().map_err(|e| e.to_string())?);
                }
            }
        }
        if !items.is_empty() {
            let index_by_root: HashMap<i64, usize> = items.iter().enumerate().map(|(i, p)| (p.id, i)).collect();
            let placeholders = vec!["?"; items.len()].join(",");
            let root_params: Vec<rusqlite::types::Value> = items.iter().map(|p| rusqlite::types::Value::Integer(p.id)).collect();
            let entries_sql = format!(
                "SELECT id, root, entry_type, epistemic, status, summary, rationale, discarded_alternatives,
                        source_turn, changed_by_turn, supersedes_entry, due_at, session_id, created_at, updated_at
                 FROM aether_purpose_entries
                 WHERE root IN ({placeholders})
                 ORDER BY updated_at DESC, id DESC"
            );
            let mut estmt = tx.prepare(&entries_sql).map_err(|e| e.to_string())?;
            let mut erows = estmt.query(rusqlite::params_from_iter(root_params.iter())).map_err(|e| e.to_string())?;
            while let Some(r) = erows.next().map_err(|e| e.to_string())? {
                let root: i64 = r.get(1).map_err(|e| e.to_string())?;
                if let Some(&idx) = index_by_root.get(&root) {
                    let discarded_raw: Option<String> = r.get(7).map_err(|e| e.to_string())?;
                    let discarded_alternatives = discarded_raw
                        .and_then(|s| serde_json::from_str::<Vec<DiscardedAlternative>>(&s).ok())
                        .unwrap_or_default();
                    let entry = PurposeEntry {
                        id: r.get(0).map_err(|e| e.to_string())?,
                        root,
                        entry_type: r.get(2).map_err(|e| e.to_string())?,
                        epistemic: r.get(3).map_err(|e| e.to_string())?,
                        status: r.get(4).map_err(|e| e.to_string())?,
                        summary: r.get(5).map_err(|e| e.to_string())?,
                        rationale: r.get(6).map_err(|e| e.to_string())?,
                        discarded_alternatives,
                        source_turn: r.get(8).map_err(|e| e.to_string())?,
                        changed_by_turn: r.get(9).map_err(|e| e.to_string())?,
                        supersedes_entry: r.get(10).map_err(|e| e.to_string())?,
                        due_at: r.get::<_, Option<i64>>(11).map_err(|e| e.to_string())?.and_then(|v| u64::try_from(v).ok()),
                        session_id: r.get(12).map_err(|e| e.to_string())?,
                        created_at: r.get::<_, i64>(13).map_err(|e| e.to_string())? as u64,
                        updated_at: r.get::<_, i64>(14).map_err(|e| e.to_string())? as u64,
                    };
                    items[idx].entries.push(entry);
                }
            }
            let deps_sql = format!(
                "SELECT root, depends_on, relation, source_turn
                 FROM aether_purpose_deps
                 WHERE root IN ({placeholders})
                 ORDER BY depends_on ASC"
            );
            let mut dstmt = tx.prepare(&deps_sql).map_err(|e| e.to_string())?;
            let mut drows = dstmt.query(rusqlite::params_from_iter(root_params.iter())).map_err(|e| e.to_string())?;
            while let Some(r) = drows.next().map_err(|e| e.to_string())? {
                let root: i64 = r.get(0).map_err(|e| e.to_string())?;
                if let Some(&idx) = index_by_root.get(&root) {
                    items[idx].deps.push(PurposeDep {
                        root,
                        depends_on: r.get(1).map_err(|e| e.to_string())?,
                        relation: r.get(2).map_err(|e| e.to_string())?,
                        source_turn: r.get(3).map_err(|e| e.to_string())?,
                    });
                }
            }
        }
        Ok(Some(Book { focus: focus.filter(|id| items.iter().any(|p| p.id == *id)), items, more }))
    }

    pub(crate) fn edit_purposes(&self, scope: &Scope, turn: i64, items: &[&Purpose], focus: Option<i64>) -> Result<bool, String> {
        self.store_purposes(scope, Some(turn), items, focus, None)
    }

    /// A new observation and its (optional) single local message share a transaction.
    /// A second window cannot deliver against a revision the user muted or cancelled.
    pub(crate) fn observe_purpose(&self, scope: &Scope, item: &Purpose, notice: Option<(&str, u64)>) -> Result<(), String> {
        self.store_purposes(scope, None, &[item], None, notice).map(|_| ())
    }

    fn store_purposes(&self, scope: &Scope, turn: Option<i64>, items: &[&Purpose], focus: Option<i64>,
        notice: Option<(&str, u64)>) -> Result<bool, String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        if !scope.valid() || excluded(&tx, &scope.chat)? { return Err(CHANGED.into()); }
        if let Some(turn) = turn { user_turn(&tx, &scope.chat, turn)?; }
        let mut revised = false;
        for item in items {
            if item.parts.len() > 32 || item.title.len() > 1024 || item.parts.values().any(|p| p.body.len() > 4096) {
                return Err(CHANGED.into());
            }
            if item.revision == 0 {
                if turn != Some(item.id) || item.owner != scope.chat || item.forget { return Err(CHANGED.into()); }
                tx.execute(
                    "INSERT INTO aether_purposes(root,family,project,restricted,title,touched,revision,kind,status,epistemic,parent_root,superseded_by,wake_at)
                     VALUES (?1,?2,?3,?4,?5,?6,1,?7,?8,?9,?10,?11,?12)",
                    params![
                        item.id, scope.family, item.project, item.restricted, item.title, item.touched as i64,
                        item.kind, item.status, item.epistemic, item.parent_root, item.superseded_by,
                        item.wake_at.map(|v| v as i64)
                    ],
                ).map_err(|e| e.to_string())?;
            } else {
                let access = format!("SELECT EXISTS(SELECT 1 FROM aether_purposes p JOIN aether_conversation_turns t
                    ON t.id=p.root WHERE {VISIBLE} AND p.root=?5 AND p.revision=?6)");
                let current: bool = tx.query_row(&access, params![scope.family, scope.chat, scope.project, scope.overview,
                    item.id, item.revision], |r| r.get(0)).map_err(|e| e.to_string())?;
                if !current { return Err(CHANGED.into()); }
                if turn.is_some() { revised |= projection::revise(&tx, item).map_err(|e| e.to_string())?; }
                if item.forget {
                    if turn.is_none() { return Err(CHANGED.into()); }
                    cleanup_purpose_followups(&tx, item.id)?;
                    tx.execute("DELETE FROM aether_purposes WHERE root=?1", [item.id]).map_err(|e| e.to_string())?;
                    continue;
                }
                if matches!(item.get("state"), Some("done" | "cancelled"))
                    || CLOSED_STATUSES.contains(&item.status.as_str())
                    || item.get("mute").is_some()
                {
                    cleanup_purpose_followups(&tx, item.id)?;
                }
                tx.execute(
                    "UPDATE aether_purposes
                     SET revision=revision+1, project=?1, restricted=?2, touched=?3,
                         kind=?4, status=?5, epistemic=?6, parent_root=?7, superseded_by=?8, wake_at=?9
                     WHERE root=?10",
                    params![
                        item.project, item.restricted, item.touched as i64,
                        item.kind, item.status, item.epistemic, item.parent_root, item.superseded_by,
                        item.wake_at.map(|v| v as i64), item.id
                    ],
                ).map_err(|e| e.to_string())?;
                tx.execute("DELETE FROM aether_purpose_parts WHERE root=?1", [item.id]).map_err(|e| e.to_string())?;
                for entry_id in &item.forget_entries {
                    tx.execute("DELETE FROM aether_purpose_entries WHERE id=?1 AND root=?2", params![entry_id, item.id])
                        .map_err(|e| e.to_string())?;
                }
            }
            if let Some(turn) = turn {
                projection::link(&tx, item.id, turn).map_err(|e| e.to_string())?;
            }
            for (slot, part) in &item.parts {
                let bare = part.session.as_deref().map(|s| s.rsplit(':').next().unwrap_or(s));
                let rows = tx.execute("INSERT INTO aether_purpose_parts(root,slot,user_turn,observed,body,session_id)
                    SELECT ?1,?2,id,?4,?5,?6 FROM aether_conversation_turns t WHERE id=?3 AND role='user'
                    AND (conversation=?7 OR substr(conversation,1,length(?7)+1)=?7 || '-')
                    AND NOT EXISTS (SELECT 1 FROM aether_purpose_exclusions WHERE conversation=t.conversation)
                    AND NOT EXISTS (SELECT 1 FROM hidden_agents WHERE session_id IN (?6,?8))",
                    params![item.id, slot, part.turn, part.at as i64, part.body, part.session, scope.family, bare])
                    .map_err(|e| e.to_string())?;
                if rows != 1 { return Err(CHANGED.into()); }
            }
        }
        if let Some(turn) = turn {
            tx.execute("DELETE FROM aether_purpose_focus WHERE conversation=?1", [&scope.chat]).map_err(|e| e.to_string())?;
            if let Some(root) = focus {
                if !items.iter().any(|p| !p.forget && p.id == root) { return Err(CHANGED.into()); }
                tx.execute("INSERT INTO aether_purpose_focus(conversation,user_turn,root) VALUES (?1,?2,?3)",
                    params![scope.chat, turn, root]).map_err(|e| e.to_string())?;
            }
        }
        if let Some((text, now)) = notice { projection::display(&tx, &scope.chat, text, now)?; }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(revised)
    }

    pub(crate) fn purpose_upsert_goal(&self, scope: &Scope, turn: i64, now: u64, input: UpsertGoalInput) -> Result<RecordOutcome, String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        if !scope.valid() || excluded(&tx, &scope.chat)? { return Err(CHANGED.into()); }
        user_turn(&tx, &scope.chat, turn)?;
        let epistemic = input.epistemic.as_deref().unwrap_or("user_direct");
        if !EPISTEMIC_TIERS.contains(&epistemic) { return Err("Invalid epistemic tier".into()); }
        let req_status = input.status.as_deref().unwrap_or("active");
        if !PURPOSE_STATUSES.contains(&req_status) { return Err("Invalid purpose status".into()); }
        if CLOSED_STATUSES.contains(&req_status) && input.id.is_none() {
            return Err("Use set_status to close an existing goal".into());
        }
        let title = input.title.as_deref().map(str::trim).unwrap_or("");
        if title.len() > 1024 { return Err("Purpose title too long".into()); }
        if let Some(parent) = input.parent_root {
            if Some(parent) == input.id || (input.id.is_none() && parent == turn) {
                return Err("A purpose cannot be its own parent".into());
            }
            visible_purpose(&tx, scope, parent)?.ok_or_else(|| CHANGED.to_owned())?;
        }

        let target_id = if let Some(id) = input.id {
            Some(id)
        } else if let Some((existing_title, existing_kind, existing_status, _)) = visible_purpose(&tx, scope, turn)? {
            if is_purpose_closed(&tx, turn, &existing_status)? {
                return Err("Cannot modify a closed goal without explicit set_status to active".into());
            }
            if !existing_title.is_empty() && existing_kind != "standalone" && !title.is_empty()
                && existing_title.trim().to_lowercase() != title.to_lowercase()
            {
                return Err("Only one new goal can be created per user turn; pass id to update the existing goal".into());
            }
            Some(turn)
        } else if !title.is_empty() {
            find_open_by_title(&tx, scope, title)?
        } else {
            None
        };

        let (purpose_id, status, revision, retired) = if let Some(id) = target_id {
            let Some((old_title, old_kind, old_status, old_rev)) = visible_purpose(&tx, scope, id)? else {
                return Err(CHANGED.into());
            };
            if is_purpose_closed(&tx, id, &old_status)? {
                return Err("Cannot modify a closed goal without explicit set_status to active".into());
            }
            let new_title = if !title.is_empty() { title } else { old_title.as_str() };
            let new_kind = if !new_title.is_empty() { "goal" } else { old_kind.as_str() };
            let new_status = input.status.as_deref().unwrap_or(old_status.as_str());
            let new_epistemic = input.epistemic.as_deref();
            let new_rev = old_rev + 1;
            let wake_at = if new_status == "paused" { input.wake_at.map(|v| v as i64) } else { None };
            tx.execute(
                "UPDATE aether_purposes
                 SET title=?1, kind=?2, status=?3,
                     epistemic=COALESCE(?4, epistemic),
                     parent_root=COALESCE(?5, parent_root),
                     wake_at=CASE WHEN ?3='paused' THEN COALESCE(?6, wake_at) ELSE NULL END,
                     touched=MAX(touched, ?7), revision=?8
                 WHERE root=?9",
                params![new_title, new_kind, new_status, new_epistemic, input.parent_root, wake_at, now as i64, new_rev, id],
            ).map_err(|e| e.to_string())?;
            let retired = CLOSED_STATUSES.contains(&new_status);
            if retired {
                cleanup_closed_parts(&tx, id)?;
                cleanup_purpose_followups(&tx, id)?;
                tx.execute("DELETE FROM aether_purpose_focus WHERE root=?1", [id]).map_err(|e| e.to_string())?;
                projection::retire(&tx, id).map_err(|e| e.to_string())?;
            } else if new_kind == "goal" && new_status != "paused" {
                set_focus(&tx, &scope.chat, turn, id)?;
            }
            projection::link(&tx, id, turn).map_err(|e| e.to_string())?;
            (id, new_status.to_string(), new_rev, retired)
        } else {
            if title.is_empty() {
                return Err("upsert_goal requires a non-empty title".into());
            }
            enforce_family_purpose_cap(&tx, &scope.family)?;
            let wake_at = if req_status == "paused" { input.wake_at.map(|v| v as i64) } else { None };
            tx.execute(
                "INSERT INTO aether_purposes(root,family,project,restricted,title,touched,revision,kind,status,epistemic,parent_root,superseded_by,wake_at)
                 VALUES (?1,?2,?3,0,?4,?5,1,'goal',?6,?7,?8,NULL,?9)",
                params![turn, scope.family, scope.project, title, now as i64, req_status, epistemic, input.parent_root, wake_at],
            ).map_err(|e| e.to_string())?;
            if req_status != "paused" {
                set_focus(&tx, &scope.chat, turn, turn)?;
            }
            projection::link(&tx, turn, turn).map_err(|e| e.to_string())?;
            (turn, req_status.to_string(), 1, false)
        };

        tx.commit().map_err(|e| e.to_string())?;
        Ok(RecordOutcome { purpose_id, entry_id: None, status, revision, retired })
    }

    pub(crate) fn purpose_add_entry(&self, scope: &Scope, turn: i64, now: u64, input: AddEntryInput) -> Result<RecordOutcome, String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        if !scope.valid() || excluded(&tx, &scope.chat)? { return Err(CHANGED.into()); }
        user_turn(&tx, &scope.chat, turn)?;
        if !ENTRY_TYPES.contains(&input.entry_type.as_str()) { return Err("Invalid entry_type".into()); }
        if !EPISTEMIC_TIERS.contains(&input.epistemic.as_str()) { return Err("Invalid epistemic tier".into()); }
        let summary = input.summary.trim();
        if summary.is_empty() || summary.len() > 2048 { return Err("Invalid entry summary".into()); }
        if input.rationale.as_deref().is_some_and(|r| r.len() > 2048) { return Err("Entry rationale too long".into()); }
        if input.discarded_alternatives.len() > 4 { return Err("Too many discarded alternatives".into()); }
        if let Some(ref sid) = input.session_id {
            if session_hidden(&tx, sid)? { return Err(CHANGED.into()); }
        }

        let (root, kind, status, mut revision) = match input.purpose_id {
            Some(id) => {
                let Some((_, kind, status, rev)) = visible_purpose(&tx, scope, id)? else {
                    return Err(CHANGED.into());
                };
                if is_purpose_closed(&tx, id, &status)? {
                    return Err("Cannot append to a closed goal without explicit set_status to active".into());
                }
                (id, kind, status, rev)
            }
            None => {
                if let Some((_, kind, status, rev)) = visible_purpose(&tx, scope, turn)? {
                    if is_purpose_closed(&tx, turn, &status)? {
                        return Err("Cannot append to a closed goal without explicit set_status to active".into());
                    }
                    (turn, kind, status, rev)
                } else {
                    enforce_family_purpose_cap(&tx, &scope.family)?;
                    tx.execute(
                        "INSERT INTO aether_purposes(root,family,project,restricted,title,touched,revision,kind,status,epistemic,parent_root,superseded_by,wake_at)
                         VALUES (?1,?2,?3,0,'',?4,1,'standalone','active',?5,NULL,NULL,NULL)",
                        params![turn, scope.family, scope.project, now as i64, input.epistemic],
                    ).map_err(|e| e.to_string())?;
                    (turn, "standalone".into(), "active".into(), 0)
                }
            }
        };

        enforce_purpose_entry_cap(&tx, root)?;
        let discarded_json = encode_discarded(&input.discarded_alternatives)?;
        let rationale = input.rationale.as_deref().map(str::trim).filter(|s| !s.is_empty());
        tx.execute(
            "INSERT INTO aether_purpose_entries(
                root, entry_type, epistemic, status, summary, rationale, discarded_alternatives,
                source_turn, changed_by_turn, supersedes_entry, due_at, session_id, created_at, updated_at
             ) VALUES (?1,?2,?3,'active',?4,?5,?6,?7,NULL,NULL,?8,?9,?10,?10)",
            params![
                root, input.entry_type, input.epistemic, summary, rationale, discarded_json,
                turn, input.due_at.map(|v| v as i64), input.session_id, now as i64
            ],
        ).map_err(|e| e.to_string())?;
        let entry_id = tx.last_insert_rowid();
        if revision == 0 {
            revision = 1;
        } else {
            revision += 1;
            tx.execute(
                "UPDATE aether_purposes SET touched=MAX(touched, ?1), revision=?2 WHERE root=?3",
                params![now as i64, revision, root],
            ).map_err(|e| e.to_string())?;
        }
        if kind == "goal" && status != "paused" {
            set_focus(&tx, &scope.chat, turn, root)?;
        }
        projection::link(&tx, root, turn).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(RecordOutcome { purpose_id: root, entry_id: Some(entry_id), status, revision, retired: false })
    }

    pub(crate) fn purpose_supersede_entry(&self, scope: &Scope, turn: i64, now: u64, input: SupersedeEntryInput) -> Result<RecordOutcome, String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        if !scope.valid() || excluded(&tx, &scope.chat)? { return Err(CHANGED.into()); }
        user_turn(&tx, &scope.chat, turn)?;
        if !EPISTEMIC_TIERS.contains(&input.epistemic.as_str()) { return Err("Invalid epistemic tier".into()); }
        let summary = input.summary.trim();
        if summary.is_empty() || summary.len() > 2048 { return Err("Invalid entry summary".into()); }
        if input.rationale.as_deref().is_some_and(|r| r.len() > 2048) { return Err("Entry rationale too long".into()); }
        if input.discarded_alternatives.len() > 4 { return Err("Too many discarded alternatives".into()); }

        let sql = format!(
            "SELECT e.root, e.entry_type, e.status, p.status, p.revision
             FROM aether_purpose_entries e
             JOIN aether_purposes p ON p.root=e.root
             JOIN aether_conversation_turns t ON t.id=p.root
             WHERE {VISIBLE} AND e.id=?5"
        );
        let found: Option<(i64, String, String, String, i64)> = tx.query_row(
            &sql,
            params![scope.family, scope.chat, scope.project, scope.overview, input.supersedes_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        ).optional().map_err(|e| e.to_string())?;
        let Some((root, old_type, old_entry_status, purpose_status, old_rev)) = found else {
            return Err(CHANGED.into());
        };
        if input.purpose_id.is_some_and(|pid| pid != root) { return Err(CHANGED.into()); }
        if is_purpose_closed(&tx, root, &purpose_status)? {
            return Err("Cannot supersede an entry on a closed goal without explicit set_status to active".into());
        }
        if old_entry_status != "active" {
            return Err("Entry is already inactive and cannot be superseded".into());
        }
        let entry_type = input.entry_type.as_deref().unwrap_or(old_type.as_str());
        if !ENTRY_TYPES.contains(&entry_type) { return Err("Invalid entry_type".into()); }

        let discarded_json = encode_discarded(&input.discarded_alternatives)?;
        let rationale = input.rationale.as_deref().map(str::trim).filter(|s| !s.is_empty());
        tx.execute(
            "UPDATE aether_purpose_entries SET status='superseded', changed_by_turn=?1, updated_at=?2 WHERE id=?3",
            params![turn, now as i64, input.supersedes_id],
        ).map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO aether_purpose_entries(
                root, entry_type, epistemic, status, summary, rationale, discarded_alternatives,
                source_turn, changed_by_turn, supersedes_entry, due_at, session_id, created_at, updated_at
             ) VALUES (?1,?2,?3,'active',?4,?5,?6,?7,NULL,?8,?9,NULL,?10,?10)",
            params![
                root, entry_type, input.epistemic, summary, rationale, discarded_json,
                turn, input.supersedes_id, input.due_at.map(|v| v as i64), now as i64
            ],
        ).map_err(|e| e.to_string())?;
        let new_entry_id = tx.last_insert_rowid();
        let new_rev = old_rev + 1;
        tx.execute(
            "UPDATE aether_purposes SET touched=MAX(touched, ?1), revision=?2 WHERE root=?3",
            params![now as i64, new_rev, root],
        ).map_err(|e| e.to_string())?;
        projection::retire(&tx, root).map_err(|e| e.to_string())?;
        projection::link(&tx, root, turn).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(RecordOutcome {
            purpose_id: root,
            entry_id: Some(new_entry_id),
            status: purpose_status,
            revision: new_rev,
            retired: true,
        })
    }

    pub(crate) fn purpose_set_status(&self, scope: &Scope, turn: i64, now: u64, input: SetStatusInput) -> Result<RecordOutcome, String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        if !scope.valid() || excluded(&tx, &scope.chat)? { return Err(CHANGED.into()); }
        user_turn(&tx, &scope.chat, turn)?;

        if let Some(entry_id) = input.entry_id {
            if !ENTRY_STATUSES.contains(&input.status.as_str()) { return Err("Invalid entry status".into()); }
            let sql = format!(
                "SELECT e.root, e.status, p.status, p.revision
                 FROM aether_purpose_entries e
                 JOIN aether_purposes p ON p.root=e.root
                 JOIN aether_conversation_turns t ON t.id=p.root
                 WHERE {VISIBLE} AND e.id=?5"
            );
            let found: Option<(i64, String, String, i64)> = tx.query_row(
                &sql,
                params![scope.family, scope.chat, scope.project, scope.overview, entry_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            ).optional().map_err(|e| e.to_string())?;
            let Some((root, old_entry_status, purpose_status, old_rev)) = found else {
                return Err(CHANGED.into());
            };
            if input.purpose_id.is_some_and(|pid| pid != root) { return Err(CHANGED.into()); }
            if is_purpose_closed(&tx, root, &purpose_status)? {
                return Err("Cannot change entry status on a closed goal without explicit set_status to active".into());
            }
            if input.status == "active" && old_entry_status != "active" {
                enforce_purpose_entry_cap(&tx, root)?;
            }
            let changed_turn = if input.status == "active" { None } else { Some(turn) };
            tx.execute(
                "UPDATE aether_purpose_entries SET status=?1, changed_by_turn=?2, updated_at=?3 WHERE id=?4",
                params![input.status, changed_turn, now as i64, entry_id],
            ).map_err(|e| e.to_string())?;
            let new_rev = old_rev + 1;
            tx.execute(
                "UPDATE aether_purposes SET touched=MAX(touched, ?1), revision=?2 WHERE root=?3",
                params![now as i64, new_rev, root],
            ).map_err(|e| e.to_string())?;
            let retired = input.status != "active";
            if retired {
                projection::retire(&tx, root).map_err(|e| e.to_string())?;
            }
            projection::link(&tx, root, turn).map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
            return Ok(RecordOutcome {
                purpose_id: root,
                entry_id: Some(entry_id),
                status: input.status,
                revision: new_rev,
                retired,
            });
        }

        if !PURPOSE_STATUSES.contains(&input.status.as_str()) { return Err("Invalid purpose status".into()); }
        let root = input.purpose_id.ok_or_else(|| "set_status requires id".to_owned())?;
        let Some((_, kind, old_status, old_rev)) = visible_purpose(&tx, scope, root)? else {
            return Err(CHANGED.into());
        };
        let was_closed = is_purpose_closed(&tx, root, &old_status)?;
        if was_closed && input.status != "active" {
            return Err("Closed goal can only transition to active".into());
        }
        if was_closed && input.status == "active" {
            enforce_family_purpose_cap(&tx, &scope.family)?;
        }
        let wake_at = if input.status == "paused" { input.wake_at.map(|v| v as i64) } else { None };
        let new_rev = old_rev + 1;
        tx.execute(
            "UPDATE aether_purposes SET status=?1, wake_at=?2, touched=MAX(touched, ?3), revision=?4 WHERE root=?5",
            params![input.status, wake_at, now as i64, new_rev, root],
        ).map_err(|e| e.to_string())?;
        // Keep legacy slots consistent with authoritative v2 status.
        tx.execute("DELETE FROM aether_purpose_parts WHERE root=?1 AND slot IN ('state','after')", [root])
            .map_err(|e| e.to_string())?;
        let retired = CLOSED_STATUSES.contains(&input.status.as_str());
        if retired {
            cleanup_closed_parts(&tx, root)?;
            cleanup_purpose_followups(&tx, root)?;
            tx.execute("DELETE FROM aether_purpose_focus WHERE root=?1", [root]).map_err(|e| e.to_string())?;
            projection::retire(&tx, root).map_err(|e| e.to_string())?;
        } else if input.status == "paused" {
            tx.execute("DELETE FROM aether_purpose_focus WHERE conversation=?1 AND root=?2", params![scope.chat, root])
                .map_err(|e| e.to_string())?;
        } else if kind == "goal" {
            set_focus(&tx, &scope.chat, turn, root)?;
        }
        projection::link(&tx, root, turn).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(RecordOutcome { purpose_id: root, entry_id: None, status: input.status, revision: new_rev, retired })
    }

    pub(crate) fn purpose_link_dep(&self, scope: &Scope, turn: i64, now: u64, input: LinkDepInput) -> Result<RecordOutcome, String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        if !scope.valid() || excluded(&tx, &scope.chat)? { return Err(CHANGED.into()); }
        user_turn(&tx, &scope.chat, turn)?;
        if input.root == input.depends_on { return Err("A purpose cannot depend on itself".into()); }
        if !DEP_RELATIONS.contains(&input.relation.as_str()) { return Err("Invalid dependency relation".into()); }
        let Some((_, _, status, old_rev)) = visible_purpose(&tx, scope, input.root)? else {
            return Err(CHANGED.into());
        };
        if is_purpose_closed(&tx, input.root, &status)? {
            return Err("Cannot link dependency on a closed goal without explicit set_status to active".into());
        }
        visible_purpose(&tx, scope, input.depends_on)?.ok_or_else(|| CHANGED.to_owned())?;
        tx.execute(
            "INSERT INTO aether_purpose_deps(root, depends_on, relation, source_turn)
             VALUES (?1,?2,?3,?4)
             ON CONFLICT(root, depends_on) DO UPDATE SET relation=excluded.relation, source_turn=excluded.source_turn",
            params![input.root, input.depends_on, input.relation, turn],
        ).map_err(|e| e.to_string())?;
        let new_rev = old_rev + 1;
        tx.execute(
            "UPDATE aether_purposes SET touched=MAX(touched, ?1), revision=?2 WHERE root=?3",
            params![now as i64, new_rev, input.root],
        ).map_err(|e| e.to_string())?;
        projection::link(&tx, input.root, turn).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(RecordOutcome { purpose_id: input.root, entry_id: None, status, revision: new_rev, retired: false })
    }
}

fn visible_purpose(conn: &Connection, scope: &Scope, root: i64) -> Result<Option<(String, String, String, i64)>, String> {
    let sql = format!(
        "SELECT p.title, p.kind, p.status, p.revision
         FROM aether_purposes p
         JOIN aether_conversation_turns t ON t.id=p.root
         WHERE {VISIBLE} AND p.root=?5"
    );
    conn.query_row(
        &sql,
        params![scope.family, scope.chat, scope.project, scope.overview, root],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    ).optional().map_err(|e| e.to_string())
}

fn find_open_by_title(conn: &Connection, scope: &Scope, title: &str) -> Result<Option<i64>, String> {
    let sql = format!(
        "SELECT p.root, p.title
         FROM aether_purposes p
         JOIN aether_conversation_turns t ON t.id=p.root
         WHERE {VISIBLE}
           AND p.title<>''
           AND p.status NOT IN ('completed','abandoned','superseded','lifted')
           AND NOT EXISTS (SELECT 1 FROM aether_purpose_parts s WHERE s.root=p.root AND s.slot='state' AND s.body IN ('done','cancelled'))
         ORDER BY p.touched DESC, p.root DESC"
    );
    let needle = title.trim().to_lowercase();
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let mut rows = stmt.query(params![scope.family, scope.chat, scope.project, scope.overview]).map_err(|e| e.to_string())?;
    while let Some(r) = rows.next().map_err(|e| e.to_string())? {
        let root: i64 = r.get(0).map_err(|e| e.to_string())?;
        let existing: String = r.get(1).map_err(|e| e.to_string())?;
        if existing.trim().to_lowercase() == needle {
            return Ok(Some(root));
        }
    }
    Ok(None)
}

fn is_purpose_closed(conn: &Connection, root: i64, status: &str) -> Result<bool, String> {
    if CLOSED_STATUSES.contains(&status) { return Ok(true); }
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM aether_purpose_parts WHERE root=?1 AND slot='state' AND body IN ('done','cancelled'))",
        [root], |r| r.get(0),
    ).map_err(|e| e.to_string())
}

fn enforce_family_purpose_cap(conn: &Connection, family: &str) -> Result<(), String> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM aether_purposes p
         WHERE p.family=?1
           AND p.status NOT IN ('completed','abandoned','superseded','lifted')
           AND NOT EXISTS (SELECT 1 FROM aether_purpose_parts s WHERE s.root=p.root AND s.slot='state' AND s.body IN ('done','cancelled'))",
        [family], |r| r.get(0),
    ).map_err(|e| e.to_string())?;
    if count >= MAX_ACTIVE_PURPOSES_PER_FAMILY {
        return Err(format!("Active purposes limit reached ({MAX_ACTIVE_PURPOSES_PER_FAMILY})"));
    }
    Ok(())
}

fn enforce_purpose_entry_cap(conn: &Connection, root: i64) -> Result<(), String> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM aether_purpose_entries WHERE root=?1 AND status='active'",
        [root], |r| r.get(0),
    ).map_err(|e| e.to_string())?;
    if count >= MAX_ACTIVE_ENTRIES_PER_PURPOSE {
        return Err(format!("Active entries limit reached ({MAX_ACTIVE_ENTRIES_PER_PURPOSE})"));
    }
    Ok(())
}

fn session_hidden(conn: &Connection, sid: &str) -> Result<bool, String> {
    let bare = sid.rsplit(':').next().unwrap_or(sid);
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM hidden_agents WHERE session_id IN (?1, ?2))",
        params![sid, bare], |r| r.get(0),
    ).map_err(|e| e.to_string())
}

fn encode_discarded(items: &[DiscardedAlternative]) -> Result<Option<String>, String> {
    if items.is_empty() { return Ok(None); }
    serde_json::to_string(items).map(Some).map_err(|e| e.to_string())
}

fn cleanup_closed_parts(conn: &Connection, root: i64) -> Result<(), String> {
    conn.execute(
        "DELETE FROM aether_purpose_parts WHERE root=?1 AND slot IN ('wait','after','condition','offer','notify','state')",
        [root],
    ).map_err(|e| e.to_string())?;
    Ok(())
}

/// Unifies watch and follow-up claim lifecycles when a purpose is closed, cancelled, muted or forgotten.
fn cleanup_purpose_followups(conn: &Connection, root: i64) -> Result<(), String> {
    conn.execute("DELETE FROM aether_goal_watches WHERE purpose_root=?1", [root])
        .map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE aether_followup_claims SET state='suppressed' WHERE purpose_root=?1 AND state='deferred'",
        [root],
    ).map_err(|e| e.to_string())?;
    Ok(())
}

fn set_focus(conn: &Connection, chat: &str, turn: i64, root: i64) -> Result<(), String> {
    conn.execute(
        "INSERT INTO aether_purpose_focus(conversation,user_turn,root) VALUES (?1,?2,?3)
         ON CONFLICT(conversation) DO UPDATE SET user_turn=excluded.user_turn, root=excluded.root",
        params![chat, turn, root],
    ).map_err(|e| e.to_string())?;
    Ok(())
}
