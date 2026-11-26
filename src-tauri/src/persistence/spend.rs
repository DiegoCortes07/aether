//! What AETHER spent through the user's own API keys (`anthropic-api`, `openai-api`), by local day.
//!
//! One row per day, provider and model: how many calls, how many of them could not be priced, and the sum of the ones
//! that could, in millionths of a US dollar (`assistant::pricing`). Only counts and money: no prompt, answer or key.
//! Every process that spends writes to the same table, so each shows what all of them spent. The local day is SQLite's
//! (`'localtime'`), the same clock for the write and for the read.
use super::Memory;
use rusqlite::{params, Connection};
use std::path::Path;

/// What one provider's key was charged through AETHER, as of the moment it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiSpend {
    pub provider: String,
    /// Millionths of a US dollar spent on the local day of the reading.
    pub today_micro_usd: u64,
    /// The same for its calendar month.
    pub month_micro_usd: u64,
    /// Calls of this month whose cost is unknown (a model without a listed price, or no token counts).
    pub month_unpriced: u64,
}

const RECORD: &str = "INSERT INTO api_spend (day, provider, model, calls, unpriced, micro_usd)
    VALUES (date(?1 / 1000, 'unixepoch', 'localtime'), ?2, ?3, 1, ?4, ?5)
    ON CONFLICT(day, provider, model) DO UPDATE SET
      calls = calls + 1, unpriced = unpriced + excluded.unpriced, micro_usd = micro_usd + excluded.micro_usd";

/// Every provider that was ever charged, with today's and this month's sums (zero when it was not used in them).
const READ: &str = "SELECT provider,
      COALESCE(SUM(CASE WHEN day = date(?1 / 1000, 'unixepoch', 'localtime') THEN micro_usd END), 0),
      COALESCE(SUM(CASE WHEN substr(day, 1, 7) = strftime('%Y-%m', ?1 / 1000, 'unixepoch', 'localtime') THEN micro_usd END), 0),
      COALESCE(SUM(CASE WHEN substr(day, 1, 7) = strftime('%Y-%m', ?1 / 1000, 'unixepoch', 'localtime') THEN unpriced END), 0)
    FROM api_spend GROUP BY provider ORDER BY provider";

fn load(conn: &Connection, now_ms: u64) -> Vec<ApiSpend> {
    let Ok(mut query) = conn.prepare(READ) else { return Vec::new() };
    let rows = query.query_map([now_ms as i64], |r| {
        let sum = |at| r.get::<_, i64>(at).map(|n| n.max(0) as u64);
        Ok(ApiSpend { provider: r.get(0)?, today_micro_usd: sum(1)?, month_micro_usd: sum(2)?, month_unpriced: sum(3)? })
    });
    rows.map(|rows| rows.flatten().collect()).unwrap_or_default()
}

/// The spend as a client that does not own the database reads it (the terminal's quota panel): read-only, and an
/// absent file or table reads as nothing spent, never as an error on screen.
pub fn read_api_spend(path: &Path, now_ms: u64) -> Vec<ApiSpend> {
    use rusqlite::OpenFlags;
    let Ok(conn) = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX) else { return Vec::new() };
    let _ = conn.busy_timeout(std::time::Duration::from_millis(200));
    load(&conn, now_ms)
}

impl Memory {
    /// Adds one answered call of `provider` at `ts_ms`. `micro_usd` of `None` is a call whose cost is unknown: it is
    /// counted as such, never as free. Best effort, like every write of a live path: a failure loses the row only.
    pub fn record_api_spend(&self, provider: &str, model: &str, ts_ms: u64, micro_usd: Option<u64>) {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let cost = micro_usd.unwrap_or(0).min(i64::MAX as u64) as i64;
        let _ = conn.execute(RECORD, params![ts_ms as i64, provider, model, i64::from(micro_usd.is_none()), cost]);
    }

    pub fn api_spend(&self, now_ms: u64) -> Vec<ApiSpend> {
        load(&self.conn.lock().unwrap_or_else(|e| e.into_inner()), now_ms)
    }
}
