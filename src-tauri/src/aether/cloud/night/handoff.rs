//! Called only from separately confirmed human decisions, never by the daemon.
use super::*;

const UNSAFE: &str =
    "Cloud: recibo incompleto o cambiado; conserva las ramas para inspección manual.";

pub(super) fn bound(g: &Grant, p: &Profile, a: &Attempt, value: &Value) -> Result<Batch, String> {
    let b = identity(g, p, a, &value["review_batch"])?;
    if b.stage != Stage::Review
        || b.candidate != a.head
        || b.run.is_none()
        || &receipt(p, &b) != value
    {
        return Err(UNSAFE.into());
    }
    Ok(b)
}

pub(super) fn cleanup_bound(
    g: &Grant,
    p: &Profile,
    a: &Attempt,
    value: &Value,
) -> Result<Batch, String> {
    let b = identity(g, p, a, &value["cleanup_batch"])?;
    if !matches!(
        (b.stage, b.run),
        (Stage::Running, Some(_)) | (Stage::Submitting, None)
    ) || (b.run.is_none() && b.attempt != 0)
        || b.candidate.is_some()
        || !b.platforms.is_empty()
        || &cleanup_receipt(p, &b) != value
    {
        return Err(UNSAFE.into());
    }
    Ok(b)
}

fn identity(g: &Grant, p: &Profile, a: &Attempt, value: &Value) -> Result<Batch, String> {
    let mut row = delivery(g, p, &p.target, a)?;
    row.published = true;
    let b: Batch = serde_json::from_value(value.clone()).map_err(|_| UNSAFE)?;
    if b.id != a.key
        || b.base != g.base_sha
        || g.scope["control"] != b.control
        || b.approval.is_some()
        || b.pr.is_some()
        || b.error.is_some()
        || b.deliveries != [row]
        || b.run == Some(0)
        || b.fixes > p.retries.min(g.max_fixes.min(2) as u8)
        || b.attempt != u32::from(b.fixes)
        || (b.fixes == 0) != b.revision.is_none()
        || b.revision.as_deref().is_some_and(|s| !oid(s))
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
        let temporary = b.candidate.as_ref().map(|_| b.temporary());
        for name in std::iter::once(row.branch.clone()).chain(temporary) {
            args.push(format!("--force-with-lease=refs/heads/{name}:{}", row.sha));
            deletes.push(format!(":refs/heads/{name}"));
        }
    }
    args.push("origin".into());
    args.extend(deletes);
    args
}

pub(super) fn confirm_cleanup(
    client: &Client<'_>,
    b: &mut Batch,
    remote: &Remote,
) -> Result<(), String> {
    if remote
        .temporary
        .as_ref()
        .is_some_and(|sha| sha != &b.deliveries[0].sha)
    {
        return Err(UNSAFE.into());
    }
    if b.run.is_none() {
        return remote
            .temporary
            .is_none()
            .then_some(())
            .ok_or_else(|| UNSAFE.into());
    }
    let mut observed = b.clone();
    client.observe(&mut observed, remote)?;
    if !matches!(
        observed.stage,
        Stage::Fix | Stage::Escalated | Stage::Review
    ) || observed.candidate != remote.temporary
    {
        return Err(UNSAFE.into());
    }
    // Failed runs can infer a candidate from the remote tip. Require the jobs
    // themselves to attest it before leasing a workflow-owned head.
    if observed.stage != Stage::Review && remote.temporary.is_some() {
        let mut proof = b.clone();
        let mut without_tip = remote.clone();
        without_tip.temporary = None;
        client.observe(&mut proof, &without_tip)?;
        if proof != observed {
            return Err(UNSAFE.into());
        }
    }
    *b = observed;
    Ok(())
}

fn revalidate(
    client: &Client<'_>,
    prior: Option<&Remote>,
    b: &mut Batch,
) -> Result<Remote, String> {
    let remote = client.snapshot(Some(b))?;
    same_account(prior, &remote)?;
    if remote.base != b.base || remote.control != b.control {
        return Err(CHANGED.into());
    }
    client.trusted_recipe(&b.control)?;
    client.published(&b.deliveries)?;
    if b.stage == Stage::Review {
        let mut observed = b.clone();
        client.observe(&mut observed, &remote)?;
        if observed != *b || remote.temporary != b.candidate {
            return Err(UNSAFE.into());
        }
    } else {
        confirm_cleanup(client, b, &remote)?;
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
            || self.read_only_host()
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
                || (review && (c.stage != "reviewed" || c.review.is_null()))
                || batches
                    .iter()
                    .chain(project.batch.iter())
                    .chain(project.latest.iter())
                    .any(|b| b.id == a.key)
            {
                return Err(UNSAFE.into());
            }
            if !review && c.checks["cloud"].is_null() {
                batches.push(cleanup_bound(g, &profile, a, &c.checks["cloud_cleanup"])?);
            } else {
                if c.checks["local"]["sha"] != c.sha || c.checks["local"]["base"] != g.base_sha {
                    return Err(UNSAFE.into());
                }
                batches.push(bound(g, &profile, a, &c.checks["cloud"])?);
            }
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
            for b in &mut batches {
                remote = Some(revalidate(&client, project.remote.as_ref(), b)?);
            }
            if self.stop.load(Ordering::SeqCst)
                || self.read_only_host()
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
