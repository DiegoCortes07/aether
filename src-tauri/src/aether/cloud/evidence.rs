//! A workflow_dispatch runs on the *control* SHA. The matrix job names identify
//! the different, merged commit that was actually tested and built.
use super::{
    github::{number, string, Client, INCOMPLETE, WORKFLOW}, state::oid,
    Batch, PlatformResult, Profile, Remote, Stage,
};
use serde_json::{json, Value};
use std::{collections::HashSet, fs, path::Path};

fn bound(profile: &Profile, b: &Batch, run: &Value) -> Result<(), String> {
    let file = format!(".github/workflows/{WORKFLOW}");
    let path = string(run, "path")?;
    if Some(number(run, "id")?) != b.run || run["run_attempt"] != 1
        || run["event"] != "workflow_dispatch" || run["head_sha"] != b.control
        || run["head_branch"] != profile.control || run["display_title"] != b.title()
        || !string(&run["repository"], "full_name")?.eq_ignore_ascii_case(&profile.repository)
        || (path != file && path != format!("{file}@{}", profile.control)
            && path != format!("{file}@refs/heads/{}", profile.control))
    {
        return Err(INCOMPLETE.into());
    }
    Ok(())
}

fn step(row: &Value, name: &str) -> String {
    let mut steps = row["steps"].as_array().into_iter().flatten().filter(|s| s["name"] == name);
    let Some(s) = steps.next() else { return "pending".into() };
    if steps.next().is_some() { return "ambiguous".into(); }
    match s["conclusion"].as_str().or_else(|| s["status"].as_str()) {
        Some(x @ ("success" | "in_progress" | "failure" | "skipped" | "cancelled" | "timed_out")) => x.into(),
        _ => "pending".into(),
    }
}

fn artifact(items: &Value, run: u64, name: &str) -> Result<u64, String> {
    let mut matching = items["artifacts"].as_array().ok_or(INCOMPLETE)?.iter().filter(|a| a["name"] == name);
    let item = matching.next().ok_or(INCOMPLETE)?;
    if matching.next().is_some() || item["expired"] != false || item["workflow_run"]["id"] != run {
        return Err(INCOMPLETE.into());
    }
    number(item, "id")
}

/// No artifact response means progress only. Never use it to mark a batch verified.
fn checks(profile: &Profile, b: &Batch, jobs: &Value, proof: Option<&Value>)
    -> Result<(Option<String>, Vec<PlatformResult>), String>
{
    let rows = jobs["jobs"].as_array().ok_or(INCOMPLETE)?;
    let run = b.run.ok_or(INCOMPLETE)?;
    if jobs["total_count"].as_u64() != Some(rows.len() as u64) || rows.iter().any(|r| r["run_id"] != run) {
        return Err(INCOMPLETE.into());
    }
    if proof.is_some() && (rows.len() != profile.platforms.len() + 1
        || rows.iter().filter(|r| r["name"] == "Prepare" && r["conclusion"] == "success").count() != 1)
    {
        return Err(INCOMPLETE.into());
    }
    let mut candidate: Option<String> = None;
    let mut results = vec![];
    for p in &profile.platforms {
        let prefix = format!("Check {} @ ", p.id);
        let mut matches = rows.iter().filter_map(|r| r["name"].as_str()?.strip_prefix(&prefix).map(|sha| (r, sha)));
        let mut result = PlatformResult { id: p.id.clone(), test: "pending".into(), build: "pending".into(), artifact: None };
        if let Some((row, sha)) = matches.next() {
            if matches.next().is_some() || !oid(sha) || candidate.as_ref().is_some_and(|c| c != sha) {
                return Err(INCOMPLETE.into());
            }
            candidate = Some(sha.to_owned());
            result.test = step(row, "Test");
            result.build = step(row, "Build");
            if let Some(items) = proof {
                if row["conclusion"] != "success" || result.test != "success" || result.build != "success" {
                    return Err(INCOMPLETE.into());
                }
                if !p.artifacts.is_empty() {
                    if step(row, "Verify configured artifacts") != "success"
                        || step(row, "Upload configured artifacts") != "success" { return Err(INCOMPLETE.into()); }
                    result.artifact = Some(artifact(items, run, &format!("aether-{}-{sha}", p.id))?);
                }
            }
        } else if proof.is_some() {
            return Err(INCOMPLETE.into());
        }
        results.push(result);
    }
    Ok((candidate, results))
}

/// The CLI extracts a named artifact, not an artifact ID. Require a fresh, exact
/// manifest and reject links, empty files and payloads outside the approved list.
fn verify_download(destination: &Path, files: &[String]) -> Result<(), String> {
    const BAD: &str = "Download does not match the approved artifact list. Do not use these files.";
    let root = destination.canonicalize().map_err(|_| BAD)?;
    let mut needed = files.iter().map(|name| root.join(name)).collect::<HashSet<_>>();
    if needed.is_empty() || needed.len() != files.len() { return Err(BAD.into()); }
    let mut pending = vec![root];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(folder).map_err(|_| BAD)? {
            let path = entry.map_err(|_| BAD)?.path();
            let info = fs::symlink_metadata(&path).map_err(|_| BAD)?;
            if info.is_symlink() || path.canonicalize().map_err(|_| BAD)? != path { return Err(BAD.into()); }
            if info.is_dir() && needed.iter().any(|f| f.starts_with(&path) && f != &path) {
                pending.push(path);
            } else if !info.is_file() || info.len() == 0 || !needed.remove(&path) {
                return Err(BAD.into());
            }
        }
    }
    if !needed.is_empty() { return Err(BAD.into()); }
    Ok(())
}

impl Client<'_> {
    pub(super) fn run(&self, b: &Batch) -> Result<Value, String> {
        let id = b.run.ok_or(INCOMPLETE)?;
        let run = self.get(&format!("actions/runs/{id}"),
            "{id,run_attempt,event,head_sha,head_branch,path,display_title,status,conclusion,repository:{full_name:.repository.full_name}}")?;
        bound(self.profile, b, &run)?;
        Ok(run)
    }

    pub(super) fn cancel(&self, b: &Batch) -> Result<Stage, String> {
        let run = self.run(b)?;
        if run["status"] == "completed" { return Ok(Stage::Cancelled); }
        let id = b.run.ok_or(INCOMPLETE)?;
        self.api("POST", &format!("actions/runs/{id}/cancel"), &[])?;
        Ok(Stage::Cancelling)
    }

    /// Re-read the entire evidence set for promotion and download. A rerun or a
    /// replacement artifact requires another approval instead of aliasing this run.
    pub(super) fn observe(&self, b: &mut Batch, remote: &Remote) -> Result<(), String> {
        let id = b.run.ok_or(INCOMPLETE)?;
        let run = self.run(b)?;
        let complete = run["status"] == "completed";
        if b.stage == Stage::Cancelling || run["conclusion"] == "cancelled" {
            b.stage = if complete { Stage::Cancelled } else { Stage::Cancelling };
            b.approval = None;
            return Ok(());
        }
        let jobs = self.get(&format!("actions/runs/{id}/attempts/1/jobs?per_page=100"),
            "{total_count,jobs:[.jobs[]|{run_id,name,conclusion,steps:[.steps[]?|{name,status,conclusion}]}]}")?;
        let success = complete && run["conclusion"] == "success";
        let artifacts = if success && self.profile.platforms.iter().any(|p| !p.artifacts.is_empty()) {
            self.get(&format!("actions/runs/{id}/artifacts?per_page=100"),
                "{artifacts:[.artifacts[]|{id,name,expired,workflow_run:{id:.workflow_run.id}}]}")?
        } else { json!({}) };
        let (candidate, results) = checks(self.profile, b, &jobs, success.then_some(&artifacts))?;
        if b.candidate.is_some() && b.candidate != candidate { return Err(INCOMPLETE.into()); }
        b.candidate = candidate;
        b.platforms = results;
        b.approval = None;
        if !complete { b.stage = Stage::Running; return Ok(()); }
        if !success && (b.candidate.is_some() || remote.temporary.is_some()) {
            if b.candidate.is_none() { b.candidate.clone_from(&remote.temporary); }
            b.failure(format!("External run {id} failed. Inspect the failed step logs."), self.profile.retries);
        } else if remote.base != b.base || remote.control != b.control {
            b.stale();
        } else if !success {
            // A run that failed before publishing a temporary candidate needs the
            // owner's attention, not an invented correction branch.
            b.stage = Stage::Escalated;
            b.error = Some(format!("External run {id} failed before a candidate was available. Inspect setup and permissions."));
        } else {
            let sha = b.candidate.as_deref().ok_or(INCOMPLETE)?;
            if remote.temporary.as_deref() != Some(sha) {
                b.failure("Temporary head changed after validation; validate its replacement.".into(), self.profile.retries);
                return Ok(());
            }
            self.contains(sha, &b.base)?;
            for row in &b.deliveries { self.contains(sha, &row.sha)?; }
            if let Some(revision) = &b.revision { self.contains(sha, revision)?; }
            b.error = None;
            b.stage = Stage::Review;
        }
        Ok(())
    }

    /// Fetch only an artifact recorded for this exact run. Downloading is not execution.
    pub(super) fn download(&self, batch: &Batch, platform: &str, destination: &Path) -> Result<(), String> {
        if !matches!(batch.stage, Stage::Verified | Stage::Delivered) || batch.approval.is_none() {
            return Err("No independently verified build.".into());
        }
        let item = batch.platforms.iter().find(|p| p.id == platform).ok_or(INCOMPLETE)?;
        let recipe = self.profile.platforms.iter().find(|p| p.id == platform && !p.artifacts.is_empty()).ok_or(INCOMPLETE)?;
        let sha = batch.candidate.as_deref().filter(|s| oid(s)).ok_or(INCOMPLETE)?;
        let id = batch.run.ok_or(INCOMPLETE)?;
        let run = self.run(batch)?;
        if run["status"] != "completed" || run["conclusion"] != "success" { return Err(INCOMPLETE.into()); }
        let name = format!("aether-{platform}-{sha}");
        let check_identity = || -> Result<(), String> {
            let items = self.get(&format!("actions/runs/{id}/artifacts?per_page=100"),
                "{artifacts:[.artifacts[]|{id,name,expired,workflow_run:{id:.workflow_run.id}}]}")?;
            if Some(artifact(&items, id, &name)?) != item.artifact { return Err(INCOMPLETE.into()); }
            Ok(())
        };
        check_identity()?;
        let parent = destination.parent().ok_or(INCOMPLETE)?;
        std::fs::create_dir_all(parent).map_err(|_| "Could not prepare the Aether download directory.")?;
        std::fs::create_dir(destination).map_err(|_| "Choose a fresh download destination.")?;
        let args = vec!["run".into(), "download".into(), id.to_string(), "--repo".into(),
            format!("github.com/{}", self.profile.repository), "--name".into(), name.clone(),
            "--dir".into(), destination.to_string_lossy().into_owned()];
        match self.runner.run_gh(&args, self.root, false) {
            Ok((0, _)) => {
                verify_download(destination, &recipe.artifacts)?;
                let after = self.run(batch)?;
                if after["status"] != "completed" || after["conclusion"] != "success" { return Err(INCOMPLETE.into()); }
                check_identity()
            }
            _ => Err("Download interrupted; do not use a partial download.".into()),
        }
    }
}

#[cfg(test)]
#[path = "evidence_tests.rs"]
mod tests;
