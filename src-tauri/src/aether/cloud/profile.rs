//! A deployment recipe, not a grant. Nothing here is executed on the client.
use super::super::{github_ci::repo_slug, workspace::{self, Runner}};
use crate::assistant::{field_key_is_sensitive, redact};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs, io::Read, path::Path};

pub(super) const FILE: &str = ".aether/cloud.json";
const LIMIT: usize = 32 * 1024;
pub(super) const PREFIX: &str = "aether-cloud/";
const INVALID: &str = "Invalid .aether/cloud.json. Check the cloud profile schema; never include credentials.";

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum LocalPolicy { GitOnly, Standard }

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct Profile {
    pub provider: String,
    pub repository: String,
    pub control: String,
    pub target: String,
    pub local_policy: LocalPolicy,
    pub main: String,
    pub fixer: String,
    pub reviewer: String,
    pub retries: u8,
    pub platforms: Vec<Platform>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Platform {
    pub id: String,
    pub runner: String,
    #[serde(default)]
    pub setup: Vec<Vec<String>>,
    pub test: Vec<Vec<String>>,
    pub build: Vec<Vec<String>>,
    #[serde(default)]
    pub artifacts: Vec<String>,
}

pub(in crate::aether) fn branch(name: &str) -> bool {
    !name.is_empty() && name.len() <= 180 && !name.starts_with('-')
        && !name.contains("..") && !name.ends_with('.')
        && !name.to_ascii_lowercase().starts_with(PREFIX)
        && name.split('/').all(|part| !part.is_empty() && !part.starts_with('.')
            && !part.ends_with(".lock") && part.bytes().all(|b|
                b.is_ascii_alphanumeric() || b"-_.".contains(&b)))
}

fn label(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 60 && name == name.trim()
        && name.chars().all(|c| c.is_alphanumeric() || " ._-".contains(c))
        && redact(name) == name
}

fn commands(steps: &[Vec<String>]) -> bool {
    steps.len() <= 32 && steps.iter().all(|step| {
        !step.is_empty() && step.len() <= 64 && !step[0].trim().is_empty()
            && step.iter().all(|arg| arg.len() <= 2048 && !arg.chars().any(char::is_control)
                && !arg.split_once('=').is_some_and(|(k, _)| field_key_is_sensitive(k)))
            && redact(&step.join(" ")) == step.join(" ")
    })
}

impl Platform {
    fn valid(&self) -> bool {
        let (os, version) = self.runner.split_once('-').unwrap_or_default();
        let hosted = matches!(os, "windows" | "ubuntu" | "macos")
            && (version == "latest" || (!version.is_empty() && version.len() <= 8
                && version.bytes().all(|b| b.is_ascii_digit() || b == b'.')));
        hosted && !self.id.is_empty() && self.id.len() <= 32
            && self.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !self.test.is_empty() && !self.build.is_empty()
            && commands(&self.setup) && commands(&self.test) && commands(&self.build)
            && self.artifacts.len() <= 64 && self.artifacts.iter().all(|path| {
                path.len() <= 256 && path.split('/').all(|part| {
                    !part.is_empty() && !part.starts_with('.') && !part.ends_with(['.', ' '])
                        && part.bytes().all(|b| b.is_ascii_alphanumeric() || b" ._-".contains(&b))
                })
            })
    }
}

impl Profile {
    pub(super) fn parse(raw: &str) -> Result<Self, String> {
        if raw.len() > LIMIT { return Err(INVALID.into()); }
        // Do not include rejected values (possibly credentials) in errors, chat, or audit.
        let profile: Self = serde_json::from_str(raw.trim_start_matches('\u{feff}')).map_err(|_| INVALID)?;
        profile.validate()?;
        Ok(profile)
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        let url = format!("https://github.com/{}", self.repository);
        let mut ids = HashSet::new();
        if self.provider != "github-actions" || self.main != "manual"
            || repo_slug(&url).as_deref() != Some(format!("github.com/{}", self.repository).as_str())
            || !branch(&self.target) || !branch(&self.control)
            || self.protected(&self.target)
            || !label(&self.fixer) || !label(&self.reviewer)
            || self.fixer.eq_ignore_ascii_case(&self.reviewer)
            || self.retries > 10 || !(1..=12).contains(&self.platforms.len())
            || self.platforms.iter().any(|p| !p.valid() || !ids.insert(&p.id))
        {
            return Err(INVALID.into());
        }
        Ok(())
    }

    pub(super) fn protected(&self, name: &str) -> bool {
        ["main", "master", self.control.as_str()].iter().any(|n| name.eq_ignore_ascii_case(n))
    }

    pub(super) fn source(&self, name: &str) -> bool {
        branch(name) && !self.protected(name) && !name.eq_ignore_ascii_case(&self.target)
    }

    /// Only a definite absence is an invitation to create. Never follow a dangling
    /// link, replace a malformed profile, or treat access denied as not found.
    pub(super) fn missing(root: &Path) -> bool {
        if !root.is_dir() || !workspace::real_path(root).is_ok_and(|p| p == root) { return false; }
        let parent = root.join(".aether");
        match fs::symlink_metadata(&parent) {
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
            Ok(meta) => meta.is_dir() && workspace::real_path(&parent).is_ok_and(|p| p == parent)
                && fs::symlink_metadata(root.join(FILE)).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
        }
    }

    pub(super) fn read(root: &Path) -> Result<Self, String> {
        let path = root.join(FILE);
        if !fs::symlink_metadata(root.join(".aether")).is_ok_and(|m| m.is_dir())
            || !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file())
            || !workspace::real_path(&path).is_ok_and(|p| p.starts_with(root))
        {
            return Err("Add a regular .aether/cloud.json inside the project before enabling cloud integration.".into());
        }
        let mut raw = String::new();
        fs::File::open(path).map_err(|_| INVALID)?.take(LIMIT as u64 + 1)
            .read_to_string(&mut raw).map_err(|_| INVALID)?;
        Self::parse(&raw)
    }

    pub(super) fn origin(&self, runner: &dyn Runner, root: &Path) -> Result<String, String> {
        let url = workspace::origin_url(runner, root)?;
        let expected = format!("github.com/{}", self.repository);
        if !repo_slug(&url).is_some_and(|slug| slug.eq_ignore_ascii_case(&expected)) {
            return Err("The GitHub push destination must match the approved cloud repository.".into());
        }
        // The publication guard reads origin as well as pushing. Do not contact a
        // second host through a split fetch URL, or fan out to multiple push URLs.
        for mode in [vec!["--all"], vec!["--push", "--all"]] {
            let mut args = vec!["remote".to_owned(), "get-url".to_owned()];
            args.extend(mode.into_iter().map(str::to_owned));
            args.push("origin".into());
            let (code, addresses) = runner.run("git", &args, root)?;
            if code != 0 || addresses.trim() != url {
                return Err("Cloud Integration requires one matching fetch and push address.".into());
            }
        }
        Ok(url)
    }
}

#[cfg(test)]
#[path = "profile_tests.rs"]
mod tests;
