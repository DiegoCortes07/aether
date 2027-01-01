//! Terminal results are snapshots relative to the approved base, not deltas
//! relative to the last delivery. Keep each offer, quarantine and patch separate;
//! only the final immutable receipt counts as delivery, even for an empty offer.
use super::*;
use crate::aether::compute::{machines::Machine, store::private_dir};
use serde_json::Value;
use std::fs;

const UNSAFE: &str = private::UNSAFE;

#[derive(Serialize, Deserialize)]
pub(super) struct Receipt {
    generation: u64,
    pub(super) mark: Option<Mark>,
}

impl Receipt {
    pub(super) fn report(self, repo: &Checkout<'_>, r: &Record) -> Result<Report, String> {
        let what = format!("Visita {} a la terminal de {}", self.generation, r.agent_name());
        let Some(mark) = self.mark else {
            return Ok(Report::new(true, format!("{what}: no cambió ningún archivo.")));
        };
        let plan = mark.plan(repo, r);
        if worktree::registered(repo.runner, &plan).is_err() {
            return Ok(Report::new(true, format!("{what}: se entregó en {}, pero ya no encuentro su carpeta registrada.", plan.branch)));
        }
        let text = format!("{what}: resultado en la rama {}, sin unir a nada. Para verlo: /diff {}", plan.branch, plan.slug);
        let landed = Landed { plan, profile: r.agent().unwrap_or_default(), task: continuity::summary(r)? };
        Ok(Report { landed: Some(landed), ..Report::new(true, text) })
    }
}

pub(super) fn lock(db: &Store, r: &Record) -> Result<private::PrivateLock, String> {
    db.writable()?;
    if !private::safe_dir(&db.dir) { return Err(UNSAFE.into()); }
    private::lock(&db.dir.join(format!(".deliver-{}.lock", r.id())))
}

fn root(db: &Store, r: &Record) -> PathBuf {
    db.dir.join(format!("visits-{}", r.id()))
}

pub(super) fn latest(db: &Store, r: &Record) -> Result<Option<Receipt>, String> {
    let path = root(db, r);
    if !path.try_exists().map_err(|_| UNSAFE)? { return Ok(None); }
    if !private::safe_dir(&path) { return Err(UNSAFE.into()); }
    let mut highest = 0;
    for entry in fs::read_dir(&path).map_err(|_| UNSAFE)? {
        let name = entry.map_err(|_| UNSAFE)?.file_name();
        if let Some(n) = name.to_str().and_then(|s| s.strip_suffix(".json")).and_then(|s| s.parse::<u64>().ok()) {
            highest = highest.max(n);
        }
    }
    if highest == 0 { return Ok(None); }
    let bytes = private::read(&path.join(format!("{highest}.json")), 64 * 1024)?;
    let receipt: Receipt = serde_json::from_slice(&bytes).map_err(|_| UNSAFE)?;
    if receipt.generation != highest || highest > 10_000 { return Err(UNSAFE.into()); }
    Ok(Some(receipt))
}

pub(in crate::aether::compute) fn visited(db: &Store, r: &Record) -> u64 {
    latest(db, r).ok().flatten().map_or(0, |last| last.generation)
}

/// Called only after confirmation of a closed visit on an approved chat job.
pub(in crate::aether::compute) fn visit(
    db: &Store, repo: &Checkout<'_>, r: &Record, branch: Option<&str>, generation: u64, io: &Io<'_>,
) -> Result<Report, String> {
    if !(1..=10_000).contains(&generation) || r.stop_requested || r.outcome != Some(Outcome::Passed) {
        return Err("no hay una visita terminada que entregar".into());
    }
    continuity::result_target(r)?;
    let _lock = lock(db, r)?;
    let previous = match latest(db, r)? {
        Some(last) if last.generation >= generation => return last.report(repo, r),
        Some(last) => last.mark,
        None => results::folder(db, r).and_then(|(dir, _)| delivered(&dir)),
    };
    let root = root(db, r);
    // Each result, quarantine and export already includes the full run id.
    // Keep the outer prefix short for Git for Windows' path limit while isolating concurrent runs.
    let scratch = db.dir.join(format!("v{generation}-{}", &r.id()[..4]));
    for dir in [&root, &scratch] {
        private_dir(dir)?;
        if !private::safe_dir(dir) { return Err(UNSAFE.into()); }
    }
    // Authorization, project identity and host pins still come from runs.db.
    let mut scoped = Store::open(db.dir.parent().ok_or(UNSAFE)?)?;
    scoped.dir = scratch;
    let request = |_: &Path, machine: &Machine, body: &Value| {
        let mut body = body.clone();
        if matches!(body["op"].as_str(), Some("agent_result" | "agent_recv")) {
            body["visit"] = json!(generation);
        }
        (io.request)(&db.dir, machine, &body)
    };
    (io.say)("trayendo el resultado de la terminal");
    let brought = results::bring(&scoped, repo, r, io.now, &request)?;
    let task = continuity::summary(r)?;
    let base = &r.plan.run.source_sha;
    let mut staging = None;
    let (tip, tree) = if let Some(b) = brought {
        let plan = fresh(repo, r, branch, &format!("visita-{generation}"))?;
        let path = plan.path.to_str().ok_or(UNSAFE)?;
        git(repo.runner, &plan.repo, &["worktree", "add", "--detach", path, base])?;
        let tip = commit(repo.runner, &plan, r, &task, &b.patch)?;
        let tree = quarantine::reviewed_tree(&scoped, repo, &b.bundle, &b.pack, &tip)?;
        staging = Some(plan);
        (tip, tree)
    } else {
        let (dir, bundle) = results::retained_offer(&scoped, r).ok_or(UNSAFE)?;
        let tree = quarantine::reviewed_tree(&scoped, repo, &bundle, &dir.join("result.pack"), base)?;
        (base.clone(), tree)
    };
    let mark = if let Some(mark) = previous.as_ref().and_then(|old| advance(repo, r, old, &tree, generation).ok()) {
        if let Some(plan) = staging {
            // Never force removal, even of our own temporary checkout.
            if clean_at(repo.runner, &plan.path, &tip).is_ok() {
                let _ = git(repo.runner, &plan.repo, &["worktree", "remove", &plan.path.to_string_lossy()]);
            }
        }
        Some(mark)
    } else if let Some(plan) = staging {
        clean_at(repo.runner, &plan.path, &tip)?;
        git(repo.runner, &plan.path, &["switch", "-c", &plan.branch, &tip])?;
        Some(Mark::new(&plan, tip))
    } else if previous.is_some() {
        let plan = fresh(repo, r, branch, &format!("visita-{generation}"))?;
        worktree::create(repo.runner, &plan)?;
        Some(Mark::new(&plan, tip))
    } else { None };
    let receipt = Receipt { generation, mark };
    let bytes = serde_json::to_vec(&receipt).map_err(|_| UNSAFE)?;
    private::publish(&root.join(format!("{generation}.json")), |f| f.write_all(&bytes).map_err(|_| UNSAFE.into()))?;
    receipt.report(repo, r)
}

pub(super) fn fresh(repo: &Checkout<'_>, r: &Record, branch: Option<&str>, what: &str) -> Result<worktree::Plan, String> {
    let short = &r.id()[..6];
    let slug = format!("nube-{short}-{what}-{}", &uuid::Uuid::new_v4().simple().to_string()[..6]);
    let mut plan = worktree::plan(repo.runner, repo.root, &slug, short)?;
    plan.commit_base.clone_from(&r.plan.run.source_sha);
    if let Some(branch) = branch { plan.source_branch = Some(branch.into()); }
    Ok(plan)
}

pub(super) fn clean_at(runner: &dyn Runner, path: &Path, tip: &str) -> Result<(), String> {
    let status = git(runner, path, &["status", "--porcelain", "--untracked-files=all", "--ignored", "--ignore-submodules=none"])?;
    if !status.is_empty() || git(runner, path, &["rev-parse", "--verify", "HEAD"])?.trim() != tip {
        return Err("la carpeta de entrega cambió".into());
    }
    Ok(())
}

/// Re-parent only the reviewed tree. A fast-forward cannot combine it with
/// unrelated work. Never use checkout/reset on the existing delivery.
fn advance(repo: &Checkout<'_>, r: &Record, old: &Mark, tree: &str, generation: u64) -> Result<Mark, String> {
    let parent = old.tip.as_deref().filter(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())).ok_or(UNSAFE)?;
    let plan = old.plan(repo, r);
    let runner = repo.runner;
    let prior = git(runner, repo.root, &["--no-replace-objects", "rev-parse", "--verify", &format!("{parent}^{{tree}}")])?;
    let identity = ["-c", "user.name=AETHER", "-c", "user.email=aether@localhost"];
    let tip = if prior.trim() == tree {
        parent.to_owned()
    } else {
        let message = format!("Visita {generation} a la terminal\n\nAether-Run: {}", r.id());
        let args = ["--no-replace-objects", "commit-tree", tree, "-p", parent, "-m", &message];
        git(runner, repo.root, &args).or_else(|_| git(runner, repo.root, &[&identity[..], &args].concat()))?.trim().to_owned()
    };
    if tip.len() != 40 || !tip.bytes().all(|b| b.is_ascii_hexdigit()) { return Err(UNSAFE.into()); }
    worktree::registered(runner, &plan)?;
    // status alone hides skip-worktree and assume-unchanged entries.
    let tracked = delivery::git_long(runner, &plan.path, &["ls-files", "-v", "-z"])?;
    if tracked.split_terminator('\0').any(|entry| !entry.starts_with("H ")) { return Err(UNSAFE.into()); }
    clean_at(runner, &plan.path, parent)?;
    if git(runner, &plan.path, &["symbolic-ref", "HEAD"])?.trim() != format!("refs/heads/{}", plan.branch) {
        return Err(UNSAFE.into());
    }
    if tip != parent {
        let args = ["--no-replace-objects", "merge", "--ff-only", "--no-autostash", "--no-overwrite-ignore", "--no-edit", &tip];
        git(runner, &plan.path, &[&identity[..], &args].concat())?;
        clean_at(runner, &plan.path, &tip)?;
    }
    Ok(Mark::new(&plan, tip))
}
