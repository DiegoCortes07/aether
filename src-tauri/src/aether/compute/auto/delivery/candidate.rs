//! Isolated multi-branch candidate creation, conflict-staging commits, and verified repair
//! commit materialization. Never touches the user's checked-out branch or worktrees.

use super::{
    store::DeliveryRecord, DeliveryRequest, SkippedBranch, SourceBranch,
};
use crate::aether::{
    compute::{
        quarantine,
        results::Brought,
        source::Checkout,
        store::{Record, Store},
    },
    workspace::Runner,
};
use crate::assistant::clean;
use aether_worktrees::{base, config, status};
use std::{
    fs,
    path::{Path, PathBuf},
};

const IDENTITY: [&str; 4] = ["-c", "user.name=AETHER", "-c", "user.email=aether@localhost"];

pub(super) struct ResolvedSources {
    pub target_branch: String,
    pub target_base_sha: String,
    pub target_worktree: Option<PathBuf>,
    pub included_branches: Vec<SourceBranch>,
    pub skipped_branches: Vec<SkippedBranch>,
}

pub(super) enum MergeOutcome {
    Ready {
        candidate_sha: String,
    },
    NeedsConflictRepair {
        parent_sha: String,
        branch: String,
        tip_sha: String,
        conflict_commit_sha: String,
        conflicted_files: Vec<String>,
        merged_before: usize,
    },
    ConflictUnresolvable {
        branch: String,
        files: Vec<String>,
    },
}

/// Private Git ref pinning the active delivery candidate against GC.
pub(super) fn delivery_ref(delivery_id: &str) -> String {
    format!("refs/aether-delivery/{delivery_id}/head")
}

/// Private Git ref pinning a temporary 2-parent conflict-staging commit while the agent resolves it.
pub(super) fn conflict_ref(delivery_id: &str) -> String {
    format!("refs/aether-delivery/{delivery_id}/conflict")
}

pub(super) fn pin_ref(runner: &dyn Runner, root: &Path, refname: &str, sha: &str) -> Result<(), String> {
    git(runner, root, &["update-ref", refname, sha])?;
    Ok(())
}

pub(super) fn unpin_delivery_refs(runner: &dyn Runner, root: &Path, delivery_id: &str) {
    let _ = git(runner, root, &["update-ref", "-d", &delivery_ref(delivery_id)]);
    let _ = git(runner, root, &["update-ref", "-d", &conflict_ref(delivery_id)]);
}

/// Resolves target branch, base SHA, and 1..N source branches (explicit or auto-discovered)
/// strictly read-only, without mutating any branch or worktree.
pub(super) fn resolve_sources(
    repo: &Checkout<'_>,
    req: &DeliveryRequest,
) -> Result<ResolvedSources, String> {
    let cfg = config::load(repo.root).unwrap_or_default();
    let base_info = base::resolve(repo.root, req.target.as_deref(), cfg.base.as_deref())?;
    let target_branch = base_info.branch.clone();
    let target_base_sha = branch_tip(repo.runner, repo.root, &target_branch)?
        .ok_or_else(|| format!("la rama destino «{target_branch}» no existe localmente"))?;

    let facts = status::collect(repo.root, &base_info)?;
    let target_entry = facts.iter().find(|e| e.state == status::State::Base);
    let target_worktree = target_entry
        .and_then(|e| e.worktree.as_ref().filter(|_| !e.prunable).cloned());

    // Fail fast if local integration is requested and the target worktree is already blocked.
    if req.integrate_target {
        if let Some(base_wt) = &target_worktree {
            check_target_worktree_ready(base_wt, &target_branch)?;
        }
    }

    let mut included = Vec::new();
    let mut skipped = Vec::new();

    if let Some(explicit) = &req.branches {
        if explicit.is_empty() {
            return Err("indica al menos una rama en «branches» u omítelo para detectar worktrees listos".into());
        }
        let mut seen = Vec::new();
        for raw in explicit {
            let name = raw.trim().strip_prefix("refs/heads/").unwrap_or(raw.trim());
            if name.is_empty() {
                return Err("«branches» contiene un nombre de rama vacío".into());
            }
            if seen.iter().any(|s| s == name) {
                return Err(format!("la rama «{name}» aparece repetida en «branches»"));
            }
            seen.push(name.to_owned());
        }

        // Single-branch direct validation of `target_branch` itself (no merge required).
        if seen.len() == 1 && seen[0] == target_branch {
            if let Some(entry) = target_entry {
                if let Some(reason) = entry_blocker(entry) {
                    return Err(format!("la rama «{target_branch}» no está lista: {reason}"));
                }
            }
            included.push(SourceBranch {
                branch: target_branch.clone(),
                tip_sha: target_base_sha.clone(),
                worktree: target_worktree.clone(),
                ahead: 0,
                behind: 0,
            });
            return Ok(ResolvedSources {
                target_branch,
                target_base_sha,
                target_worktree,
                included_branches: included,
                skipped_branches: skipped,
            });
        }

        for name in seen {
            if name == target_branch {
                return Err(format!(
                    "no incluyas la rama destino «{target_branch}» junto a otras ramas en «branches»"
                ));
            }
            let Some(entry) = facts.iter().find(|e| e.branch.as_deref() == Some(name.as_str())) else {
                return Err(format!("la rama local «{name}» no existe en este repositorio"));
            };
            if let Some(reason) = entry_blocker(entry) {
                return Err(format!("la rama «{name}» no está lista para entregar: {reason}"));
            }
            let tip_sha = entry
                .head
                .clone()
                .ok_or_else(|| format!("la rama «{name}» no tiene ningún commit"))?;
            if entry.ahead == 0 {
                skipped.push(SkippedBranch {
                    branch: name,
                    reason: format!("ya está integrada en {target_branch}"),
                });
                continue;
            }
            included.push(SourceBranch {
                branch: name,
                tip_sha,
                worktree: entry.worktree.clone(),
                ahead: entry.ahead,
                behind: entry.behind,
            });
        }
        if included.is_empty() {
            return Err(format!(
                "las ramas indicadas ya están integradas en «{target_branch}»; no hay cambios nuevos que validar"
            ));
        }
    } else {
        // Auto-discover ready linked worktrees ahead of target, oldest tip first.
        let mut candidates: Vec<(Option<i64>, SourceBranch)> = Vec::new();
        for entry in &facts {
            if entry.state == status::State::Base {
                continue;
            }
            let Some(branch) = entry.branch.clone() else {
                continue;
            };
            if entry.worktree.is_none() || entry.main_worktree || entry.ahead == 0 {
                continue;
            }
            if let Some(reason) = entry_blocker(entry) {
                skipped.push(SkippedBranch { branch, reason });
                continue;
            }
            if let Some(tip_sha) = entry.head.clone() {
                candidates.push((
                    entry.committed_unix,
                    SourceBranch {
                        branch,
                        tip_sha,
                        worktree: entry.worktree.clone(),
                        ahead: entry.ahead,
                        behind: entry.behind,
                    },
                ));
            }
        }
        // Fallback: if no linked worktree is ahead, check if the main checkout is on a non-target branch.
        if candidates.is_empty() {
            for entry in &facts {
                if !entry.main_worktree || entry.state == status::State::Base || entry.ahead == 0 {
                    continue;
                }
                let Some(branch) = entry.branch.clone() else {
                    continue;
                };
                if let Some(reason) = entry_blocker(entry) {
                    skipped.push(SkippedBranch { branch, reason });
                } else if let Some(tip_sha) = entry.head.clone() {
                    candidates.push((
                        entry.committed_unix,
                        SourceBranch {
                            branch,
                            tip_sha,
                            worktree: entry.worktree.clone(),
                            ahead: entry.ahead,
                            behind: entry.behind,
                        },
                    ));
                }
            }
        }
        candidates.sort_by(|a, b| (a.0, &a.1.branch).cmp(&(b.0, &b.1.branch)));
        included = candidates.into_iter().map(|(_, s)| s).collect();

        if included.is_empty() {
            let skipped_note = if skipped.is_empty() {
                String::new()
            } else {
                let list = skipped
                    .iter()
                    .map(|s| format!("{} ({})", s.branch, s.reason))
                    .collect::<Vec<_>>()
                    .join("; ");
                format!(" Ramas omitidas: {list}.")
            };
            return Err(format!(
                "no encontré ramas o worktrees limpios con commits por delante de «{target_branch}».{skipped_note}"
            ));
        }
    }

    Ok(ResolvedSources {
        target_branch,
        target_base_sha,
        target_worktree,
        included_branches: included,
        skipped_branches: skipped,
    })
}

fn entry_blocker(entry: &status::Entry) -> Option<String> {
    if entry.worktree.is_none() {
        return None;
    }
    if entry.prunable {
        return Some("el directorio del worktree no existe".into());
    }
    if entry.locked.is_some() {
        return Some("el worktree está bloqueado".into());
    }
    if let Some(op) = entry.operation {
        return Some(format!("{} en curso", op.token()));
    }
    match entry.uncommitted {
        Some(0) => None,
        Some(_) if !entry.hidden.is_empty() => {
            Some("cambios ocultos por skip-worktree/assume-unchanged".into())
        }
        Some(_) => Some("tiene cambios sin commitear".into()),
        None => Some("no se pudo leer el estado del worktree".into()),
    }
}

pub(super) fn check_target_worktree_ready(base_wt: &Path, target_branch: &str) -> Result<(), String> {
    if let Some(op) = status::operation_in(base_wt) {
        return Err(format!(
            "el worktree de «{target_branch}» tiene un {} en curso; termínalo o abórtalo antes",
            op.token()
        ));
    }
    let changes = status::local_changes(base_wt, false)?;
    if changes.visible > 0 {
        return Err(format!(
            "el worktree de «{target_branch}» tiene {} cambio(s) sin commitear; guárdalos o haz commit antes",
            changes.visible
        ));
    }
    if !changes.hidden.is_empty() {
        return Err(format!(
            "el worktree de «{target_branch}» tiene cambios ocultos (skip-worktree/assume-unchanged)"
        ));
    }
    Ok(())
}

/// Re-verifies that target base and every pinned source branch tip are unchanged before starting.
pub(super) fn recheck_pinned_tips(
    runner: &dyn Runner,
    root: &Path,
    target_branch: &str,
    target_base_sha: &str,
    sources: &[SourceBranch],
) -> Result<(), String> {
    let current_target = branch_tip(runner, root, target_branch)?
        .ok_or_else(|| format!("la rama destino «{target_branch}» desapareció desde la confirmación"))?;
    if current_target != target_base_sha {
        return Err(format!(
            "la rama destino «{target_branch}» cambió desde la confirmación ({:.7} -> {:.7}); pide la entrega otra vez",
            target_base_sha, current_target
        ));
    }
    for src in sources {
        let current = branch_tip(runner, root, &src.branch)?
            .ok_or_else(|| format!("la rama «{}» desapareció desde la confirmación", src.branch))?;
        if current != src.tip_sha {
            return Err(format!(
                "la rama «{}» cambió desde la confirmación ({:.7} -> {:.7}); pide la entrega otra vez",
                src.branch, src.tip_sha, current
            ));
        }
    }
    Ok(())
}

/// Continues building the isolated detached candidate from `rec.state.merged_branches`.
pub(super) fn merge_next_or_all(
    repo: &Checkout<'_>,
    rec: &DeliveryRecord,
) -> Result<MergeOutcome, String> {
    let sources = &rec.contract.included_branches;
    let mut current_sha = rec
        .state
        .candidate_sha
        .clone()
        .unwrap_or_else(|| rec.contract.target_base_sha.clone());
    let mut merged = rec.state.merged_branches;

    // Single-branch pass-through when delivering `target_branch` itself directly.
    if sources.len() == 1 && sources[0].branch == rec.contract.target_branch {
        pin_ref(repo.runner, repo.root, &delivery_ref(&rec.delivery_id), &current_sha)?;
        return Ok(MergeOutcome::Ready {
            candidate_sha: current_sha,
        });
    }

    if merged >= sources.len() {
        verify_candidate_ancestry(
            repo.runner,
            repo.root,
            &rec.contract.target_base_sha,
            sources,
            &current_sha,
        )?;
        pin_ref(repo.runner, repo.root, &delivery_ref(&rec.delivery_id), &current_sha)?;
        return Ok(MergeOutcome::Ready {
            candidate_sha: current_sha,
        });
    }

    let temp = TempWorktree::create(repo.runner, repo.root, &rec.delivery_id, &current_sha)?;
    for src in &sources[merged..] {
        // Ensure source branch did not move concurrently while we prepare.
        let tip = branch_tip(repo.runner, repo.root, &src.branch)?
            .ok_or_else(|| format!("la rama «{}» ya no existe", src.branch))?;
        if tip != src.tip_sha {
            return Err(format!(
                "la rama «{}» cambió durante la preparación ({:.7} -> {:.7})",
                src.branch, src.tip_sha, tip
            ));
        }

        let merge_res = git_with_identity(
            repo.runner,
            &temp.path,
            &["merge", "--no-ff", "--no-edit", "--no-verify", &src.tip_sha],
        );
        match merge_res {
            Ok(_) => {
                current_sha = git(repo.runner, &temp.path, &["rev-parse", "--verify", "HEAD"])?
                    .trim()
                    .to_owned();
                pin_ref(repo.runner, repo.root, &delivery_ref(&rec.delivery_id), &current_sha)?;
                merged += 1;
            }
            Err(problem) => {
                let files = conflicted_files(repo.runner, &temp.path)?;
                if files.is_empty() {
                    let _ = git(repo.runner, &temp.path, &["merge", "--abort"]);
                    return Err(format!(
                        "falló la fusión de «{}»: {problem}",
                        src.branch
                    ));
                }
                if rec.contract.max_repairs == 0 || rec.contract.agent_target.is_none() {
                    let _ = git(repo.runner, &temp.path, &["merge", "--abort"]);
                    return Ok(MergeOutcome::ConflictUnresolvable {
                        branch: src.branch.clone(),
                        files,
                    });
                }
                // Build temporary 2-parent conflict-staging commit so the VM repair agent has
                // both HEAD^1 (current candidate) and HEAD^2 (conflicting branch tip) plus markers.
                let conflict_commit = stage_conflict_commit(
                    repo.runner,
                    &temp.path,
                    &current_sha,
                    &src.branch,
                    &src.tip_sha,
                    &files,
                )?;
                let _ = git(repo.runner, &temp.path, &["merge", "--abort"]);
                pin_ref(repo.runner, repo.root, &conflict_ref(&rec.delivery_id), &conflict_commit)?;
                pin_ref(repo.runner, repo.root, &delivery_ref(&rec.delivery_id), &current_sha)?;
                return Ok(MergeOutcome::NeedsConflictRepair {
                    parent_sha: current_sha,
                    branch: src.branch.clone(),
                    tip_sha: src.tip_sha.clone(),
                    conflict_commit_sha: conflict_commit,
                    conflicted_files: files,
                    merged_before: merged,
                });
            }
        }
    }

    drop(temp);
    verify_candidate_ancestry(
        repo.runner,
        repo.root,
        &rec.contract.target_base_sha,
        sources,
        &current_sha,
    )?;
    pin_ref(repo.runner, repo.root, &delivery_ref(&rec.delivery_id), &current_sha)?;
    Ok(MergeOutcome::Ready {
        candidate_sha: current_sha,
    })
}

fn stage_conflict_commit(
    runner: &dyn Runner,
    wt: &Path,
    parent_sha: &str,
    branch: &str,
    tip_sha: &str,
    files: &[String],
) -> Result<String, String> {
    for file in files {
        let on_disk = wt.join(file);
        if fs::symlink_metadata(&on_disk).is_ok_and(|m| m.is_file()) {
            git(runner, wt, &["add", "--", file])?;
        } else {
            // Delete/modify conflict: stage surviving side or removal so write-tree succeeds;
            // the agent inspects HEAD^1 and HEAD^2 directly to resolve cleanly.
            if git(runner, wt, &["checkout", "--ours", "--", file]).is_ok() {
                let _ = git(runner, wt, &["add", "--", file]);
            } else if git(runner, wt, &["checkout", "--theirs", "--", file]).is_ok() {
                let _ = git(runner, wt, &["add", "--", file]);
            } else {
                git(runner, wt, &["rm", "-f", "--ignore-unmatch", "--", file])?;
            }
        }
    }
    let tree = git(runner, wt, &["write-tree"])?.trim().to_owned();
    let msg = format!("Aether conflict staging: {}", clean(branch, 72));
    let commit = git_with_identity(
        runner,
        wt,
        &[
            "commit-tree",
            &tree,
            "-p",
            parent_sha,
            "-p",
            tip_sha,
            "-m",
            &msg,
        ],
    )?
    .trim()
    .to_owned();
    if !is_sha(&commit) {
        return Err("no se pudo crear el commit temporal de conflicto".into());
    }
    Ok(commit)
}

/// Applies the agent's quarantined conflict resolution onto `conflict_commit_sha`, verifies the
/// exact reviewed tree and ZERO remaining conflict markers, then creates a clean 2-parent merge
/// commit `(parent_sha, tip_sha)` (discarding the temporary conflict-staging commit completely).
pub(super) fn finalize_conflict_resolution(
    db: &Store,
    repo: &Checkout<'_>,
    rec: &DeliveryRecord,
    agent_run: &Record,
    brought: &Brought,
    parent_sha: &str,
    branch: &str,
    tip_sha: &str,
    conflict_commit_sha: &str,
    conflict_files: &[String],
) -> Result<String, String> {
    let temp = TempWorktree::create(repo.runner, repo.root, &rec.delivery_id, conflict_commit_sha)?;
    git(
        repo.runner,
        &temp.path,
        &["apply", "--index", "--whitespace=nowarn", &brought.patch.to_string_lossy()],
    )?;
    let temp_msg = format!("Aether conflict verify {}", rec.delivery_id);
    git_with_identity(
        repo.runner,
        &temp.path,
        &["commit", "--quiet", "--no-verify", "--no-gpg-sign", "-m", &temp_msg],
    )?;
    let temp_tip = git(repo.runner, &temp.path, &["rev-parse", "--verify", "HEAD"])?
        .trim()
        .to_owned();
    let resolved_tree = quarantine::reviewed_tree(db, repo, &brought.bundle, &brought.pack, &temp_tip)?;

    // Check every previously conflicted file AND every changed file in the bundle for leftover markers.
    let changed_list = git(
        repo.runner,
        &temp.path,
        &["diff-tree", "--no-commit-id", "--name-only", "-r", conflict_commit_sha, &temp_tip],
    )?;
    let mut to_scan: Vec<String> = conflict_files.to_vec();
    for line in changed_list.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if !to_scan.iter().any(|existing| existing == line) {
            to_scan.push(line.to_owned());
        }
    }
    for path in &to_scan {
        let spec = format!("{resolved_tree}:{path}");
        // Only skip when the resolved tree intentionally deleted the path.
        let exists = repo
            .runner
            .run_readonly_git(&["cat-file".into(), "-e".into(), spec.clone()], repo.root)
            .map_err(|why| format!("no se pudo verificar la existencia de {path} tras resolver el conflicto: {why}"))?;
        if exists.0 != 0 {
            continue;
        }
        let (code, content) = repo
            .runner
            .run_readonly_git_long(&["cat-file".into(), "-p".into(), spec], repo.root)
            .map_err(|why| format!("no se pudo inspeccionar {path} en busca de marcadores de conflicto: {why}"))?;
        if code != 0 {
            return Err(format!(
                "no se pudo leer {path} en el árbol resuelto para verificar marcadores de conflicto"
            ));
        }
        if has_conflict_markers(&content) {
            return Err(format!(
                "la resolución del conflicto conserva marcadores Git sin resolver en {path}"
            ));
        }
    }

    let message = format!(
        "Merge branch '{}' into {} (resolved by {})\n\nAether-Delivery: {}\nAether-Run: {}\nAether-Agent: {} ({})",
        clean(branch, 72),
        clean(&rec.contract.target_branch, 72),
        agent_run.agent_name(),
        rec.delivery_id,
        agent_run.id(),
        agent_run.agent_name(),
        agent_run.plan.run.destination,
    );
    let clean_merge = git_with_identity(
        repo.runner,
        repo.root,
        &[
            "commit-tree",
            &resolved_tree,
            "-p",
            parent_sha,
            "-p",
            tip_sha,
            "-m",
            &message,
        ],
    )?
    .trim()
    .to_owned();
    drop(temp);

    if !is_sha(&clean_merge) {
        return Err("no se pudo crear el commit de fusión limpio tras resolver el conflicto".into());
    }
    pin_ref(repo.runner, repo.root, &delivery_ref(&rec.delivery_id), &clean_merge)?;
    let _ = git(repo.runner, repo.root, &["update-ref", "-d", &conflict_ref(&rec.delivery_id)]);
    Ok(clean_merge)
}

/// Applies a verified repair `Bundle` onto `base_sha` (`C_k`) in a detached worktree, verifies
/// `quarantine::reviewed_tree`, and returns clean child commit `C_{k+1}` pinned on the delivery ref.
pub(super) fn materialize_repair_commit(
    db: &Store,
    repo: &Checkout<'_>,
    rec: &DeliveryRecord,
    agent_run: &Record,
    brought: &Brought,
    base_sha: &str,
    round: u8,
) -> Result<String, String> {
    if brought.bundle.base != base_sha {
        return Err("el resultado del agente de reparación no parte del candidato esperado".into());
    }
    let temp = TempWorktree::create(repo.runner, repo.root, &rec.delivery_id, base_sha)?;
    git(
        repo.runner,
        &temp.path,
        &["apply", "--index", "--whitespace=nowarn", &brought.patch.to_string_lossy()],
    )?;
    let message = format!(
        "fix(cloud-repair): ronda {round} en {}\n\nAether-Delivery: {}\nAether-Run: {}\nAether-Agent: {} ({})",
        clean(&rec.contract.target_branch, 64),
        rec.delivery_id,
        agent_run.id(),
        agent_run.agent_name(),
        agent_run.plan.run.destination,
    );
    git_with_identity(
        repo.runner,
        &temp.path,
        &["commit", "--quiet", "--no-verify", "--no-gpg-sign", "-m", &message],
    )?;
    let new_sha = git(repo.runner, &temp.path, &["rev-parse", "--verify", "HEAD"])?
        .trim()
        .to_owned();
    quarantine::reviewed_tree(db, repo, &brought.bundle, &brought.pack, &new_sha)?;

    // Confirm linear child commit of `base_sha` (preserving all prior branch merge ancestry).
    let parents = git(repo.runner, repo.root, &["rev-list", "--parents", "-n", "1", &new_sha])?;
    let words: Vec<&str> = parents.split_whitespace().collect();
    if words.as_slice() != [new_sha.as_str(), base_sha] {
        return Err("el commit de reparación no conserva exactamente el candidato anterior como padre".into());
    }
    drop(temp);

    pin_ref(repo.runner, repo.root, &delivery_ref(&rec.delivery_id), &new_sha)?;
    Ok(new_sha)
}

pub(super) fn verify_candidate_ancestry(
    runner: &dyn Runner,
    root: &Path,
    target_base_sha: &str,
    sources: &[SourceBranch],
    candidate_sha: &str,
) -> Result<(), String> {
    if !is_ancestor(runner, root, target_base_sha, candidate_sha)? {
        return Err("el candidato verificado ya no desciende de la base destino aprobada".into());
    }
    for src in sources {
        if !is_ancestor(runner, root, &src.tip_sha, candidate_sha)? {
            return Err(format!(
                "el candidato verificado no contiene todos los commits de la rama «{}»",
                src.branch
            ));
        }
    }
    Ok(())
}

pub(in crate::aether) fn is_ancestor(
    runner: &dyn Runner,
    root: &Path,
    ancestor: &str,
    descendant: &str,
) -> Result<bool, String> {
    let args = [
        "merge-base".into(),
        "--is-ancestor".into(),
        ancestor.into(),
        descendant.into(),
    ];
    match runner.run_readonly_git(&args, root)? {
        (0, _) => Ok(true),
        (1, _) => Ok(false),
        (_, out) => Err(format!("no se pudo comprobar el historial Git: {}", clean(&out, 160))),
    }
}

pub(in crate::aether) fn branch_tip(runner: &dyn Runner, root: &Path, branch: &str) -> Result<Option<String>, String> {
    let args = [
        "rev-parse".into(),
        "--verify".into(),
        "--quiet".into(),
        format!("refs/heads/{branch}^{{commit}}"),
    ];
    match runner.run_readonly_git(&args, root)? {
        (0, out) => {
            let sha = out.trim().to_owned();
            if is_sha(&sha) {
                Ok(Some(sha))
            } else {
                Ok(None)
            }
        }
        _ => Ok(None),
    }
}

pub(in crate::aether) fn conflicted_files(runner: &dyn Runner, wt: &Path) -> Result<Vec<String>, String> {
    let out = git(runner, wt, &["diff", "--name-only", "--diff-filter=U"])?;
    Ok(out
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect())
}

pub(super) fn has_conflict_markers(content: &str) -> bool {
    content.lines().any(|line| {
        let trimmed = line.trim_end_matches('\r');
        trimmed.starts_with("<<<<<<<")
            || trimmed == "======="
            || trimmed.starts_with("=======") && trimmed.trim_start_matches('=').is_empty()
            || trimmed.starts_with(">>>>>>>")
            || trimmed.starts_with("|||||||")
    })
}

pub(super) fn is_sha(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(in crate::aether) fn git(runner: &dyn Runner, dir: &Path, args: &[&str]) -> Result<String, String> {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    answer(args, runner.run("git", &owned, dir)?)
}

/// The same when the answer may have a line for each file of the project.
pub(in crate::aether) fn git_long(runner: &dyn Runner, dir: &Path, args: &[&str]) -> Result<String, String> {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    answer(args, runner.run_long("git", &owned, dir)?)
}

fn answer(args: &[&str], ended: (i32, String)) -> Result<String, String> {
    match ended {
        (0, out) => Ok(out),
        (_, out) => {
            let sub = args
                .iter()
                .find(|a| !a.starts_with('-') && !a.contains('='))
                .copied()
                .unwrap_or("");
            Err(format!("git {sub} falló: {}", clean(&out, 180)))
        }
    }
}

pub(in crate::aether) fn git_with_identity(runner: &dyn Runner, dir: &Path, args: &[&str]) -> Result<String, String> {
    git(runner, dir, args).or_else(|first_err| {
        let mut fallback = Vec::with_capacity(IDENTITY.len() + args.len());
        fallback.extend_from_slice(&IDENTITY);
        fallback.extend_from_slice(args);
        git(runner, dir, &fallback).map_err(|_| first_err)
    })
}

/// RAII detached temporary worktree beside the repository (never inside the repo or AppData).
struct TempWorktree<'a> {
    runner: &'a dyn Runner,
    repo_root: &'a Path,
    path: PathBuf,
}

impl<'a> TempWorktree<'a> {
    fn create(
        runner: &'a dyn Runner,
        repo_root: &'a Path,
        delivery_id: &str,
        commit: &str,
    ) -> Result<Self, String> {
        let parent = repo_root
            .parent()
            .ok_or("el repositorio no puede estar en la raíz de un disco")?;
        let short = &delivery_id[..delivery_id.len().min(6)];
        let nonce = &uuid::Uuid::new_v4().simple().to_string()[..6];
        let path = parent.join(format!("aed-{short}-{nonce}"));
        let path_str = path.to_string_lossy().into_owned();
        git(runner, repo_root, &["worktree", "add", "--detach", &path_str, commit])?;
        Ok(Self {
            runner,
            repo_root,
            path,
        })
    }
}

impl Drop for TempWorktree<'_> {
    fn drop(&mut self) {
        let _ = git(self.runner, &self.path, &["merge", "--abort"]);
        let path_str = self.path.to_string_lossy().into_owned();
        if git(self.runner, self.repo_root, &["worktree", "remove", "--force", &path_str]).is_err() {
            let _ = fs::remove_dir_all(&self.path);
            let _ = git(self.runner, self.repo_root, &["worktree", "prune"]);
        }
    }
}
