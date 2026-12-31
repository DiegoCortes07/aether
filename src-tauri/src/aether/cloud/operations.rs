//! A single confirmed operation, never an authorization for the next step.
use super::{
    github::{same_account, Client, INCOMPLETE}, Action, Batch, Delivery, Plan, Profile, Project, Remote, Stage,
};
use crate::{aether::{workspace, Aether}, assistant::clean, collector::now_ms, persistence::Memory};
use std::{sync::atomic::Ordering, time::Duration};

/// The window after which an operation counts as interrupted (`Project::recover`). Each command keeps its own shorter limit.
const RESERVED: Duration = Duration::from_secs(30 * 60);
const CHANGED: &str = "The project, account or refs changed after the preview. Refresh and confirm again.";

impl Project {
    pub(super) fn begin_batch(&mut self, rows: Vec<Delivery>, remote: &Remote) -> Result<(), String> {
        if self.active() || !self.waiting.is_empty() || rows.is_empty() || rows.iter().any(|r| !r.published || !self.queue.contains(r)) {
            return Err("Only published, queued commits can start a new batch.".into());
        }
        self.queue.retain(|row| !rows.contains(row));
        self.batch = Some(Batch::new(rows, remote.base.clone(), remote.control.clone()));
        Ok(())
    }

    pub(super) fn recover(&mut self, now: u64) -> Result<(), String> {
        if let Some(pending) = &self.pending {
            let since = pending.split(' ').next().and_then(|s| s.parse::<u64>().ok()).ok_or(INCOMPLETE)?;
            if u128::from(now.saturating_sub(since)) < RESERVED.as_millis() {
                return Err("An operation may still be running. Wait 30 minutes and inspect GitHub before recovery.".into());
            }
        }
        if let Some(b) = self.batch.as_mut().filter(|b| b.stage.untracked()) {
            b.stage = Stage::Cancelled;
            b.approval = None;
            b.error = Some("Stopped tracking an unconfirmed run. Check GitHub; no remote cancellation or approval inferred.".into());
            self.notify = false;
        }
        self.pending = None;
        self.observer = None;
        Ok(())
    }

    fn report(&self) -> String {
        let config = &self.profile;
        let mut lines = vec![format!("{} · {} · {} local deliveries · {} waiting",
            config.repository, config.target, self.queue.len(), self.waiting.len())];
        if let Some(b) = &self.batch {
            lines.push(format!("{} · {} · {}/{} corrections", b.title(), b.stage.label(), b.fixes, config.retries));
            if let Some(sha) = &b.candidate { lines.push(format!("Candidate: {sha}")); }
            if let Some(run) = b.run { lines.push(format!("https://github.com/{}/actions/runs/{run}", config.repository)); }
            if let Some(pr) = b.pr { lines.push(format!("https://github.com/{}/pull/{pr}", config.repository)); }
            if let Some(error) = &b.error { lines.push(format!("External diagnostics (untrusted): {}", clean(error, 640))); }
            match b.stage {
                Stage::Fix => lines.push(format!("Correction brief for {} available via brief · not sent.", config.fixer)),
                Stage::Escalated => lines.push("No more retries. Owner escalation brief available via brief.".into()),
                Stage::Review => lines.push(format!("Independent brief for {} available via brief · no approval inferred.", config.reviewer)),
                _ => {}
            }
        }
        lines.join("\n")
    }
}

impl Aether {
    pub(in crate::aether) fn execute_cloud(&self, plan: &Plan, db: &Memory) -> Result<String, String> {
        use Action::*;
        let mut p = plan.project.clone();
        let action = plan.action;
        if self.read_only_host() || self.stop.load(Ordering::SeqCst) { return Err("Cloud operation cancelled.".into()); }
        let root = workspace::real_path(&self.agent_repository(&p.root.to_string_lossy())?)?;
        let current = self.cloud_project(&root)?;
        if root != p.root || current.as_ref().map_or(0, |x| x.version) != p.version
            || (action != Enable && current.as_ref() != Some(&p))
        {
            return Err(CHANGED.into());
        }
        if !action.remote(&p) {
            let message = match action {
                Enable => {
                    if Profile::read(&root)? != p.profile { return Err(CHANGED.into()); }
                    p.enabled = true;
                    "Enabled locally. No repository, account or workflow was changed."
                }
                Disable => {
                    p.enabled = false;
                    p.notify = false;
                    p.observer = None;
                    p.remote = None;
                    for row in &mut p.queue { row.published = false; }
                    "Disabled. No remote changes."
                }
                Queue => {
                    if self.cloud_rows(&p, &plan.names)? != plan.rows { return Err(CHANGED.into()); }
                    p.enqueue(plan.rows.clone())?;
                    "Queued locally. Publish and start validation separately."
                }
                Wait => {
                    p.waiting = self.cloud_names(&p, &plan.names)?;
                    "Waiting locally. Publication will require the final commit IDs and another confirmation."
                }
                Remove => {
                    p.queue.retain(|row| !plan.rows.contains(row));
                    "Removed from the queue only."
                }
                Notify => {
                    p.notify = true;
                    "Local notification saved. For live GitHub updates, request notification again on an active run."
                }
                Unwatch => {
                    p.notify = false;
                    p.observer = None;
                    "Notifications stopped. The external batch is unchanged."
                }
                Cancel => {
                    if let Some(b) = p.batch.as_mut().filter(|b| !b.stage.final_state()) {
                        b.stage = Stage::Cancelled;
                        b.approval = None;
                    }
                    p.waiting.clear();
                    p.notify = false;
                    p.observer = None;
                    "Local tracking cancelled. No branch or PR was deleted."
                }
                Recover => {
                    p.recover(now_ms())?;
                    "Local reservation released. Refresh GitHub; no remote operation was replayed."
                }
                _ => return Err(INCOMPLETE.into()),
            };
            p.notice = Some(message.into());
            db.cloud_store(&mut p)?;
            return Ok(format!("{message}\n{}", p.report()));
        }

        if crate::offline::enabled() { return Err("Offline: no GitHub access.".into()); }
        let origin = p.profile.origin(self.runner.as_ref(), &root)?;
        if plan.origin.as_ref() != Some(&origin) { return Err(CHANGED.into()); }
        if matches!(action, Publish | Dispatch) {
            let live = self.cloud_rows(&p, &plan.names)?;
            if live.len() != plan.rows.len() || live.iter().zip(&plan.rows).any(|(a,b)| a.sha != b.sha || a.branch != b.branch) {
                return Err("Local tips changed. Queue the intended commits again.".into());
            }
        }

        // Reserve via SQL CAS before contacting GitHub. A second confirmation cannot use
        // the same version, even from another Aether window. Keep no DB lock during I/O.
        p.pending = Some(format!("{} {}", now_ms(), action.label()));
        db.cloud_store(&mut p)?;
        // Cancelling the turn stops the command in flight and every later one: no further remote write starts.
        let result = crate::tool_time::bounded(RESERVED, &self.stop, || self.remote_cloud(plan, db, &mut p));
        p.pending = None;
        if result.is_err() && matches!(action, Refresh | Promote | Download) {
            if let Some(b) = p.batch.as_mut().filter(|b| b.stage == Stage::Verified) {
                // Fail closed even if the first account or ref read failed, before poll_cloud.
                b.stage = Stage::Review;
                b.approval = None;
            }
        }
        p.notice = Some(match &result { Ok(text) => text.clone(), Err(why) => clean(why, 360) });
        db.cloud_store(&mut p)?;
        let message = result?;
        if action == Notify { self.follow_cloud(&p, origin)?; }
        Ok(format!("{message}\n{}", p.report()))
    }

    fn remote_cloud(&self, plan: &Plan, db: &Memory, p: &mut Project) -> Result<String, String> {
        use Action::*;
        let client = Client::new(self.runner.as_ref(), &plan.project.root, &plan.project.profile);
        let remote = client.snapshot(p.batch.as_ref())?;
        same_account(p.remote.as_ref(), &remote)?;
        if plan.action != Refresh && plan.action != Publish && plan.action != Cancel
            && plan.action != Notify && p.remote.as_ref() != Some(&remote)
        {
            return Err(CHANGED.into());
        }
        if self.stop.load(Ordering::SeqCst) || crate::offline::enabled() { return Err("Cancelled before the remote operation.".into()); }
        match plan.action {
            Refresh => {
                // Do not downgrade local rows to "published" on a partial HTTP response.
                let mut rows = p.queue.clone();
                for row in &mut rows {
                    row.published = client.reference(&row.branch)?.as_deref() == Some(row.sha.as_str());
                }
                p.queue = rows;
                self.poll_cloud(&client, p, remote)?;
                Ok("Updated GitHub evidence. No remote write.".into())
            }
            Publish => {
                client.publish(&plan.rows, plan.origin.as_deref().ok_or(INCOMPLETE)?)?;
                for row in &mut p.queue {
                    if plan.rows.contains(row) { row.published = true; }
                }
                p.remote = Some(remote);
                Ok("Selected commits confirmed on GitHub. Dispatch still requires approval.".into())
            }
            Dispatch | Retry => {
                client.trusted_recipe(&remote.control)?;
                if plan.action == Dispatch {
                    client.published(&plan.rows)?;
                    p.begin_batch(plan.rows.clone(), &remote)?;
                } else {
                    let batch = p.batch.as_mut().ok_or(INCOMPLETE)?;
                    client.published(&batch.deliveries)?;
                    if let Some(old) = &batch.candidate {
                        client.contains(remote.temporary.as_deref().ok_or(INCOMPLETE)?, old)?;
                    }
                    batch.advance(&remote.base, &remote.control, remote.temporary.clone(), p.profile.retries)?;
                }
                // Save the unique batch/attempt before dispatch. A lost response is never
                // repaired by attaching an arbitrary latest successful workflow.
                p.observer = None;
                db.cloud_store(p)?;
                let b = p.batch.as_mut().ok_or(INCOMPLETE)?;
                let run = client.dispatch(b).map_err(|_| {
                    "Unconfirmed dispatch. Inspect Actions for this batch and recover locally; do not blindly repeat it."
                })?;
                b.run = Some(run);
                b.stage = Stage::Running;
                Ok(format!("Started run {run}. Refresh for evidence or request live notification."))
            }
            Review => {
                let mut b = p.active_batch()?.clone();
                client.observe(&mut b, &remote)?;
                if b.stage != Stage::Review { return Err(CHANGED.into()); }
                b.pr = Some(client.open_pr(&b, false)?);
                p.batch = Some(b);
                Ok("Review PR available. Send the independent brief; no merge requested.".into())
            }
            Promote => {
                let b = p.batch.as_mut().ok_or(INCOMPLETE)?;
                client.promote(b, &remote)?;
                b.stage = Stage::Delivered;
                p.latest = Some(b.clone());
                p.notify = false;
                p.observer = None;
                let mut next = remote;
                next.base = b.candidate.clone().ok_or(INCOMPLETE)?;
                p.remote = Some(next);
                Ok(format!("{} is ready at the verified commit. The default branch is unchanged.", p.profile.target))
            }
            MainPr => {
                let pr = client.open_pr(p.deliverable()?, true)?;
                Ok(format!("Manual review only: https://github.com/{}/pull/{pr} · no merge.", p.profile.repository))
            }
            Cancel => {
                let b = p.batch.as_mut().ok_or(INCOMPLETE)?;
                b.stage = client.cancel(b)?;
                p.observer = None;
                p.notify = false;
                Ok("Stopped local delivery. Refresh to confirm the remote cancellation status.".into())
            }
            Notify => {
                self.poll_cloud(&client, p, remote)?;
                p.notify = true;
                p.observer = Some(uuid::Uuid::new_v4().to_string());
                Ok("Notification saved for this batch. Remote observation ends when Aether closes.".into())
            }
            Download => {
                let dir = plan.download.as_deref().ok_or(INCOMPLETE)?;
                let release = p.release()?;
                if release.stage == Stage::Verified { client.revalidate(release, &remote)?; }
                client.download(release, plan.platform.as_deref().ok_or(INCOMPLETE)?, dir)?;
                Ok(format!("Verified build downloaded to {}. Nothing was executed.", dir.display()))
            }
            _ => Err(INCOMPLETE.into()),
        }
    }
}
