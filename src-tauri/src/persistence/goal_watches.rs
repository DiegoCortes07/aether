//! Explicit chat subscriptions and autonomous follow-up ledger.
//! Never infer a watch by parsing a model reply or replaying a copied chat.
use super::{params, purposes, short_session, Memory};
use rusqlite::{OptionalExtension, TransactionBehavior};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GoalWatch {
    pub session: String,
    pub source: String,
    pub after: u64,
    pub alerted: bool,
    pub purpose_root: Option<i64>,
    pub(crate) turn: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FollowupClaim {
    pub claim_key: String,
    pub family: String,
    pub purpose_root: Option<i64>,
    pub watch_turn: Option<i64>,
    pub tier: String,
    pub state: String,
    pub event_ts: u64,
    pub claimed_ms: u64,
    pub chat: Option<String>,
    pub summary: String,
}

impl Memory {
    /// The tag is for cancelling from the UI. Delivery requires both the full ID and the source.
    pub(crate) fn watch_goal(&self, chat: &str, turn: i64, id: &str, source: &str, after: u64) -> Result<bool, String> {
        self.watch_goal_linked(chat, turn, id, source, after, None)
    }

    /// Registers an explicit watch, optionally linked to a single active matching purpose in the same project.
    pub(crate) fn watch_goal_linked(
        &self,
        chat: &str,
        turn: i64,
        id: &str,
        source: &str,
        after: u64,
        purpose_root: Option<i64>,
    ) -> Result<bool, String> {
        let bare = id.rsplit(':').next().unwrap_or(id);
        self.conn.lock().unwrap().execute(
            "INSERT OR IGNORE INTO aether_goal_watches (conversation, user_turn, session_id, source, tag, after_ms, purpose_root)
             SELECT conversation, id, ?3, ?4, ?5, ?6, ?8 FROM aether_conversation_turns
             WHERE conversation=?1 AND id=?2 AND role='user'
               AND NOT EXISTS (SELECT 1 FROM aether_purpose_exclusions WHERE conversation=?1)
               AND NOT EXISTS (SELECT 1 FROM hidden_agents WHERE session_id IN (?3, ?7))",
            params![chat, turn, id, source, short_session(id), after as i64, bare, purpose_root],
        ).map(|n| n == 1).map_err(|e| e.to_string())
    }

    /// Cancels an explicit watch and clears any unified `"wait"` slot + deferred claims on its linked purpose.
    pub(crate) fn cancel_goal(&self, chat: &str, tag: &str) -> Result<bool, String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let found: Option<(i64, Option<i64>)> = tx.query_row(
            "SELECT user_turn, purpose_root FROM aether_goal_watches
             WHERE conversation=?1 AND (tag=?2 OR session_id=?2)",
            params![chat, tag],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ).optional().map_err(|e| e.to_string())?;
        let Some((turn, purpose_root)) = found else {
            return Ok(false);
        };
        let deleted = tx.execute("DELETE FROM aether_goal_watches WHERE user_turn=?1", [turn])
            .map_err(|e| e.to_string())?;
        if deleted == 0 {
            return Ok(false);
        }
        if let Some(root) = purpose_root {
            tx.execute(
                "DELETE FROM aether_purpose_parts WHERE root=?1 AND slot IN ('wait','condition','offer')",
                [root],
            ).map_err(|e| e.to_string())?;
            tx.execute("UPDATE aether_purposes SET revision=revision+1 WHERE root=?1", [root])
                .map_err(|e| e.to_string())?;
            tx.execute(
                "UPDATE aether_followup_claims SET state='suppressed'
                 WHERE purpose_root=?1 AND state='deferred'",
                [root],
            ).map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(true)
    }

    pub(crate) fn goal_watches(&self, chat: &str) -> Result<Vec<GoalWatch>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT user_turn, session_id, source, after_ms, alerted, purpose_root
             FROM aether_goal_watches WHERE conversation=?1"
        ).map_err(|e| e.to_string())?;
        let rows = stmt.query_map([chat], |r| Ok(GoalWatch {
            turn: r.get(0)?,
            session: r.get(1)?,
            source: r.get(2)?,
            after: r.get::<_, i64>(3)? as u64,
            alerted: r.get(4)?,
            purpose_root: r.get(5)?,
        })).map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    /// Lists all active watches across non-excluded conversations in `family`.
    pub(crate) fn goal_watches_in_family(&self, family: &str) -> Result<Vec<(String, GoalWatch)>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT w.conversation, w.user_turn, w.session_id, w.source, w.after_ms, w.alerted, w.purpose_root
             FROM aether_goal_watches w
             WHERE (w.conversation=?1 OR substr(w.conversation, 1, length(?1)+1) = ?1 || '-')
               AND NOT EXISTS (SELECT 1 FROM aether_purpose_exclusions x WHERE x.conversation = w.conversation)"
        ).map_err(|e| e.to_string())?;
        let rows = stmt.query_map([family], |r| Ok((
            r.get(0)?,
            GoalWatch {
                turn: r.get(1)?,
                session: r.get(2)?,
                source: r.get(3)?,
                after: r.get::<_, i64>(4)? as u64,
                alerted: r.get(5)?,
                purpose_root: r.get(6)?,
            },
        ))).map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    /// Consumes a watch atomically (used when cross-chat follow-up delivers or cleans up an interrupted watch).
    pub(crate) fn finish_goal_watch(&self, watch_chat: &str, watch: &GoalWatch, finished: bool) -> Result<bool, String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let sql = if finished {
            "DELETE FROM aether_goal_watches WHERE conversation=?1 AND user_turn=?2 AND session_id=?3 AND source=?4"
        } else {
            "UPDATE aether_goal_watches SET alerted=1 WHERE conversation=?1 AND user_turn=?2 AND session_id=?3 AND source=?4 AND alerted=0"
        };
        let changed = tx.execute(sql, params![watch_chat, watch.turn, watch.session, watch.source]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(changed > 0)
    }

    /// Claim one alert and one eventual result. A cancellation, undo, re-arm or second window
    /// racing this tick cannot consume a newer request. A failed transcript insert rolls back.
    pub(crate) fn post_goal_notice(&self, chat: &str, watch: &GoalWatch, finished: bool, text: &str, now: u64) -> Result<bool, String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let sql = if finished {
            "DELETE FROM aether_goal_watches WHERE conversation=?1 AND user_turn=?2 AND session_id=?3 AND source=?4"
        } else {
            "UPDATE aether_goal_watches SET alerted=1 WHERE conversation=?1 AND user_turn=?2 AND session_id=?3 AND source=?4 AND alerted=0"
        };
        let changed = tx.execute(sql, params![chat, watch.turn, watch.session, watch.source]).map_err(|e| e.to_string())?;
        if changed == 0 { return Ok(false); }
        Self::insert_named_turn(&tx, chat, "aether", text, now)?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(true)
    }

    // ---- Follow-up claim ledger (aether_followup_claims) ------------------------------------------

    /// Returns the stored state (`'deferred'`, `'delivered'`, `'suppressed'`) of `claim_key`, if any.
    pub(crate) fn followup_claim_state(&self, claim_key: &str) -> Option<String> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT state FROM aether_followup_claims WHERE claim_key=?1",
            [claim_key],
            |r| r.get(0),
        ).optional().ok().flatten()
    }

    /// Counts delivered claims for `family` with `claimed_ms > since_ms`, split into `(routine, emergency)`.
    /// `routine` counts `'relevant'`; `emergency` counts `'blocking'`. (`'critical'` never consumes routine/blocking caps.)
    pub(crate) fn followup_delivered_counts(&self, family: &str, since_ms: u64) -> (u32, u32) {
        let conn = self.conn.lock().unwrap();
        let routine: i64 = conn.query_row(
            "SELECT COUNT(*) FROM aether_followup_claims
             WHERE family=?1 AND state='delivered' AND tier='relevant' AND claimed_ms>?2",
            params![family, since_ms as i64],
            |r| r.get(0),
        ).unwrap_or(0);
        let emergency: i64 = conn.query_row(
            "SELECT COUNT(*) FROM aether_followup_claims
             WHERE family=?1 AND state='delivered' AND tier='blocking' AND claimed_ms>?2",
            params![family, since_ms as i64],
            |r| r.get(0),
        ).unwrap_or(0);
        (routine.max(0) as u32, emergency.max(0) as u32)
    }

    /// Stores a `'deferred'` or `'suppressed'` claim idempotently without writing a chat notice.
    pub(crate) fn followup_record_claim(&self, claim: &FollowupClaim) -> Result<bool, String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let changed = tx.execute(
            "INSERT OR IGNORE INTO aether_followup_claims
             (claim_key, family, purpose_root, watch_turn, tier, state, event_ts, claimed_ms, chat, summary)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                claim.claim_key,
                claim.family,
                claim.purpose_root,
                claim.watch_turn,
                claim.tier,
                claim.state,
                claim.event_ts as i64,
                claim.claimed_ms as i64,
                claim.chat,
                claim.summary,
            ],
        ).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(changed == 1)
    }

    /// Atomically claims one or more follow-up signals as `'delivered'` (upgrading any `'deferred'` row)
    /// and writes the single rendered notice into `chat` via `projection::display` (withheld from model context).
    /// Returns `Ok(true)` iff at least one claim transitioned to `'delivered'`.
    pub(crate) fn followup_commit_delivery(
        &self,
        family: &str,
        chat: &str,
        claims: &[FollowupClaim],
        notice_text: &str,
        now: u64,
    ) -> Result<bool, String> {
        if claims.is_empty() { return Ok(false); }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let excluded: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM aether_purpose_exclusions WHERE conversation=?1)",
            [chat],
            |r| r.get(0),
        ).map_err(|e| e.to_string())?;
        if excluded {
            return Ok(false);
        }
        let mut claimed = 0usize;
        for claim in claims {
            let existing: Option<String> = tx.query_row(
                "SELECT state FROM aether_followup_claims WHERE claim_key=?1",
                [&claim.claim_key],
                |r| r.get(0),
            ).optional().map_err(|e| e.to_string())?;
            match existing.as_deref() {
                Some("delivered" | "suppressed") => continue,
                Some("deferred") => {
                    let n = tx.execute(
                        "UPDATE aether_followup_claims
                         SET state='delivered', tier=?2, claimed_ms=?3, chat=?4, summary=?5
                         WHERE claim_key=?1 AND state='deferred'",
                        params![claim.claim_key, claim.tier, now as i64, chat, claim.summary],
                    ).map_err(|e| e.to_string())?;
                    claimed += n;
                }
                _ => {
                    let n = tx.execute(
                        "INSERT OR IGNORE INTO aether_followup_claims
                         (claim_key, family, purpose_root, watch_turn, tier, state, event_ts, claimed_ms, chat, summary)
                         VALUES (?1,?2,?3,?4,?5,'delivered',?6,?7,?8,?9)",
                        params![
                            claim.claim_key,
                            family,
                            claim.purpose_root,
                            claim.watch_turn,
                            claim.tier,
                            claim.event_ts as i64,
                            now as i64,
                            chat,
                            claim.summary,
                        ],
                    ).map_err(|e| e.to_string())?;
                    claimed += n;
                }
            }
        }
        if claimed == 0 {
            return Ok(false);
        }
        purposes::display_notice(&tx, chat, notice_text, now)?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(true)
    }

    /// Reads pending `'deferred'` follow-up items for `family`, newest event first.
    /// Exclude retired mission-overlap claims before applying the inbox limit.
    pub(crate) fn followup_deferred_inbox(&self, family: &str, limit: usize) -> Vec<FollowupClaim> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare(
            "SELECT claim_key, family, purpose_root, watch_turn, tier, state, event_ts, claimed_ms, chat, summary
             FROM aether_followup_claims
             WHERE family=?1 AND state='deferred'
               AND claim_key NOT GLOB 'conflict:missions:*'
             ORDER BY event_ts DESC, claim_key ASC
             LIMIT ?2",
        ) else { return Vec::new() };
        stmt.query_map(params![family, limit.clamp(1, 32) as i64], |r| Ok(FollowupClaim {
            claim_key: r.get(0)?,
            family: r.get(1)?,
            purpose_root: r.get(2)?,
            watch_turn: r.get(3)?,
            tier: r.get(4)?,
            state: r.get(5)?,
            event_ts: r.get::<_, i64>(6)?.max(0) as u64,
            claimed_ms: r.get::<_, i64>(7)?.max(0) as u64,
            chat: r.get(8)?,
            summary: r.get(9)?,
        })).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }
}
