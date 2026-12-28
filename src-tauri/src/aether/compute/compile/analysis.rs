//! Baseline comparison is optional, read-only and conservative. In particular,
//! "no evidence" never means "the base was green" or authorizes another run.
use super::*;
use crate::aether::compute::evidence::ValidatedEvidence;

#[cfg(test)]
mod tests;

pub(super) struct Difference {
    pub previous: Vec<String>,
    new: Vec<String>,
}

impl Difference {
    pub(super) fn message(&self) -> String {
        if self.new.is_empty() { return String::new(); }
        let tests = self.new.iter().map(|name| format!("  · {name}")).collect::<Vec<_>>().join("\n");
        format!("Pruebas nuevas frente a la base (texto no confiable). No se ha repetido.\n{tests}")
    }
}

fn names(e: &ValidatedEvidence) -> Option<&[String]> {
    if e.dependencies != CheckStatus::Passed || !e.failed_tests_complete
        || e.failures.iter().any(|f| f.kind != FailureKind::Test)
        || !["image", "image_version", "node", "npm", "rustc", "cargo"].iter().all(|key|
            e.versions.get(*key).and_then(|v| v.as_str()).is_some_and(|s|
                !s.is_empty() && !s.starts_with("unavailable") && !s.contains("redacted"))) {
        return None;
    }
    let tests = e.failed_tests.as_deref()?;
    match (&e.suite, tests.is_empty()) {
        (CheckStatus::Passed, true) if e.failures.is_empty() => Some(tests),
        (CheckStatus::Failed, false) if tests.iter().all(|s| !s.trim().is_empty()) => Some(tests),
        _ => None,
    }
}

fn difference(candidate: &ValidatedEvidence, base: &ValidatedEvidence) -> Option<Difference> {
    if candidate.platform != base.platform || candidate.versions != base.versions { return None; }
    let before = names(base)?;
    let mut result = Difference { previous: Vec::new(), new: Vec::new() };
    for name in names(candidate)? {
        let group = if before.contains(name) { &mut result.previous } else { &mut result.new };
        if !group.contains(name) { group.push(name.clone()); }
    }
    Some(result)
}

pub(super) fn compare(db: &Store, r: &Record, candidate: &ValidatedEvidence) -> Option<Difference> {
    let src = github::source(r).ok()?;
    let commit = src.base.as_deref().filter(|s| *s != r.plan.run.source_sha)?;
    let run = &r.plan.run;
    for receipt in db.for_commit(&run.project, commit, github::DESTINATION).ok()? {
        if receipt.plan.run.recipe != run.recipe || receipt.plan.route["workflow_v1"] != r.plan.route["workflow_v1"]
            || !github::source(&receipt).ok()?.slug.eq_ignore_ascii_case(&src.slug) { continue; }
        let Some(report) = github::Report::read(&receipt).ok()? else { continue };
        for part in &report.parts {
            if part.artifact.is_none() || !matches!(part.job, Some(Remote::Success | Remote::Failure)) { continue; }
            if let Some(delta) = part.evidence.as_ref().and_then(|base| difference(candidate, base)) {
                return Some(delta);
            }
        }
    }
    None
}

/// Sum measured setup, full suite and build time only, not queue time,
/// upload or time between human refreshes.
pub(super) fn elapsed(e: &ValidatedEvidence) -> Option<u64> {
    ["dependencies","full_suite","release_build"].iter().try_fold(0u64, |sum,key|
        sum.checked_add(e.step_times_ms.get(*key)?.as_u64()?))
}

pub(super) fn last(db: &Store, r: &Record) -> Option<String> {
    for recent in db.list(Some(&r.plan.run.project)).ok()? {
        if recent.phase != Phase::Ended || recent.plan.run.destination != github::DESTINATION
            || recent.plan.run.recipe != r.plan.run.recipe { continue; }
        if let Some(report) = github::Report::read(&recent).ok()? {
            let times: Vec<_> = report.parts.iter().filter_map(|p| p.evidence.as_ref().and_then(elapsed)
                .map(|ms| format!("{} {} s",p.platform.id(),ms.div_ceil(1000)))).collect();
            if !times.is_empty() { return Some(times.join(" · ")); }
        }
    }
    None
}
