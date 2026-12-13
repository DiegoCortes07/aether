//! Read-only evidence for two missions that share a task. This is a comparison aid, not an acceptance reviewer:
//! it reports bounded patches and observable verification/integration state, and leaves requirement compliance open.

use crate::aether::dispatch::diff;
use crate::aether::dispatch::tools::{completion_evidence, read_changes, Mission};
use crate::aether::{workspace, Aether};
use serde_json::{json, Value};
use std::collections::BTreeSet;

const PATCH_FILES: usize = 3;
const PATCH_CHANGED_LINES: usize = 12;
const PATCH_CHARS: usize = 1_200;
const EVIDENCE_CHARS: usize = 1_000;

use crate::aether::dispatch::comparison_verdict::{
    review_is_current, verdict_for, AcceptanceAssessment, CandidateFacts,
};

/// Compare exactly two in-memory mission records. No persistence is consulted and no integration or discard action is
/// offered. Acceptance remains explicitly unassessed until an independent reviewer supplies that evidence.
pub(crate) fn compare(aether: &Aether, missions: [Option<&Mission>; 2], acceptance: &str) -> Value {
    compare_with_assessments(aether, missions, acceptance, [None, None])
}

/// Internal extension point for the future reviewer integration; no reviewer is launched here.
pub(crate) fn compare_with_assessments(
    aether: &Aether,
    missions: [Option<&Mission>; 2],
    acceptance: &str,
    reviews: [Option<&AcceptanceAssessment>; 2],
) -> Value {
    let [a, b] = [
        candidate(aether, missions[0], acceptance, reviews[0]),
        candidate(aether, missions[1], acceptance, reviews[1]),
    ];
    let facts = [a.1, b.1];
    json!({
        "verdict": verdict_for(facts),
        "candidates": [a.0, b.0],
    })
}

fn candidate(
    aether: &Aether,
    mission: Option<&Mission>,
    acceptance: &str,
    review: Option<&AcceptanceAssessment>,
) -> (Value, CandidateFacts) {
    let Some(mission) = mission else {
        return unobserved_candidate();
    };
    let plan = &mission.request.plan;
    if plan.is_folder() {
        return (
            json!({
                "evidence": "Sin worktree Git: no hay diff aislado. Criterios: no evaluados; falta revisión independiente.",
                "patch": "No hay parche verificable.",
            }),
            unknown_facts(),
        );
    }
    let changes = match read_changes(plan) {
        Ok(changes) => changes,
        Err(why) => {
            return (
                json!({
                    "evidence": format!("No se pudo leer el worktree registrado: {}. Criterios no evaluados.", crate::assistant::clean(&why, EVIDENCE_CHARS)),
                    "patch": "Diff no observado; no se infiere que esté vacío.",
                }),
                unknown_facts(),
            )
        }
    };
    let (base, conflict_state) = base_evidence(aether, plan);
    let review_is_applicable = mission.settled.is_some()
        && mission.failed.is_none()
        && !mission.discarded
        && mission.merged.is_none()
        && !changes.truncated
        && changes.uncommitted.is_empty()
        && !changes.committed.is_empty()
        && conflict_state == Some(false);
    let acceptance_review = review.filter(|r| {
        review_is_applicable && review_is_current(r, changes.head.as_deref(), acceptance)
    });
    let mut facts = mission_facts_with_changes(mission, Some(&changes), acceptance_review);
    let patch = patch_for(plan, &changes);
    let acceptance_note = if acceptance.trim().is_empty() {
        "Criterios: no disponibles; sin evaluación.".to_owned()
    } else {
        format!(
            "Criterios: sin evaluar (pendiente revisión independiente): {}",
            crate::assistant::clean(acceptance, 220)
        )
    };
    facts.base_status_known = conflict_state.is_some();
    facts.base_conflict = conflict_state.unwrap_or(true);
    let files = diff::summary(&changes, &plan.commit_base, 4);
    let verification = match facts.verification.as_str() {
        "full_passed" => "recibo completo aprobado",
        "failed" if facts.full_failure => "recibo completo fallido",
        "failed" => "fallo registrado",
        "quick_only" => "solo recibo rápido",
        "full_incomplete" => "recibo incompleto",
        _ => "sin recibo aplicable",
    };
    let settled = if facts.settled_clean {
        "misión finalizada; cambios confirmados y árbol limpio"
    } else {
        "misión no evaluable o cambios pendientes"
    };
    let acceptance_note = acceptance_review.map_or(acceptance_note, |r| {
        format!(
            "Revisión de criterios ({}): {}",
            r.outcome.label(),
            crate::assistant::clean(&r.reasons.join("; "), 220)
        )
    });
    (
        json!({
            "evidence": crate::assistant::clean(&format!("{settled}; {files}; verificación: {verification}; {base}; {acceptance_note}"), EVIDENCE_CHARS),
            "patch": patch,
        }),
        facts,
    )
}

fn mission_facts_with_changes(
    mission: &Mission,
    changes: Option<&diff::MissionDiff>,
    review: Option<&AcceptanceAssessment>,
) -> CandidateFacts {
    let evidence =
        changes.map(|changes| completion_evidence(&mission.request.plan, Some(changes), false));
    let verification = evidence
        .as_ref()
        .and_then(|v| v["verification"].as_str())
        .unwrap_or("unobserved")
        .to_owned();
    let receipt = evidence.as_ref().and_then(|v| v["receipt"].as_object());
    let full_failure = verification == "failed"
        && receipt.is_some_and(|r| {
            r.get("level").and_then(Value::as_str) == Some("full")
                && r.get("completeRun").and_then(Value::as_bool) == Some(true)
                && r.get("passed").and_then(Value::as_bool) == Some(false)
        });
    let settled_clean = mission.settled.is_some()
        && mission.failed.is_none()
        && !mission.discarded
        && mission.merged.is_none()
        && changes
            .is_some_and(|d| !d.truncated && d.uncommitted.is_empty() && !d.committed.is_empty());
    CandidateFacts {
        verification,
        full_failure,
        acceptance: review.map(|r| r.outcome),
        settled_clean,
        observable_changes: changes.is_some_and(|d| !d.truncated && !d.is_empty()),
        base_status_known: false,
        base_conflict: true,
    }
}

fn unknown_facts() -> CandidateFacts {
    CandidateFacts {
        verification: "unobserved".into(),
        full_failure: false,
        acceptance: None,
        settled_clean: false,
        observable_changes: false,
        base_status_known: false,
        base_conflict: true,
    }
}

fn unobserved_candidate() -> (Value, CandidateFacts) {
    (
        json!({ "evidence": "Misión no observada; no hay evidencia para evaluarla.", "patch": "Sin diff observado." }),
        unknown_facts(),
    )
}

fn base_evidence(
    aether: &Aether,
    plan: &crate::aether::dispatch::worktree::Plan,
) -> (String, Option<bool>) {
    let Some(base) = plan.source_branch.as_deref() else {
        return (
            "conflictos frente a base: no evaluados (rama de origen desconocida)".into(),
            None,
        );
    };
    match crate::aether::worktree_tools::probe_conflicts(
        &*aether.runner,
        &plan.repo,
        &plan.branch,
        base,
    ) {
        Ok(files) if files.is_empty() => (
            format!("conflictos frente a {base}: ninguno observado por merge-tree"),
            Some(false),
        ),
        Ok(files) => {
            let safe: Vec<String> = files
                .iter()
                .filter(|path| {
                    matches!(
                        crate::aether::edit::paths::classify_write_path(
                            &plan.repo,
                            std::path::Path::new(path)
                        ),
                        crate::aether::edit::paths::PathGuard::Ok
                    )
                })
                .take(4)
                .map(|path| crate::assistant::clean(path, 80))
                .collect();
            if safe.is_empty() {
                (
                    format!("conflictos frente a {base}: observados; rutas protegidas omitidas"),
                    Some(true),
                )
            } else {
                (
                    format!(
                        "conflictos frente a {base}: {} ({})",
                        safe.join(", "),
                        if files.len() > safe.len() {
                            "lista recortada"
                        } else {
                            "observados"
                        }
                    ),
                    Some(true),
                )
            }
        }
        Err(_) => (
            format!("conflictos frente a {base}: no se pudieron comprobar"),
            None,
        ),
    }
}

fn patch_for(
    plan: &crate::aether::dispatch::worktree::Plan,
    changes: &diff::MissionDiff,
) -> String {
    if changes.truncated {
        return "Vista de cambios recortada; el parche no es completo.".into();
    }
    if changes.is_empty() {
        return "Sin cambios observados respecto a la base.".into();
    }

    let mut paths = BTreeSet::new();
    paths.extend(changes.committed.iter().map(|change| change.path.clone()));
    paths.extend(changes.uncommitted.iter().map(|(path, _)| path.clone()));
    let runner = workspace::SystemRunner;
    let mut output = String::new();
    let total_paths = paths.len();
    for path in paths.iter().take(PATCH_FILES) {
        let target = std::path::Path::new(path);
        if !matches!(
            crate::aether::edit::paths::classify_write_path(&plan.path, target),
            crate::aether::edit::paths::PathGuard::Ok
        ) {
            append_bounded(&mut output, "Archivo omitido por protección de ruta\n");
            continue;
        }
        match crate::file_diff::diff_whole(
            &runner,
            &plan.path.to_string_lossy(),
            path,
            Some(&plan.commit_base),
        ) {
            Ok(diff) if matches!(diff.state, "modified" | "added" | "deleted" | "untracked") => {
                append_file_patch(&mut output, &diff);
            }
            Ok(diff) => append_bounded(
                &mut output,
                &format!(
                    "{}: parche omitido ({})\n",
                    crate::assistant::clean(&diff.path, 100),
                    diff.state
                ),
            ),
            Err(why) => append_bounded(
                &mut output,
                &format!(
                    "{}: no se pudo leer ({})\n",
                    crate::assistant::clean(path, 100),
                    crate::assistant::clean(&why, 100)
                ),
            ),
        }
    }
    if total_paths > PATCH_FILES {
        append_bounded(
            &mut output,
            &format!(
                "… {} archivos más no mostrados.\n",
                total_paths - PATCH_FILES
            ),
        );
    }
    if output.is_empty() {
        "No se pudo producir un parche de texto seguro.".into()
    } else {
        output
    }
}

fn append_file_patch(output: &mut String, diff: &crate::file_diff::FileDiff) {
    append_bounded(
        output,
        &format!(
            "--- {} (+{} -{}) ---\n",
            crate::assistant::clean(&diff.path, 100),
            diff.additions,
            diff.deletions
        ),
    );
    let mut shown = 0;
    let mut truncated = diff.truncated;
    for line in diff.hunks.iter().flat_map(|hunk| hunk.lines.iter()) {
        if line.kind == "ctx" {
            continue;
        }
        if shown >= PATCH_CHANGED_LINES {
            truncated = true;
            break;
        }
        let sign = match line.kind {
            "add" => "+",
            "del" => "-",
            "meta" => "\\",
            _ => " ",
        };
        append_bounded(
            output,
            &format!("{sign}{}\n", crate::assistant::clean(&line.text, 180)),
        );
        shown += 1;
    }
    if truncated {
        append_bounded(output, "… parche recortado.\n");
    }
}

fn append_bounded(output: &mut String, text: &str) {
    let remaining = PATCH_CHARS.saturating_sub(output.chars().count());
    if remaining == 0 {
        if !output.ends_with('…') {
            output.pop();
            output.push('…');
        }
        return;
    }
    let len = text.chars().count();
    if len > remaining {
        output.extend(text.chars().take(remaining.saturating_sub(1)));
        if remaining > 0 {
            output.push('…');
        }
    } else {
        output.push_str(text);
    }
}

#[cfg(test)]
mod tests;
