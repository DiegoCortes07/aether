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

impl Aether {
    fn night_policy(&self, m: &Memory, w: &Workbench) -> Result<(), String> {
        let repo = Path::new(&w.repo);
        self.mission_repo_allowed(repo)?;
        let g = &w.night.as_ref().ok_or("falta contrato")?.grant;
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

    fn save_night(&self, m: &Memory, w: &mut Workbench) -> Result<(), String> {
        m.night_save(w, now_ms())?;
        self.write_report(m, w);
        Ok(())
    }

    pub(crate) fn night_run(&self, m: &Memory, mut w: Workbench, turn: Turn) -> Result<(), String> {
        let repo = PathBuf::from(&w.repo);
        let g = w
            .night
            .as_ref()
            .ok_or("no es un encargo estructurado")?
            .grant
            .clone();
        let dir = self
            .workbenches
            .report_dir()
            .ok_or("sin carpeta de informes")?
            .join(&w.id);
        while w.status == Status::Running {
            let now = now_ms();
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
                let ready = n.tracks.iter().filter(|t| t.status == "ready").count();
                let summary = format!(
                    "{ready} de {} pistas listas para revisión. Sin integración automática.",
                    n.tracks.len()
                );
                w.finish(&summary)?;
                return self.save_night(m, &mut w);
            };
            if let Err(why) = self.night_policy(m, &w) {
                w.pause(&why)?;
                return self.save_night(m, &mut w);
            }
            if step.role != "verify" {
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
                        t.close("blocked", "Área fuera del contrato", now);
                        self.save_night(m, &mut w)?;
                        continue;
                    }
                }
                if let Err(reason) = self.permitted(&mut w, &step) {
                    let n = w.night.as_mut().unwrap();
                    n.incidents
                        .push(format!("{}: {reason}", g.executors[step.executor].program));
                    n.unavailable.push(step.executor);
                    self.save_night(m, &mut w)?;
                    continue;
                }
            }
            let edit = matches!(step.role, "implement" | "fix");
            if edit {
                w.iterations += 1
            }
            let a = attempt(&repo, &w.base_branch, &step, w.iterations)?;
            let n = w.night.as_mut().unwrap();
            let index = n.tracks.iter().position(|t| t.id == step.track);
            if let Some(i) = index {
                let t = &mut n.tracks[i];
                t.status = "active".into();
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
                        interrupted.detail = "interrumpido por el usuario".into();
                        interrupted.ended_ms = at;
                    }
                    return self.save_night(m, &mut live);
                }
            }
            let n = w.night.as_mut().unwrap();
            let current = &mut n.attempts[pos];
            if outcome.is_err() && current.head.is_none() && a.path.exists() {
                // Keep a clean failed checkout discardable, but only if it is
                // still at the reserved base. Never infer a delivery this way.
                current.head = trees::inspect(&repo, &a, Some(&a.base), false).ok();
            }
            current.ended_ms = at;
            current.cursor += 1;
            match outcome {
                Ok(detail) => {
                    current.state = "ok".into();
                    current.delivery = if edit { "delivered" } else { "observed" }.into();
                    current.detail = note(&detail);
                }
                Err(reason) => {
                    let reason = note(&reason);
                    let lower = reason.to_lowercase();
                    let blocked = [
                        "permiso",
                        "permission",
                        "login",
                        "bloque",
                        "trust",
                        "autorización",
                    ]
                    .iter()
                    .any(|s| lower.contains(s));
                    current.state = if at >= until {
                        "timed_out"
                    } else if blocked {
                        "blocked"
                    } else {
                        "failed"
                    }
                    .into();
                    current.detail = reason.clone();
                    current.delivery = "failed".into();
                    if step.role == "verify" && at < until && !blocked {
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
                        }
                        n.reject(index.unwrap(), &reason, at);
                    } else if !blocked
                        && step.role != "verify"
                        && g.deadline > at
                        && (at >= until
                            || [
                                "cuota",
                                "quota",
                                "rate limit",
                                "proveedor",
                                "provider",
                                "no disponible",
                                "no se pudo iniciar",
                                "api error",
                                "429",
                            ]
                            .iter()
                            .any(|key| lower.contains(key)))
                    {
                        n.unavailable.push(step.executor);
                        n.incidents.push(format!(
                            "{} no disponible: {reason}",
                            g.executors[step.executor].program
                        ));
                    } else if let Some(i) = index {
                        n.tracks[i].close(if blocked { "blocked" } else { "partial" }, &reason, at)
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
