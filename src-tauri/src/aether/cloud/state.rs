//! Local delivery records and remote evidence deliberately have different lifetimes.
use super::{profile::PREFIX, Profile};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::PathBuf};

pub(crate) fn oid(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        && s.bytes().any(|b| b != b'0')
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Delivery {
    pub branch: String,
    pub sha: String,
    pub summary: String,
    pub checks: Vec<String>,
    pub pending: Vec<String>,
    /// Observed on the configured remote, not just present in a local tracking ref.
    pub published: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Remote {
    pub base: String,
    pub control: String,
    pub login: String,
    pub node: String,
    pub temporary: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Stage {
    Submitting, Running, Fix, Escalated, Review, Verified, Stale, Cancelling, Cancelled, Delivered,
}

impl Stage {
    pub fn final_state(self) -> bool { matches!(self, Self::Cancelled | Self::Delivered) }

    pub fn label(self) -> &'static str {
        match self {
            Self::Submitting => "Awaiting run ID",
            Self::Running => "Validating",
            Self::Fix => "Correction needed",
            Self::Escalated => "Retry limit reached",
            Self::Review => "Independent review",
            Self::Verified => "Verified · approval to deliver required",
            Self::Stale => "Base changed · revalidate",
            Self::Cancelling => "Cancelling",
            Self::Cancelled => "Cancelled",
            Self::Delivered => "Delivered",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct PlatformResult {
    pub id: String,
    pub test: String,
    pub build: String,
    pub artifact: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Approval {
    pub login: String,
    pub id: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Batch {
    pub id: String,
    pub deliveries: Vec<Delivery>,
    pub stage: Stage,
    pub base: String,
    pub control: String,
    pub attempt: u32,
    pub fixes: u8,
    pub revision: Option<String>,
    pub run: Option<u64>,
    pub candidate: Option<String>,
    pub platforms: Vec<PlatformResult>,
    pub error: Option<String>,
    pub pr: Option<u64>,
    pub approval: Option<Approval>,
}

impl Batch {
    pub(super) fn new(deliveries: Vec<Delivery>, base: String, control: String) -> Self {
        Self {
            id: uuid::Uuid::new_v4().simple().to_string(), deliveries, stage: Stage::Submitting,
            base, control, attempt: 0, fixes: 0, revision: None, run: None, candidate: None,
            platforms: vec![], error: None, pr: None, approval: None,
        }
    }

    pub fn temporary(&self) -> String { format!("{PREFIX}{}", self.id) }
    pub fn title(&self) -> String { format!("Aether Cloud {}.{}", self.id, self.attempt) }

    pub(super) fn failure(&mut self, message: String, limit: u8) {
        self.error = Some(message);
        self.approval = None;
        self.stage = if self.fixes < limit { Stage::Fix } else { Stage::Escalated };
    }

    pub(super) fn stale(&mut self) {
        self.stage = Stage::Stale;
        self.approval = None;
        self.error = Some("Target or control branch moved. Reconcile and revalidate before delivery.".into());
    }

    /// Reconciliation is not a free extra correction. Only an observed change of base or
    /// control is eligible for it. Every new run loses the old verdict, including review.
    pub(super) fn advance(&mut self, base: &str, control: &str, revision: Option<String>, limit: u8) -> Result<(), String> {
        match self.stage {
            Stage::Fix if self.fixes < limit => {
                if !revision.as_deref().is_some_and(oid) || revision == self.candidate {
                    return Err("Push a new correction commit on the temporary branch and refresh first.".into());
                }
                self.fixes += 1;
            }
            Stage::Stale if self.base != base || self.control != control => {}
            _ => return Err("No eligible correction or reconciliation. Check the batch and retry limit.".into()),
        }
        self.base = base.into();
        self.control = control.into();
        self.revision = revision;
        self.attempt += 1;
        self.stage = Stage::Submitting;
        self.run = None;
        self.platforms.clear();
        self.error = None;
        self.approval = None;
        self.candidate = None;
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Project {
    pub root: PathBuf,
    pub version: u64,
    pub enabled: bool,
    pub profile: Profile,
    pub queue: Vec<Delivery>,
    pub waiting: Vec<String>,
    pub remote: Option<Remote>,
    pub batch: Option<Batch>,
    /// Last successful delivery survives the start of the next batch.
    pub latest: Option<Batch>,
    pub notify: bool,
    /// Identifies the one live, explicitly requested observer. Never spawned from disk.
    #[serde(default)]
    pub observer: Option<String>,
    pub notice: Option<String>,
    /// A persisted reservation closes the window between confirmation and a remote write.
    pub pending: Option<String>,
}

impl Project {
    pub(crate) fn new(root: PathBuf, profile: Profile) -> Self {
        Self {
            root, version: 0, enabled: true, profile, queue: vec![], waiting: vec![],
            remote: None, batch: None, latest: None, notify: false, observer: None, notice: None, pending: None,
        }
    }

    pub fn active(&self) -> bool {
        self.batch.as_ref().is_some_and(|b| !b.stage.final_state())
    }

    pub(super) fn enqueue(&mut self, rows: Vec<Delivery>) -> Result<(), String> {
        let mut next = self.queue.clone();
        let mut names = HashSet::new();
        if !(1..=10).contains(&rows.len()) { return Err("Choose 1–10 deliveries.".into()); }
        for row in rows {
            if !self.profile.source(&row.branch) || !oid(&row.sha) || !names.insert(row.branch.to_ascii_lowercase()) {
                return Err("Expected distinct topic branches with full commit IDs.".into());
            }
            if let Some(old) = next.iter_mut().find(|d| d.branch.eq_ignore_ascii_case(&row.branch)) {
                *old = row;
            } else {
                next.push(row);
            }
        }
        if next.len() > 100 { return Err("The delivery queue is full.".into()); }
        self.queue = next;
        Ok(())
    }

    pub(super) fn select(&self, names: &[String], published: bool) -> Result<Vec<Delivery>, String> {
        let mut seen = HashSet::new();
        if !(1..=10).contains(&names.len()) { return Err("Select 1–10 queued branches explicitly.".into()); }
        names.iter().map(|name| {
            let row = self.queue.iter().find(|r| &r.branch == name).ok_or("Queue this branch first.")?;
            if !seen.insert(name) { return Err("A delivery was selected twice.".into()); }
            if published && !row.published { return Err("Publish the exact commits or refresh GitHub first.".into()); }
            Ok(row.clone())
        }).collect()
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
