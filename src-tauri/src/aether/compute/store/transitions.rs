use super::*;
use rusqlite::Transaction;

fn event(tx: &Transaction<'_>, old: &Record, now: u64, kind: &str) -> Result<(), String> {
    tx.execute("INSERT INTO run_events(run_id,revision,at_ms,kind) VALUES(?1,?2,?3,?4)",
        params![old.id(),old.revision+1,now,kind]).map_err(error)?;
    Ok(())
}

fn one(n: usize) -> Result<(), String> {
    if n == 1 { Ok(()) } else { Err(CHANGED.into()) }
}

impl Store {
    /// Only a successful commit here permits a *single* call to the executor.
    /// If the response is lost, look it up by identity; never resubmit the offer.
    pub fn claim(&mut self, old: &Record, confirmation: &str, account: &str, now: u64) -> Result<Record, String> {
        self.claim_checked(old, confirmation, account, now, |_| Ok(()))
    }

    /// Read current ACLs and capacity in the same write transaction as the offer.
    /// The check must be local: never block a writer on a network round trip.
    pub fn claim_checked(
        &mut self, old: &Record, confirmation: &str, account: &str, now: u64,
        check: impl FnOnce(&Connection) -> Result<(), String>,
    ) -> Result<Record, String> {
        self.writable()?;
        let plan: Plan = serde_json::from_str(&old.body).map_err(error)?;
        let run = &plan.run;
        if old.phase != Phase::Proposed || confirmation != old.challenge() || now >= plan.expires_ms
            || account.is_empty() || account.len() > 128 || account.chars().any(char::is_control)
            || sha256(old.body.as_bytes()) != old.digest || run != &old.plan.run || plan.route != old.plan.route
            || decide(&DecisionInput { run, now_ms: now, failure: None }) != (Decision::StartAttempt { attempt: 1 }) {
            return Err("confirmación incorrecta, vencida o ya usada; no se envió nada".into());
        }
        let binding = ApprovalBinding {
            project: run.project.clone(), source_sha: run.source_sha.clone(), destination: run.destination.clone(),
            recipe_sha: sha256(&serde_json::to_vec(&run.recipe).map_err(error)?), limits: run.permit.limits.clone(),
        };
        let approval = Approval::bind(old.body.as_bytes(), binding, plan.expires_ms)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error)?;
        super::super::loss::allow_offer(&tx, run)?;
        check(&tx)?;
        one(tx.execute("UPDATE run_specs SET approval=?1,approved_ms=?2,account=?3
            WHERE spec_sha=?4 AND body=?5 AND expires_ms>?2 AND approval IS NULL",
            params![serde_json::to_string(&approval).map_err(error)?,now,account,old.digest,old.body]).map_err(error)?)?;
        one(tx.execute("UPDATE runs SET state='offered',revision=revision+1,changed_ms=?1
            WHERE run_id=?2 AND revision=?3 AND spec_sha=?4 AND state='proposed' AND desired='run'",
            params![now,run.id,old.revision,old.digest]).map_err(error)?)?;
        tx.execute("INSERT INTO attempts(run_id,attempt,owner,epoch,state,created_ms) VALUES(?1,1,?2,?3,'offered',?4)",
            params![run.id,run.owner,run.epoch,now]).map_err(error)?;
        event(&tx, old, now, "approved-and-offered")?;
        tx.commit().map_err(error)?;
        let claimed = self.lookup(&run.project, &run.id)?;
        if claimed.phase != Phase::Offered || claimed.stop_requested || claimed.revision != old.revision+1 {
            return Err(CHANGED.into());
        }
        Ok(claimed)
    }

    /// A reference supplied by the executor is immutable. Observations from another
    /// window with a stale revision cannot reopen a terminal run or attach a different job.
    pub fn observe(&mut self, old: &Record, observed: Observation<'_>, now: u64) -> Result<Record, String> {
        self.observe_checked(old, observed, now, |_| Ok(None))
    }

    /// Operator annotations use the normal optimistic attempt transition. Bind
    /// the confirmation and audit event while the same write lock is held.
    pub(in crate::aether::compute) fn observe_checked(
        &mut self, old: &Record, observed: Observation<'_>, now: u64,
        check: impl FnOnce(&Connection) -> Result<Option<&'static str>, String>,
    ) -> Result<Record, String> {
        self.writable()?;
        if matches!(old.phase, Phase::Ended | Phase::Proposed) { return Err(CHANGED.into()); }
        let encode = |receipt: &Value| -> Result<String, String> {
            if !receipt.is_object() { return Err(INVALID.into()); }
            let body = serde_json::to_string(receipt).map_err(error)?;
            if body.len() > 512 * 1024 { return Err("resumen de recibo demasiado grande".into()); }
            Ok(body)
        };
        let (state, handle, outcome, receipt) = match observed {
            Observation::Unknown => ("uncertain", None, None, None),
            Observation::Active(id) | Observation::Progress(id, _) => {
                if id.is_empty() || id.len() > 128 || id.chars().any(char::is_control)
                    || old.handle.as_deref().is_some_and(|existing| existing != id) { return Err(INVALID.into()); }
                let progress = match observed {
                    Observation::Progress(_, data) => Some(encode(data)?),
                    _ => None,
                };
                ("active", Some(id), None, progress)
            }
            Observation::Finished(outcome, receipt) => {
                if outcome == Outcome::Passed && old.handle.is_none() { return Err(INVALID.into()); }
                ("ended", None, Some(outcome.key()), Some(encode(receipt)?))
            }
        };
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error)?;
        let annotation = check(&tx)?;
        one(tx.execute("UPDATE runs SET state=?1,outcome=?2,revision=revision+1,changed_ms=?3
            WHERE run_id=?4 AND revision=?5 AND spec_sha=?6 AND state NOT IN ('ended','proposed')",
            params![state,outcome,now,old.id(),old.revision,old.digest]).map_err(error)?)?;
        one(tx.execute("UPDATE attempts SET state=?1,handle=coalesce(handle,?2),receipt=coalesce(?3,receipt),receipt_sha=coalesce(?4,receipt_sha),ended_ms=?5
            WHERE run_id=?6 AND attempt=1 AND ended_ms IS NULL AND (handle IS NULL OR ?2 IS NULL OR handle=?2)",
            params![state,handle,receipt,receipt.as_ref().map(|v| sha256(v.as_bytes())),outcome.map(|_| now),old.id()]).map_err(error)?)?;
        event(&tx, old, now, annotation.or(outcome).unwrap_or(state))?;
        super::super::notices::record(&tx, old, state, outcome, receipt.as_deref(), now)?;
        tx.commit().map_err(error)?;
        self.lookup(&old.plan.run.project, old.id())
    }

    /// Persist a single explicit suspension instruction before contacting the node.
    /// Unknown delivery must be reconciled, never inferred from the command itself.
    pub fn request_suspension(&mut self, old: &Record, proof: &str, now: u64) -> Result<Record, String> {
        self.writable()?;
        if old.phase != Phase::Active || old.stop_requested || old.handle.as_deref() != Some(old.id())
            || old.plan.run.recipe.name != "codex-agent" || proof.len() != 64 {
            return Err(CHANGED.into());
        }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error)?;
        one(tx.execute("UPDATE runs SET state='uncertain',revision=revision+1,changed_ms=?1
             WHERE run_id=?2 AND revision=?3 AND spec_sha=?4 AND state='active' AND desired='run'",
             params![now,old.id(),old.revision,old.digest]).map_err(error)?)?;
        one(tx.execute("UPDATE attempts SET state='uncertain' WHERE run_id=?1 AND attempt=1
             AND handle=?1 AND epoch=?2 AND state='active' AND ended_ms IS NULL",
             params![old.id(),old.plan.run.epoch]).map_err(error)?)?;
        event(&tx, old, now, &format!("quota-suspend:{proof}"))?;
        tx.commit().map_err(error)?;
        let saved = self.lookup(&old.plan.run.project, old.id())?;
        if saved.phase != Phase::Uncertain || saved.stop_requested || saved.revision != old.revision+1 {
            return Err(CHANGED.into());
        }
        Ok(saved)
    }

    pub(in crate::aether::compute) fn requested_suspension(
        db: &Connection, r: &Record, proof: &str,
    ) -> Result<bool, String> {
        db.query_row("SELECT EXISTS(SELECT 1 FROM run_events
             WHERE run_id=?1 AND revision<=?2 AND kind=?3)",
             params![r.id(),r.revision,format!("quota-suspend:{proof}")],|row| row.get(0)).map_err(error)
    }

    pub fn request_stop(&mut self, old: &Record, now: u64) -> Result<Record, String> {
        self.writable()?;
        if old.phase == Phase::Ended || old.stop_requested { return Err(CHANGED.into()); }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error)?;
        one(tx.execute("UPDATE runs SET desired='stop',revision=revision+1,changed_ms=?1,
            state=CASE WHEN state='proposed' THEN 'ended' ELSE state END,
            outcome=CASE WHEN state='proposed' THEN 'cancelled' ELSE NULL END
            WHERE run_id=?2 AND revision=?3 AND spec_sha=?4 AND desired='run' AND state!='ended'",
            params![now,old.id(),old.revision,old.digest]).map_err(error)?)?;
        event(&tx, old, now, "stop-requested")?;
        tx.commit().map_err(error)?;
        self.lookup(&old.plan.run.project, old.id())
    }
}
