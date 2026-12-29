//! Explicit terminal-only final decisions. Never registered as model tools.
use super::{
    super::{Status, Workbench, WorkbenchOp},
    *,
};
use crate::{
    aether::{cloud_policy, Aether, Op, ToolOutcome},
    collector::now_ms,
    persistence::Memory,
};
use serde_json::json;
use std::path::Path;

#[cfg(test)]
mod tests;

struct DecisionLock(std::fs::File);

impl DecisionLock {
    fn acquire(file: std::fs::File) -> Result<Self, String> {
        file.try_lock().map_err(|_| "hay otra decisión en curso")?;
        Ok(Self(file))
    }
}

impl Drop for DecisionLock {
    fn drop(&mut self) {
        // A concurrent fork may keep the open file description alive after
        // this decision ends. Release it explicitly, including on early returns.
        let _ = self.0.unlock();
    }
}

fn diff_choice(items: &str) -> Result<(), String> {
    if items.contains(',') {
        return Err("/diff: selecciona una sola pista".into());
    }
    Ok(())
}

fn intent(branch: &str, base: &str, attempts: &[Attempt], commit: &str) -> serde_json::Value {
    let selected: Vec<_> = attempts
        .iter()
        .map(|a| json!({"track":a.track,"attempt":a.id,"sha":a.head}))
        .collect();
    json!({"branch":branch,"base":base,"commit":commit,"selected":selected})
}

fn resume(
    receipt: &serde_json::Value,
    branch: &str,
    base: &str,
    attempts: &[Attempt],
) -> Result<String, String> {
    let sha = receipt["commit"].as_str().ok_or("integración sin SHA")?;
    if *receipt != intent(branch, base, attempts, sha) {
        return Err("hay una integración pendiente; repite la selección original".into());
    }
    Ok(sha.to_owned())
}

fn pending(n: &Night) -> bool {
    n.integration.is_some() && !n.tracks.iter().any(|t| t.status == "accepted")
}

// Only a positively observed, unrelated advance can retire an intent.
// The same observation is required again under the cross-process decision lock.
fn unpublished_drift(w: &Workbench, n: &Night) -> Result<String, String> {
    let repo = Path::new(&w.repo);
    let tip = trees::tip(repo, &w.base_branch)?;
    let receipt = n.integration.as_ref().ok_or("sin integración")?;
    let joint = receipt["commit"].as_str().ok_or("falta el SHA conjunto")?;
    if tip == n.grant.base_sha || trees::contains(repo, &tip, joint)? {
        return Err("hay una integración pendiente; repite /merge".into());
    }
    Ok(tip)
}

fn is_valid_sha(sha: &str) -> bool {
    matches!(sha.len(), 40 | 64) && sha.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_inspectable_stage(stage: &str) -> bool {
    matches!(
        stage,
        "delivered"
            | "implemented_pending_verification"
            | "verified"
            | "partial"
            | "reviewed"
            | "accepted"
            | "rejected"
            | "no_gain"
    )
}

fn collect_unique(primary: &[String], secondary: &[String]) -> Vec<String> {
    let mut out = primary.to_vec();
    for item in secondary {
        if !out.contains(item) {
            out.push(item.clone());
        }
    }
    out
}

fn night_diff_row(
    raw: &str,
    w: &Workbench,
    n: &Night,
    a: &Attempt,
    diff: &str,
    candidate: Option<&Candidate>,
    merged: Option<&str>,
) -> serde_json::Value {
    let track = n.tracks.iter().find(|t| t.id == a.track);
    let state = candidate
        .map(|c| c.stage.as_str())
        .unwrap_or(a.state.as_str());
    let turn_state = candidate
        .and_then(|c| c.turn_state)
        .or(a.turn_state)
        .or_else(|| match a.state.as_str() {
            "ok" => Some(TurnState::Finished),
            "timed_out" => Some(TurnState::TimedOut),
            "blocked" => Some(TurnState::Blocked),
            "uncertain" => Some(TurnState::Uncertain),
            "interrupted_clean" => Some(TurnState::Interrupted),
            _ => None,
        });
    let goal_state = candidate
        .map(|c| c.goal_state)
        .filter(|g| *g != GoalState::Pending)
        .or_else(|| a.goal_state.filter(|g| *g != GoalState::Pending))
        .or_else(|| track.map(|t| t.goal_state))
        .unwrap_or_default();
    let verification_state = candidate
        .map(|c| c.verification_state)
        .filter(|v| *v != VerificationState::Unverified)
        .or_else(|| {
            a.verification_state
                .filter(|v| *v != VerificationState::Unverified)
        })
        .or_else(|| track.map(|t| t.verification_state))
        .unwrap_or_default();
    let is_current_candidate = candidate.is_some_and(|c| {
        track.is_some_and(|t| {
            t.last.as_deref() == Some(c.id.as_str())
                || t.latest_candidate.as_deref() == Some(c.id.as_str())
        })
    });
    let track_verified = track.map(|t| t.verified_items.as_slice()).unwrap_or(&[]);
    let track_pending_v = track
        .map(|t| t.pending_verifications.as_slice())
        .unwrap_or(&[]);
    let redact_list = |items: Vec<String>| -> Vec<String> {
        items
            .into_iter()
            .map(|item| n.redact_evidence(&item))
            .collect()
    };
    let verified_items = redact_list(if let Some(c) = candidate {
        let base = if !c.verified_items.is_empty() {
            c.verified_items.as_slice()
        } else {
            a.verified_items.as_slice()
        };
        if is_current_candidate || base.is_empty() {
            collect_unique(base, track_verified)
        } else {
            base.to_vec()
        }
    } else if !a.verified_items.is_empty() {
        collect_unique(&a.verified_items, track_verified)
    } else {
        track_verified.to_vec()
    });
    let pending_verifications = redact_list(if let Some(c) = candidate {
        let base = if !c.pending_verifications.is_empty() {
            c.pending_verifications.as_slice()
        } else {
            a.pending_verifications.as_slice()
        };
        if is_current_candidate || base.is_empty() {
            collect_unique(base, track_pending_v)
        } else {
            base.to_vec()
        }
    } else if !a.pending_verifications.is_empty() {
        collect_unique(&a.pending_verifications, track_pending_v)
    } else {
        track_pending_v.to_vec()
    });
    let pending_items = redact_list(
        track
            .map(|t| t.pending_items.clone())
            .unwrap_or_default(),
    );
    let design_improvements = redact_list(
        track
            .map(|t| t.design_improvements.clone())
            .unwrap_or_default(),
    );
    let round = if a.round > 0 { a.round } else { n.round };
    let origin = track
        .map(|t| t.origin.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("user");
    json!({
        "mission": raw,
        "slug": raw,
        "branch": a.branch,
        "worktree": a.path,
        "base": w.base_branch,
        "diff": crate::assistant::redact(diff),
        "state": state,
        "merged": merged,
        "into": w.base_branch,
        "turnState": turn_state,
        "goalState": goal_state,
        "verificationState": verification_state,
        "verifiedItems": verified_items,
        "pendingVerifications": pending_verifications,
        "pendingItems": pending_items,
        "designImprovements": design_improvements,
        "round": round,
        "origin": origin,
    })
}

#[derive(Clone)]
pub(in crate::aether) struct Selection {
    pub id: String,
    pub revision: u64,
    pub merge: bool,
    pub cloud: bool,
    drift: Option<String>,
    inspect_candidate: Option<String>,
    pub tracks: Vec<String>,
    pub attempts: Vec<Attempt>,
    pub card: String,
}

fn selection(w: &Workbench, items: &str, merge: bool, inspect: bool) -> Result<Selection, String> {
    if items.split(',').any(|item| item.contains(':')) {
        return Err("resuelve cada encargo nocturno por separado".into());
    }
    if inspect {
        diff_choice(items)?;
    }
    let n = w.night.as_ref().ok_or("no es un encargo de pistas")?;
    let decidable = w.status.is_final() || (!n.grant.cloud && w.status == Status::Paused);
    if (!inspect && !decidable)
        || n.attempts
            .iter()
            .any(|a| matches!(a.state.as_str(), "running" | "launching"))
    {
        return Err("el encargo no ha terminado de reconciliar sus intentos".into());
    }
    if merge && !inspect && n.base_moved {
        return Err("la base se movió; revisa las pistas sin integrar".into());
    }
    let mut out = Selection {
        id: w.id.clone(),
        revision: n.revision,
        merge,
        cloud: n.grant.cloud,
        drift: None,
        inspect_candidate: None,
        tracks: vec![],
        attempts: vec![],
        card: format!(
            "{} · {} · {} @ {}",
            w.id, w.repo, w.base_branch, n.grant.base_sha
        ),
    };
    for item in items.split(',') {
        let (id, sha) = item
            .split_once('@')
            .map_or((item, None), |(id, sha)| (id, Some(sha)));
        let t = n
            .tracks
            .iter()
            .find(|t| t.id == id)
            .ok_or("pista desconocida")?;
        if out.tracks.contains(&t.id)
            || (!inspect && matches!(t.status.as_str(), "accepted" | "rejected"))
        {
            return Err("pista repetida o ya decidida".into());
        }
        out.tracks.push(t.id.clone());
        if inspect {
            let find_candidate = |cid: &str| {
                n.candidates
                    .iter()
                    .find(|c| c.id == cid && c.track == id && is_inspectable_stage(&c.stage))
            };
            let picked_candidate = match sha {
                Some(s) => n
                    .candidates
                    .iter()
                    .rev()
                    .find(|c| c.track == id && is_inspectable_stage(&c.stage) && c.sha == s),
                None => t
                    .last
                    .as_deref()
                    .and_then(find_candidate)
                    .or_else(|| t.latest_candidate.as_deref().and_then(find_candidate))
                    .or_else(|| {
                        n.candidates
                            .iter()
                            .rev()
                            .find(|c| c.track == id && is_inspectable_stage(&c.stage))
                    }),
            };
            if let Some(c) = picked_candidate {
                let a = n
                    .attempts
                    .iter()
                    .find(|a| a.id == c.attempt)
                    .ok_or("sin entrega registrada")?;
                let commit_sha = if is_valid_sha(&c.sha) {
                    Some(c.sha.as_str())
                } else {
                    a.head.as_deref().filter(|h| is_valid_sha(h))
                }
                .ok_or("sin entrega registrada")?;
                let mut att = a.clone();
                att.head = Some(commit_sha.to_owned());
                out.inspect_candidate = Some(c.id.clone());
                out.card.push_str(&format!(
                    "\n{} · {} · {}\n{}",
                    t.id, att.branch, commit_sha, c.diff_stat
                ));
                out.attempts.push(att);
            } else {
                let uncertain = n.attempts.iter().rev().find(|a| {
                    a.track == id
                        && a.state == "uncertain"
                        && sha.map_or_else(
                            || a.head.as_deref().is_some_and(is_valid_sha),
                            |s| is_valid_sha(s) && a.head.as_deref() == Some(s),
                        )
                });
                let a = uncertain.ok_or("no hay un candidato revisado con ese SHA")?;
                out.card.push_str(&format!(
                    "\n{} · {} · {} (uncertain)",
                    t.id,
                    a.branch,
                    a.head.as_deref().unwrap()
                ));
                out.attempts.push(a.clone());
            }
        } else if merge {
            let c = n
                .candidates
                .iter()
                .find(|c| {
                    c.track == id
                        && c.stage == "reviewed"
                        && sha.map_or(t.last.as_ref() == Some(&c.id), |s| s == c.sha)
                })
                .ok_or("no hay un candidato revisado con ese SHA")?;
            let a = n
                .attempts
                .iter()
                .find(|a| a.id == c.attempt && a.head.as_ref() == Some(&c.sha) && a.state == "ok")
                .ok_or("sin entrega registrada")?;
            out.card.push_str(&format!(
                "\n{} · {} · {}\n{}",
                t.id, a.branch, c.sha, c.diff_stat
            ));
            let pending_checks = collect_unique(&c.pending_verifications, &t.pending_verifications);
            if !pending_checks.is_empty() {
                out.card.push_str(&format!(
                    "\nAviso ({}): quedan verificaciones finales pendientes declaradas: {}",
                    t.id,
                    pending_checks.join("; ")
                ));
            }
            out.attempts.push(a.clone());
        } else {
            if sha.is_some() {
                return Err("descarta la pista completa, sin @SHA".into());
            }
            for a in n.attempts.iter().filter(|a| a.track == id) {
                if !a.path.exists() {
                    continue;
                }
                let clean_interrupted = a.state == "interrupted_clean"
                    && a.head.as_deref() == Some(a.base.as_str());
                if !clean_interrupted
                    && (a.state == "uncertain"
                        || a.state == "interrupted_clean"
                        || a.head.is_none())
                {
                    return Err(format!(
                        "revisa manualmente el intento sin reconciliar {}",
                        a.id
                    ));
                }
                out.card.push_str(&format!(
                    "\n{} · {} · {} · {}",
                    id,
                    a.branch,
                    a.path.display(),
                    a.head.as_deref().unwrap()
                ));
                out.attempts.push(a.clone());
            }
        }
    }
    if !inspect && pending(n) {
        if !merge {
            let tip = unpublished_drift(w, n)?;
            out.card.push_str(&format!("\nLa base avanzó a {}. Se anulará la integración pendiente no publicada. Se descartarán solo las pistas elegidas, sin tocar la base.",&tip[..12]));
            out.drift = Some(tip);
            return Ok(out);
        }
        let sha = resume(
            n.integration.as_ref().unwrap(),
            &w.base_branch,
            &n.grant.base_sha,
            &out.attempts,
        )?;
        out.card.push_str(&format!(
            "\nReanudar la integración ya verificada en {sha}. Sin push."
        ));
    } else if n.grant.cloud && !inspect {
        if merge && out.attempts.len() != 1 {
            return Err("Cloud: selecciona un solo lote para revisión".into());
        }
        out.card.push_str(if merge {
            "\nTransferir a la cola Cloud para revisión humana. Sin abrir PR, integrar ni promover."
        } else {
            "\nEliminar también las fuentes y lotes temporales de Cloud si el recibo sigue vigente."
        });
        for a in &out.attempts {
            if n.candidates.iter().any(|c| c.attempt == a.id) {
                out.card.push_str(&format!(
                    "\n{} · {} · aether-cloud/{}",
                    n.grant.scope["repository"], a.branch, a.key
                ));
            }
        }
    } else if merge && !inspect {
        out.card.push_str(&format!(
            "\nSe verificará el conjunto con {:?} antes de avanzar la base. Se limpiarán los worktrees integrados sin cambios locales. Sin push.",
            n.grant.checks
        ));
    }
    Ok(out)
}

impl Aether {
    pub(in crate::aether) fn night_decision(&self, raw: &str, action: &str) -> ToolOutcome {
        let prepare = || -> Result<ToolOutcome, String> {
            let (id, items) = raw.split_once(':').ok_or("usa encargo:pista")?;
            if id.contains(',') || items.contains(':') {
                return Err("resuelve cada encargo nocturno por separado".into());
            }
            let m = self.assistant.memory().ok_or("sin almacenamiento")?;
            let w = m.workbench_load(id)?.ok_or("encargo desconocido")?;
            self.mission_repo_allowed(Path::new(&w.repo))?;
            let mut choice = selection(
                &w,
                items,
                action != "discard_mission",
                action == "mission_status",
            )?;
            if action == "mission_status" {
                let n = w.night.as_ref().unwrap();
                let a = choice.attempts.first().ok_or("sin entrega")?;
                let diff = trees::diff(
                    Path::new(&w.repo),
                    &n.grant.base_sha,
                    a.head.as_deref().unwrap(),
                    false,
                )?;
                let candidate = choice
                    .inspect_candidate
                    .as_deref()
                    .and_then(|cid| n.candidates.iter().find(|c| c.id == cid))
                    .or_else(|| n.candidates.iter().rev().find(|c| c.attempt == a.id));
                if candidate.is_none() && a.state != "uncertain" {
                    return Err("sin candidato".into());
                }
                let mut merged = None;
                if candidate.is_some_and(|c| c.stage == "accepted") {
                    merged = n
                        .integration
                        .as_ref()
                        .and_then(|r| r["commit"].as_str())
                        .or(a.head.as_deref());
                } else if pending(n) {
                    let receipt = n.integration.as_ref().unwrap();
                    if receipt["selected"]
                        .as_array()
                        .is_some_and(|rows| rows.iter().any(|r| r["attempt"] == a.id))
                    {
                        let tip = trees::tip(Path::new(&w.repo), &w.base_branch)?;
                        if receipt["commit"] == tip
                            || (tip != n.grant.base_sha
                                && trees::contains(
                                    Path::new(&w.repo),
                                    &tip,
                                    receipt["commit"].as_str().ok_or("falta el SHA conjunto")?,
                                )?)
                        {
                            merged = receipt["commit"].as_str();
                        } else if tip != n.grant.base_sha {
                            return Err("integración pendiente con base desplazada".into());
                        }
                    }
                }
                let row = night_diff_row(raw, &w, n, a, &diff, candidate, merged);
                return Ok(ToolOutcome::Result(json!({"rows":[row]}).to_string()));
            }
            if choice.merge && !choice.cloud && cloud_policy::git_only(Some(&m), Path::new(&w.repo))
            {
                return Err("git-only: promoción exclusivamente externa".into());
            }
            let danger = if choice.merge {
                vec![]
            } else {
                vec!["Eliminar las ramas y los worktrees de estas pistas".to_owned()]
            };
            let n = w.night.as_ref().ok_or("sin contrato")?;
            choice.card = n.redact_evidence(&choice.card);
            Ok(self.ask_op(Op::Workbench(Box::new(WorkbenchOp::Decide(choice))), danger))
        };
        prepare().unwrap_or_else(|e| self.refuse(action, &e))
    }

    pub(in crate::aether) fn night_apply(
        &self,
        m: &Memory,
        s: &Selection,
    ) -> Result<String, String> {
        // A per-grant lock serializes decisions across TUIs without blocking
        // the global coordinator through a network roundtrip or a benchmark.
        let report_dir = self.workbenches.report_dir().ok_or("sin directorio")?;
        let lock = std::fs::File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(report_dir.join(format!("{}.decision.lock", s.id)))
            .map_err(|e| e.to_string())?;
        let _decision = DecisionLock::acquire(lock)?;
        let mut w = m.workbench_load(&s.id)?.ok_or("encargo desconocido")?;
        let repo_path = w.repo.clone();
        let repo = Path::new(&repo_path);
        self.mission_repo_allowed(repo)?;
        let n = w.night.as_ref().ok_or("sin contrato")?;
        // The first CAS advances exactly one revision without changing candidates.
        // A repeated confirmation must still match the complete durable receipt below.
        let retry = pending(n) && s.merge && s.revision.checked_add(1) == Some(n.revision);
        if !(w.status.is_final()
            || (!n.grant.cloud
                && w.status == Status::Paused
                && !n
                    .attempts
                    .iter()
                    .any(|a| matches!(a.state.as_str(), "running" | "launching"))))
            || (n.revision != s.revision && !retry)
        {
            return Err("la selección ha caducado".into());
        }
        if pending(n) && !s.merge {
            let tip = unpublished_drift(&w, n)?;
            if s.drift.as_ref() != Some(&tip) {
                return Err("la base cambió desde la confirmación".into());
            }
            m.night_abandon_unpublished(&mut w, &tip, now_ms())?;
            self.write_report(m, &w);
        }
        let n = w.night.as_ref().ok_or("sin contrato")?;
        let g = &n.grant;
        let mut result = String::new();
        if s.merge {
            if !s.tracks.iter().eq(s.attempts.iter().map(|a| &a.track)) {
                return Err("las pistas no coinciden con la selección".into());
            }
            if g.cloud {
                let [a] = s.attempts.as_slice() else {
                    return Err("Cloud: solo una pista por lote".into());
                };
                trees::inspect(repo, a, a.head.as_deref(), true)?;
                trees::independent(
                    repo,
                    &a.track,
                    a.head.as_deref().ok_or("sin SHA")?,
                    &n.attempts,
                )?;
                return self.night_cloud_review(&w, a);
            }
            if cloud_policy::git_only(Some(m), repo) {
                return Err("no se permite la integración local".into());
            }
            for a in &s.attempts {
                trees::independent(
                    repo,
                    &a.track,
                    a.head.as_deref().ok_or("sin SHA")?,
                    &n.attempts,
                )?;
            }
            let until = now_ms().saturating_add(g.timeout_ms);
            let dir = self
                .workbenches
                .report_dir()
                .ok_or("sin directorio")?
                .join(&w.id)
                .join("combined");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let performance = n
                .tracks
                .iter()
                .any(|t| s.tracks.contains(&t.id) && t.category == "performance");
            let mut check = |baseline: &Path, tree: &Path, sha: &str| {
                let category = if performance { "performance" } else { "goal" };
                let stats =
                    verify::measure(g, baseline, tree, sha, category, &dir, until, &|| {
                        now_ms() >= until || self.stop.load(std::sync::atomic::Ordering::SeqCst)
                    })?;
                if stats.no_gain {
                    return Err("El conjunto no acredita mejora de rendimiento".into());
                }
                Ok(())
            };
            let base = g.base_sha.clone();
            let reconciling = pending(n);
            let commit = if let Some(receipt) = &n.integration {
                resume(receipt, &w.base_branch, &base, &s.attempts)?
            } else {
                let sha = trees::prepare(repo, &w.base_branch, &base, &s.attempts, &mut check)?;
                let receipt = intent(&w.base_branch, &base, &s.attempts, &sha);
                w.night.as_mut().unwrap().integration = Some(receipt);
                m.night_save(&mut w, now_ms())?;
                sha
            };
            let tip = trees::tip(repo, &w.base_branch)?;
            if reconciling && tip != base && tip != commit && trees::contains(repo, &tip, &commit)?
            {
                // This is a journal-only acknowledgement of an already published
                // joint, not authority to advance or rewrite the new tip.
                if trees::tip(repo, &w.base_branch)? != tip {
                    return Err("la base se movió".into());
                }
            } else {
                trees::publish(repo, &w.base_branch, &base, &s.attempts, &commit)?;
            }
            result.push_str(&format!("Integración verificada en {commit}. Sin push."));
        } else {
            for a in &s.attempts {
                if !a.path.exists() {
                    continue;
                }
                trees::inspect(
                    repo,
                    a,
                    a.head.as_deref(),
                    a.head.as_deref() != Some(a.base.as_str()),
                )?;
            }
            if g.cloud {
                result.push_str(&self.night_cloud_discard(&w, &s.attempts)?);
                result.push(' ');
            }
            for a in &s.attempts {
                if !a.path.exists() {
                    continue;
                }
                trees::discard(repo, a)?;
            }
            result.push_str("Pistas descartadas; se conservan el informe y la auditoría.");
        }
        let n = w.night.as_mut().ok_or("sin contrato")?;
        let stage = if s.merge { "accepted" } else { "rejected" };
        for c in &mut n.candidates {
            if if s.merge {
                s.attempts.iter().any(|a| a.id == c.attempt)
            } else {
                s.tracks.contains(&c.track)
            } {
                c.stage = stage.into();
            }
        }
        for t in &mut n.tracks {
            if s.tracks.contains(&t.id) {
                t.status = stage.into();
                t.last = n
                    .candidates
                    .iter()
                    .find(|c| c.track == t.id && c.stage == "accepted")
                    .map(|c| c.id.clone());
                t.reason = result.clone();
            }
        }
        m.night_save(&mut w, now_ms())?;
        self.write_report(m, &w);
        if s.merge {
            for a in &w.night.as_ref().unwrap().attempts {
                if !s.tracks.contains(&a.track) || a.state != "ok" || !a.path.exists() {
                    continue;
                }
                if let Err(e) = trees::cleanup_integrated(Path::new(&w.repo), &w.base_branch, a) {
                    result.push_str(&format!("\nSe conserva {}: {e}", a.path.display()));
                }
            }
        }
        Ok(result)
    }
}
