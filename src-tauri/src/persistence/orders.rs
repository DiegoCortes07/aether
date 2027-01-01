//! Orders («encargos»): each one is a document with a revision, so a restart keeps all of it. Only the process that carries
//! orders changes a document. Whatever the user writes meanwhile waits in its own table, and no document is saved over it
//! unread: nothing starts after a «cancela» was stored. What the chat has to tell is stored in the same transaction as what
//! happened, and told by one window.
use super::Memory;
use crate::aether::orders::{Command, Order, Status, Telling};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};

const UNAVAILABLE: &str = "los encargos no están disponibles";
pub(crate) const NEWER: &str = "este encargo lo lleva una versión más nueva de Aether";
const GONE: &str = "ese encargo ya no existe";
/// How documents are written. An older program leaves alone what a newer one wrote.
const FORMAT: i64 = 1;
/// Orders that are over and are still kept; the oldest beyond this are deleted.
const KEEP_OVER: i64 = 50;
/// News wait this long for the window that has the chat of their order open. After that, any other one tells them.
const OTHER_CHAT_MS: u64 = 10_000;
const MOST_COMMANDS: i64 = 64;

pub(super) const TABLE: &str = "
CREATE TABLE IF NOT EXISTS aether_orders (
  id TEXT PRIMARY KEY,
  status TEXT NOT NULL CHECK(status IN ('working','paused','done','cancelled')),
  format INTEGER NOT NULL,
  revision INTEGER NOT NULL,
  runs INTEGER NOT NULL,
  created_ms INTEGER NOT NULL,
  updated_ms INTEGER NOT NULL,
  body TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS aether_orders_by_status ON aether_orders(status, created_ms);
CREATE TABLE IF NOT EXISTS aether_order_commands (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  order_id TEXT NOT NULL REFERENCES aether_orders(id),
  ts INTEGER NOT NULL,
  body TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS aether_order_commands_by_order ON aether_order_commands(order_id, seq);
CREATE TABLE IF NOT EXISTS aether_order_news (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  order_id TEXT NOT NULL REFERENCES aether_orders(id),
  conversation TEXT,
  kind TEXT NOT NULL CHECK(kind IN ('question','done')),
  about TEXT NOT NULL,
  text TEXT NOT NULL,
  ts INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS aether_order_news_by_order ON aether_order_news(order_id, seq);
";

/// Why an order was not saved.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Unsaved {
    /// Somebody else saved it since it was read.
    Stale,
    /// The user wrote something for it that was not read yet.
    Unread,
    Failed(String),
}

/// Something that a window has to tell now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Told {
    pub order: String,
    pub kind: Telling,
    pub text: String,
    /// It is from the chat that is open, which already has it written.
    pub here: bool,
}

fn unavailable<E>(_: E) -> String { UNAVAILABLE.to_owned() }

fn failed<E>(_: E) -> Unsaved { Unsaved::Failed(UNAVAILABLE.to_owned()) }

fn said(kind: Telling) -> &'static str { match kind { Telling::Question => "question", Telling::Done => "done" } }

fn audit(tx: &Transaction, kind: &str, order: &Order, before: Option<&str>, commands: &[String], now: u64) -> rusqlite::Result<()> {
    let steps: Vec<serde_json::Value> = order.steps.iter().map(|step| serde_json::json!({ "step": step.id, "state": step.state, "mission": step.runs.last().map(|run| &run.mission) })).collect();
    let payload = serde_json::json!({ "order": order.id, "before": before, "after": order.status.as_str(), "commands": commands, "steps": steps });
    tx.execute(
        "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,?3,NULL,?4,1,'ok')",
        params![uuid::Uuid::new_v4().to_string(), now as i64, kind, super::agent_digest::store_redact(&payload.to_string())],
    ).map(|_| ())
}

fn order_from(row: &rusqlite::Row) -> rusqlite::Result<Result<Order, String>> {
    let (format, revision, body): (i64, i64, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
    if format > FORMAT { return Ok(Err(NEWER.to_owned())); }
    Ok(serde_json::from_str::<Order>(&body).map(|mut order| { order.revision = revision; order }).map_err(unavailable))
}

fn load_in(conn: &Connection, id: &str) -> Result<Option<Order>, String> {
    conn.query_row("SELECT format, revision, body FROM aether_orders WHERE id = ?1", [id], order_from).optional().map_err(unavailable)?.transpose()
}

/// The ones that can be read. One that cannot never hides the others, and a read that fails is not an empty list.
fn list_in(conn: &Connection, over_since: i64) -> Result<Vec<Order>, String> {
    let mut stmt = conn.prepare(
        "SELECT format, revision, body FROM aether_orders WHERE status IN ('working','paused') OR updated_ms >= ?1 ORDER BY created_ms, id",
    ).map_err(unavailable)?;
    let (mut rows, mut found) = (stmt.query([over_since]).map_err(unavailable)?, Vec::new());
    while let Some(row) = rows.next().map_err(unavailable)? { found.extend(order_from(row).ok().and_then(Result::ok)); }
    Ok(found)
}

fn put_news(tx: &Transaction, order: &Order, now: u64) -> Result<(), String> {
    // What was answered before any window told it is not told any more.
    let open = order.awaiting();
    let mut stmt = tx.prepare("SELECT seq, about FROM aether_order_news WHERE order_id = ?1 AND kind = 'question'").map_err(unavailable)?;
    let old: Vec<(i64, String)> = stmt.query_map([&order.id], |row| Ok((row.get(0)?, row.get(1)?))).map_err(unavailable)?.flatten().collect();
    for (seq, _) in old.iter().filter(|(_, about)| order.status.is_over() || !open.contains(about)) {
        tx.execute("DELETE FROM aether_order_news WHERE seq = ?1", [seq]).map_err(unavailable)?;
    }
    for news in &order.news {
        tx.execute(
            "INSERT INTO aether_order_news (order_id, conversation, kind, about, text, ts) VALUES (?1,?2,?3,?4,?5,?6)",
            params![order.id, order.conversation, said(news.kind), news.about, news.text, now as i64],
        ).map_err(unavailable)?;
        if let Some(chat) = &order.conversation { Memory::insert_named_turn(tx, chat, "aether", &news.text, now)?; }
    }
    Ok(())
}

/// Deletes the orders that ended long ago, with all that is theirs. One with a check left to stop stays.
fn prune(tx: &Transaction) -> Result<(), String> {
    let old = "SELECT id FROM aether_orders WHERE status IN ('done','cancelled') AND runs = 0 ORDER BY updated_ms DESC, id DESC LIMIT -1 OFFSET ?1";
    for (table, column) in [("aether_order_commands", "order_id"), ("aether_order_news", "order_id"), ("aether_orders", "id")] {
        tx.execute(&format!("DELETE FROM {table} WHERE {column} IN ({old})"), [KEEP_OVER]).map_err(unavailable)?;
    }
    Ok(())
}

impl Memory {
    /// From now on, what this connection commits survives a power cut too: an order saves the name of what it is about to
    /// start, and that has to be there afterwards.
    pub(crate) fn orders_durable(&self) -> Result<(), String> {
        self.conn.lock().map_err(unavailable)?.execute_batch("PRAGMA synchronous = FULL;").map_err(unavailable)
    }

    pub(crate) fn order_create(&self, order: &Order, now: u64) -> Result<(), String> {
        let body = serde_json::to_string(order).map_err(unavailable)?;
        let mut conn = self.conn.lock().map_err(unavailable)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(unavailable)?;
        tx.execute(
            "INSERT INTO aether_orders (id, status, format, revision, runs, created_ms, updated_ms, body) VALUES (?1,?2,?3,0,?4,?5,?6,?7)",
            params![order.id, order.status.as_str(), FORMAT, order.runs(), order.created_ms as i64, now as i64, body],
        ).map_err(unavailable)?;
        audit(&tx, "order_create", order, None, &[], now).map_err(unavailable)?;
        prune(&tx)?;
        tx.commit().map_err(unavailable)
    }

    pub(crate) fn order_load(&self, id: &str) -> Result<Option<Order>, String> { load_in(&*self.conn.lock().map_err(unavailable)?, id) }

    /// The ones that are not over, and the ones that ended since `over_since`, the oldest first. For a window: it waits for
    /// nobody that writes.
    pub(crate) fn orders_seen(&self, over_since: u64) -> Result<Vec<Order>, String> {
        list_in(&*self.read_conn.as_ref().unwrap_or(&self.conn).lock().map_err(unavailable)?, over_since.min(i64::MAX as u64) as i64)
    }

    /// The ids of the orders that somebody has to look at: something goes on without the user, or they wrote something.
    pub(crate) fn orders_to_run(&self) -> Result<Vec<String>, String> {
        let conn = self.conn.lock().map_err(unavailable)?;
        let mut stmt = conn.prepare(
            "SELECT id FROM aether_orders o WHERE format <= ?1 AND (runs = 1 OR EXISTS (SELECT 1 FROM aether_order_commands c WHERE c.order_id = o.id)) ORDER BY created_ms, id",
        ).map_err(unavailable)?;
        let rows = stmt.query_map([FORMAT], |row| row.get(0)).map_err(unavailable)?;
        rows.collect::<Result<_, _>>().map_err(unavailable)
    }

    /// Whether the user wrote something for an order that nobody read yet.
    pub(crate) fn order_has_commands(&self, id: &str) -> bool {
        let Ok(conn) = self.read_conn.as_ref().unwrap_or(&self.conn).lock() else { return false };
        conn.query_row("SELECT EXISTS (SELECT 1 FROM aether_order_commands WHERE order_id = ?1)", [id], |row| row.get(0)).unwrap_or(false)
    }

    /// An order with what the user wrote for it since, in order. Reading takes nothing away: saving does.
    pub(crate) fn order_with_commands(&self, id: &str) -> Result<Option<(Order, Vec<(i64, Command)>)>, String> {
        let mut conn = self.conn.lock().map_err(unavailable)?;
        let tx = conn.transaction().map_err(unavailable)?;
        let Some(order) = load_in(&tx, id)? else { return Ok(None) };
        let commands = {
            let mut stmt = tx.prepare("SELECT seq, body FROM aether_order_commands WHERE order_id = ?1 ORDER BY seq").map_err(unavailable)?;
            let rows = stmt.query_map([id], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))).map_err(unavailable)?;
            let mut commands = Vec::new();
            for row in rows {
                let (seq, body) = row.map_err(unavailable)?;
                match serde_json::from_str(&body) {
                    Ok(command) => commands.push((seq, command)),
                    // Nobody can do it: it must not hold the order for ever.
                    Err(_) => { tx.execute("DELETE FROM aether_order_commands WHERE seq = ?1", [seq]).map_err(unavailable)?; }
                }
            }
            commands
        };
        tx.commit().map_err(unavailable)?;
        Ok(Some((order, commands)))
    }

    /// Saves an order with its news. `taken`: the commands that were already done in it, which go with this save.
    pub(crate) fn order_save(&self, order: &mut Order, taken: &[i64], now: u64) -> Result<(), Unsaved> {
        let body = serde_json::to_string(&*order).map_err(failed)?;
        let mut conn = self.conn.lock().map_err(failed)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(failed)?;
        let stored: Option<(i64, String, String)> = tx.query_row(
            "SELECT revision, status, body FROM aether_orders WHERE id = ?1", [&order.id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        ).optional().map_err(failed)?;
        let Some((revision, status, before)) = stored else { return Err(Unsaved::Failed(GONE.to_owned())) };
        if revision != order.revision { return Err(Unsaved::Stale); }
        let waiting: Vec<(i64, String)> = {
            let mut stmt = tx.prepare("SELECT seq, body FROM aether_order_commands WHERE order_id = ?1").map_err(failed)?;
            let rows = stmt.query_map([&order.id], |row| Ok((row.get(0)?, row.get(1)?))).map_err(failed)?;
            rows.collect::<Result<_, _>>().map_err(failed)?
        };
        if waiting.iter().any(|(seq, _)| !taken.contains(seq)) { return Err(Unsaved::Unread); }
        // A look that found nothing new writes nothing.
        if body == before && order.news.is_empty() && waiting.is_empty() { return Ok(()); }
        tx.execute(
            "UPDATE aether_orders SET status = ?2, format = ?3, revision = revision + 1, runs = ?4, updated_ms = ?5, body = ?6 WHERE id = ?1",
            params![order.id, order.status.as_str(), FORMAT, order.runs(), now as i64, body],
        ).map_err(failed)?;
        put_news(&tx, order, now).map_err(Unsaved::Failed)?;
        if status != order.status.as_str() || !waiting.is_empty() {
            let commands: Vec<String> = waiting.into_iter().map(|(_, body)| body).collect();
            audit(&tx, "order_update", order, Some(&status), &commands, now).map_err(failed)?;
        }
        tx.execute("DELETE FROM aether_order_commands WHERE order_id = ?1", [&order.id]).map_err(failed)?;
        tx.commit().map_err(failed)?;
        order.revision += 1;
        order.news.clear();
        Ok(())
    }

    /// An order that could be neither read nor saved stays as it is, and the user knows. Nobody tries again until they write
    /// something for it.
    pub(crate) fn order_set_aside(&self, id: &str, now: u64) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(unavailable)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(unavailable)?;
        let body: Option<String> = tx.query_row("SELECT body FROM aether_orders WHERE id = ?1", [id], |row| row.get(0)).optional().map_err(unavailable)?;
        let Some(body) = body else { return Ok(()) };
        let known: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
        let text = format!("**Dejé quieto «{}».** No pude leerlo ni guardarlo varias veces seguidas. Di «sigue» y lo intento otra vez.", known["title"].as_str().unwrap_or("un encargo"));
        tx.execute("UPDATE aether_orders SET runs = 0 WHERE id = ?1", [id]).map_err(unavailable)?;
        tx.execute("DELETE FROM aether_order_commands WHERE order_id = ?1", [id]).map_err(unavailable)?;
        tx.execute(
            "INSERT INTO aether_order_news (order_id, conversation, kind, about, text, ts) VALUES (?1,?2,'question','',?3,?4)",
            params![id, known["conversation"].as_str(), text, now as i64],
        ).map_err(unavailable)?;
        tx.commit().map_err(unavailable)
    }

    /// Leaves what the user wrote for whoever carries the order. `false`: it is over, so there is nothing to do with it.
    pub(crate) fn order_command(&self, id: &str, command: &Command, now: u64) -> Result<bool, String> {
        let body = serde_json::to_string(command).map_err(unavailable)?;
        let mut conn = self.conn.lock().map_err(unavailable)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(unavailable)?;
        let status: Option<String> = tx.query_row("SELECT status FROM aether_orders WHERE id = ?1", [id], |row| row.get(0)).optional().map_err(unavailable)?;
        if !matches!(status.as_deref(), Some("working" | "paused")) { return Ok(false); }
        let waiting: i64 = tx.query_row("SELECT COUNT(*) FROM aether_order_commands WHERE order_id = ?1", [id], |row| row.get(0)).map_err(unavailable)?;
        if waiting >= MOST_COMMANDS { return Err("ese encargo todavía no lee lo último que le escribiste".to_owned()); }
        tx.execute("INSERT INTO aether_order_commands (order_id, ts, body) VALUES (?1,?2,?3)", params![id, now as i64, body]).map_err(unavailable)?;
        tx.commit().map_err(unavailable)?;
        Ok(true)
    }

    /// «Parar todo»: one command for every order that is not over, all of them or none.
    pub(crate) fn orders_command_all(&self, command: &Command, now: u64) -> Result<usize, String> {
        let body = serde_json::to_string(command).map_err(unavailable)?;
        let conn = self.conn.lock().map_err(unavailable)?;
        conn.execute(
            "INSERT INTO aether_order_commands (order_id, ts, body) SELECT id, ?1, ?2 FROM aether_orders WHERE status IN ('working','paused')",
            params![now as i64, body],
        ).map_err(unavailable)
    }

    /// Takes what a window has to tell: one window tells it, and the one with the chat of the order goes first.
    pub(crate) fn orders_tell(&self, conversation: Option<&str>, now: u64) -> Result<Vec<Told>, String> {
        // Cheap when there is nothing, which is nearly always.
        {
            let conn = self.read_conn.as_ref().unwrap_or(&self.conn).lock().map_err(unavailable)?;
            let any: bool = conn.query_row("SELECT EXISTS (SELECT 1 FROM aether_order_news)", [], |row| row.get(0)).map_err(unavailable)?;
            if !any { return Ok(Vec::new()); }
        }
        let mut conn = self.conn.lock().map_err(unavailable)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(unavailable)?;
        let found: Vec<(i64, Told)> = {
            let mut stmt = tx.prepare(
                "SELECT seq, order_id, kind, text, conversation IS ?1 FROM aether_order_news WHERE conversation IS ?1 OR ts <= ?2 ORDER BY seq",
            ).map_err(unavailable)?;
            let rows = stmt.query_map(params![conversation, now.saturating_sub(OTHER_CHAT_MS) as i64], |row| {
                let kind = if row.get::<_, String>(2)? == "done" { Telling::Done } else { Telling::Question };
                Ok((row.get(0)?, Told { order: row.get(1)?, kind, text: row.get(3)?, here: row.get(4)? }))
            }).map_err(unavailable)?;
            rows.collect::<Result<_, _>>().map_err(unavailable)?
        };
        for (seq, _) in &found { tx.execute("DELETE FROM aether_order_news WHERE seq = ?1", [seq]).map_err(unavailable)?; }
        tx.commit().map_err(unavailable)?;
        Ok(found.into_iter().map(|(_, told)| told).collect())
    }

    #[cfg(test)]
    pub(crate) fn order_spoil(&self, id: &str) { self.conn.lock().unwrap().execute("UPDATE aether_orders SET body = '{\"title\":\"Roto\"}' WHERE id = ?1", [id]).unwrap(); }

    /// Whether `status` of an order still lets something be done with it.
    pub(crate) fn order_is_open(&self, id: &str) -> bool {
        self.order_load(id).ok().flatten().is_some_and(|order| matches!(order.status, Status::Working | Status::Paused))
    }
}
