//! The model can select an operation and branches, never a SHA, status, command,
//! job ID, destination path, credential, permission or reviewer verdict.
use super::{Batch, Delivery, Profile, Project, Stage};
use crate::aether::{workspace, Aether, ConfirmPart};
use crate::assistant::{clean, norm};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    Status, Brief, Draft, Enable, Disable, Queue, Wait, Remove, Publish, Refresh, Dispatch, Retry,
    Review, Promote, Cancel, Notify, Unwatch, Download, MainPr, Recover,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub action: Action,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub branches: Vec<String>,
    pub platform: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Plan {
    pub project: Project,
    pub action: Action,
    pub names: Vec<String>,
    pub rows: Vec<Delivery>,
    pub origin: Option<String>,
    pub download: Option<PathBuf>,
    pub platform: Option<String>,
    /// Agents whose last word was that their branch is not ready. Shown, never a verdict.
    pub doubts: Vec<String>,
}

/// The chat keeps this much of one part of a card. A longer scope takes more parts: nothing approved is ever clipped.
const PART_CHARS: usize = 3_000;

fn pages(text: &str) -> Vec<String> {
    let mut pages = vec![String::new()];
    let mut room = PART_CHARS;
    for line in text.split('\n') {
        let chars: Vec<char> = line.chars().collect();
        for (i, piece) in chars.chunks(PART_CHARS - 1).enumerate().chain(chars.is_empty().then_some((0, &[][..]))) {
            if piece.len() + 1 > room { pages.push(String::new()); room = PART_CHARS; }
            let page = pages.last_mut().unwrap();
            if i == 0 && !page.is_empty() { page.push('\n'); }
            page.extend(piece);
            room = room.saturating_sub(piece.len() + 1);
        }
    }
    pages
}

impl Project {
    pub(super) fn active_batch(&self) -> Result<&Batch, String> {
        self.batch.as_ref().filter(|b| !b.stage.final_state()).ok_or_else(|| "No active cloud batch.".into())
    }

    pub(super) fn release(&self) -> Result<&Batch, String> {
        self.batch.as_ref().filter(|b| matches!(b.stage, Stage::Verified | Stage::Delivered))
            .or(self.latest.as_ref()).filter(|b| b.approval.is_some())
            .ok_or_else(|| "There is no independently verified build to download.".into())
    }

    pub(super) fn deliverable(&self) -> Result<&Batch, String> {
        self.batch.as_ref().filter(|b| b.stage == Stage::Delivered && b.approval.is_some())
            .ok_or_else(|| "First deliver a verified candidate to the integration branch.".into())
    }
}

impl Action {
    pub(super) fn remote(self, p: &Project) -> bool {
        match self {
            Self::Publish | Self::Refresh | Self::Dispatch | Self::Retry | Self::Review |
            Self::Promote | Self::Download | Self::MainPr => true,
            Self::Cancel => p.batch.as_ref().is_some_and(|b| b.stage == Stage::Running),
            Self::Notify => p.batch.as_ref().is_some_and(|b|
                matches!(b.stage, Stage::Running | Stage::Review | Stage::Cancelling) && b.run.is_some()),
            _ => false,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Status => "Show local status",
            Self::Brief => "Prepare an external brief",
            Self::Draft => "Propose an agent to draft .aether/cloud.json",
            Self::Enable => "Activate this cloud profile locally",
            Self::Disable => "Deactivate the local cloud policy",
            Self::Queue => "Queue exact local deliveries",
            Self::Wait => "Wait for these agents, then queue their commits locally",
            Self::Remove => "Remove selected queue entries, not branches",
            Self::Publish => "Publish selected commits without force; set their upstreams",
            Self::Refresh => "Read GitHub refs, run evidence, failed logs and reviews",
            Self::Dispatch => "Start a hosted integration, test and build run",
            Self::Retry => "Reconcile and validate a new candidate on hosted runners",
            Self::Review => "Open or reuse a candidate review PR; do not merge",
            Self::Promote => "Advance the integration branch to the verified commit",
            Self::Cancel => "Cancel the active batch or local wait; preserve all refs",
            Self::Notify => "Notify me when the target is ready; follow this run while Aether is open",
            Self::Unwatch => "Stop following this run and turn off local notifications",
            Self::Download => "Download one verified build without running it",
            Self::MainPr => "Open or reuse a PR for human approval; do not merge into the default branch",
            Self::Recover => "Release an interrupted local operation after manually reconciling GitHub; never repeat it",
        }
    }
}

impl Plan {
    pub(in crate::aether) fn target(&self) -> String {
        format!("{} | {} | {}", self.project.profile.repository, self.project.profile.target, self.action.label())
    }

    pub(in crate::aether) fn summary(&self) -> String {
        let p = &self.project.profile;
        format!("{} · {} → {}", self.action.label(), p.repository,
            if self.action == Action::MainPr { &p.control } else { &p.target })
    }

    pub(in crate::aether) fn details(&self) -> String {
        let p = &self.project;
        let config = &p.profile;
        let mut lines = vec![format!("Local: {}", clean(&p.root.to_string_lossy(), 320))];
        if let Some(url) = &self.origin {
            lines.push(format!("GitHub: {url} · active gh session on github.com ({})",
                p.remote.as_ref().map_or("current login", |r| r.login.as_str())));
            if self.action == Action::Publish {
                lines.push("Use the configured Git credential/session for origin. Code leaves this PC.".into());
            }
            if let Some(r) = &p.remote {
                lines.push(format!("{} @ {}\n{} @ {}", config.control, r.control, config.target, r.base));
                if let Some(tip) = &r.temporary { lines.push(format!("Temporary tip: {tip}")); }
            }
        }
        if matches!(self.action, Action::Enable | Action::Dispatch | Action::Retry) {
            lines.push(format!("{} · {:?} · {} retries · {} / {} · main: manual",
                config.provider, config.local_policy, config.retries, config.fixer, config.reviewer));
            for platform in &config.platforms {
                let stages = [&platform.setup, &platform.test, &platform.build];
                lines.push(format!("{} ({}) · {}", platform.id, platform.runner,
                    // The argument arrays themselves: joined with spaces, two different commands can read the same.
                    stages.iter().flat_map(|steps| steps.iter()).map(|cmd| json!(cmd).to_string()).collect::<Vec<_>>().join(" ; ")));
            }
        }
        if self.action == Action::Wait { lines.push(format!("Only: {}. Publication asks again.", self.names.join(", "))); }
        if self.action == Action::Recover {
            lines.push("Only after checking GitHub for any outstanding writes. Unknown runs are not cancelled or treated as successes.".into());
            if let Some(run) = p.batch.as_ref().filter(|b| b.stage.untracked()).and_then(|b| b.run) {
                lines.push(format!("Stops tracking run {run} on this PC. It may still be running on GitHub."));
            }
        }
        if matches!(self.action, Action::Dispatch | Action::Retry) {
            lines.push("Writes only a temporary batch branch. Hosted minutes and storage may be billed.".into());
        }
        if self.action == Action::Notify && self.origin.is_some() {
            lines.push("Read this run, refs, failed logs and review via gh at most once per minute until it needs attention or the app closes.".into());
        }
        if matches!(self.action, Action::Review | Action::MainPr) { lines.push("PR creation can trigger repository workflows.".into()); }
        for d in &self.rows { lines.push(format!("{} @ {}", d.branch, d.sha)); }
        lines.extend(self.doubts.iter().cloned());
        let batch = if self.download.is_some() { p.release().ok() } else { p.batch.as_ref() };
        if let Some(b) = batch {
            lines.push(format!("{} · {} · {}", b.title(), b.temporary(), b.stage.label()));
            if let Some(run) = b.run { lines.push(format!("Run: {run}")); }
            if let Some(sha) = &b.candidate { lines.push(format!("Candidate: {sha}")); }
            if let Some(pr) = b.pr { lines.push(format!("PR #{pr}")); }
            if let Some(vote) = &b.approval { lines.push(format!("Review {} by {}", vote.id, vote.login)); }
        }
        if let Some(dir) = &self.download { lines.push(format!("{} → {}", self.platform.as_deref().unwrap_or(""), dir.display())); }
        if let Some(pending) = &p.pending { lines.push(format!("Interrupted: {pending}")); }
        lines.join("\n")
    }

    pub(in crate::aether) fn parts(&self) -> Vec<ConfirmPart> {
        let pages = pages(&self.details());
        let total = pages.len();
        let mut parts = vec![ConfirmPart::action(self.summary())];
        parts.extend(pages.into_iter().enumerate().map(|(i, page)| {
            let of = if total > 1 { format!(" ({}/{total})", i + 1) } else { String::new() };
            ConfirmPart::data(format!("Scope{of} · no other operation is authorized"), page)
        }));
        parts
    }

    pub(in crate::aether) fn danger(&self) -> Vec<String> {
        match self.action {
            Action::Publish | Action::Dispatch | Action::Retry | Action::Review | Action::MainPr | Action::Promote
            | Action::Recover => vec![self.summary()],
            _ => vec![],
        }
    }
}

impl Aether {
    pub(crate) fn cloud_projects(&self) -> Result<Vec<Project>, String> {
        self.assistant.memory().ok_or("Cloud Integration requires local memory.")?.cloud_projects()
    }

    pub(in crate::aether) fn cloud_project(&self, root: &Path) -> Result<Option<Project>, String> {
        let key = norm(&root.to_string_lossy());
        Ok(self.cloud_projects()?.into_iter().find(|p| norm(&p.root.to_string_lossy()) == key))
    }

    pub(in crate::aether) fn cloud_plan(&self, req: Request) -> Result<Plan, String> {
        use Action::*;
        let root = workspace::real_path(&self.agent_repository(&req.folder)?)?;
        let existing = self.cloud_project(&root)?;
        let mut p = match existing {
            Some(p) => p,
            None if req.action == Enable => Project::new(root.clone(), Profile::read(&root)?),
            None => return Err("Enable this project's .aether/cloud.json first.".into()),
        };
        if req.action != Enable && !p.enabled { return Err("Cloud Integration is inactive here.".into()); }
        if p.pending.is_some() && req.action != Recover { return Err("An operation is already reserved. If interrupted, inspect GitHub before recovery.".into()); }
        if (!req.branches.is_empty() && !matches!(req.action, Queue | Wait | Remove | Publish | Dispatch))
            || (req.platform.is_some() && req.action != Download) { return Err("Unexpected options for this operation.".into()); }
        let mut names = req.branches;
        let mut rows = Vec::new();
        let mut download = None;
        let mut platform = req.platform;
        let mut doubts = Vec::new();
        match req.action {
            Status | Brief | Draft => return Err("This request does not create a cloud operation.".into()),
            Enable | Disable if p.active() || !p.waiting.is_empty() => return Err("Cancel or finish the batch and wait before changing its policy.".into()),
            Enable => {
                let profile = Profile::read(&root)?;
                if profile != p.profile {
                    if !p.queue.is_empty() { return Err("Remove queued entries before changing the approved profile.".into()); }
                    p = Project { version: p.version, ..Project::new(root.clone(), profile) };
                }
            }
            Disable => {}
            Queue | Wait => {
                if !p.waiting.is_empty() { return Err("Cancel or finish the current local wait first.".into()); }
                names = self.cloud_names(&p, &names)?;
                if req.action == Queue {
                    rows = self.cloud_rows(&p, &names)?;
                    doubts = self.cloud_doubts(&p, &names)?;
                }
                if req.action == Wait && p.active() { return Err("Finish the active batch before scheduling a wait.".into()); }
            }
            Remove | Publish | Dispatch => {
                if req.action == Dispatch && (p.active() || !p.waiting.is_empty()) {
                    return Err("One active batch or wait per checkout.".into());
                }
                rows = p.select(&names, req.action == Dispatch)?;
            }
            Retry if !matches!(p.active_batch()?.stage, Stage::Fix | Stage::Stale) => return Err("No eligible retry.".into()),
            Review if p.active_batch()?.stage != Stage::Review => return Err("Complete platform validation before seeking review.".into()),
            Promote if p.active_batch()?.stage != Stage::Verified => return Err("No reviewed candidate to deliver.".into()),
            Cancel if p.waiting.is_empty() && !p.active() => return Err("No active wait or batch.".into()),
            Cancel if p.batch.as_ref().is_some_and(|b| matches!(b.stage, Stage::Submitting | Stage::Cancelling)) =>
                return Err("Reconcile an unknown run before recovery, or refresh a cancellation already requested.".into()),
            MainPr => { p.deliverable()?; }
            Download => {
                let batch = p.release()?;
                let id = platform.get_or_insert_with(|| std::env::consts::OS.to_owned());
                if !batch.platforms.iter().any(|r| r.id == *id && r.artifact.is_some()) {
                    return Err("Choose a platform ID with a recorded downloadable artifact.".into());
                }
                let base = crate::platform_paths::local_state_dir().ok_or("No local state directory.")?;
                download = Some(base.join("aether").join("downloads").join(uuid::Uuid::new_v4().to_string()));
            }
            Recover if p.pending.is_none() && !p.batch.as_ref().is_some_and(|b| b.stage.untracked()) =>
                return Err("Nothing to recover.".into()),
            _ => {}
        }
        p.profile.validate()?;
        let origin = if req.action.remote(&p) {
            if crate::offline::enabled() { return Err("Offline: no GitHub access.".into()); }
            if !matches!(req.action, Refresh | Publish) && p.remote.is_none() {
                return Err("Refresh the remote refs before this action.".into());
            }
            Some(p.profile.origin(self.runner.as_ref(), &root)?)
        } else { None };
        Ok(Plan { project: p, action: req.action, names, rows, origin, download, platform, doubts })
    }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
