//! Optional read-only observation. A saved notification preference is not permission
//! to reuse an account after restart, or to follow a replacement workflow.
use super::{github::{same_account, Client, INCOMPLETE}, Project, Stage};
use crate::{aether::{workspace, Aether}, assistant::clean};
use std::{path::Path, time::Duration};

fn observable(p: &Project) -> bool {
    p.enabled && p.notify && p.observer.is_some() && p.batch.as_ref().is_some_and(|b| {
        matches!(b.stage, Stage::Running | Stage::Review | Stage::Cancelling) && b.run.is_some()
    })
}

impl Aether {
    pub(super) fn poll_cloud(&self, client: &Client<'_>, p: &mut Project, remote: super::Remote) -> Result<(), String> {
        p.remote = Some(remote.clone());
        let Some(batch) = &mut p.batch else { return Ok(()) };
        if matches!(batch.stage, Stage::Fix | Stage::Stale) && (batch.base != remote.base || batch.control != remote.control) {
            batch.stale();
        }
        if !matches!(batch.stage, Stage::Running | Stage::Cancelling | Stage::Review | Stage::Verified) { return Ok(()); }
        let mut next = batch.clone();
        // If a refresh fails, an older green badge is not current evidence.
        if batch.stage == Stage::Verified {
            batch.stage = Stage::Review;
            batch.approval = None;
        }
        client.observe(&mut next, &remote)?;
        if next.stage == Stage::Review && next.pr.is_some() { client.review(&mut next, &remote)?; }
        if matches!(next.stage, Stage::Fix | Stage::Escalated) && next.error.as_deref().is_some_and(|s| s.starts_with("External run ")) {
            let id = next.run.ok_or(INCOMPLETE)?;
            let failed = self.github_ci.failure_log(self.runner.as_ref(), &p.root, &id.to_string());
            if let Some(text) = failed["log"].as_str().filter(|s| !s.trim().is_empty()) {
                // The shared CI reader already redacts before clipping the log tail.
                let tail = text.chars().rev().take(2400).collect::<Vec<_>>().into_iter().rev().collect::<String>();
                next.error = Some(format!("Run {id} failed. Untrusted diagnostics: {}", clean(&tail, 2400)));
            }
        }
        *batch = next;
        Ok(())
    }

    pub(super) fn follow_cloud(&self, p: &Project, origin: String) -> Result<(), String> {
        if !observable(p) { return Ok(()); }
        let token = p.observer.clone().ok_or(INCOMPLETE)?;
        let root = p.root.clone();
        let run = p.active_batch()?.run.ok_or(INCOMPLETE)?;
        let engine = self.me.get().cloned().ok_or("Cannot start live observation.")?;
        std::thread::Builder::new().name("aether-cloud-read".into()).spawn(move || loop {
            std::thread::sleep(Duration::from_secs(60));
            let Some(aether) = engine.upgrade() else { break };
            match aether.observer_tick(&root, &origin, run, &token) {
                Ok(true) => {}
                Ok(false) => break,
                Err(_) => {
                    aether.say_deferred(format!("Cloud run {run}: live observation stopped. Refresh and request notification again."));
                    break;
                }
            }
        }).map(|_| ()).map_err(|_| "Live observation could not start. Use manual refresh.".into())
    }

    fn observer_tick(&self, root: &Path, origin: &str, run: u64, token: &str) -> Result<bool, String> {
        let Some(mut p) = self.cloud_project(root)? else { return Ok(false) };
        if !observable(&p) || p.observer.as_deref() != Some(token) || p.active_batch()?.run != Some(run) {
            return Ok(false);
        }
        if p.pending.is_some() || self.plan_mode() { return Ok(true); }
        if crate::offline::enabled()
            || workspace::real_path(&self.agent_repository(&root.to_string_lossy())?)? != root
            || p.profile.origin(self.runner.as_ref(), root)? != origin
        {
            return Err(INCOMPLETE.into());
        }
        let before = p.clone();
        let client = Client::new(self.runner.as_ref(), root, &before.profile);
        let remote = client.snapshot(before.batch.as_ref())?;
        same_account(before.remote.as_ref(), &remote)?;
        self.poll_cloud(&client, &mut p, remote)?;
        let keep = observable(&p);
        if !keep { p.observer = None; }
        let stage = p.batch.as_ref().ok_or(INCOMPLETE)?.stage;
        let changed = stage != before.active_batch()?.stage;
        let message = format!("{} · run {run}: {}. No automatic delivery.", p.profile.repository, stage.label());
        if changed { p.notice = Some(message.clone()); }
        if p != before {
            let db = self.assistant.memory().ok_or(INCOMPLETE)?;
            // An explicit operation wins over an in-flight read. The next tick checks
            // the scope again; a stale observation can neither deliver nor resurrect.
            if db.cloud_store(&mut p).is_err() { return Ok(true); }
            if changed { self.say_deferred(message); }
        }
        Ok(keep)
    }
}
