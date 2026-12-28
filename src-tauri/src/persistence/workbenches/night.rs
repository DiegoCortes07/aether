//! The snapshot is the typed source of truth. An IMMEDIATE transaction serializes
//! revision checks across connections, journal projections and audit before spawn.
//! Only the daemon holding the exclusive lock may reconcile orphaned launches.
use super::{audit, load_in, unavailable, Memory, Status, Transaction, Workbench, NOT_FOUND};
use crate::aether::workbench::{
    night::{is_open_track, Attempt, FailureClass, GoalState, Night, TurnState},
    Area, MAX_PLAN_ITEMS,
};
use rusqlite::{params, TransactionBehavior};

mod rows;
#[cfg(test)]
mod tests;

const STOP_ALL: &str = "detenido por «parar todo»";
const INVALID: &str = "transición nocturna no válida";
const UNCERTAIN: &str = "intento interrumpido sin confirmación; no se relanzará";

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReconcileFact {
    CleanUnstarted,
    CleanAt { head: String },
    Uncertain { reason: String },
}

pub(super) fn initialize(tx: &Transaction, w: &Workbench, n: &Night) -> Result<(), String> {
    if w.status != Status::PendingApproval
        || n.revision != 0
        || n.integration.is_some()
        || !n.attempts.is_empty()
        || !n.candidates.is_empty()
        || !n.findings.is_empty()
        || !n.round_reviews.is_empty()
        || n.return_requested_ms.is_some()
        || !n.grant.target.is_local()
        || (n.grant.max_ideas > 0 && n.tracks.len() > n.grant.idea_cap() as usize)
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
    updated.turn_state = a.turn_state;
    updated.failure_class = a.failure_class;
    updated.goal_state = a.goal_state;
    updated.verification_state = a.verification_state;
    updated.verified_items = a.verified_items.clone();
    updated.pending_verifications = a.pending_verifications.clone();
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
            "ended_with_pending" => a.turn_state == Some(TurnState::EndedWithPending),
            "interrupted_clean" => {
                a.failure_class == Some(FailureClass::InterruptedClean)
                    && (a.head.is_none() || a.head.as_deref() == Some(a.base.as_str()))
            }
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
                if new.stage == "accepted" && (n.grant.cloud || n.base_moved) {
                    return Err(INVALID.into());
                }
                if new.stage == "rejected" && t.last.as_ref() == Some(&c.id) {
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

fn history(old: &Night, n: &Night, w: &Workbench) -> Result<(), String> {
    if n.tracks.len() < old.tracks.len()
        || n.attempts.len() < old.attempts.len()
        || n.candidates.len() < old.candidates.len()
        || n.findings.len() < old.findings.len()
        || n.round_reviews.len() < old.round_reviews.len()
        || n.round < old.round
        || n.epoch < old.epoch
        || !n.round_reviews.starts_with(&old.round_reviews)
        || (old.return_requested_ms.is_some() && n.return_requested_ms != old.return_requested_ms)
        || !n.incidents.starts_with(&old.incidents)
        || (old.base_moved && !n.base_moved)
    {
        return Err(INVALID.into());
    }
    let new_reviews = &n.round_reviews[old.round_reviews.len()..];
    for r in new_reviews {
        if (r.mode != "deterministic_fallback"
            || !r.added_tracks.is_empty()
            || r.track_verdicts.iter().any(|v| v.action == "refine"))
            && !n
                .attempts
                .iter()
                .any(|a| a.id == r.attempt && a.role == "supervise" && a.track == "S0")
        {
            return Err(INVALID.into());
        }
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
        let refined = t.budget.checked_add(1) == Some(next.budget)
            && is_open_track(&t.status)
            && next.budget <= n.grant.max_iterations
            && n.grant.mode != "variantes"
            && new_reviews.iter().any(|r| {
                r.track_verdicts
                    .iter()
                    .any(|v| v.track == t.id && v.action == "refine")
            });
        if t.id != next.id
            || t.origin != next.origin
            || (t.budget != next.budget && !refined)
            || t.category != next.category
            || t.title != next.title
            || (t.spec.is_some() && t.spec != next.spec)
            || (t.last.is_some() && next.last.is_none() && !revoked)
            || (matches!(next.status.as_str(), "accepted" | "rejected") && next.status != t.status)
            || (!is_open_track(&t.status) && t != next && !revoked)
        {
            return Err(INVALID.into());
        }
    }
    let new_tracks = &n.tracks[old.tracks.len()..];
    if !new_tracks.is_empty() {
        let cap = n.grant.idea_cap().min(MAX_PLAN_ITEMS as u32) as usize;
        if n.tracks.len() > cap {
            return Err(INVALID.into());
        }
        let discovery_seed = n.grant.kind == "descubrimiento" && old.tracks.is_empty();
        for nt in new_tracks {
            let area = match nt.category.as_str() {
                "performance" => {
                    if n.grant.benchmark.is_none() {
                        return Err(INVALID.into());
                    }
                    Area::Rendimiento
                }
                "visual" => Area::Diseno,
                "feature" | "goal" => Area::Features,
                _ => return Err(INVALID.into()),
            };
            if nt.status != "pending"
                || nt.last.is_some()
                || nt.passes != 0
                || nt.fixes != 0
                || nt.budget != 1
                || !w.limits.allows_area(area)
            {
                return Err(INVALID.into());
            }
            let by_discovery = discovery_seed && nt.id.starts_with('P');
            let by_supervisor = nt.origin == "supervisor_proposed"
                && nt.id.starts_with('X')
                && new_reviews
                    .iter()
                    .any(|r| r.added_tracks.iter().any(|id| id == &nt.id));
            if !by_discovery && !by_supervisor {
                return Err(INVALID.into());
            }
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
        if old.candidates.get(i) == Some(c) {
            continue;
        }
        if !matches!(
            c.stage.as_str(),
            "delivered"
                | "implemented_pending_verification"
                | "verified"
                | "partial"
                | "reviewed"
                | "no_gain"
                | "rejected"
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
                        "delivered"
                            | "implemented_pending_verification"
                            | "verified"
                            | "partial"
                            | "no_gain"
                            | "rejected"
                    ) | (
                        "implemented_pending_verification",
                        "implemented_pending_verification"
                            | "verified"
                            | "partial"
                            | "no_gain"
                            | "rejected"
                    ) | ("partial", "partial" | "verified" | "no_gain" | "rejected")
                        | ("verified", "verified" | "reviewed" | "no_gain" | "rejected")
                )
            {
                return Err(INVALID.into());
            }
        }
    }
    for (i, t) in n.tracks.iter().enumerate() {
        if let Some(last) = &t.last {
            let already_accepted = old.tracks.get(i).is_some_and(|ot| {
                ot.id == t.id && ot.status == "accepted" && ot.last.as_ref() == Some(last)
            });
            if !n.candidates.iter().any(|c| {
                &c.id == last
                    && c.track == t.id
                    && (c.stage == "reviewed"
                        || (already_accepted && t.status == "accepted" && c.stage == "accepted"))
            }) {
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
        if old.integration.is_some() {
            integration(before, w, old, n)?;
        }
        return Ok("night_decision");
    }
    if before.status == Status::Paused
        && w.status == Status::Paused
        && !old.attempts.iter().any(pending)
    {
        if n.integration != old.integration {
            if integration(before, w, old, n)? {
                return Ok("night_integration_intent");
            }
            return Err(INVALID.into());
        }
        if decision(before, w, n).is_ok() {
            integration(before, w, old, n)?;
            return Ok("night_decision");
        }
    }
    if before.status == Status::Paused
        && w.status == Status::Running
        && (old.integration.is_some()
            || old.tracks.iter().any(|t| t.status == "accepted")
            || old.candidates.iter().any(|c| c.stage == "accepted"))
    {
        return Err(INVALID.into());
    }
    if n.integration != old.integration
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
    history(old, n, w)?;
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
                .any(|t| t.id == a.track && is_open_track(&t.status))
                || (n.grant.kind == "descubrimiento" && a.track == "D0" && n.tracks.is_empty())
                || (a.role == "supervise" && a.track == "S0")) =>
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
        let can_decide = before.status.is_final()
            || (before.status == Status::Paused && !n.attempts.iter().any(pending));
        if before != *w
            || !can_decide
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

    /// Requires the daemon lock. Reconciles orphaned launches using caller-provided
    /// Git facts without blindly assuming success.
    pub(crate) fn night_recover_reconciled(
        &self,
        now: u64,
        probe: impl Fn(&Workbench, &Attempt) -> ReconcileFact,
    ) -> Result<(), String> {
        for mut w in self.workbenches_active()? {
            let Some(idx) = w
                .night
                .as_ref()
                .and_then(|n| n.attempts.iter().position(pending))
            else {
                continue;
            };
            let fact = {
                let a = &w.night.as_ref().unwrap().attempts[idx];
                probe(&w, a)
            };
            let mut finish_summary: Option<String> = None;
            {
                let n = w.night.as_mut().unwrap();
                let a = &mut n.attempts[idx];
                match fact {
                    ReconcileFact::CleanUnstarted => {
                        a.state = "interrupted_clean".into();
                        a.turn_state = Some(TurnState::Interrupted);
                        a.failure_class = Some(FailureClass::InterruptedClean);
                        a.delivery = "failed".into();
                        a.ended_ms = now;
                        a.detail =
                            "intento interrumpido sin cambios en Git; seguro para reintentar"
                                .into();
                        n.incidents.push(format!(
                            "{} · {}: interrumpido limpio sin cambios",
                            a.track, a.id
                        ));
                        if let Some(t) = n.tracks.iter_mut().find(|t| t.id == a.track) {
                            let has_progress = t.last.is_some() || t.latest_candidate.is_some();
                            t.status = if has_progress {
                                "incomplete"
                            } else {
                                "pending"
                            }
                            .into();
                            t.goal_state = if has_progress {
                                GoalState::Incomplete
                            } else {
                                GoalState::Pending
                            };
                            t.reason = "intento previo interrumpido sin cambios".into();
                        }
                    }
                    ReconcileFact::CleanAt { head } => {
                        if a.head.is_none() {
                            a.head = Some(head.clone());
                        }
                        a.state = "uncertain".into();
                        a.turn_state = Some(TurnState::Uncertain);
                        a.failure_class = Some(FailureClass::Uncertain);
                        a.ended_ms = now;
                        a.detail = format!("{UNCERTAIN} (HEAD observado: {head})");
                        n.incidents
                            .push(format!("{} · {}: {UNCERTAIN} ({head})", a.track, a.id));
                        if let Some(t) = n.tracks.iter_mut().find(|t| t.id == a.track) {
                            t.status = "partial".into();
                            t.goal_state = GoalState::Incomplete;
                            t.reason = a.detail.clone();
                            t.ended_ms = now;
                        } else if a.track == "D0" {
                            finish_summary = Some(UNCERTAIN.into());
                        }
                    }
                    ReconcileFact::Uncertain { reason } => {
                        let detail = if reason.is_empty() {
                            UNCERTAIN.to_owned()
                        } else {
                            reason
                        };
                        a.state = "uncertain".into();
                        a.turn_state = Some(TurnState::Uncertain);
                        a.failure_class = Some(FailureClass::Uncertain);
                        a.ended_ms = now;
                        a.detail = detail.clone();
                        n.incidents
                            .push(format!("{} · {}: {detail}", a.track, a.id));
                        if let Some(t) = n.tracks.iter_mut().find(|t| t.id == a.track) {
                            t.status = if t.last.is_some() {
                                "partial"
                            } else {
                                "blocked"
                            }
                            .into();
                            t.goal_state = if t.last.is_some() {
                                GoalState::Incomplete
                            } else {
                                GoalState::Blocked
                            };
                            t.reason = detail;
                            t.ended_ms = now;
                        } else if a.track == "D0" {
                            finish_summary = Some(detail);
                        }
                    }
                }
            }
            if let Some(summary) = finish_summary {
                w.status = Status::Finished;
                w.summary = Some(summary);
            }
            w.in_flight = None;
            self.night_save(&mut w, now)?;
        }
        Ok(())
    }

    /// Requires the daemon lock. Never infer that an unanswered launch was safe to repeat.
    pub(crate) fn night_recover(&self, now: u64) -> Result<(), String> {
        self.night_recover_reconciled(now, |_, _| ReconcileFact::Uncertain {
            reason: UNCERTAIN.into(),
        })
    }
}
