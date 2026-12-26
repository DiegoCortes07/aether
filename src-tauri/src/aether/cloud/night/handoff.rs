//! Called only from separately confirmed human decisions, never by the daemon.
use super::*;

const UNSAFE: &str =
    "Cloud: recibo incompleto o cambiado; conserva las ramas para inspección manual.";

pub(super) fn bound(g: &Grant, p: &Profile, a: &Attempt, value: &Value) -> Result<Batch, String> {
    let mut row = delivery(g, p, &p.target, a)?;
    row.published = true;
    let b: Batch = serde_json::from_value(value["review_batch"].clone()).map_err(|_| UNSAFE)?;
    if b.id != a.key
        || b.base != g.base_sha
        || g.scope["control"] != b.control
        || b.stage != Stage::Review
        || b.approval.is_some()
        || b.pr.is_some()
        || b.error.is_some()
        || b.candidate != a.head
        || b.deliveries != [row]
        || !b.run.is_some_and(|id| id != 0)
        || b.fixes > p.retries.min(g.max_fixes.min(2) as u8)
        || b.attempt != u32::from(b.fixes)
        || (b.fixes == 0) != b.revision.is_none()
        || b.revision.as_deref().is_some_and(|s| !oid(s))
        || &receipt(p, &b) != value
    {
        return Err(UNSAFE.into());
    }
    Ok(b)
}

// Explicit leases, never inferred from local tracking refs. No fallback if the
// server lacks atomic push or one of the exact tips has moved.
pub(super) fn leases(batches: &[Batch]) -> Vec<String> {
    let mut args: Vec<String> = [
        "-c",
        "remote.origin.mirror=false",
        "push",
        "--atomic",
        "--no-follow-tags",
        "--recurse-submodules=no",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let mut deletes = vec![];
    for b in batches {
        let row = &b.deliveries[0];
        for name in [row.branch.clone(), b.temporary()] {
            args.push(format!("--force-with-lease=refs/heads/{name}:{}", row.sha));
            deletes.push(format!(":refs/heads/{name}"));
        }
    }
    args.push("origin".into());
    args.extend(deletes);
    args
}

fn revalidate(client: &Client<'_>, prior: Option<&Remote>, b: &Batch) -> Result<Remote, String> {
    let remote = client.snapshot(Some(b))?;
    same_account(prior, &remote)?;
    if remote.base != b.base || remote.control != b.control || remote.temporary != b.candidate {
        return Err(CHANGED.into());
    }
    client.trusted_recipe(&b.control)?;
    client.published(&b.deliveries)?;
    let mut observed = b.clone();
    client.observe(&mut observed, &remote)?;
    if &observed != b {
        return Err(UNSAFE.into());
    }
    let (owner, _) = client.profile.repository.split_once('/').ok_or(CHANGED)?;
    for head in [b.temporary(), b.deliveries[0].branch.clone()] {
        let route = format!("pulls?state=all&head={owner}:{head}&per_page=1");
        if client.get(&route, "map(.number)")? != json!([]) {
            return Err(
                "Cloud: existe una PR para la rama temporal; requiere inspección manual.".into(),
            );
        }
    }
    Ok(remote)
}

impl Aether {
    pub(crate) fn night_cloud_review(&self, w: &Workbench, a: &Attempt) -> Result<String, String> {
        self.night_handoff(w, std::slice::from_ref(a), true)
    }

    pub(crate) fn night_cloud_discard(
        &self,
        w: &Workbench,
        attempts: &[Attempt],
    ) -> Result<String, String> {
        self.night_handoff(w, attempts, false)
    }

    fn night_handoff(
        &self,
        w: &Workbench,
        attempts: &[Attempt],
        review: bool,
    ) -> Result<String, String> {
        let n = w.night.as_ref().ok_or(CHANGED)?;
        let g = &n.grant;
        if !g.cloud
            || n.base_moved
            || !w.status.is_final()
            || attempts.is_empty()
            || self.plan_mode()
            || crate::offline::enabled()
        {
            return Err(CHANGED.into());
        }
        let root = workspace::real_path(&self.agent_repository(&w.repo)?)?;
        let db = self.assistant.memory().ok_or(CHANGED)?;
        let mut project = self.cloud_project(&root)?.ok_or(CHANGED)?;
        let profile = project.profile.clone();
        if project.root != root
            || Profile::read(&root)? != profile
            || scope(
                &project,
                &w.base_branch,
                &g.base_sha,
                enrollment().as_deref(),
            )? != g.scope
            || (cloud_policy::git_only(Some(&db), &root) && g.scope["external"] != true)
        {
            return Err(CHANGED.into());
        }
        let mut batches: Vec<Batch> = vec![];
        for a in attempts {
            if !n.attempts.contains(a)
                || !n.tracks.iter().any(|t| {
                    t.id == a.track && !matches!(t.status.as_str(), "accepted" | "rejected")
                })
            {
                return Err(CHANGED.into());
            }
            let mut rows = n.candidates.iter().filter(|c| c.attempt == a.id);
            let Some(c) = rows.next() else {
                // Reviewers and measurement worktrees have no Cloud delivery.
                if review {
                    return Err(UNSAFE.into());
                }
                continue;
            };
            if rows.next().is_some()
                || c.track != a.track
                || Some(&c.sha) != a.head.as_ref()
                || a.state != "ok"
                || c.checks["local"]["sha"] != c.sha
                || c.checks["local"]["base"] != g.base_sha
                || (review && (c.stage != "reviewed" || c.review.is_null()))
                || batches
                    .iter()
                    .chain(project.batch.iter())
                    .chain(project.latest.iter())
                    .any(|b| b.id == a.key)
            {
                return Err(UNSAFE.into());
            }
            batches.push(bound(g, &profile, a, &c.checks["cloud"])?);
        }
        if batches.is_empty() {
            return Err(UNSAFE.into());
        }
        let client = Client::new(self.runner.as_ref(), &root, &profile);
        let origin = profile.origin(client.runner, &root)?;
        project.pending = Some(format!("{} night-handoff {}", now_ms(), batches[0].id));
        db.cloud_store(&mut project)?;
        let result = crate::tool_time::bounded(Duration::from_secs(600), &self.stop, || {
            let mut remote = None;
            for b in &batches {
                remote = Some(revalidate(&client, project.remote.as_ref(), b)?);
            }
            if self.stop.load(Ordering::SeqCst)
                || self.plan_mode()
                || crate::offline::enabled()
                || Profile::read(&root)? != profile
                || profile.origin(client.runner, &root)? != origin
            {
                return Err(CHANGED.into());
            }
            if review {
                project.remote = remote;
                project.batch = Some(batches[0].clone());
                project.observer = None;
                Ok("Cloud: lote en revisión independiente. Abrir PR y Promote requieren autorización aparte.".to_owned())
            } else {
                match client.runner.run("git",&leases(&batches),&root) {
                    Ok((0,_)) => Ok("Cloud: ramas temporales descartadas.".to_owned()),
                    _ => Err("Cloud: borrado atómico sin confirmar; inspecciona las ramas antes de continuar.".into()),
                }
            }
        });
        project.pending = None;
        db.cloud_store(&mut project)?;
        result
    }
}
