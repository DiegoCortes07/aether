//! Baseline comparison is optional, read-only and conservative. In particular,
//! "no evidence" never means "the base was green" or authorizes another run.
use super::*;
use crate::aether::compute::evidence::ValidatedEvidence;
use std::fmt::Write as _;

#[cfg(test)]
mod tests;

pub(super) struct Difference {
    pub previous: Vec<String>,
    new: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FlakyPlatform {
    pub platform: crate::aether::compute::evidence::Platform,
    pub tests: Vec<String>,
}

#[derive(Clone)]
struct RetryIdentity {
    id: String,
    project: String,
    destination: String,
    sha: String,
    recipe: String,
    workflow: Option<String>,
    route: Option<String>,
    created_ms: u64,
    result: &'static str,
}

fn retry_identity(record: &Record) -> RetryIdentity {
    let route = github::source(record).ok().map(|source|
        format!("{}|{}|{}|{}", source.slug.to_ascii_lowercase(), source.branch, source.default, source.control));
    let result = match (record.phase, record.outcome) {
        (Phase::Ended, Some(Outcome::Passed)) => "passed",
        (Phase::Ended, Some(Outcome::Failed)) => "failed",
        (Phase::Ended, Some(Outcome::Incomplete)) => "incomplete",
        (Phase::Ended, _) => "unknown",
        _ => "running",
    };
    RetryIdentity {
        id: record.id().to_owned(), project: record.plan.run.project.clone(),
        destination: record.plan.run.destination.clone(), sha: record.plan.run.source_sha.clone(),
        recipe: record.plan.run.recipe.name.clone(),
        workflow: record.plan.route.get("workflow_v1").and_then(serde_json::Value::as_str).map(str::to_owned),
        route, created_ms: record.created_ms, result,
    }
}

fn retry_supersedes(current: &RetryIdentity, newer: &RetryIdentity) -> bool {
    if current.id == newer.id || newer.created_ms < current.created_ms
        || current.project != newer.project || current.destination != newer.destination
        || current.sha != newer.sha || current.recipe != newer.recipe {
        return false;
    }
    if let (Some(a), Some(b)) = (&current.workflow, &newer.workflow) {
        if a != b { return false; }
    }
    if let (Some(a), Some(b)) = (&current.route, &newer.route) {
        if a != b { return false; }
    }
    // Equal timestamps or an unparseable route are deliberately ambiguous: no stale notice.
    true
}

/// Used both for display and inside the final author reservation transaction.
pub(in crate::aether::compute) fn newer_retry_status(
    conn: &rusqlite::Connection, record: &Record,
) -> Result<Option<&'static str>, String> {
    let current = retry_identity(record);
    let found = Store::subsequent(conn, record, |candidate| {
        let mut next = retry_identity(candidate);
        // A late change to an earlier attempt is ambiguous, not a safe order.
        next.created_ms = next.created_ms.max(record.created_ms);
        retry_supersedes(&current, &next)
    })?;
    Ok(found.as_ref().map(|entry| retry_identity(entry).result))
}

impl Difference {
    pub(super) fn message(&self) -> String {
        if self.new.is_empty() { return String::new(); }
        let tests = self.new.iter().take(12).map(|name| format!("  · {name}")).collect::<Vec<_>>().join("\n");
        let suffix = if self.new.len() > 12 { "\n  · lista acotada; el recibo conserva el total" } else { "" };
        format!("Pruebas nuevas frente a la base (texto no confiable). No se ha repetido.\n{tests}{suffix}")
    }
}

pub(super) fn failure_guidance(
    evidence: &ValidatedEvidence, sha: &str, base: Option<&str>, compared: Option<&Difference>,
) -> String {
    if !names(evidence).is_some_and(|tests| !tests.is_empty()) {
        return "\nEjecución fallida sin diagnóstico completo. Revisa el recibo y los registros del trabajo. No se atribuye a una prueba ni se avisa al autor.".into();
    }
    let mut out = String::new();
    if let Some(delta) = compared {
        out.push_str("\nError inmediato · comprobando si ya fallaba en la base.");
        if !delta.previous.is_empty() {
            let previous = delta.previous.iter().take(12).map(|name| format!("  · {name}"))
                .collect::<Vec<_>>().join("\n");
            let _ = write!(out, "\n{} pruebas ya fallaban en la base:\n{previous}", delta.previous.len());
            if delta.previous.len() > 12 { out.push_str("\n(Se muestran 12; el recibo conserva el total.)"); }
        }
        let message = delta.message();
        if !message.is_empty() { let _ = write!(out, "\n{message}"); }
    } else {
        out.push_str("\nNo hay una base comparable confirmada.");
        if let Some(base) = base.filter(|base| super::super::source::sha(base) && *base != sha) {
            let _ = write!(out, " Vista previa manual de esa base (no inicia hasta tu confirmación): /compilar full {base}");
        }
    }
    if super::super::source::sha(sha) {
        let _ = write!(out, "\nRepetición limpia manual, nunca automática y sujeta a aprobación: /compilar full {sha}");
    }
    out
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
        (CheckStatus::Failed, false) if !e.failures.is_empty()
            && e.failures.iter().all(|f| f.step == "full_suite" && f.exit_code.is_some_and(|n| n > 0))
            && tests.iter().all(|s| !s.trim().is_empty()) => Some(tests),
        _ => None,
    }
}

// glibc_max describes the binaries, not the runner that built them. It may
// be absent precisely when a failed build is being compared to its base.
fn environment_of(evidence: &ValidatedEvidence) -> serde_json::Value {
    let mut versions = evidence.versions.clone();
    if let Some(fields) = versions.as_object_mut() {
        fields.remove("glibc_max");
    }
    versions
}

fn difference(candidate: &ValidatedEvidence, base: &ValidatedEvidence) -> Option<Difference> {
    if candidate.platform != base.platform || environment_of(candidate) != environment_of(base) { return None; }
    let before = names(base)?;
    let mut result = Difference { previous: Vec::new(), new: Vec::new() };
    for name in names(candidate)? {
        let group = if before.contains(name) { &mut result.previous } else { &mut result.new };
        if !group.contains(name) { group.push(name.clone()); }
    }
    Some(result)
}

fn repeated_failure(previous: &ValidatedEvidence, current: &ValidatedEvidence) -> Option<Vec<String>> {
    if previous.platform != current.platform || environment_of(previous) != environment_of(current) { return None; }
    let failed = names(previous)?;
    if failed.is_empty() || !names(current)?.is_empty() { return None; }
    let mut unique = Vec::new();
    for name in failed { if !unique.contains(name) { unique.push(name.clone()); } }
    Some(unique)
}

fn feedback_line(sha: &str, project: &str, platform: Platform, tests: &[String]) -> Option<String> {
    let safe_label = |s: &str, max| !s.is_empty() && s.len() <= max
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    if !super::super::source::sha(sha) || !safe_label(project, 128) || tests.is_empty() || tests.len() > 12
        || tests.iter().any(|name| name.is_empty() || name.len() > 160
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_:.-".contains(&b))) {
        return None;
    }
    let text = tests.iter().map(|name| format!("- {name}")).collect::<Vec<_>>().join("\n");
    // Only display prefixes. The record and authorization retain both full IDs.
    Some(format!("Commit {} · proyecto {} · {} · pruebas nuevas:\n{text}",
        &sha[..12], &project[..project.len().min(12)], platform.id()))
}

pub(super) fn compare(db: &Store, r: &Record, candidate: &ValidatedEvidence) -> Option<Difference> {
    let src = github::source(r).ok()?;
    let commit = src.base.as_deref().filter(|s| *s != r.plan.run.source_sha)?;
    let run = &r.plan.run;
    for receipt in db.for_commit(&run.project, commit, github::DESTINATION).ok()? {
        if receipt.phase != Phase::Ended || !matches!(receipt.outcome, Some(Outcome::Passed | Outcome::Failed))
            || receipt.plan.run.recipe != run.recipe || receipt.plan.route["workflow_v1"] != r.plan.route["workflow_v1"] {
            continue;
        }
        let Ok(previous_source) = github::source(&receipt) else { continue };
        if !previous_source.slug.eq_ignore_ascii_case(&src.slug)
            || previous_source.default != src.default || previous_source.control != src.control { continue; }
        let Some(report) = github::Report::read(&receipt).ok()? else { continue };
        if report.conclusion() != receipt.outcome { continue; }
        for part in &report.parts {
            if part.artifact.is_none() || !matches!(part.job, Some(Remote::Success | Remote::Failure)) { continue; }
            if let Some(delta) = part.evidence.as_ref().and_then(|base| difference(candidate, base)) {
                return Some(delta);
            }
        }
    }
    None
}

/// New tests only. The caller must obtain explicit approval before sending this
/// bounded, sanitized text to an author; no logs, commands, or old failures are included.
pub(in crate::aether::compute) fn feedback(db: &Store, r: &Record) -> Result<String, String> {
    if r.phase != Phase::Ended || r.outcome != Some(Outcome::Failed)
        || r.plan.run.destination != github::DESTINATION { return Ok(String::new()); }
    if newer_retry_status(&db.conn, r)?.is_some() { return Ok(String::new()); }
    if github::source(r).is_err() { return Ok(String::new()); }
    let report = match github::Report::read(r) { Ok(Some(report)) => report, _ => return Ok(String::new()) };
    if report.conclusion() != Some(Outcome::Failed) { return Ok(String::new()); }
    let mut sections = Vec::new();
    for part in &report.parts {
        match (part.job, part.evidence.as_ref()) {
            (Some(Remote::Success), Some(evidence)) if names(evidence).is_some_and(|tests| tests.is_empty()) => continue,
            (Some(Remote::Failure), Some(evidence)) if evidence.platform == part.platform => {
                let Some(delta) = compare(db, r, evidence) else { return Ok(String::new()) };
                if delta.new.is_empty() { continue; }
                let Some(line) = feedback_line(&r.plan.run.source_sha, &r.plan.run.project, part.platform, &delta.new) else {
                    return Ok(String::new());
                };
                let versions = serde_json::to_vec(&environment_of(evidence)).map_err(|_| "no hay identidad del entorno")?;
                let environment = aether_run::sha256(&versions);
                sections.push(format!("Entorno {} · {line}", &environment[..12]));
            }
            _ => return Ok(String::new()),
        }
    }
    if sections.is_empty() { return Ok(String::new()); }
    let text = sections.join("\n");
    Ok(if text.len() <= 4096 { text } else { String::new() })
}

/// Detect a demonstrated clean pass after one or more complete explicit test failures
/// of this exact commit. This is informational; it never changes the stored outcome.
pub(super) fn passed_flaky(db: &Store, r: &Record) -> Vec<FlakyPlatform> {
    if r.phase != Phase::Ended || r.outcome != Some(Outcome::Passed)
        || r.plan.run.destination != github::DESTINATION { return Vec::new(); }
    let Ok(src) = github::source(r) else { return Vec::new() };
    let Ok(Some(current)) = github::Report::read(r) else { return Vec::new() };
    if current.conclusion() != Some(Outcome::Passed) { return Vec::new(); }
    let Ok(previous_runs) = db.for_commit(&r.plan.run.project, &r.plan.run.source_sha, github::DESTINATION) else {
        return Vec::new();
    };
    let mut result: Vec<FlakyPlatform> = Vec::new();
    for previous in previous_runs {
        if previous.id() == r.id() || previous.changed_ms > r.created_ms || previous.created_ms >= r.created_ms || previous.phase != Phase::Ended
            || previous.outcome != Some(Outcome::Failed) || previous.plan.run.source_sha != r.plan.run.source_sha
            || previous.plan.run.recipe != r.plan.run.recipe
            || previous.plan.route["workflow_v1"] != r.plan.route["workflow_v1"]
            || github::source(&previous).ok().as_ref() != Some(&src) { continue; }
        let Ok(Some(prior)) = github::Report::read(&previous) else { continue };
        if prior.conclusion() != Some(Outcome::Failed) { continue; }
        for current_part in &current.parts {
            let Some(current_evidence) = current_part.evidence.as_ref() else { continue };
            if current_part.job != Some(Remote::Success) { continue; }
            let Some(previous_part) = prior.parts.iter().find(|part| part.platform == current_part.platform) else { continue };
            let Some(previous_evidence) = previous_part.evidence.as_ref() else { continue };
            if previous_part.job != Some(Remote::Failure) { continue; }
            let Some(tests) = repeated_failure(previous_evidence, current_evidence) else { continue };
            let Some(index) = result.iter().position(|item| item.platform == current_part.platform) else {
                result.push(FlakyPlatform { platform: current_part.platform, tests });
                continue;
            };
            for test in tests {
                if !result[index].tests.contains(&test) { result[index].tests.push(test); }
            }
        }
    }
    result
}

/// Sum measured setup, full suite and build time only, not queue time,
/// upload or time between human refreshes.
pub(in crate::aether::compute) fn elapsed(e: &ValidatedEvidence) -> Option<u64> {
    ["dependencies","full_suite","release_build"].iter().try_fold(0u64, |sum,key|
        sum.checked_add(e.step_times_ms.get(*key)?.as_u64()?))
}

pub(super) fn last(db: &Store, r: &Record) -> Option<String> {
    for recent in db.history(Some(&r.plan.run.project), super::super::store::History::Build).ok()? {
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
