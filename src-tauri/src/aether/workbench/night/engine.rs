//! The only writer of live night transitions runs inside the headless workbench.
//! A successful turn alone never credits Git, a check, or a reviewer.
use super::super::{check_launch, Area, LaunchCheck, Status, Workbench};
use super::{schedule::Step, *};
use crate::{aether::Aether, collector::now_ms, model::Agent, persistence::Memory};
use serde_json::json;
mod pass;
use std::{fs, io::Write, path::Path};

/// Tests inject replies, never receipts, Git facts, checks or final decisions.
pub(crate) type Turn = fn(
    &Executor,
    &Path,
    &str,
    Option<&str>,
    Option<&[String; 2]>,
    bool,
    u64,
    &dyn Fn() -> bool,
    &mut dyn FnMut(&str, &str) -> Result<(), String>,
) -> Result<String, String>;

fn note(s: &str) -> String {
    crate::assistant::redact(s).chars().take(6000).collect()
}

fn record(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    f.write_all(bytes)
        .and_then(|_| f.sync_all())
        .map_err(|e| e.to_string())?;
    let mut p = f.metadata().map_err(|e| e.to_string())?.permissions();
    p.set_readonly(true);
    f.set_permissions(p).map_err(|e| e.to_string())
}

fn attempt(repo: &Path, branch: &str, step: &Step, round: u32) -> Result<Attempt, String> {
    let key = uuid::Uuid::new_v4().simple().to_string();
    let (path, branch) = trees::plan(repo, branch, &step.base, &key)?;
    Ok(Attempt {
        id: key.clone(),
        key,
        track: step.track.clone(),
        round,
        role: step.role.into(),
        executor: step.executor,
        base: step.base.clone(),
        path,
        branch,
        state: "launching".into(),
        delivery: "pending".into(),
        started_ms: now_ms(),
        ..Default::default()
    })
}

fn push_unavailable(n: &mut Night, executor: usize) {
    if !n.unavailable.contains(&executor) {
        n.unavailable.push(executor);
    }
}

fn deterministic_fallback_review(
    n: &Night,
    attempt: String,
    now: u64,
    summary: &str,
) -> RoundReview {
    let track_verdicts = n
        .tracks
        .iter()
        .filter(|t| t.open())
        .filter_map(|t| {
            let latest_evaluated_pending = n
                .candidates
                .iter()
                .rev()
                .find(|c| c.track == t.id)
                .is_some_and(|c| {
                    c.stage == "implemented_pending_verification" && c.evaluated_pending
                });
            let (action, reason) = if t.status == "implemented_pending_verification"
                && latest_evaluated_pending
            {
                (
                    "close",
                    if t.reason.is_empty() {
                        "implementada y evaluada; verificación pendiente para revisión humana"
                    } else {
                        t.reason.as_str()
                    },
                )
            } else if t.status == "implemented_pending_verification" {
                (
                    "verify",
                    if t.reason.is_empty() {
                        "verificación pendiente"
                    } else {
                        t.reason.as_str()
                    },
                )
            } else if t.status == "incomplete" {
                (
                    "continue",
                    if t.reason.is_empty() {
                        "continúa en la siguiente ronda"
                    } else {
                        t.reason.as_str()
                    },
                )
            } else {
                return None;
            };
            Some(TrackVerdict {
                track: t.id.clone(),
                goal_state: t.goal_state,
                verification_state: t.verification_state,
                action: action.into(),
                reason: reason.into(),
                pending_verifications: t.pending_verifications.clone(),
                pending_items: t.pending_items.clone(),
                design_improvements: t.design_improvements.clone(),
            })
        })
        .collect();
    RoundReview {
        round: n.current_round(),
        attempt,
        mode: "deterministic_fallback".into(),
        summary: summary.into(),
        track_verdicts,
        added_tracks: vec![],
        design_improvements: vec![],
        created_ms: now,
    }
}

impl Aether {
    fn night_policy(&self, m: &Memory, w: &Workbench) -> Result<(), String> {
        let repo = Path::new(&w.repo);
        self.mission_repo_allowed(repo)?;
        let g = &w.night.as_ref().ok_or("falta contrato")?.grant;
        if !g.target.is_local() {
            return Err("Compute 3.1: destino remoto no habilitado".into());
        }
        if g.cloud && self.night_scope(repo, &w.base_branch, &g.base_sha)? != g.scope {
            return Err("Cloud: concesión caducada".into());
        }
        if crate::aether::cloud_policy::git_only(Some(m), repo)
            && (!g.cloud || g.scope["external"] != true)
        {
            return Err("git-only: ejecución local bloqueada".into());
        }
        if let Some(why) = self.budget_gate_missions(repo, &[], false).exceeded {
            return Err(why);
        }
        Ok(())
    }

    fn permitted(&self, w: &mut Workbench, step: &Step) -> Result<(), String> {
        let n = w.night.as_ref().unwrap();
        let program = n.grant.executors[step.executor].program.clone();
        let agent = match program.as_str() {
            "codex" => Some(Agent::Codex),
            "claude" => Some(Agent::Claude),
            "agy" => Some(Agent::Agy),
            _ => None,
        };
        let used = agent
            .and_then(|a| self.quota_remaining().remaining(a))
            .map(|r| 100.0 - r);
        let category = n
            .tracks
            .iter()
            .find(|t| t.id == step.track)
            .map(|t| t.category.as_str());
        let area = match category {
            Some("performance") => Area::Rendimiento,
            Some("visual") => Area::Diseno,
            Some("feature") => Area::Features,
            _ => w
                .limits
                .areas
                .iter()
                .next()
                .copied()
                .unwrap_or(Area::Features),
        };
        let start = used.map(|u| u - w.observe_quota(&program, u));
        // Iterations gate edits, not checks or review of the last allowed commit.
        let limits = Limits {
            max_iterations: None,
            ..w.limits.clone()
        };
        check_launch(
            &limits,
            &LaunchCheck {
                iterations_done: w.iterations,
                started_ms: w.started_ms.unwrap_or(0),
                now_ms: now_ms(),
                area: Some(area),
                provider: Some(&program),
                used_now: used,
                used_at_start: start,
            },
        )
        .map_err(|e| e.text().to_string())
    }

    fn try_sync_return_requested(live: &Workbench, w: &mut Workbench) -> bool {
        if live.status != Status::Running {
            return false;
        }
        let (Some(live_n), Some(cur_n)) = (live.night.as_ref(), w.night.as_mut()) else {
            return false;
        };
        if live_n.return_requested_ms.is_some()
            && cur_n.return_requested_ms.is_none()
            && live_n.revision > cur_n.revision
            && live_n.attempts.len() <= cur_n.attempts.len()
            && live_n.tracks.len() <= cur_n.tracks.len()
            && live_n.candidates.len() <= cur_n.candidates.len()
            && live_n.round_reviews.len() <= cur_n.round_reviews.len()
            && live_n.integration == cur_n.integration
            && live_n
                .attempts
                .iter()
                .zip(&cur_n.attempts)
                .all(|(a, b)| a.id == b.id)
            && live_n
                .tracks
                .iter()
                .zip(&cur_n.tracks)
                .all(|(a, b)| a.id == b.id)
            && live_n
                .candidates
                .iter()
                .zip(&cur_n.candidates)
                .all(|(a, b)| a.id == b.id)
            && live_n
                .round_reviews
                .iter()
                .zip(&cur_n.round_reviews)
                .all(|(a, b)| a == b)
        {
            cur_n.return_requested_ms = live_n.return_requested_ms;
            cur_n.revision = live_n.revision;
            true
        } else {
            false
        }
    }

    pub(super) fn save_night_reconciling_return(
        &self,
        m: &Memory,
        w: &mut Workbench,
    ) -> Result<(), String> {
        match m.night_save(w, now_ms()) {
            Ok(()) => Ok(()),
            Err(err) if err.contains("el encargo cambió") => {
                if let Some(live) = m.workbench_load(&w.id)? {
                    if Self::try_sync_return_requested(&live, w) {
                        return m.night_save(w, now_ms());
                    }
                }
                Err(err)
            }
            Err(err) => Err(err),
        }
    }

    fn save_night(&self, m: &Memory, w: &mut Workbench) -> Result<(), String> {
        self.save_night_reconciling_return(m, w)?;
        self.write_report(m, w);
        Ok(())
    }

    pub(crate) fn night_run(&self, m: &Memory, mut w: Workbench, turn: Turn) -> Result<(), String> {
        let repo = PathBuf::from(&w.repo);
        let g = {
            let n = w
                .night
                .as_mut()
                .ok_or("no es un encargo estructurado")?;
            n.owner = Some(format!(
                "local:{}:{}",
                std::process::id(),
                uuid::Uuid::new_v4().simple()
            ));
            n.epoch = n.epoch.saturating_add(1);
            n.grant.clone()
        };
        let dir = self
            .workbenches
            .report_dir()
            .ok_or("sin carpeta de informes")?
            .join(&w.id);
        while w.status == Status::Running {
            let now = now_ms();
            if let Some(live) = m.workbench_load(&w.id)? {
                if live.status != Status::Running {
                    return Ok(());
                }
                Self::try_sync_return_requested(&live, &mut w);
            }
            let n = w.night.as_mut().unwrap();
            n.base_moved |= trees::tip(&repo, &w.base_branch).as_deref() != Ok(g.base_sha.as_str());
            if n.attempts
                .iter()
                .any(|a| matches!(a.state.as_str(), "launching" | "running"))
            {
                return Err("hay un intento sin reconciliar".into());
            }
            // A later process or a user can still move a candidate branch.
            // Re-check the original registered checkout before chaining or reporting.
            for track in &mut n.tracks {
                let Some(id) = track.last.as_ref() else {
                    continue;
                };
                let valid = n
                    .candidates
                    .iter()
                    .find(|c| &c.id == id && c.track == track.id && c.stage == "reviewed")
                    .and_then(|c| {
                        n.attempts
                            .iter()
                            .find(|a| a.id == c.attempt)
                            .map(|a| (a, c))
                    })
                    .is_some_and(|(a, c)| trees::inspect(&repo, a, Some(&c.sha), true).is_ok());
                if !valid {
                    if let Some(c) = n.candidates.iter_mut().find(|c| &c.id == id) {
                        c.stage = "rejected".into()
                    }
                    track.last = None;
                    track.close(
                        "partial",
                        "el candidato revisado ya no coincide con Git",
                        now,
                    );
                }
            }
            let Some(step) = n.next(w.iterations, now) else {
                let total = n.tracks.len();
                let ready = n.tracks.iter().filter(|t| t.status == "ready").count();
                let pending_v = n
                    .tracks
                    .iter()
                    .filter(|t| {
                        t.status == "implemented_pending_verification"
                            || (t.status != "ready"
                                && t.goal_state == GoalState::ImplementedPendingVerification)
                    })
                    .count();
                let blocked = n.tracks.iter().filter(|t| t.status == "blocked").count();
                let incomplete = n
                    .tracks
                    .iter()
                    .filter(|t| {
                        matches!(t.status.as_str(), "incomplete" | "partial")
                            && t.goal_state != GoalState::ImplementedPendingVerification
                    })
                    .count();
                let mut extras = Vec::new();
                if pending_v > 0 {
                    extras.push(format!(
                        "{pending_v} implementadas con verificación pendiente"
                    ));
                }
                if incomplete > 0 {
                    extras.push(format!("{incomplete} incompletas"));
                }
                if blocked > 0 {
                    extras.push(format!("{blocked} bloqueadas"));
                }
                let summary = if extras.is_empty() {
                    format!(
                        "{ready} de {total} pistas listas para revisión. Sin integración automática."
                    )
                } else {
                    format!(
                        "{ready} de {total} pistas listas para revisión ({}). Sin integración automática.",
                        extras.join(", ")
                    )
                };
                w.finish(&summary)?;
                return self.save_night(m, &mut w);
            };
            if let Err(why) = self.night_policy(m, &w) {
                w.pause(&why)?;
                return self.save_night(m, &mut w);
            }
            if step.role == "supervise" {
                let usable = {
                    let n = w.night.as_ref().unwrap();
                    g.executors
                        .get(step.executor)
                        .is_some_and(|e| matches!(e.program.as_str(), "claude" | "codex"))
                        && !n.unavailable.contains(&step.executor)
                };
                if !usable {
                    let n = w.night.as_mut().unwrap();
                    let review = deterministic_fallback_review(
                        n,
                        String::new(),
                        now,
                        "Revisión determinista automática al cierre de ronda (sin ejecutor de solo lectura disponible).",
                    );
                    n.apply_supervision(
                        review,
                        vec![],
                        &w.limits.areas,
                        w.limits.yolo,
                        w.iterations,
                        now,
                    );
                    self.save_night(m, &mut w)?;
                    continue;
                }
                if let Err(reason) = self.permitted(&mut w, &step) {
                    let n = w.night.as_mut().unwrap();
                    n.incidents
                        .push(format!("{}: {reason}", g.executors[step.executor].program));
                    push_unavailable(n, step.executor);
                    self.save_night(m, &mut w)?;
                    continue;
                }
            } else if step.role != "verify" {
                // An out-of-scope proposal blocks that track, not its executor.
                let n = w.night.as_mut().unwrap();
                if let Some(t) = n.tracks.iter_mut().find(|t| t.id == step.track) {
                    let restricted = match t.category.as_str() {
                        "performance" => !w.limits.allows_area(Area::Rendimiento),
                        "feature" => !w.limits.allows_area(Area::Features),
                        "visual" => !w.limits.allows_area(Area::Diseno),
                        _ => false,
                    };
                    if restricted {
                        t.goal_state = GoalState::Blocked;
                        t.close("blocked", "Área fuera del contrato", now);
                        self.save_night(m, &mut w)?;
                        continue;
                    }
                }
                if let Err(reason) = self.permitted(&mut w, &step) {
                    let n = w.night.as_mut().unwrap();
                    n.incidents
                        .push(format!("{}: {reason}", g.executors[step.executor].program));
                    push_unavailable(n, step.executor);
                    self.save_night(m, &mut w)?;
                    continue;
                }
            }
            let edit = matches!(step.role, "implement" | "fix");
            if edit {
                w.iterations += 1
            }
            let round = if step.role == "supervise" {
                w.night.as_ref().unwrap().current_round()
            } else {
                w.iterations
            };
            let a = attempt(&repo, &w.base_branch, &step, round)?;
            let n = w.night.as_mut().unwrap();
            let index = n.tracks.iter().position(|t| t.id == step.track);
            if let Some(i) = index {
                let t = &mut n.tracks[i];
                if t.status == "pending" {
                    t.status = "active".into();
                }
                if t.started_ms == 0 {
                    t.started_ms = now
                }
            }
            let pos = n.attempts.len();
            n.attempts.push(a.clone());
            self.save_night(m, &mut w)?;
            let until = g.until(step.role, now);
            let id = w.id.clone();
            let stop = || {
                now_ms() >= until
                    || !matches!(m.workbench_load(&id),Ok(Some(ref stored)) if stored.status==Status::Running)
            };
            let mut outcome =
                self.night_step(m, &mut w, &a, index, &dir.join(&a.key), until, &stop, turn);
            let at = now_ms();
            if at >= until {
                // Discard late in-memory evidence, retaining any durable identity.
                w = m.workbench_load(&id)?.ok_or("encargo no disponible")?;
                outcome = Err("tiempo agotado".into());
            }
            // Reject results that raced a pause/cancel. A fresh snapshot is also
            // mandatory if the turn might have edited a previously clean tree.
            if let Some(mut live) = m.workbench_load(&id)? {
                if live.status.is_final() {
                    return Ok(());
                }
                if live.status != Status::Running {
                    let n = live.night.as_mut().ok_or("contrato perdido")?;
                    if let Some(t) = n.tracks.iter_mut().find(|t| t.id == a.track) {
                        t.reason =
                            "Interrumpido por el usuario; se exige reanudación escrita".into();
                    }
                    if let Some(interrupted) = n.attempts.iter_mut().find(|v| v.id == a.id) {
                        interrupted.state = "blocked".into();
                        interrupted.turn_state = Some(TurnState::Interrupted);
                        interrupted.detail = "interrumpido por el usuario".into();
                        interrupted.ended_ms = at;
                    }
                    return self.save_night(m, &mut live);
                }
                Self::try_sync_return_requested(&live, &mut w);
            }
            let n = w.night.as_mut().unwrap();
            {
                let current = &mut n.attempts[pos];
                if outcome.is_err() && current.head.is_none() && a.path.exists() {
                    // Keep a clean failed checkout discardable, but only if it is
                    // still at the reserved base. Never infer a delivery this way.
                    current.head = trees::inspect(&repo, &a, Some(&a.base), false).ok();
                }
                current.ended_ms = at;
                current.cursor += 1;
            }
            match outcome {
                Ok(detail) => {
                    let current = &mut n.attempts[pos];
                    if current.state != "ended_with_pending" {
                        current.state = "ok".into();
                    }
                    if current.turn_state.is_none() {
                        current.turn_state = Some(TurnState::Finished);
                    }
                    current.delivery = if edit {
                        if current.state == "ended_with_pending" {
                            "partial"
                        } else {
                            "delivered"
                        }
                    } else {
                        "observed"
                    }
                    .into();
                    current.detail = note(&detail);
                }
                Err(reason) => {
                    let reason = note(&reason);
                    let timed_out = at >= until;
                    let (class, global_fault) =
                        FailureClass::classify_error(&reason, timed_out, step.role == "verify");
                    let dirty_edit = edit
                        && !timed_out
                        && reason.contains("hay cambios o archivos sin guardar");
                    {
                        let current = &mut n.attempts[pos];
                        current.failure_class = Some(class);
                        current.detail = reason.clone();
                        current.delivery = "failed".into();
                        if timed_out {
                            current.state = "timed_out".into();
                            current.turn_state = Some(TurnState::TimedOut);
                        } else if dirty_edit {
                            current.state = "ended_with_pending".into();
                            current.turn_state = Some(TurnState::EndedWithPending);
                            current.goal_state = Some(GoalState::Incomplete);
                        } else if class == FailureClass::AuthOrPermission {
                            current.state = "blocked".into();
                            current.turn_state = Some(TurnState::Blocked);
                        } else {
                            current.state = "failed".into();
                            current.turn_state = Some(match class {
                                FailureClass::QuotaExhausted
                                | FailureClass::ProviderUnavailable
                                | FailureClass::TransientInfra
                                | FailureClass::InterruptedClean => TurnState::Interrupted,
                                FailureClass::Uncertain => TurnState::Uncertain,
                                _ => TurnState::Finished,
                            });
                        }
                    }
                    if step.role == "supervise" {
                        if class.is_global_executor_fault()
                            || (class == FailureClass::AuthOrPermission && global_fault)
                        {
                            push_unavailable(n, step.executor);
                            n.incidents.push(format!(
                                "{} no disponible durante supervisión: {reason}",
                                g.executors[step.executor].program
                            ));
                        } else if class == FailureClass::TransientInfra {
                            let count = n.transient_failures.entry(step.executor).or_insert(0);
                            *count += 1;
                            if *count > g.retry_budget.max_transient {
                                push_unavailable(n, step.executor);
                            }
                            n.incidents.push(format!(
                                "Error transitorio en supervisión ({}): {reason}",
                                g.executors[step.executor].program
                            ));
                        } else {
                            n.incidents.push(format!(
                                "Supervisión de ronda {} con respaldo determinista: {reason}",
                                n.current_round()
                            ));
                        }
                        let review = deterministic_fallback_review(
                            n,
                            a.id.clone(),
                            at,
                            "Revisión determinista automática tras fallo del supervisor del modelo.",
                        );
                        n.apply_supervision(
                            review,
                            vec![],
                            &w.limits.areas,
                            w.limits.yolo,
                            w.iterations,
                            at,
                        );
                    } else if timed_out {
                        n.incidents
                            .push(format!("{} · tiempo agotado: {reason}", step.track));
                        if let Some(i) = index {
                            n.tracks[i].timeout_retries += 1;
                            let retries = n.tracks[i].timeout_retries;
                            if retries <= g.retry_budget.max_timeout {
                                let track_id = n.tracks[i].id.clone();
                                n.tracks[i].status = "incomplete".into();
                                n.tracks[i].goal_state = GoalState::Incomplete;
                                n.tracks[i].reason = format!(
                                    "tiempo agotado en intento; reintentable ({retries}/{})",
                                    g.retry_budget.max_timeout
                                );
                                n.mark_round_done(&track_id);
                            } else {
                                n.tracks[i].goal_state = GoalState::Incomplete;
                                n.tracks[i].close("partial", &reason, at);
                            }
                        }
                    } else if dirty_edit {
                        if let Some(i) = index {
                            if n.tracks[i].fixes < g.max_fixes {
                                let track_id = n.tracks[i].id.clone();
                                n.tracks[i].status = "incomplete".into();
                                n.tracks[i].goal_state = GoalState::Incomplete;
                                n.tracks[i].fixes += 1;
                                n.tracks[i].reason = "el agente cerró su turno dejando cambios sin commitear; idea incompleta".into();
                                n.mark_round_done(&track_id);
                            } else {
                                n.tracks[i].goal_state = GoalState::Incomplete;
                                n.tracks[i].close("partial", &reason, at);
                            }
                        } else {
                            n.incidents.push(reason);
                        }
                    } else if step.role == "verify"
                        && class == FailureClass::CodeOrCheckFailure
                    {
                        if let Some(c) = n
                            .candidates
                            .iter_mut()
                            .rev()
                            .find(|c| c.track == step.track)
                        {
                            let mut failure =
                                json!({"sha":c.sha,"commands":g.checks,"error":reason});
                            if let Some(receipt) = c.checks.get("cloud_cleanup") {
                                failure["cloud_cleanup"] = receipt.clone();
                            }
                            c.checks = failure;
                            c.verification_state = VerificationState::Failed;
                        }
                        let i = index.unwrap();
                        n.tracks[i].verification_state = VerificationState::Failed;
                        n.reject(i, &reason, at);
                    } else if step.role != "verify"
                        && (matches!(
                            class,
                            FailureClass::QuotaExhausted | FailureClass::ProviderUnavailable
                        ) || (class == FailureClass::AuthOrPermission && global_fault))
                    {
                        push_unavailable(n, step.executor);
                        n.incidents.push(format!(
                            "{} no disponible: {reason}",
                            g.executors[step.executor].program
                        ));
                    } else if step.role != "verify" && class == FailureClass::TransientInfra {
                        let count = {
                            let entry = n.transient_failures.entry(step.executor).or_insert(0);
                            *entry += 1;
                            *entry
                        };
                        if count > g.retry_budget.max_transient {
                            push_unavailable(n, step.executor);
                        }
                        n.incidents.push(format!(
                            "{} error transitorio ({count}): {reason}",
                            g.executors[step.executor].program
                        ));
                        if let Some(i) = index {
                            n.tracks[i].transient_retries += 1;
                            let retries = n.tracks[i].transient_retries;
                            if retries <= g.retry_budget.max_transient {
                                let track_id = n.tracks[i].id.clone();
                                n.tracks[i].status = "incomplete".into();
                                n.tracks[i].goal_state = GoalState::Incomplete;
                                n.tracks[i].reason = format!(
                                    "fallo transitorio de infraestructura; reintentable ({retries}/{})",
                                    g.retry_budget.max_transient
                                );
                                n.mark_round_done(&track_id);
                            } else {
                                n.tracks[i].goal_state = GoalState::Incomplete;
                                n.tracks[i].close("partial", &reason, at);
                            }
                        }
                    } else if class == FailureClass::AuthOrPermission {
                        if let Some(i) = index {
                            n.tracks[i].goal_state = GoalState::Blocked;
                            n.tracks[i].close("blocked", &reason, at);
                        } else {
                            n.incidents.push(reason);
                        }
                    } else if let Some(i) = index {
                        n.tracks[i].goal_state = GoalState::Incomplete;
                        n.tracks[i].close("partial", &reason, at);
                    } else {
                        n.incidents.push(reason);
                    }
                }
            }
            self.save_night(m, &mut w)?;
        }
        Ok(())
    }
}
