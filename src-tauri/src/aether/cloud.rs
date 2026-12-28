//! Opt-in coordination only. Neither loading a profile nor opening the dashboard authorizes work.
mod profile;
mod state;
mod delivery;
mod github;
mod evidence;
mod review;
mod plan;
mod operations;
mod monitor;
mod night;
mod chat;
mod onboarding;
pub(super) use onboarding::Offers;
pub(super) use github::api_args as github_api_args;
pub(super) use profile::branch as source_branch;
pub(crate) use plan::{Action, Plan, Request};
pub(crate) use profile::{LocalPolicy, Profile};
pub(crate) use state::{Approval, Batch, Delivery, PlatformResult, Project, Remote, Stage};

impl super::Aether {
    pub(crate) fn cloud_git_only(&self, folder: &std::path::Path) -> bool {
        self.assistant.memory().is_some_and(|memory| memory.cloud_git_only(folder))
    }
}
