//! Deliverable 2: Safe CAS Git integration into the user's chosen target branch plus
//! optional cleanup of absorbed clean worktrees & branches.
//! Never force-updates, never silently rebases, and never discards uncommitted or precious files.

use super::{
    candidate::{
        branch_tip, check_target_worktree_ready, git, git_long, git_with_identity, is_ancestor,
        unpin_delivery_refs, verify_candidate_ancestry,
    },
    store::DeliveryRecord,
};
use crate::aether::compute::{
    source::Checkout,
    store::{Outcome, Phase, Store},
};
use aether_worktrees::{base, config, git as wt_git, ignored, integrate, status};
use std::{env, path::Path};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct IntegrationOutcome {
    pub integrated_ref: Option<String>,
    pub preserved_branch: Option<String>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct CleanupOutcome {
    pub cleaned: Vec<String>,
    pub kept: Vec<String>,
}

/// How a try to move a branch to a verified commit ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::aether) enum Advance {
    Done,
    /// It ends somewhere else now. Nothing changed.
    Moved,
    /// The folder where it is checked out cannot be moved safely, and why. Nothing changed.
    Held(String),
    /// Git refused, and why.
    Failed(String),
}

/// Moves `branch` from `from` to `to`, which has to descend from it, together with the folder where it is checked out if
/// there is one. Never forces, stashes, rebases or overwrites anything.
pub(in crate::aether) fn advance_branch(
    runner: &dyn crate::aether::workspace::Runner,
    root: &Path,
    branch: &str,
    from: &str,
    to: &str,
) -> Result<Advance, String> {
    // What `from` has and `to` lacks would be in no branch any more.
    if branch_tip(runner, root, branch)?.as_deref() != Some(from) || !is_ancestor(runner, root, from, to)? {
        return Ok(Advance::Moved);
    }
    // Locate whether the branch is checked out in any worktree.
    let target_wt = wt_git::worktrees(root)?
        .into_iter()
        .find(|wt| wt.branch.as_deref() == Some(branch) && wt.prunable.is_none() && wt.path.is_dir())
        .map(|wt| wt.path);
    let Some(base_wt) = target_wt else {
        // Not checked out anywhere: atomic CAS update-ref!
        return Ok(match git(runner, root, &["update-ref", &format!("refs/heads/{branch}"), to, from]) {
            Ok(_) => Advance::Done,
            Err(problem) => Advance::Failed(problem),
        });
    };
    // Guard its folder: clean, no in-progress op, no hidden index flags, no overwritten untracked/ignored paths.
    if let Err(reason) = ensure_target_worktree_safe(runner, &base_wt, branch, from, to) {
        return Ok(Advance::Held(reason));
    }
    // Fast-forward strictly without autostash or overwriting ignored files.
    let merged = git_with_identity(
        runner,
        &base_wt,
        &[
            "--no-replace-objects",
            "merge",
            "--ff-only",
            "--no-autostash",
            "--no-overwrite-ignore",
            "--no-edit",
            to,
        ],
    );
    if let Err(problem) = merged {
        let _ = git(runner, &base_wt, &["merge", "--abort"]);
        return Ok(Advance::Failed(problem));
    }
    let head_after = git(runner, &base_wt, &["rev-parse", "--verify", "HEAD"])?
        .trim()
        .to_owned();
    if head_after != to {
        return Err(format!(
            "el worktree de «{branch}» no quedó en el commit verificado ({head_after:.7} vs {to:.7})"
        ));
    }
    Ok(Advance::Done)
}

/// Integrates `verified_sha` into `rec.contract.target_branch` using strict CAS verification.
/// If `target_branch` moved concurrently or its checked-out worktree became dirty/unsafe,
/// preserves `verified_sha` on a unique branch `aether/cloud-delivered-<shortid>` instead.
pub(super) fn integrate_verified_commit(
    db: &Store,
    repo: &Checkout<'_>,
    rec: &DeliveryRecord,
    verified_sha: &str,
) -> Result<IntegrationOutcome, String> {
    // 1. Re-verify durable green build receipt for the exact `verified_sha`.
    verify_green_receipts(db, rec, verified_sha)?;

    // 2. Verify full Git ancestry: target_base + every absorbed branch tip must be an ancestor.
    verify_candidate_ancestry(
        repo.runner,
        repo.root,
        &rec.contract.target_base_sha,
        &rec.contract.included_branches,
        verified_sha,
    )?;

    let target_branch = &rec.contract.target_branch;
    let target_ref = format!("refs/heads/{target_branch}");
    let expected_base = &rec.contract.target_base_sha;

    // 3. CAS check on `refs/heads/<target_branch>`.
    let current_target = branch_tip(repo.runner, repo.root, target_branch)?
        .ok_or_else(|| format!("la rama destino «{target_branch}» ya no existe"))?;

    if current_target != *expected_base {
        let preserved = preserve_on_branch(repo, rec, verified_sha)?;
        return Ok(IntegrationOutcome {
            integrated_ref: None,
            preserved_branch: Some(preserved),
            notes: vec![format!(
                "La rama «{target_branch}» avanzó durante la validación en la nube ({:.7} -> {:.7}); no se sobrescribió.",
                expected_base, current_target
            )],
        });
    }

    // No-op fast path when validating target_branch directly with zero repair commits.
    if verified_sha == expected_base {
        unpin_delivery_refs(repo.runner, repo.root, &rec.delivery_id);
        return Ok(IntegrationOutcome {
            integrated_ref: Some(target_ref),
            preserved_branch: None,
            notes: vec![format!(
                "La rama «{target_branch}» ya apunta al commit verificado {:.7}.",
                verified_sha
            )],
        });
    }

    // 4. Move the branch, and the worktree that has it checked out.
    let problem = match advance_branch(repo.runner, repo.root, target_branch, expected_base, verified_sha)? {
        Advance::Done => {
            return Ok(IntegrationOutcome {
                integrated_ref: Some(target_ref),
                preserved_branch: None,
                notes: Vec::new(),
            })
        }
        Advance::Moved => format!("La rama «{target_branch}» cambió en paralelo; no se sobrescribió."),
        Advance::Held(reason) => {
            format!("No se pudo avanzar el worktree de «{target_branch}» de forma segura: {reason}")
        }
        Advance::Failed(problem) => format!("No se pudo mover «{target_branch}» al commit verificado: {problem}"),
    };
    Ok(IntegrationOutcome {
        integrated_ref: None,
        preserved_branch: Some(preserve_on_branch(repo, rec, verified_sha)?),
        notes: vec![problem],
    })
}

fn verify_green_receipts(db: &Store, rec: &DeliveryRecord, verified_sha: &str) -> Result<(), String> {
    let check_run = |id: &str| -> Result<(), String> {
        let r = db.lookup(&rec.project_id, id)?;
        if r.phase != Phase::Ended || r.outcome != Some(Outcome::Passed) {
            return Err(format!("el trabajo de verificación {:.8} no terminó en verde", r.id()));
        }
        if r.plan.run.source_sha != verified_sha {
            return Err(format!(
                "el trabajo {:.8} validó otro commit ({:.7} != {:.7})",
                r.id(),
                r.plan.run.source_sha,
                verified_sha
            ));
        }
        Ok(())
    };

    if let Some(id) = &rec.state.verified_deliver_run_id {
        return check_run(id);
    }
    let full_id = rec
        .state
        .verified_full_run_id
        .as_deref()
        .ok_or("falta el recibo verde de pruebas antes de integrar")?;
    check_run(full_id)?;
    for platform in &rec.contract.platforms {
        match platform {
            super::DeliveryPlatform::Linux => {
                let id = rec
                    .state
                    .verified_linux_run_id
                    .as_deref()
                    .ok_or("falta el recibo verde de compilación Linux antes de integrar")?;
                check_run(id)?;
            }
            super::DeliveryPlatform::Windows => {
                let id = rec
                    .state
                    .verified_windows_run_id
                    .as_deref()
                    .ok_or("falta el recibo verde de compilación Windows antes de integrar")?;
                check_run(id)?;
            }
        }
    }
    Ok(())
}

fn ensure_target_worktree_safe(
    runner: &dyn crate::aether::workspace::Runner,
    base_wt: &Path,
    target_branch: &str,
    expected_base: &str,
    verified_sha: &str,
) -> Result<(), String> {
    check_target_worktree_ready(base_wt, target_branch)?;
    // Verify symbolic HEAD still points at refs/heads/<target_branch> and expected_base.
    let sym = git(runner, base_wt, &["symbolic-ref", "--quiet", "HEAD"])?.trim().to_owned();
    if sym != format!("refs/heads/{target_branch}") {
        return Err(format!("HEAD en {} dejó de apuntar a {target_branch}", base_wt.display()));
    }
    let head = git(runner, base_wt, &["rev-parse", "--verify", "HEAD"])?.trim().to_owned();
    if head != expected_base {
        return Err(format!("HEAD cambió ({:.7} -> {:.7})", expected_base, head));
    }
    // Check ls-files -v -z for hidden skip-worktree / assume-unchanged flags.
    let tracked = git_long(runner, base_wt, &["ls-files", "-v", "-z"])?;
    if tracked.split_terminator('\0').any(|entry| !entry.starts_with("H ")) {
        return Err("hay entradas marcadas con skip-worktree o assume-unchanged".into());
    }
    // Refuse if candidate adds any file that already exists untracked/ignored in target worktree.
    integrate::nothing_overwritten_ref(base_wt, target_branch, verified_sha)?;
    Ok(())
}

/// Atomically creates a unique preservation branch `aether/cloud-delivered-<shortid>` for `verified_sha`.
fn preserve_on_branch(
    repo: &Checkout<'_>,
    rec: &DeliveryRecord,
    verified_sha: &str,
) -> Result<String, String> {
    const ZERO_OID: &str = "0000000000000000000000000000000000000000";
    let short = &rec.delivery_id[..rec.delivery_id.len().min(8)];
    for suffix in 0u32..50 {
        let name = if suffix == 0 {
            format!("aether/cloud-delivered-{short}")
        } else {
            format!("aether/cloud-delivered-{short}-{suffix}")
        };
        let full = format!("refs/heads/{name}");
        if git(repo.runner, repo.root, &["update-ref", &full, verified_sha, ZERO_OID]).is_ok() {
            unpin_delivery_refs(repo.runner, repo.root, &rec.delivery_id);
            return Ok(name);
        }
    }
    Err("no se pudo crear una rama segura para preservar el commit verificado".into())
}

/// Safely removes absorbed worktrees & deletes absorbed branches after target integration succeeded.
/// Re-checks every safety invariant: tip unchanged, ancestor of target, not main/in-use/dirty/locked,
/// zero precious ignored files, and zero nested Git repositories.
pub(super) fn cleanup_absorbed_worktrees(
    repo: &Checkout<'_>,
    rec: &DeliveryRecord,
) -> Result<CleanupOutcome, String> {
    let mut outcome = CleanupOutcome::default();
    let cfg = config::load(repo.root).unwrap_or_default();
    let base_info = base::Base {
        branch: rec.contract.target_branch.clone(),
        source: base::BaseSource::Flag,
    };
    let current_dir = env::current_dir().ok().and_then(|d| d.canonicalize().ok());
    let target_tip = branch_tip(repo.runner, repo.root, &rec.contract.target_branch)?
        .ok_or_else(|| format!("la rama destino «{}» no existe", rec.contract.target_branch))?;

    for src in &rec.contract.included_branches {
        if src.branch == rec.contract.target_branch {
            continue;
        }
        // Re-check branch tip unchanged since confirmation!
        let Some(current_tip) = branch_tip(repo.runner, repo.root, &src.branch)? else {
            continue;
        };
        if current_tip != src.tip_sha {
            outcome.kept.push(format!(
                "{} (recibió commits nuevos desde la confirmación)",
                src.branch
            ));
            continue;
        }
        // Re-verify merged into target_branch!
        if !is_ancestor(repo.runner, repo.root, &src.tip_sha, &target_tip)? {
            outcome.kept.push(format!(
                "{} (no consta como ancestro de {})",
                src.branch, rec.contract.target_branch
            ));
            continue;
        }

        let entry = match status::of_branch(repo.root, &base_info, &src.branch) {
            Ok(found) => found,
            Err(why) => {
                outcome
                    .kept
                    .push(format!("{} (no se pudo comprobar el estado del worktree: {why})", src.branch));
                continue;
            }
        };
        if let Some(entry) = entry {
            if let Some(wt_path) = &entry.worktree {
                if entry.main_worktree {
                    outcome
                        .kept
                        .push(format!("{} (está en el worktree principal)", src.branch));
                    continue;
                }
                if entry.prunable {
                    outcome
                        .kept
                        .push(format!("{} (directorio de worktree ausente)", src.branch));
                    continue;
                }
                if entry.locked.is_some() {
                    outcome
                        .kept
                        .push(format!("{} (worktree bloqueado)", src.branch));
                    continue;
                }
                if let Some(op) = entry.operation {
                    outcome
                        .kept
                        .push(format!("{} ({} en curso)", src.branch, op.token()));
                    continue;
                }
                if entry.dirty() || entry.uncommitted.is_none() {
                    outcome
                        .kept
                        .push(format!("{} (tiene cambios sin commitear)", src.branch));
                    continue;
                }
                if current_dir.as_ref().is_some_and(|cwd| {
                    wt_path
                        .canonicalize()
                        .is_ok_and(|wt| cwd.starts_with(&wt))
                }) {
                    outcome
                        .kept
                        .push(format!("{} (worktree en uso por el proceso actual)", src.branch));
                    continue;
                }
                match ignored::scan(wt_path, &cfg.regenerable) {
                    Ok(found) if !found.blocks(false) => {}
                    Ok(found) => {
                        outcome.kept.push(format!(
                            "{} (contiene archivos ignorados o repositorios anidados: {})",
                            src.branch,
                            found.describe(3)
                        ));
                        continue;
                    }
                    Err(err) => {
                        outcome.kept.push(format!(
                            "{} (no se pudieron revisar archivos ignorados: {err})",
                            src.branch
                        ));
                        continue;
                    }
                }
                // Never use `--force` on a user worktree!
                let wt_str = wt_path.to_string_lossy().into_owned();
                if let Err(err) = git(repo.runner, repo.root, &["worktree", "remove", &wt_str]) {
                    outcome
                        .kept
                        .push(format!("{} (no se pudo quitar el worktree: {err})", src.branch));
                    continue;
                }
            }
        }

        // Delete merged branch strictly with `-d` (never `-D`).
        if let Err(err) = git(repo.runner, repo.root, &["branch", "-d", &src.branch]) {
            outcome
                .kept
                .push(format!("{} (worktree retirado, rama conservada: {err})", src.branch));
            continue;
        }
        outcome.cleaned.push(src.branch.clone());
    }

    unpin_delivery_refs(repo.runner, repo.root, &rec.delivery_id);
    Ok(outcome)
}
