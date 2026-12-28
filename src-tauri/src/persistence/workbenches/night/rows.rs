//! Stable, workbench-scoped identities. Never replace/delete history on update.
use super::{unavailable, Night, Transaction, Workbench, INVALID};
use rusqlite::params;
use std::collections::HashSet;

fn unique<'a>(ids: impl Iterator<Item = &'a str>) -> Result<(), String> {
    let mut seen = HashSet::new();
    for id in ids {
        if id.is_empty() || !seen.insert(id) {
            return Err(INVALID.into());
        }
    }
    Ok(())
}

pub(super) fn sync(tx: &Transaction, w: &Workbench, n: &Night) -> Result<(), String> {
    unique(n.tracks.iter().map(|t| t.id.as_str()))?;
    unique(n.attempts.iter().map(|a| a.id.as_str()))?;
    unique(n.candidates.iter().map(|c| c.id.as_str()))?;
    unique(n.findings.iter().map(|f| f.id.as_str()))?;
    let g = &n.grant;
    let default_origin = if g.kind == "descubrimiento" {
        "discovered"
    } else {
        "user"
    };
    let mode = if g.mode == "encadenado" {
        "chained"
    } else {
        "independent"
    };
    for t in &n.tracks {
        let origin = if t.origin.is_empty() {
            default_origin
        } else {
            t.origin.as_str()
        };
        tx.execute(
            "INSERT INTO workbench_tracks VALUES (?,?,?,?,?,?,?,?,?,?,?,?)
            ON CONFLICT(workbench_id,track_id) DO UPDATE SET mini_spec_ref=excluded.mini_spec_ref,
            last_valid_candidate_id=excluded.last_valid_candidate_id,
            budget_iterations=excluded.budget_iterations, status=excluded.status",
            params![
                w.id,
                t.id,
                mode,
                origin,
                t.category,
                t.title,
                g.original,
                t.spec.as_ref().map(ToString::to_string),
                g.base_sha,
                t.last,
                t.budget,
                t.status
            ],
        )
        .map_err(unavailable)?;
    }
    for a in &n.attempts {
        let e = g.executors.get(a.executor).ok_or(INVALID)?;
        tx.execute("INSERT INTO workbench_attempts VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
            ON CONFLICT(workbench_id,attempt_id) DO UPDATE SET executor_version=excluded.executor_version,
            external_session_id=excluded.external_session_id,
            commit_head=excluded.commit_head, run_state=excluded.run_state, delivery_state=excluded.delivery_state,
            last_event_cursor=excluded.last_event_cursor",
            params![w.id,a.id,a.track,a.round,a.role,a.key,e.program,a.version,e.profile.as_ref().or(e.model.as_ref()),
                a.session,w.repo,a.path.to_str().ok_or(INVALID)?,a.branch,a.base,a.head,a.state,a.delivery,a.cursor]).map_err(unavailable)?;
    }
    for c in &n.candidates {
        let t = n.tracks.iter().find(|t| t.id == c.track).ok_or(INVALID)?;
        let valid = t.last.as_ref() == Some(&c.id) && c.stage != "rejected";
        tx.execute("INSERT INTO workbench_candidates VALUES (?,?,?,?,?,?,?,?,?,?,?)
            ON CONFLICT(workbench_id,candidate_id) DO UPDATE SET stage=excluded.stage,
            is_last_valid=excluded.is_last_valid, check_recipe_sha=excluded.check_recipe_sha,
            bench_before_json=excluded.bench_before_json, bench_after_json=excluded.bench_after_json",
            params![w.id,c.id,c.track,c.sha,c.parent,c.stage,valid,c.recipe_sha,c.before.to_string(),
                c.after.to_string(),c.created_ms]).map_err(unavailable)?;
    }
    for f in &n.findings {
        if !n
            .candidates
            .iter()
            .any(|c| c.id == f.candidate && c.track == f.track)
        {
            return Err(INVALID.into());
        }
        tx.execute(
            "INSERT INTO workbench_findings VALUES (?,?,?,?,?,?,?,?,?,?)
            ON CONFLICT(workbench_id,finding_id) DO UPDATE SET status=excluded.status,
            resolved_by_candidate_id=excluded.resolved_by_candidate_id",
            params![
                w.id,
                f.id,
                f.track,
                f.candidate,
                f.criterion,
                f.kind,
                f.severity,
                f.evidence,
                f.status,
                f.resolved_by
            ],
        )
        .map_err(unavailable)?;
    }
    Ok(())
}
