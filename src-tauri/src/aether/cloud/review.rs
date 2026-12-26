//! A prepared brief is not a review. Trust only live GitHub reviews of the
//! actual candidate from a collaborator who did not write it or open its PR.
use super::{
    github::{number, string, Client, INCOMPLETE}, state::oid,
    Approval, Batch, Remote, Stage,
};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, PartialEq, Eq)]
enum Decision { Wait, Changes, Approve(Approval) }

fn decide(rows: &[Value], authors: &HashSet<String>, sha: &str) -> Result<Decision, String> {
    let mut latest = BTreeMap::new();
    // Reviews are returned in chronological order. A later comment is not a vote. Votes on earlier candidates count too:
    // as on GitHub, a reviewer who asked for changes still blocks until they vote again, whoever else approves.
    for r in rows {
        if !matches!(r["association"].as_str(), Some("OWNER" | "MEMBER" | "COLLABORATOR")) {
            continue;
        }
        let login = string(r, "login")?.to_ascii_lowercase();
        if !authors.contains(&login) && matches!(r["state"].as_str(), Some("APPROVED" | "CHANGES_REQUESTED" | "DISMISSED")) {
            latest.insert(login, r);
        }
    }
    let blocks = |r: &&Value| r["state"] == "CHANGES_REQUESTED";
    if latest.values().any(|r| blocks(r) && r["sha"] == sha) { return Ok(Decision::Changes); }
    // Answered by this candidate, perhaps, but not yet by its reviewer. No correction is spent on it.
    if latest.values().any(|r| blocks(r)) { return Ok(Decision::Wait); }
    let Some((login, row)) = latest.into_iter().find(|(_, r)| r["state"] == "APPROVED" && r["sha"] == sha) else {
        return Ok(Decision::Wait);
    };
    Ok(Decision::Approve(Approval { login, id: number(row, "id")? }))
}

impl Client<'_> {
    /// One already authorized request, never a merge or a provider API call. Reuse an
    /// exact open PR after a lost response instead of creating duplicates.
    pub(super) fn open_pr(&self, b: &Batch, to_main: bool) -> Result<u64, String> {
        let sha = b.candidate.as_deref().filter(|s| oid(s)).ok_or(INCOMPLETE)?;
        let (head, base, purpose) = if to_main {
            if b.stage != Stage::Delivered || b.approval.is_none() { return Err(INCOMPLETE.into()); }
            (self.profile.target.clone(), self.profile.control.as_str(), "Human integration decision")
        } else {
            if !matches!(b.stage, Stage::Review | Stage::Verified) { return Err(INCOMPLETE.into()); }
            (b.temporary(), self.profile.target.as_str(), "Independent candidate review")
        };
        if self.reference(&head)?.as_deref() != Some(sha) { return Err(INCOMPLETE.into()); }
        let (owner, _) = self.profile.repository.split_once('/').ok_or(INCOMPLETE)?;
        let filter = format!("pulls?state=open&head={owner}:{head}&base={base}&per_page=100");
        let existing = self.get(&filter, "[.[] | {number,sha:.head.sha,repo:.head.repo.full_name}]")?;
        let rows = existing.as_array().ok_or(INCOMPLETE)?;
        if let Some(row) = rows.first() {
            if rows.len() != 1 || row["sha"] != sha || !string(row, "repo")?.eq_ignore_ascii_case(&self.profile.repository) {
                return Err(INCOMPLETE.into());
            }
            return number(row, "number");
        }
        let run = b.run.ok_or(INCOMPLETE)?;
        let body = format!("{purpose} for {sha}.\n\nExternal validation: https://github.com/{}/actions/runs/{run}\n\nCheck this exact head. Do not merge or enable auto-merge. Record your decision as a GitHub review.",
            self.profile.repository);
        let response = self.post("pulls", &[
            ("title", &format!("{}: {purpose}", b.title())), ("head", &head), ("base", base), ("body", &body),
        ])?;
        if response["head"]["sha"] != sha || response["base"]["ref"] != base { return Err(INCOMPLETE.into()); }
        number(&response, "number")
    }

    fn pages(&self, route: &str, projection: &str) -> Result<Vec<Value>, String> {
        let mut items = vec![];
        for page in 1..=10 {
            let value = self.get(&format!("{route}?per_page=100&page={page}"), projection)?;
            let rows = value.as_array().ok_or(INCOMPLETE)?;
            items.extend(rows.iter().cloned());
            if rows.len() < 100 { return Ok(items); }
        }
        Err("Too many records to establish complete independent review evidence.".into())
    }

    pub(super) fn review(&self, b: &mut Batch, remote: &Remote) -> Result<(), String> {
        if b.stage != Stage::Review { return Err(INCOMPLETE.into()); }
        let Some(pr) = b.pr else { return Ok(()) };
        let sha = b.candidate.as_deref().ok_or(INCOMPLETE)?;
        let row = self.get(&format!("pulls/{pr}"),
            "{state,draft,merged,commits,opener:.user.login,head:{ref:.head.ref,sha:.head.sha,repo:.head.repo.node_id},base:{ref:.base.ref,sha:.base.sha,repo:.base.repo.node_id}}")?;
        if row["state"] != "open" || row["merged"] != false || row["draft"] != false
            || row["head"]["sha"] != sha || row["head"]["ref"] != b.temporary()
            || row["base"]["sha"] != b.base || row["base"]["ref"] != self.profile.target
            || row["base"]["repo"] != remote.node || row["head"]["repo"] != remote.node
        {
            return Err("Review PR closed, changed or points at another repository. Confirm a matching review PR.".into());
        }
        let mut authors = HashSet::from([string(&row, "opener")?.to_ascii_lowercase(), remote.login.to_ascii_lowercase()]);
        let commits = self.pages(&format!("pulls/{pr}/commits"), "[.[]|{author:.author.login,committer:.committer.login}]")?;
        if number(&row, "commits")? != commits.len() as u64 {
            return Err("Incomplete PR commit list. Use a smaller batch for independent review.".into());
        }
        for commit in commits {
            for field in ["author", "committer"] {
                if let Some(login) = commit[field].as_str() { authors.insert(login.to_ascii_lowercase()); }
            }
        }
        let votes = self.pages(&format!("pulls/{pr}/reviews"),
            "[.[]|{id,sha:.commit_id,login:.user.login,association:.author_association,state}]")?;
        match decide(&votes, &authors, sha)? {
            Decision::Approve(approval) => { b.approval = Some(approval); b.stage = Stage::Verified; }
            Decision::Changes => b.failure(format!("Changes requested on review PR #{pr}."), self.profile.retries),
            Decision::Wait => {}
        }
        Ok(())
    }

    pub(super) fn revalidate(&self, b: &Batch, remote: &Remote) -> Result<(), String> {
        if b.stage != Stage::Verified { return Err("Wait for independent review of the exact build.".into()); }
        let mut fresh = b.clone();
        self.trusted_recipe(&b.control)?;
        self.observe(&mut fresh, remote)?;
        if fresh.stage == Stage::Review { self.review(&mut fresh, remote)?; }
        if &fresh != b || &self.snapshot(Some(b))? != remote {
            return Err("Evidence, base, candidate or account changed. Refresh and revalidate before delivery.".into());
        }
        Ok(())
    }

    pub(super) fn promote(&self, b: &Batch, remote: &Remote) -> Result<(), String> {
        self.revalidate(b, remote)?;
        self.update_target(b, remote)
    }

    /// This is the sole target writer. A preflight read followed by an ordinary ref
    /// PATCH is not atomic: even a different, fast-forwardable base must be rejected.
    fn update_target(&self, b: &Batch, remote: &Remote) -> Result<(), String> {
        let sha = b.candidate.as_deref().filter(|s| oid(s)).ok_or(INCOMPLETE)?;
        if b.stage != Stage::Verified || b.approval.is_none() || b.pr.is_none() || b.run.is_none()
            || remote.base != b.base || remote.control != b.control || remote.temporary.as_deref() != Some(sha)
            || self.profile.protected(&self.profile.target) || !oid(&b.base) || b.base == sha
        {
            return Err(INCOMPLETE.into());
        }
        let mutation = "mutation($repo:ID!,$ref:GitRefname!,$before:GitObjectID!,$after:GitObjectID!,$batch:String!) {
            updateRefs(input:{repositoryId:$repo,clientMutationId:$batch,refUpdates:[
                {name:$ref,beforeOid:$before,afterOid:$after,force:false}
            ]}){clientMutationId}
        }";
        let response = self.post("graphql", &[
            ("query", mutation), ("repo", &remote.node), ("batch", &b.id),
            ("ref", &format!("refs/heads/{}", self.profile.target)), ("before", &b.base), ("after", sha),
        ])?;
        if !response["errors"].is_null() || response["data"]["updateRefs"]["clientMutationId"] != b.id
            || self.reference(&self.profile.target)?.as_deref() != Some(sha)
        {
            return Err("No confirmed atomic delivery. Inspect the target and refresh; never force-push.".into());
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "review_tests.rs"]
mod tests;
