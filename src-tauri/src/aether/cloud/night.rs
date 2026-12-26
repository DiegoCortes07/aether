//! One campaign grant, one temporary source and one workflow-owned batch ref.
//! The workflow forbids `aether-cloud/` as input: Publish can only create the
//! attempt's `aether/night-…` source. Dispatch owns `aether-cloud/<batch>`.
//! No manual queue, approval, promotion or PR is created by this path.
use super::{
    github::{same_account, Client},
    state::oid,
    Batch, Delivery, LocalPolicy, Profile, Remote, Stage,
};
use crate::{
    aether::{
        cloud_policy,
        workbench::{
            night::{Attempt, Grant},
            Workbench,
        },
        workspace, Aether,
    },
    collector::now_ms,
};
use serde_json::{json, Value};
use std::{sync::atomic::Ordering, time::Duration};

const CHANGED: &str = "Cloud: cambió la base, el control o el alcance autorizado.";
const STOP: &str =
    "Cloud: campaña detenida o plazo agotado; no se infiere éxito ni cancelación remota.";

fn delivery(g: &Grant, p: &Profile, base: &str, a: &Attempt) -> Result<Delivery, String> {
    let key = &a.key;
    if !g.cloud
        || p.local_policy == LocalPolicy::GitOnly
        || base != p.target
        || !oid(&g.base_sha)
        || key.len() != 32
        || !key
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        || a.branch != format!("aether/night-{key}-{}", &key[..6])
        || !p.source(&a.branch)
    {
        return Err(
            "Cloud: falta permiso para esta rama temporal o la política es git-only.".into(),
        );
    }
    // An extra command not in the trusted recipe cannot be credited remotely.
    if g.checks.iter().any(|cmd| {
        !p.platforms.iter().any(|platform| {
            platform
                .test
                .iter()
                .chain(&platform.build)
                .any(|step| step == cmd)
        })
    }) {
        return Err("Cloud: la receta de confianza no cubre los checks solicitados.".into());
    }
    let sha = a
        .head
        .as_ref()
        .filter(|s| oid(s) && *s != &g.base_sha)
        .ok_or("Cloud: falta el SHA exacto del candidato.")?;
    Ok(Delivery {
        branch: a.branch.clone(),
        sha: sha.clone(),
        summary: String::new(),
        checks: vec![],
        pending: vec![],
        published: false,
    })
}

fn equivalent(client: &Client<'_>, source: &str, checked: &str) -> Result<(), String> {
    if !oid(source) || !oid(checked) {
        return Err(CHANGED.into());
    }
    if checked == source {
        return Ok(());
    }
    let tree = |sha: &str| -> Result<String, String> {
        let commit = client.get(&format!("git/commits/{sha}"), "{sha,tree:{sha:.tree.sha}}")?;
        if commit["sha"] != sha {
            return Err(CHANGED.into());
        }
        commit["tree"]["sha"]
            .as_str()
            .filter(|s| oid(s))
            .map(str::to_owned)
            .ok_or_else(|| CHANGED.into())
    };
    if tree(checked)? != tree(source)? {
        return Err("Cloud: el árbol comprobado no coincide con el candidato.".into());
    }
    Ok(())
}

fn refresh(
    client: &Client<'_>,
    b: &mut Batch,
    remote: &Remote,
    limit: u8,
) -> Result<Option<Value>, String> {
    if b.base != remote.base || b.control != remote.control {
        return Err(CHANGED.into());
    }
    // observe is the sole receipt producer (bound run, checks, artifacts,
    // required ancestors, exact temporary tip and complete platform matrix).
    client.observe(b, remote)?;
    let source = &b.deliveries[0].sha;
    match b.stage {
        Stage::Running => Ok(None),
        Stage::Review => {
            let checked = b.candidate.as_deref().ok_or(CHANGED)?;
            equivalent(client, source, checked)?;
            Ok(Some(
                json!({"sha":source,"checked_sha":checked,"base":b.base,
                "control":b.control,"repository":client.profile.repository,
                "batch":b.id,"attempt":b.attempt,"run":b.run,"platforms":b.platforms}),
            ))
        }
        Stage::Fix if b.fixes < limit && b.candidate != remote.temporary => {
            let revision = remote.temporary.as_deref().ok_or(CHANGED)?;
            client.contains(revision, b.candidate.as_deref().ok_or(CHANGED)?)?;
            equivalent(client, source, revision)?;
            b.advance(
                &remote.base,
                &remote.control,
                remote.temporary.clone(),
                limit,
            )?;
            Ok(None)
        }
        _ => Err(format!(
            "Cloud: ejecución {:?} sin verificación. Plataformas: {}",
            b.run,
            json!(b.platforms)
        )),
    }
}

impl Aether {
    pub(crate) fn night_cloud(
        &self,
        w: &Workbench,
        a: &Attempt,
        deadline: u64,
        stop: &dyn Fn() -> bool,
    ) -> Result<Value, String> {
        let n = w.night.as_ref().ok_or(CHANGED)?;
        if !n.grant.cloud || n.base_moved || !n.attempts.contains(a) {
            return Err(CHANGED.into());
        }
        // Keep the entire reservation below Cloud's 30-minute recovery window.
        let until = deadline
            .min(n.grant.deadline)
            .min(now_ms().saturating_add(29 * 60 * 1000));
        let gate = || -> Result<(), String> {
            if stop()
                || self.stop.load(Ordering::SeqCst)
                || self.plan_mode()
                || crate::offline::enabled()
                || now_ms() >= until
            {
                return Err(STOP.into());
            }
            Ok(())
        };
        gate()?;
        let root = workspace::real_path(&self.agent_repository(&w.repo)?)?;
        let db = self.assistant.memory().ok_or(CHANGED)?;
        let mut project = self
            .cloud_project(&root)?
            .ok_or("Cloud: activa el perfil del proyecto antes de iniciar la campaña.")?;
        if project.root != root
            || !project.enabled
            || project.pending.is_some()
            || project.active()
            || cloud_policy::git_only(Some(&db), &root)
            || Profile::read(&root)? != project.profile
        {
            return Err(CHANGED.into());
        }
        let profile = project.profile.clone();
        let row = delivery(&n.grant, &profile, &w.base_branch, a)?;
        let limit = n.grant.max_fixes.min(2) as u8;
        let limit = profile.retries.min(limit);
        project.pending = Some(format!("{} night {}", now_ms(), a.key));
        db.cloud_store(&mut project)?;
        let result = crate::tool_time::bounded(
            Duration::from_millis(until.saturating_sub(now_ms())),
            &self.stop,
            || {
                gate()?;
                let client = Client::new(self.runner.as_ref(), &root, &profile);
                let origin = profile.origin(client.runner, &root)?;
                let first = client.snapshot(None)?;
                same_account(project.remote.as_ref(), &first)?;
                if first.base != n.grant.base_sha {
                    return Err(CHANGED.into());
                }
                client.trusted_recipe(&first.control)?;
                let mut batch = Batch::new(vec![row], first.base.clone(), first.control.clone());
                // A lost dispatch response must not turn into a new batch on restart.
                batch.id.clone_from(&a.key);
                if client.reference(&batch.temporary())?.is_some()
                    || client.reference(&a.branch)?.is_some()
                {
                    return Err("Cloud: rama temporal ya existente; inspecciona la ejecución antes de repetir.".into());
                }
                gate()?;
                client.publish(&batch.deliveries, &origin)?;
                batch.deliveries[0].published = true;
                loop {
                    gate()?;
                    let remote = client.snapshot(Some(&batch))?;
                    same_account(Some(&first), &remote)?;
                    if remote.base != first.base || remote.control != first.control {
                        return Err(CHANGED.into());
                    }
                    if batch.stage == Stage::Submitting {
                        if remote.temporary != batch.revision {
                            return Err(CHANGED.into());
                        }
                        client.trusted_recipe(&first.control)?;
                        client.published(&batch.deliveries)?;
                        gate()?;
                        batch.run = Some(client.dispatch(&batch).map_err(|_| {
                            format!(
                                "Cloud: envío sin confirmar; inspecciona el lote {}.",
                                batch.id
                            )
                        })?);
                        batch.stage = Stage::Running;
                    } else if let Some(value) = refresh(&client, &mut batch, &remote, limit)? {
                        gate()?;
                        return Ok(value);
                    }
                    if batch.stage == Stage::Running {
                        for _ in 0..50 {
                            gate()?;
                            std::thread::sleep(Duration::from_millis(200));
                        }
                    }
                }
            },
        );
        project.pending = None;
        db.cloud_store(&mut project)?;
        result
    }
}

#[cfg(test)]
mod tests;
