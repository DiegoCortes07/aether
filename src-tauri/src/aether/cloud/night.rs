//! One campaign grant, one temporary source and one workflow-owned batch ref.
//! The workflow forbids `aether-cloud/` as input: Publish can only create the
//! attempt's `aether/night-…` source. Dispatch owns `aether-cloud/<batch>`.
//! Only the separate human handoff can install a batch for manual review.
mod handoff;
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

// A grant is pinned to the previously activated project, destination, trusted
// recipe and control commit. A chat parameter cannot designate a build host.
fn scope(
    p: &super::Project,
    branch: &str,
    base: &str,
    enrolled: Option<&str>,
) -> Result<Value, String> {
    let remote = p.remote.as_ref().ok_or(CHANGED)?;
    let external = p.profile.local_policy == LocalPolicy::GitOnly;
    if !p.enabled
        || p.pending.is_some()
        || p.active()
        || !p.waiting.is_empty()
        || !p.queue.is_empty()
        || p.profile.target != branch
        || remote.base != base
        || !oid(&remote.control)
        || remote.node.is_empty()
        || remote.login.is_empty()
        || (external && enrolled != Some(p.profile.repository.as_str()))
    {
        return Err(CHANGED.into());
    }
    Ok(
        json!({"repository":p.profile.repository,"target":branch,"base":base,"external":external,
        "login":remote.login,"node":remote.node,"control":remote.control,
        "profile_sha":crate::aether::workbench::night::digest(&serde_json::to_vec(&p.profile).map_err(|_|CHANGED)?)}),
    )
}

// Machine administrator enrollment, absent by default. Never read a flag
// from the worktree, model, user home or process environment for this.
#[cfg(windows)]
fn enrollment() -> Option<String> {
    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            key: isize,
            subkey: *const u16,
            name: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut u8,
            bytes: *mut u32,
        ) -> i32;
    }
    let key: Vec<u16> = "SOFTWARE\\Aether\0".encode_utf16().collect();
    let name: Vec<u16> = "ExternalBuildRepository\0".encode_utf16().collect();
    let mut buf = [0u16; 512];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // SAFETY: HKLM pseudo-handle; NUL-terminated inputs; byte capacity and
    // storage live until this synchronous REG_SZ-only query returns.
    let result = unsafe {
        RegGetValueW(
            -2147483646isize,
            key.as_ptr(),
            name.as_ptr(),
            2,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if result != 0 {
        return None;
    }
    String::from_utf16(&buf[..buf.iter().position(|b| *b == 0)?]).ok()
}

#[cfg(unix)]
fn enrollment() -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let path = std::path::Path::new("/etc/aether/external-build-repository");
    for p in [path.parent()?, path] {
        let meta = p.symlink_metadata().ok()?;
        if meta.uid() != 0 || meta.mode() & 0o022 != 0 || meta.is_symlink() {
            return None;
        }
    }
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_owned())
}

impl Aether {
    pub(crate) fn night_scope(
        &self,
        repo: &std::path::Path,
        base: &str,
        sha: &str,
    ) -> Result<Value, String> {
        let root = workspace::real_path(repo)?;
        let p = self.cloud_project(&root)?.ok_or(CHANGED)?;
        if p.root != root || Profile::read(&root)? != p.profile {
            return Err(CHANGED.into());
        }
        scope(&p, base, sha, enrollment().as_deref())
    }
}

fn delivery(g: &Grant, p: &Profile, base: &str, a: &Attempt) -> Result<Delivery, String> {
    let key = &a.key;
    if !g.cloud
        || (p.local_policy == LocalPolicy::GitOnly && g.scope["external"] != true)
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

fn receipt(p: &Profile, b: &Batch) -> Value {
    json!({"sha":b.deliveries[0].sha,"checked_sha":b.candidate,"base":b.base,
        "control":b.control,"repository":p.repository,"batch":b.id,"attempt":b.attempt,
        "run":b.run,"platforms":b.platforms,"review_batch":b})
}

// Persist the publication/dispatch identity independently of any verdict.
// A failed check must never be usable as a review receipt.
fn cleanup_receipt(p: &Profile, b: &Batch) -> Value {
    json!({"repository":p.repository,"cleanup_batch":b})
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
            if checked != source {
                return Err("Cloud: el SHA comprobado no es el candidato entregado.".into());
            }
            Ok(Some(receipt(client.profile, b)))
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
        mut checkpoint: impl FnMut(Value) -> Result<(), String>,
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
                || self.read_only_host()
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
            || !project.waiting.is_empty()
            || scope(
                &project,
                &w.base_branch,
                &n.grant.base_sha,
                enrollment().as_deref(),
            )? != n.grant.scope
            || (cloud_policy::git_only(Some(&db), &root) && n.grant.scope["external"] != true)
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
                if first.base != n.grant.base_sha
                    || n.grant.scope["control"] != first.control
                    || n.grant.scope["node"] != first.node
                {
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
                checkpoint(cleanup_receipt(&profile, &batch))?;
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
                        // An unconfirmed dispatch cannot authorize even source-only deletion.
                        let mut cleanup = cleanup_receipt(&profile, &batch);
                        cleanup["dispatch_unknown"] = json!(true);
                        checkpoint(cleanup)?;
                        gate()?;
                        batch.run = Some(client.dispatch(&batch).map_err(|_| {
                            format!(
                                "Cloud: envío sin confirmar; inspecciona el lote {}.",
                                batch.id
                            )
                        })?);
                        batch.stage = Stage::Running;
                        checkpoint(cleanup_receipt(&profile, &batch))?;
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
