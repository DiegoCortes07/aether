//! Freeze a local queue from Git, never from a model's claim that a mission passed.
use super::{state::oid, Delivery, Profile, Project};
use crate::aether::{
    deferred_integrate::{folder_key, targets::tips, Expected},
    workspace::Runner, worktree_tools::projects::is_agent_branch, Aether,
};
use crate::assistant::clean;
use aether_worktrees::git;
use std::{collections::BTreeSet, path::Path};

fn capture(runner: &dyn Runner, root: &Path, profile: &Profile, name: &str, sha: &str) -> Result<Delivery, String> {
    if !profile.source(name) || !oid(sha) { return Err("Choose a topic branch at a full GitHub commit ID.".into()); }
    let show = |options: &[&str]| {
        let mut args = vec!["show".into(), "--no-ext-diff".into(), "--no-textconv".into(), "--no-show-signature".into()];
        args.extend(options.iter().map(|s| s.to_string()));
        args.extend([sha.into(), "--".into()]);
        runner.run_readonly_git(&args, root)
    };
    let (code, text) = show(&["-s", "--format=%s"])?;
    if code != 0 { return Err(format!("Cannot read the commit of {name}.")); }
    let (code, _) = show(&["--check", "--format="])?;
    if code != 0 { return Err(format!("git show --check failed for {name} at {sha}.")); }
    let mut pending: Vec<_> = profile.platforms.iter().map(|p| format!("{}: test + build", p.id)).collect();
    pending.push("independent review".into());
    Ok(Delivery {
        branch: name.into(), sha: sha.into(), summary: clean(text.trim(), 180),
        checks: vec!["local branch tip".into(), "git show --check".into()], pending, published: false,
    })
}

impl Aether {
    /// Wait only for the explicitly frozen set. A restart may finish the local queue,
    /// never publish the resulting (previously unknown) commits or start a remote run.
    pub(in crate::aether) fn cloud_waiting_tick(&self) {
        let Some(db) = self.assistant.memory() else { return };
        let Ok(projects) = db.cloud_projects() else { return };
        for mut p in projects {
            if !p.enabled || p.pending.is_some() || p.waiting.is_empty() { continue; }
            if self.agent_repository(&p.root.to_string_lossy()).as_deref() != Ok(p.root.as_path()) { continue; }
            let result = self.cloud_rows(&p, &p.waiting).and_then(|rows| p.enqueue(rows));
            let ready = result.is_ok();
            let text = match result {
                Ok(()) => {
                    p.waiting.clear();
                    format!("{}: deliveries queued. Review the exact commits before publishing.", p.profile.repository)
                }
                Err(why) => clean(&why, 240),
            };
            if p.notice.as_ref() == Some(&text) && !ready { continue; }
            p.notice = Some(text.clone());
            if db.cloud_store(&mut p).is_ok() && ready { self.say_deferred(text); }
        }
    }

    /// Snapshot the set once. An agent that starts later needs its own explicit selection.
    pub(super) fn cloud_names(&self, p: &Project, requested: &[String]) -> Result<Vec<String>, String> {
        let refs = tips(&p.root)?;
        let names = if requested.is_empty() {
            let key = folder_key(&p.root);
            let mut names = BTreeSet::new();
            for m in self.missions.lock().unwrap().iter() {
                let plan = &m.request.plan;
                if !m.discarded && m.merged.is_none() && folder_key(&plan.repo) == key && p.profile.source(&plan.branch) {
                    names.insert(plan.branch.clone());
                }
            }
            for tree in git::worktrees(&p.root)? {
                if let Some(name) = tree.branch.filter(|b| is_agent_branch(b) && p.profile.source(b)) {
                    names.insert(name);
                }
            }
            names.into_iter().collect()
        } else { requested.to_vec() };
        if !(1..=10).contains(&names.len()) || names.iter().collect::<BTreeSet<_>>().len() != names.len()
            || names.iter().any(|b| !p.profile.source(b) || !refs.contains_key(b))
        {
            return Err("Choose 1–10 distinct existing local topic branches. No target or control branch.".into());
        }
        Ok(names)
    }

    pub(super) fn cloud_rows(&self, p: &Project, names: &[String]) -> Result<Vec<Delivery>, String> {
        let refs = tips(&p.root)?;
        let trees = git::worktrees(&p.root)?;
        let key = folder_key(&p.root);
        let missions = self.missions.lock().unwrap().clone();
        let mut expected = Vec::new();
        for name in names {
            let sha = refs.get(name).ok_or("A selected branch disappeared.")?;
            let m = missions.iter().rev().find(|m| m.request.plan.branch == *name && folder_key(&m.request.plan.repo) == key);
            if m.is_some_and(|m| m.failed.is_some() || m.discarded || m.merged.is_some() || m.request.plan.commit_base == *sha) {
                return Err(format!("{name} has no completed, unmerged agent delivery."));
            }
            let tree = trees.iter().find(|t| t.branch.as_ref() == Some(name));
            expected.push(Expected {
                branch: name.clone(), slug: name.clone(), tip: Some(sha.clone()),
                mission: m.map(|m| m.request.id.clone()).unwrap_or_default(),
                worktree: tree.map(|t| t.path.clone()).unwrap_or_default(),
            });
        }
        self.cloud_idle(&expected, &missions)?;
        let rows: Vec<_> = names.iter().map(|name| capture(self.runner.as_ref(), &p.root, &p.profile, name, &refs[name]))
            .collect::<Result<_, _>>()?;
        let after = tips(&p.root)?;
        if rows.iter().any(|d| after.get(&d.branch) != Some(&d.sha)) {
            return Err("A branch changed while recording its delivery. Refresh the selection.".into());
        }
        Ok(rows)
    }
}

#[cfg(test)]
#[path = "delivery_tests.rs"]
mod tests;
