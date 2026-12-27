//! Agents the user hid or deleted: one persisted flag per session id, one shared set every view reads.
//!
//! Hide keeps everything and only removes the agent from what is listed (the terminal and what
//! AETHER shows the model) until `unhide_agent`. Delete (`delete_agent`) also forgets what Radar stored about
//! that session (its record, its tool digests, its verification receipts) and keeps the flag so the live
//! observation of a process that is still running cannot bring it back. Neither touches another tool's files
//! (transcripts, configuration), the feed cursors, project memory, the audit log, or any process.
use super::*;
use std::collections::HashSet;
use std::sync::RwLock;

const MAX_ID_CHARS: usize = 200;
// Reserved namespace carried by the cross-process hidden mirror, never a user-facing hidden agent.
const INTERNAL_FOLDER: &str = "@aether-integrator-folder:";
const INTERNAL_SESSION: &str = "@aether-integrator-session:";

fn internal_key(key: &str) -> bool { key.starts_with(INTERNAL_FOLDER) || key.starts_with(INTERNAL_SESSION) }

fn hides_session(set: &HashMap<String, bool>, id: &str) -> bool {
    set.contains_key(id)
        || (set.keys().any(|k| k.starts_with(INTERNAL_SESSION)) && set.contains_key(&format!("{INTERNAL_SESSION}{id}")))
}

/// Every id a hide may have flagged for a terminal of the host: its own, its `t-` ref (a terminal not linked to a
/// session yet) and the session it is linked to or its last agent runs.
pub(crate) fn terminal_keys(s: &crate::terminal::protocol::SessionInfo) -> Vec<String> {
    let run = s.agents.iter().rev().find(|a| a.running()).or_else(|| s.agents.last()).and_then(|a| a.session_id.clone());
    let mut keys = vec![s.id.clone(), format!("t-{}", s.id)];
    for id in s.linked_session_id.clone().into_iter().chain(run) {
        if !id.is_empty() && !keys.contains(&id) { keys.push(id); }
    }
    keys
}

fn folder_key(raw: &str) -> String { crate::assistant::norm(raw.trim_start_matches(r"\\?\")) }

fn contains_folder(set: &HashMap<String, bool>, raw: &str) -> bool {
    let mut folders = set.keys().filter_map(|key| key.strip_prefix(INTERNAL_FOLDER)).peekable();
    if folders.peek().is_none() { return false; }
    let folder = folder_key(raw);
    folders.any(|root| folder == root || folder.strip_prefix(root).is_some_and(|rest| rest.starts_with('/')))
}

fn hides_in(set: &HashMap<String, bool>, event: &AgentEvent) -> bool {
    hides_session(set, &event.session_id)
        || event.parent_session_id.as_deref().is_some_and(|p| hides_session(set, p))
        || event.project.as_deref().is_some_and(|path| contains_folder(set, path))
}

/// One flagged session, as `hidden_agents` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HiddenAgent {
    pub session_id: String,
    pub hidden_at: u64,
    /// Deleted (stored data forgotten) rather than only hidden.
    pub deleted: bool,
}

/// What `delete_agent` removed from Radar's own database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DeleteReport {
    pub records: usize,
    pub digests: usize,
    pub receipts: usize,
}

#[derive(Default)]
struct HiddenInner {
    flags: RwLock<HashMap<String, bool>>,
    version: AtomicU64,
}

/// The shared set of hidden session ids (value: deleted rather than only hidden). Cloning shares it, so the
/// `Memory` that writes the flag and the `EventStore` that every view reads from always agree.
#[derive(Clone, Default)]
pub struct Hidden(Arc<HiddenInner>);

impl Hidden {
    fn read(&self) -> std::sync::RwLockReadGuard<'_, HashMap<String, bool>> {
        self.0.flags.read().unwrap_or_else(|e| e.into_inner())
    }
    fn write(&self) -> std::sync::RwLockWriteGuard<'_, HashMap<String, bool>> {
        self.0.flags.write().unwrap_or_else(|e| e.into_inner())
    }

    /// Monotonic version counter incremented on every mutation of the hidden set.
    pub(crate) fn version(&self) -> u64 {
        self.0.version.load(Ordering::Acquire)
    }

    pub fn contains(&self, session_id: &str) -> bool { self.read().contains_key(session_id) }

    /// Includes both user visibility flags and protected session identities.
    pub(crate) fn hides_session_identity(&self, session_id: &str) -> bool {
        hides_session(&self.read(), session_id)
    }
    pub fn is_deleted(&self, session_id: &str) -> bool { self.read().get(session_id).copied().unwrap_or(false) }
    pub fn ids(&self) -> HashSet<String> { self.read().keys().cloned().collect() }
    pub fn is_empty(&self) -> bool { self.read().is_empty() }

    pub(crate) fn internal_folder(&self, path: &str) -> bool {
        let set = self.read();
        !set.is_empty() && contains_folder(&set, path)
    }

    pub(crate) fn internal_terminal(&self, session: &crate::terminal::protocol::SessionInfo) -> bool {
        self.internal_folder(&session.cwd) || session.agents.iter().any(|a| self.internal_folder(&a.cwd))
    }

    /// Whether the user hid (or deleted) the agent of this terminal of the host.
    pub(crate) fn flags_terminal(&self, session: &crate::terminal::protocol::SessionInfo) -> bool {
        let set = self.read();
        !set.is_empty() && terminal_keys(session).iter().any(|key| set.contains_key(key))
    }

    /// `flags_terminal`, for one the user only hid: it can be shown again as it was.
    pub(crate) fn hid_terminal(&self, session: &crate::terminal::protocol::SessionInfo) -> bool {
        let set = self.read();
        let flags: Vec<bool> = terminal_keys(session).iter().filter_map(|key| set.get(key).copied()).collect();
        !flags.is_empty() && !flags.contains(&true)
    }

    pub(crate) fn suppress_integrator(&self, path: &str) { self.set(&format!("{INTERNAL_FOLDER}{}", folder_key(path)), false); }
    pub(crate) fn suppress_integrator_session(&self, id: &str) { self.set(&format!("{INTERNAL_SESSION}{id}"), false); }

    /// Whether `event` belongs to a hidden session, or to a sub-agent of one.
    pub fn hides(&self, event: &AgentEvent) -> bool {
        let set = self.read();
        !set.is_empty() && hides_in(&set, event)
    }

    /// Clones all visible events under a single read lock, returning the exact hidden version observed under that lock.
    pub(crate) fn snapshot_visible_versioned(
        &self,
        events: &std::collections::VecDeque<AgentEvent>,
    ) -> (u64, Vec<AgentEvent>) {
        let set = self.read();
        let version = self.0.version.load(Ordering::Acquire);
        let out = if set.is_empty() {
            let mut out = Vec::with_capacity(events.len());
            out.extend(events.iter().cloned());
            out
        } else {
            events
                .iter()
                .filter(|e| !hides_in(&set, e))
                .cloned()
                .collect()
        };
        (version, out)
    }

    /// Clones all visible events under a single read lock, taking a direct copy fast path when nothing is hidden.
    pub(crate) fn snapshot_visible(
        &self,
        events: &std::collections::VecDeque<AgentEvent>,
    ) -> Vec<AgentEvent> {
        self.snapshot_visible_versioned(events).1
    }

    /// The same visibility window as `snapshot_visible`, without copying message bodies or tool payloads.
    /// Count project-bearing events before deduplicating: repeated paths still occupy the window.
    pub(crate) fn recent_visible_projects(
        &self, events: &std::collections::VecDeque<AgentEvent>, limit: usize,
    ) -> std::collections::BTreeSet<String> {
        let set = self.read();
        events.iter().rev()
            .filter_map(|event| {
                let path = event.project.as_ref()?;
                (set.is_empty() || !hides_in(&set, event)).then_some(path)
            })
            .take(limit).cloned().collect()
    }

    /// Syncs `seen` with the current hidden id set under one read lock, returning true only if the set changed.
    pub(crate) fn sync_seen(&self, seen: &mut HashSet<String>) -> bool {
        let set = self.read();
        if set.len() == seen.len() && seen.iter().all(|id| set.contains_key(id)) {
            return false;
        }
        seen.clear();
        seen.extend(set.keys().cloned());
        true
    }

    /// Replaces the whole set with `ids` (all plainly hidden), for a reader that only mirrors the database.
    pub fn replace_ids(&self, ids: HashSet<String>) {
        let mut set = self.write();
        if set.len() == ids.len() && set.iter().all(|(k, &deleted)| !deleted && ids.contains(k)) {
            return;
        }
        *set = ids.into_iter().map(|id| (id, false)).collect();
        self.0.version.fetch_add(1, Ordering::Release);
    }

    fn replace(&self, rows: HashMap<String, bool>) {
        let mut set = self.write();
        if *set == rows {
            return;
        }
        *set = rows;
        self.0.version.fetch_add(1, Ordering::Release);
    }
    fn set(&self, id: &str, deleted: bool) {
        let mut set = self.write();
        if set.get(id).copied() == Some(deleted) {
            return;
        }
        set.insert(id.to_owned(), deleted);
        self.0.version.fetch_add(1, Ordering::Release);
    }
    fn clear_one(&self, id: &str) {
        let mut set = self.write();
        if set.remove(id).is_some() {
            self.0.version.fetch_add(1, Ordering::Release);
        }
    }
}

fn valid(id: &str) -> Result<&str, String> {
    if internal_key(id) || id.is_empty() || id.chars().count() > MAX_ID_CHARS || id.chars().any(char::is_control) { Err("invalid agent identity".to_owned()) } else { Ok(id) }
}

fn load(conn: &Connection) -> HashMap<String, bool> {
    let Ok(mut stmt) = conn.prepare("SELECT session_id, deleted FROM hidden_agents") else { return HashMap::new() };
    stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0)))
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

/// The hidden ids of the database at `path`, read-only: it creates nothing and answers empty when the file or
/// the table is missing. For a process (the terminal) that must not open `Memory`. `None` while a writer holds the
/// database: the terminal reads this on its UI tick and keeps the set it has rather than wait.
pub fn read_hidden_ids(path: &Path) -> Option<HashSet<String>> {
    read_without_waiting(path, |conn| load(conn).into_keys().collect())
}

impl Memory {
    /// Makes `hidden` the set this memory keeps up to date, loaded from the database now. Call it with
    /// `EventStore::hidden()` so one flag drives every reader of that store.
    pub fn attach_hidden(&self, hidden: &Hidden) {
        let conn = self.conn.lock().unwrap();
        hidden.replace(load(&conn));
        *self.hidden.lock().unwrap() = hidden.clone();
    }

    /// Persisted before launch so sessions observed after a restart are internal. No user hide/unhide row.
    pub(crate) fn mark_integrator_folder(&self, path: &str, now: u64) -> Result<(), String> {
        self.flag(&format!("{INTERNAL_FOLDER}{}", folder_key(path)), now, false)
    }

    pub(crate) fn internal_terminal(&self, session: &crate::terminal::protocol::SessionInfo) -> bool {
        self.hidden.lock().unwrap().internal_terminal(session)
    }

    /// The host bound this id to an internal terminal. Its later events also need hiding without a cwd.
    pub(crate) fn mark_integrator_session(&self, id: &str, now: u64) -> Result<(), String> {
        self.flag(&format!("{INTERNAL_SESSION}{}", valid(id)?), now, false)
    }

    /// Flags `session_id` hidden. Keeps the first time when it already was.
    pub fn hide_agent(&self, session_id: &str, now: u64) -> Result<(), String> {
        self.flag(valid(session_id)?, now, false)
    }

    /// Shows `session_id` again. `Ok(false)` when it was not hidden.
    pub fn unhide_agent(&self, session_id: &str) -> Result<bool, String> {
        let id = valid(session_id)?;
        let conn = self.conn.lock().unwrap();
        let removed = conn.execute("DELETE FROM hidden_agents WHERE session_id = ?1", [id]).map_err(|e| e.to_string())?;
        self.hidden.lock().unwrap().clear_one(id);
        Ok(removed > 0)
    }

    /// Forgets what Radar stored about `session_id` (records, digests, receipts and its usage-ledger and benchmark rows, written or still buffered; the deletes share one transaction) and keeps it hidden. Files of other tools and processes are never touched.
    pub fn delete_agent(&self, session_id: &str, now: u64) -> Result<DeleteReport, String> {
        let id = valid(session_id)?;
        // Flag first: from here a late event no longer re-creates the record.
        self.flag(id, now, true)?;
        self.acc.lock().unwrap().remove(id);
        self.pending.lock().unwrap().remove(id);
        self.usage_forget_buffered(id);
        self.benchmark_forget(id);
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let gone = |sql: &str| tx.execute(sql, [id]).map_err(|e| e.to_string());
        let report = DeleteReport {
            records: gone("DELETE FROM session_records WHERE session_id = ?1")?,
            digests: gone("DELETE FROM agent_digest WHERE session_id = ?1")?,
            receipts: gone("DELETE FROM verify_receipts WHERE session_id = ?1")?,
        };
        gone("DELETE FROM usage_ledger WHERE session_id = ?1")?;
        gone("DELETE FROM response_benchmarks WHERE session_id = ?1")?;
        tx.commit().map_err(|e| e.to_string())?;
        self.digest_prune_invalidate();
        super::checkpoint_wal_truncate(&conn)?;
        Ok(report)
    }

    /// Every hidden or deleted agent, oldest flag first.
    pub fn hidden_agents(&self) -> Vec<HiddenAgent> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare("SELECT session_id, hidden_at, deleted FROM hidden_agents ORDER BY hidden_at, session_id") else { return vec![] };
        stmt.query_map([], |r| Ok(HiddenAgent { session_id: r.get(0)?, hidden_at: r.get::<_, i64>(1)? as u64, deleted: r.get::<_, i64>(2)? != 0 }))
            .map(|rows| rows.flatten().filter(|h| !internal_key(&h.session_id)).collect())
            .unwrap_or_default()
    }

    /// The agent, the source and the project recorded for `session_id`, when a record of it was kept.
    pub(crate) fn recorded_agent(&self, session_id: &str) -> Option<(String, String, Option<String>)> {
        self.conn.lock().unwrap()
            .query_row("SELECT agent, source, project FROM session_records WHERE session_id = ?1", [session_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .ok()
    }

    pub fn is_agent_hidden(&self, session_id: &str) -> bool { self.hidden.lock().unwrap().contains(session_id) }

    fn flag(&self, id: &str, now: u64, deleted: bool) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO hidden_agents (session_id, hidden_at, deleted) VALUES (?1, ?2, ?3)
             ON CONFLICT(session_id) DO UPDATE SET deleted = MAX(deleted, excluded.deleted)",
            params![id, now as i64, deleted as i64],
        ).map_err(|e| e.to_string())?;
        let set = self.hidden.lock().unwrap();
        let deleted = deleted || set.is_deleted(id);
        set.set(id, deleted);
        Ok(())
    }
}
