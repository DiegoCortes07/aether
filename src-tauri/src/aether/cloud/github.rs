//! Closed GitHub templates only. No API URL, command, login or token comes from chat.
//! Construct a client only inside the scope of the user's confirmation.
use super::{profile, state::oid, Batch, Delivery, Profile, Remote};
use crate::aether::{git_tools::publish, workspace::Runner};
use serde_json::{json, Value};
use std::path::Path;

pub(super) const WORKFLOW: &str = "aether-cloud.yml";
const VERSION: &str = "X-GitHub-Api-Version: 2026-03-10";
pub(super) const INCOMPLETE: &str = "GitHub did not provide complete, matching evidence. Refresh; nothing is verified.";

pub(super) struct Client<'a> {
    pub runner: &'a dyn Runner,
    pub root: &'a Path,
    pub profile: &'a Profile,
}

pub(super) fn string<'a>(value: &'a Value, name: &str) -> Result<&'a str, String> {
    value[name].as_str().filter(|s| !s.is_empty()).ok_or_else(|| INCOMPLETE.to_owned())
}

pub(super) fn number(value: &Value, name: &str) -> Result<u64, String> {
    value[name].as_u64().filter(|n| *n != 0).ok_or_else(|| INCOMPLETE.to_owned())
}

pub(super) fn same_account(before: Option<&Remote>, after: &Remote) -> Result<(), String> {
    if before.is_some_and(|r| !r.login.eq_ignore_ascii_case(&after.login) || r.node != after.node) {
        return Err("GitHub account or repository identity changed. Restore the approved session and destination.".into());
    }
    Ok(())
}

/// Shared transport for the two closed workflows. The caller supplies a validated slug,
/// a fixed method and a route constructed from validated fields, never an arbitrary URL.
pub(in crate::aether) fn api_args(repository: &str, method: &str, route: &str, extra: &[String]) -> Vec<String> {
    let endpoint = match route {
        "user" | "graphql" => route.to_owned(),
        "" => format!("repos/{repository}"),
        _ => format!("repos/{repository}/{route}"),
    };
    let mut args: Vec<String> = ["api", "--hostname", "github.com", "--method", method, "-H", VERSION, &endpoint]
        .iter().map(|s| s.to_string()).collect();
    args.extend_from_slice(extra);
    args
}

fn api(
    runner: &dyn Runner, root: &Path, repository: &str, method: &str, route: &str, extra: &[String],
) -> Result<String, String> {
    let args = api_args(repository, method, route, extra);
    match runner.run_gh(&args, root, false) {
        Ok((0, output)) => Ok(output),
        // Neither the API body nor CLI diagnostics are safe to put in the journal.
        _ => Err(format!("GitHub {method} failed or was interrupted. Check gh access and refresh before repeating any write.")),
    }
}

impl<'a> Client<'a> {
    pub(super) fn new(runner: &'a dyn Runner, root: &'a Path, profile: &'a Profile) -> Self {
        Self { runner, root, profile }
    }

    pub(super) fn api(&self, method: &str, route: &str, extra: &[String]) -> Result<String, String> {
        api(self.runner, self.root, &self.profile.repository, method, route, extra)
    }

    pub(super) fn get(&self, route: &str, projection: &str) -> Result<Value, String> {
        let options = if projection.is_empty() { vec![] } else { vec!["--jq".into(), projection.into()] };
        serde_json::from_str(&self.api("GET", route, &options)?).map_err(|_| INCOMPLETE.into())
    }

    pub(super) fn post(&self, route: &str, fields: &[(&str, &str)]) -> Result<Value, String> {
        let mut args = vec![];
        for (key, value) in fields {
            args.extend(["--raw-field".to_owned(), format!("{key}={value}")]);
        }
        serde_json::from_str(&self.api("POST", route, &args)?).map_err(|_| INCOMPLETE.into())
    }

    /// Matching refs can include longer names. Only an exact match is a tip; a failed
    /// request is never interpreted as a missing branch.
    pub(super) fn reference(&self, branch: &str) -> Result<Option<String>, String> {
        if !profile::branch(branch) && !branch.strip_prefix(profile::PREFIX)
            .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err("Invalid branch reference.".into());
        }
        let refs = self.get(&format!("git/matching-refs/heads/{branch}"), "map({ref,object})")?;
        let exact = format!("refs/heads/{branch}");
        let rows = refs.as_array().ok_or(INCOMPLETE)?;
        let Some(row) = rows.iter().find(|r| r["ref"] == exact) else { return Ok(None) };
        let sha = string(&row["object"], "sha")?;
        if !oid(sha) || row["object"]["type"] != "commit" { return Err(INCOMPLETE.into()); }
        Ok(Some(sha.into()))
    }

    pub(super) fn snapshot(&self, batch: Option<&Batch>) -> Result<Remote, String> {
        let repo = self.get("", "{full_name,default_branch,node_id,archived}")?;
        if !string(&repo, "full_name")?.eq_ignore_ascii_case(&self.profile.repository)
            || repo["default_branch"] != self.profile.control || repo["archived"] != false
        {
            return Err("The configured repository must be active and control must be its actual default branch.".into());
        }
        let user = self.get("user", "{login}")?;
        let login = string(&user, "login")?;
        if login.len() > 100 || !login.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_[]".contains(&b)) {
            return Err(INCOMPLETE.into());
        }
        Ok(Remote {
            node: string(&repo, "node_id")?.into(), login: login.into(),
            base: self.reference(&self.profile.target)?.ok_or("The configured integration branch does not exist. Have its owner initialize it with the correct history.")?,
            control: self.reference(&self.profile.control)?.ok_or(INCOMPLETE)?,
            temporary: match batch { Some(b) => self.reference(&b.temporary())?, None => None },
        })
    }

    pub(super) fn trusted_recipe(&self, control: &str) -> Result<(), String> {
        if !oid(control) { return Err(INCOMPLETE.into()); }
        let branch = self.get(&format!("branches/{}", self.profile.control), "{protected,sha:.commit.sha}")?;
        if branch["protected"] != true || branch["sha"] != control {
            return Err("The control branch must be protected and still point to the confirmed SHA.".into());
        }
        let raw = self.api("GET", &format!("contents/{}?ref={control}", profile::FILE),
            &["-H".into(), "Accept: application/vnd.github.raw+json".into()])?;
        if &Profile::parse(&raw)? != self.profile {
            return Err("The trusted remote cloud recipe differs from the activated profile.".into());
        }
        Ok(())
    }

    pub(super) fn contains(&self, candidate: &str, required: &str) -> Result<(), String> {
        if !oid(candidate) || !oid(required) { return Err(INCOMPLETE.into()); }
        if candidate == required { return Ok(()); }
        let comparison = self.get(&format!("compare/{required}...{candidate}"), "{status,base:.merge_base_commit.sha}")?;
        if comparison["status"] != "ahead" || comparison["base"] != required {
            return Err("The candidate does not preserve all required commits. Reconcile and validate again.".into());
        }
        Ok(())
    }

    /// Reuse the normal publication planner AND executor, including the outgoing secret
    /// inspection, no-force rules and second check against the current remote.
    pub(super) fn publish(&self, rows: &[Delivery], origin: &str) -> Result<(), String> {
        let mut names = vec![];
        for row in rows {
            if !self.profile.source(&row.branch) || !oid(&row.sha) { return Err(INCOMPLETE.into()); }
            if self.reference(&row.branch)?.as_deref() != Some(row.sha.as_str()) {
                names.push(row.branch.clone());
            }
        }
        if names.is_empty() { return Ok(()); }
        let op = publish::plan(self.runner, self.root, &names, &self.profile.target, false, "", "")?;
        if op.url != origin || !op.danger().is_empty() || op.branches.len() != names.len()
            || op.branches.iter().any(|b| b.skip.is_some()
                || !rows.iter().any(|r| r.branch == b.name && r.sha == b.oid))
        {
            return Err("Publication blocked: a branch changed, diverged or requires protected-branch approval.".into());
        }
        publish::run(self.runner, &op)?;
        self.published(rows)
    }

    pub(super) fn published(&self, rows: &[Delivery]) -> Result<(), String> {
        for row in rows {
            if self.reference(&row.branch)?.as_deref() != Some(row.sha.as_str()) {
                return Err(format!("{} is not published at the selected SHA. Refresh before continuing.", row.branch));
            }
        }
        Ok(())
    }

    pub(super) fn dispatch(&self, b: &Batch) -> Result<u64, String> {
        let sources: Vec<_> = b.deliveries.iter().map(|d| json!({"branch": d.branch, "sha": d.sha})).collect();
        let response = self.post(&format!("actions/workflows/{WORKFLOW}/dispatches"), &[
            ("ref", &self.profile.control), ("inputs[batch]", &b.id), ("inputs[base]", &b.base),
            ("inputs[control]", &b.control), ("inputs[attempt]", &b.attempt.to_string()),
            ("inputs[sources]", &Value::Array(sources).to_string()),
            ("inputs[revision]", b.revision.as_deref().unwrap_or("")),
        ])?;
        number(&response, "workflow_run_id")
    }
}

#[cfg(test)]
#[path = "github_tests.rs"]
mod tests;
