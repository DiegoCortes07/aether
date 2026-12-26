//! The snapshot is the typed source of truth. An IMMEDIATE transaction serializes
//! revision checks across connections, journal projections and audit before spawn.
//! Only the daemon holding the exclusive lock may reconcile orphaned launches.
use super::{audit, load_in, unavailable, Memory, Status, Transaction, Workbench, NOT_FOUND};
use crate::aether::workbench::night::{Attempt, Night};
use rusqlite::{params, TransactionBehavior};

mod rows;
#[cfg(test)]
mod tests;

const STOP_ALL: &str = "detenido por «parar todo»";
const INVALID: &str = "transición nocturna no válida";
const UNCERTAIN: &str = "intento interrumpido sin confirmación; no se relanzará";

pub(super) fn initialize(tx: &Transaction, w: &Workbench, n: &Night) -> Result<(), String> {
    if w.status != Status::PendingApproval
        || n.revision != 0
        || n.integration.is_some()
        || !n.attempts.is_empty()
        || !n.candidates.is_empty()
        || !n.findings.is_empty()
        || n.tracks.iter().any(|t| t.last.is_some())
    {
        return Err(INVALID.into());
    }
    rows::sync(tx, w, n)
}

fn pending(a: &Attempt) -> bool {
    matches!(a.state.as_str(), "launching" | "running")
}

fn valid_progress(old: &Attempt, a: &Attempt) -> bool {
    if !pending(old) {
        return old == a;
    }
    let mut updated = old.clone();
    updated.state = a.state.clone();
    updated.detail = a.detail.clone();
    updated.delivery = a.delivery.clone();
    updated.ended_ms = a.ended_ms;
    updated.cursor = a.cursor;
    if old.head.is_none() {
        updated.head = a.head.clone();
    }
    if old.version.is_empty() {
        updated.version = a.version.clone();
    }
    if old.session.is_none() {
        updated.session = a.session.clone();
    }
    updated == *a
        && a.cursor >= old.cursor
        && match a.state.as_str() {
            "launching" => old.state == "launching",
            "running" | "ok" | "failed" | "timed_out" | "uncertain" | "blocked" => true,
            _ => false,
        }
}

// The only terminal mutations are an explicit decision on an already
// reviewed SHA or rejection of an entire track. Evidence remains immutable.
fn decision(before: &Workbench, w: &Workbench, n: &Night) -> Result<(), String> {
    let mut expected = before.clone();
    let old = expected.night.as_mut().ok_or(INVALID)?;
    let mut changed = false;
    for (t, next) in old.tracks.iter_mut().zip(&n.tracks) {
        if matches!(t.status.as_str(), "accepted" | "rejected") {
            continue;
        }
        let mut chosen = None;
        let discard = next.status == "rejected";
        for (c, new) in old
            .candidates
            .iter_mut()
            .zip(&n.candidates)
            .filter(|(c, _)| c.track == t.id)
        {
            if discard {
                if c.stage == "accepted" {
                    return Err(INVALID.into());
                }
                c.stage = "rejected".into();
            } else if new.stage != c.stage {
                if c.stage != "reviewed"
                    || !matches!(new.stage.as_str(), "accepted" | "rejected")
                    || chosen.is_some()
                {
                    return Err(INVALID.into());
                }
                // A candidate-only decision is supported on the current tip.
                if next.status != "accepted" && t.last.as_ref() != Some(&c.id) {
                    return Err(INVALID.into());
                }
                chosen = Some(c.id.clone());
                c.stage = new.stage.clone();
                changed = true;
            }
        }
        if discard || next.status == "accepted" {
            if !discard
                && (chosen.is_none()
                    || n.grant.cloud
                    || n.base_moved
                    || !n
                        .candidates
                        .iter()
                        .any(|c| Some(&c.id) == chosen.as_ref() && c.stage == "accepted"))
            {
                return Err(INVALID.into());
            }
            t.status = next.status.clone();
            t.reason = next.reason.clone();
            t.last = chosen;
            changed = true;
        }
    }
    if !changed || expected != *w {
        return Err(INVALID.into());
    }
    Ok(())
}

fn history(old: &Night, n: &Night) -> Result<(), String> {
    if n.tracks.len() < old.tracks.len()
        || n.attempts.len() < old.attempts.len()
        || n.candidates.len() < old.candidates.len()
        || n.findings.len() < old.findings.len()
        || !n.incidents.starts_with(&old.incidents)
        || (old.base_moved && !n.base_moved)
    {
        return Err(INVALID.into());
    }
    for (t, next) in old.tracks.iter().zip(&n.tracks) {
        // The engine re-inspects Git even for closed tracks. If a reviewed
        // checkout drifts it must revoke credit, without rewriting its evidence.
        let revoked = t.last.as_ref().is_some_and(|id| {
            next.last.is_none()
                && next.status == "partial"
                && !next.reason.is_empty()
                && n.candidates
                    .iter()
                    .any(|c| c.id == *id && c.stage == "rejected")
        });
        if t.id != next.id
            || t.budget != next.budget
            || t.category != next.category
            || t.title != next.title
            || (t.spec.is_some() && t.spec != next.spec)
            || (t.last.is_some() && next.last.is_none() && !revoked)
            || (!matches!(t.status.as_str(), "pending" | "active") && t != next && !revoked)
        {
            return Err(INVALID.into());
        }
    }
    for (a, next) in old.attempts.iter().zip(&n.attempts) {
        if !valid_progress(a, next) {
            return Err(INVALID.into());
        }
    }
    for (f, next) in old.findings.iter().zip(&n.findings) {
        let mut expected = f.clone();
        expected.status = next.status.clone();
        expected.resolved_by = next.resolved_by.clone();
        if expected != *next {
            return Err(INVALID.into());
        }
    }
    for (i, c) in n.candidates.iter().enumerate() {
        if !matches!(
            c.stage.as_str(),
            "delivered" | "verified" | "reviewed" | "no_gain" | "rejected"
        ) || !n
            .attempts
            .iter()
            .any(|a| a.id == c.attempt && a.track == c.track)
            || c.parent.as_ref().is_some_and(|id| {
                !n.candidates[..i]
                    .iter()
                    .any(|p| &p.id == id && p.track == c.track)
            })
        {
            return Err(INVALID.into());
        }
        if let Some(prev) = old.candidates.get(i) {
            if prev == c {
                continue;
            }
            if prev.stage == "reviewed" && c.stage == "rejected" {
                let mut expected = prev.clone();
                expected.stage = c.stage.clone();
                if expected == *c
                    && old.tracks.iter().any(|t| t.last.as_ref() == Some(&c.id))
                    && n.tracks.iter().any(|t| t.id == c.track && t.last.is_none())
                {
                    continue;
                }
            }
            if prev.id != c.id
                || prev.sha != c.sha
                || prev.track != c.track
                || prev.parent != c.parent
                || prev.attempt != c.attempt
                || prev.created_ms != c.created_ms
                || !matches!(
                    (prev.stage.as_str(), c.stage.as_str()),
                    (
                        "delivered",
                        "delivered" | "verified" | "no_gain" | "rejected"
                    ) | ("verified", "verified" | "reviewed" | "no_gain" | "rejected")
                )
            {
                return Err(INVALID.into());
            }
        }
    }
    for t in &n.tracks {
        if let Some(last) = &t.last {
            if !n
                .candidates
                .iter()
                .any(|c| &c.id == last && c.track == t.id && c.stage == "reviewed")
            {
                return Err(INVALID.into());
            }
        }
    }
    Ok(())
}

// Only an exact list of reviewed deliveries may be saved as an integration
// intent. The second CAS commits those same choices; it cannot swap a SHA,
// drop a choice or discard a sibling while the receipt is unresolved.
fn integration(before: &Workbench, w: &Workbench, old: &Night, n: &Night) -> Result<bool, String> {
    let Some(receipt) = &n.integration else {
        return if old.integration.is_none() {
            Ok(false)
        } else {
            Err(INVALID.into())
        };
    };
    if let Some(prev) = &old.integration {
        if receipt != prev {
            return Err(INVALID.into());
        }
        let selected = prev["selected"].as_array().ok_or(INVALID)?;
        if n.candidates
            .iter()
            .filter(|c| c.stage == "accepted")
            .count()
            != selected.len()
            || n.tracks.iter().filter(|t| t.status == "accepted").count() != selected.len()
            || selected.iter().any(|r| {
                !n.candidates.iter().any(|c| {
                    c.stage == "accepted"
                        && r["attempt"] == c.attempt
                        && r["sha"] == c.sha
                        && r["track"] == c.track
                })
            })
        {
            return Err(INVALID.into());
        }
        return Ok(false);
    }
    let mut expected = before.clone();
    expected.night.as_mut().ok_or(INVALID)?.integration = n.integration.clone();
    let rows = receipt["selected"].as_array().ok_or(INVALID)?;
    let commit = receipt["commit"].as_str().ok_or(INVALID)?;
    let mut seen = std::collections::HashSet::new();
    if expected != *w
        || old.grant.cloud
        || old.base_moved
        || rows.is_empty()
        || old.tracks.iter().any(|t| t.status == "accepted")
        || receipt["base"] != old.grant.base_sha
        || receipt["branch"] != before.base_branch
        || commit.len() != old.grant.base_sha.len()
        || !commit.bytes().all(|b| b.is_ascii_hexdigit())
        || (rows.len() == 1 && rows[0]["sha"] != commit)
        || rows.iter().any(|r| {
            !seen.insert(r["track"].as_str())
                || !old.candidates.iter().any(|c| {
                    c.stage == "reviewed"
                        && r["track"] == c.track
                        && r["attempt"] == c.attempt
                        && r["sha"] == c.sha
                        && old.attempts.iter().any(|a| {
                            a.id == c.attempt
                                && a.track == c.track
                                && a.state == "ok"
                                && a.head.as_ref() == Some(&c.sha)
                        })
                })
        })
    {
        return Err(INVALID.into());
    }
    Ok(true)
}

fn transition(before: &Workbench, w: &Workbench, n: &Night) -> Result<&'static str, String> {
    let old = before.night.as_ref().ok_or(INVALID)?;
    if old.revision != n.revision {
        return Err("el encargo cambió; vuelve a cargarlo".into());
    }
    if before.status.is_final() {
        if integration(before, w, old, n)? {
            return Ok("night_integration_intent");
        }
        decision(before, w, n)?;
        return Ok("night_decision");
    }
    if n.integration.is_some()
        || old.grant != n.grant
        || before.repo != w.repo
        || before.base_branch != w.base_branch
        || before.limits != w.limits
        || before.objective != w.objective
        || before.kind != w.kind
        || before.created_ms != w.created_ms
        || before.conversation != w.conversation
        || w.status == Status::PendingApproval
        || (before.status == Status::PendingApproval
            && !matches!(w.status, Status::Running | Status::Cancelled))
        || (w.status.is_final() && n.attempts.iter().any(pending))
    {
        return Err(INVALID.into());
    }
    history(old, n)?;
    match &n.attempts[old.attempts.len()..] {
        [] => Ok("night_update"),
        [a] if before.status == Status::Running
            && w.status == Status::Running
            && !old.attempts.iter().any(pending)
            && a.state == "launching"
            && !a.key.is_empty()
            && (n
                .tracks
                .iter()
                .any(|t| t.id == a.track && matches!(t.status.as_str(), "active" | "pending"))
                || (n.grant.kind == "descubrimiento"
                    && a.track == "D0"
                    && n.tracks.is_empty())) =>
        {
            Ok("night_reserve")
        }
        _ => Err(INVALID.into()),
    }
}

impl Memory {
    /// Publish the incremented revision to the caller only after durable commit.
    pub(crate) fn night_save(&self, w: &mut Workbench, now: u64) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(unavailable)?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(unavailable)?;
        let before = load_in(&tx, &w.id)?.ok_or(NOT_FOUND)?;
        let next = Self::stage_night(&tx, &before, w, now)?;
        tx.commit().map_err(unavailable)?;
        *w = next;
        Ok(())
    }

    /// Select only after taking SQLite's writer lock: no daemon can advance
    /// between selection and pause, including a daemon on another connection.
    /// Leave live attempts to the owner observing the pause, or restart recovery.
    pub(crate) fn night_pause_running(&self, now: u64) -> Result<Vec<Workbench>, String> {
        let mut conn = self.conn.lock().map_err(unavailable)?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(unavailable)?;
        let ids = {
            let mut stmt = tx
                .prepare(
                    "SELECT id FROM workbenches WHERE status='running' ORDER BY created_ms, id",
                )
                .map_err(unavailable)?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(unavailable)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(unavailable)?
        };
        let mut paused = Vec::new();
        for id in ids {
            let before = load_in(&tx, &id)?.ok_or(NOT_FOUND)?;
            if before.night.is_none() {
                continue;
            }
            let mut w = before.clone();
            w.pause(STOP_ALL)?;
            paused.push(Self::stage_night(&tx, &before, &w, now)?);
        }
        tx.commit().map_err(unavailable)?;
        Ok(paused)
    }

    fn stage_night(
        tx: &Transaction,
        before: &Workbench,
        w: &Workbench,
        now: u64,
    ) -> Result<Workbench, String> {
        let n = w.night.as_ref().ok_or(INVALID)?;
        let kind = transition(before, w, n)?;
        Self::persist_night(tx, before, w, now, kind)
    }

    /// Called only after a written discard and a second observation of drift.
    /// The caller cannot supply a modified snapshot, even with a fresh revision.
    pub(crate) fn night_abandon_unpublished(
        &self,
        w: &mut Workbench,
        tip: &str,
        now: u64,
    ) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(unavailable)?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(unavailable)?;
        let before = load_in(&tx, &w.id)?.ok_or(NOT_FOUND)?;
        let mut next = before.clone();
        let n = next.night.as_mut().ok_or(INVALID)?;
        let intent = n.integration.take().ok_or(INVALID)?;
        let commit = intent["commit"].as_str().ok_or(INVALID)?;
        if before != *w
            || !before.status.is_final()
            || n.grant.cloud
            || n.base_moved
            || n.tracks.iter().any(|t| t.status == "accepted")
            || tip == n.grant.base_sha
            || tip == commit
            || tip.len() != n.grant.base_sha.len()
            || !tip.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(INVALID.into());
        }
        n.base_moved = true;
        n.incidents.push(format!(
            "Integración no publicada {commit} anulada: la base se movió a {tip}."
        ));
        let saved = Self::persist_night(&tx, &before, &next, now, "night_integration_abandoned")?;
        tx.commit().map_err(unavailable)?;
        *w = saved;
        Ok(())
    }

    fn persist_night(
        tx: &Transaction,
        before: &Workbench,
        w: &Workbench,
        now: u64,
        kind: &'static str,
    ) -> Result<Workbench, String> {
        let mut next = w.clone();
        let journal = next.night.as_mut().ok_or(INVALID)?;
        journal.revision = journal.revision.checked_add(1).ok_or(INVALID)?;
        audit(tx, kind, &next, "night", Some(before.status), now)?;
        rows::sync(tx, &next, next.night.as_ref().ok_or(INVALID)?)?;
        tx.execute(
            "UPDATE workbenches SET status=?2, updated_ms=?3, state=?4 WHERE id=?1",
            params![
                next.id,
                next.status.as_str(),
                now,
                serde_json::to_string(&next).map_err(unavailable)?
            ],
        )
        .map_err(unavailable)?;
        Ok(next)
    }

    /// Requires the daemon lock. Never infer that an unanswered launch was safe to repeat.
    pub(crate) fn night_recover(&self, now: u64) -> Result<(), String> {
        for mut w in self.workbenches_active()? {
            let Some(n) = &mut w.night else {
                continue;
            };
            let Some(a) = n.attempts.iter_mut().find(|a| pending(a)) else {
                continue;
            };
            a.state = "uncertain".into();
            a.ended_ms = now;
            a.detail = UNCERTAIN.into();
            n.incidents
                .push(format!("{} · {}: {UNCERTAIN}", a.track, a.id));
            if let Some(t) = n.tracks.iter_mut().find(|t| t.id == a.track) {
                t.status = if t.last.is_some() {
                    "partial"
                } else {
                    "blocked"
                }
                .into();
                t.reason = UNCERTAIN.into();
                t.ended_ms = now;
            } else if a.track == "D0" {
                w.status = Status::Finished;
                w.summary = Some(UNCERTAIN.into());
            }
            w.in_flight = None;
            self.night_save(&mut w, now)?;
        }
        Ok(())
    }
}
