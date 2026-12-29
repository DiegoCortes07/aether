//! Small derived records, never an index of conversation bodies. The originating
//! turn (not the provider, summary or API key) owns a purpose. Deleting a turn
//! revokes its contributions. Every write compares the revision read before it.
use super::{params, Memory};
use rusqlite::{Connection, OptionalExtension};
use std::collections::BTreeMap;

#[cfg(test)]
mod tests;
mod projection;
pub(super) use projection::retire_turns;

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
    pub started: u64,
    pub touched: u64,
    pub parts: BTreeMap<String, Part>,
    pub forget: bool,
    revision: i64,
}

impl Purpose {
    pub(crate) fn new(scope: &Scope, id: i64, started: u64, title: String) -> Self {
        Self { id, owner: scope.chat.clone(), project: scope.project.clone(), restricted: false,
            title, started, touched: started, parts: BTreeMap::new(), forget: false, revision: 0 }
    }

    pub(crate) fn put(&mut self, slot: &str, turn: i64, at: u64, body: impl Into<String>) {
        self.touched = self.touched.max(at);
        self.parts.insert(slot.to_string(), Part { turn, at, body: body.into(), session: None });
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
                "UPDATE aether_purposes SET revision=revision+1 WHERE root IN
                 (SELECT root FROM aether_purpose_parts WHERE user_turn IN (SELECT id FROM aether_conversation_turns WHERE conversation=?1))",
                "DELETE FROM aether_purpose_parts WHERE user_turn IN (SELECT id FROM aether_conversation_turns WHERE conversation=?1)",
            ] { tx.execute(sql, [&scope.chat]).map_err(|e| e.to_string())?; }
        } else {
            tx.execute("DELETE FROM aether_purpose_exclusions WHERE conversation=?1", [&scope.chat]).map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    pub(crate) fn purpose_book(&self, scope: &Scope) -> Result<Option<Book>, String> {
        self.load_purposes(scope, None)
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
                    View::Pending => "AND p.title<>'' AND NOT EXISTS (SELECT 1 FROM aether_purpose_parts s WHERE s.root=p.root AND s.slot='state' AND s.body IN ('done','cancelled'))",
                    View::Closed => "AND EXISTS (SELECT 1 FROM aether_purpose_parts s WHERE s.root=p.root AND s.slot='state' AND s.body IN ('done','cancelled'))",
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
                    n.slot,n.user_turn,n.observed,n.body,n.session_id
             FROM recent p LEFT JOIN aether_purpose_parts n ON n.root=p.root
             ORDER BY {order}");
        let mut stmt = tx.prepare(&query).map_err(|e| e.to_string())?;
        let mut rows = stmt.query(params![scope.family, scope.chat, scope.project, scope.overview, limit+1, p1, p2])
            .map_err(|e| e.to_string())?;
        let mut items: Vec<Purpose> = Vec::new();
        let mut more = false;
        while let Some(r) = rows.next().map_err(|e| e.to_string())? {
            let id = r.get::<_, i64>(0).map_err(|e| e.to_string())?;
            if items.last().is_none_or(|last| last.id != id) {
                if items.len() >= limit as usize { more = true; break; }
                let row = || -> rusqlite::Result<Purpose> {
                    Ok(Purpose { id, owner: r.get(1)?, project: r.get(2)?, restricted: r.get(3)?,
                        title: r.get(4)?, started: r.get::<_, i64>(5)? as u64, touched: r.get::<_, i64>(6)? as u64,
                        revision: r.get(7)?, parts: BTreeMap::new(), forget: false })
                };
                items.push(row().map_err(|e| e.to_string())?);
            }
            if let Some(slot) = r.get::<_, Option<String>>(8).map_err(|e| e.to_string())? {
                let part = || -> rusqlite::Result<Part> {
                    Ok(Part { turn: r.get(9)?, at: r.get::<_, i64>(10)? as u64, body: r.get(11)?, session: r.get(12)? })
                };
                items.last_mut().unwrap().parts.insert(slot, part().map_err(|e| e.to_string())?);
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
                tx.execute("INSERT INTO aether_purposes(root,family,project,restricted,title,touched,revision)
                    VALUES (?1,?2,?3,?4,?5,?6,1)", params![item.id, scope.family, item.project, item.restricted,
                        item.title, item.touched as i64]).map_err(|e| e.to_string())?;
            } else {
                let access = format!("SELECT EXISTS(SELECT 1 FROM aether_purposes p JOIN aether_conversation_turns t
                    ON t.id=p.root WHERE {VISIBLE} AND p.root=?5 AND p.revision=?6)");
                let current: bool = tx.query_row(&access, params![scope.family, scope.chat, scope.project, scope.overview,
                    item.id, item.revision], |r| r.get(0)).map_err(|e| e.to_string())?;
                if !current { return Err(CHANGED.into()); }
                if turn.is_some() { revised |= projection::revise(&tx, item).map_err(|e| e.to_string())?; }
                if item.forget {
                    if turn.is_none() { return Err(CHANGED.into()); }
                    tx.execute("DELETE FROM aether_purposes WHERE root=?1", [item.id]).map_err(|e| e.to_string())?;
                    continue;
                }
                tx.execute("UPDATE aether_purposes SET revision=revision+1, project=?1, restricted=?2, touched=?3 WHERE root=?4",
                    params![item.project, item.restricted, item.touched as i64, item.id]).map_err(|e| e.to_string())?;
                tx.execute("DELETE FROM aether_purpose_parts WHERE root=?1", [item.id]).map_err(|e| e.to_string())?;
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
}
