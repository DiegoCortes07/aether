use super::*;

/// The coordinator is a closed decision function, not a tool-enabled chat session.
/// A pass consumes the global budget when reserved; verification and review are
/// still due for the last delivery. No second pass uses an unchecked parent.
#[derive(Debug)]
pub(super) struct Step {
    pub track: String,
    pub role: &'static str,
    pub base: String,
    pub executor: usize,
}

impl Grant {
    pub(super) fn until(&self, role: &str, now: u64) -> u64 {
        let deadline = match role {
            "verify" | "critic_tech" | "critic_visual" => self.deadline,
            _ => self.deadline.saturating_sub(self.reserve_ms),
        };
        now.saturating_add(self.timeout_ms).min(deadline)
    }
}

impl Track {
    pub(super) fn close(&mut self, status: &str, reason: &str, now: u64) {
        self.status = status.into();
        self.reason = reason.into();
        self.ended_ms = now;
    }
    pub(super) fn open(&self) -> bool {
        matches!(self.status.as_str(), "pending" | "active")
    }
}

impl Night {
    pub(super) fn next(&mut self, used: u32, now: u64) -> Option<Step> {
        let g = &self.grant;
        let expired = now >= g.deadline;
        let closing = now.saturating_add(g.reserve_ms) >= g.deadline || used >= g.max_iterations;
        let count = g.executors.len();
        let pick = |start: usize, role: &str| {
            (0..count).map(|i| (i + start) % count).find(|i| {
                !self.unavailable.contains(i)
                    && match role {
                        "implement" | "fix" | "verify" => true,
                        "critic_visual" => g.executors[*i].program == "codex",
                        _ => matches!(g.executors[*i].program.as_str(), "claude" | "codex"),
                    }
            })
        };
        if self.tracks.is_empty()
            && g.kind == "descubrimiento"
            && !closing
            && self
                .attempts
                .iter()
                .all(|a| a.state == "failed" && self.unavailable.contains(&a.executor))
        {
            return Some(Step {
                track: "D0".into(),
                role: "discover",
                base: g.base_sha.clone(),
                executor: pick(0, "discover")?,
            });
        }
        for t in &mut self.tracks {
            if !t.open() {
                continue;
            }
            let c = self.candidates.iter().rev().find(|c| c.track == t.id);
            let stage = c.map_or("", |c| c.stage.as_str());
            if expired || (closing && !matches!(stage, "delivered" | "verified")) {
                let why = if expired {
                    "plazo agotado"
                } else if used >= g.max_iterations {
                    "límite de iteraciones"
                } else {
                    "reserva de cierre"
                };
                t.close(
                    if t.last.is_some() && matches!(t.category.as_str(), "visual" | "performance") {
                        "ready"
                    } else {
                        "partial"
                    },
                    why,
                    now,
                );
                continue;
            }
            let role = match stage {
                "delivered" => "verify",
                "verified" if t.category == "visual" => "critic_visual",
                "verified" => "critic_tech",
                "rejected" => "fix",
                _ if matches!(t.category.as_str(), "feature" | "performance")
                    && t.spec.is_none() =>
                {
                    "specify"
                }
                _ => "implement",
            };
            let author = c
                .and_then(|c| self.attempts.iter().find(|a| a.id == c.attempt))
                .map(|a| a.executor);
            let start = if role.starts_with("critic") {
                author.map_or(0, |a| a + 1)
            } else {
                t.passes as usize
            };
            // Mechanical verification does not consume model quota.
            let selected = if role == "verify" {
                Some(author.unwrap_or(0))
            } else {
                pick(start, role)
            };
            let Some(executor) = selected else {
                t.close(
                    "partial",
                    if role == "critic_visual" {
                        "Verificación visual pendiente: sin crítico con imágenes"
                    } else {
                        "sin ejecutores autorizados disponibles"
                    },
                    now,
                );
                continue;
            };
            let base = if role == "implement" && g.mode != "encadenado" {
                None
            } else {
                c
            };
            return Some(Step {
                track: t.id.clone(),
                role,
                base: base.map_or_else(|| g.base_sha.clone(), |c| c.sha.clone()),
                executor,
            });
        }
        None
    }

    pub(super) fn reject(&mut self, i: usize, why: &str, now: u64) {
        let t = &mut self.tracks[i];
        let c = self
            .candidates
            .iter_mut()
            .rev()
            .find(|c| c.track == t.id)
            .expect("candidate under review");
        c.stage = "rejected".into();
        t.reason = why.into();
        if t.fixes >= self.grant.max_fixes {
            for f in &mut self.findings {
                if f.track == t.id && f.status == "open" && f.severity == "blocker" {
                    f.status = "disputed".into()
                }
            }
            t.close("partial", &format!("límite de correcciones: {why}"), now);
        } else {
            t.fixes += 1;
        }
    }

    pub(super) fn judge(&mut self, i: usize, findings: Vec<Finding>, review: Value, now: u64) {
        let t = &mut self.tracks[i];
        let Some(c) = self
            .candidates
            .iter_mut()
            .rev()
            .find(|c| c.track == t.id && c.stage == "verified")
        else {
            return;
        };
        c.review = review;
        let blocked = findings.iter().any(|f| f.severity == "blocker");
        if blocked {
            self.findings.extend(findings);
            self.reject(i, "hallazgos bloqueantes", now);
            return;
        }
        for f in &mut self.findings {
            if f.track == t.id && f.status == "open" && f.severity == "blocker" {
                f.status = "fixed".into();
                f.resolved_by = Some(c.id.clone());
            }
        }
        self.findings.extend(findings);
        t.last = Some(c.id.clone());
        c.stage = "reviewed".into();
        t.passes += 1;
        t.fixes = 0;
        t.reason.clear();
        if t.passes >= t.budget {
            t.close(
                "ready",
                "criterios acreditados y revisión independiente",
                now,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run() -> Night {
        Night::new(&json!({"kind":"pistas","objective":"Ideas","plan":["uno","dos"],"executors":[{"program":"codex"},{"program":"agy"},{"program":"claude"}],"checks":[["cargo","test"]]}),&"a".repeat(40),&Default::default(),0,false).unwrap()
    }
    fn candidate(id: &str, stage: &str) -> Candidate {
        Candidate {
            id: id.into(),
            sha: id.repeat(40),
            track: "F1".into(),
            stage: stage.into(),
            ..Default::default()
        }
    }
    #[test]
    fn accreditation_precedes_edit_and_the_last_pass_still_gets_checked_and_reviewed() {
        let mut n = run();
        assert_eq!(n.next(0, 1).unwrap().role, "specify");
        n.tracks[0].spec = Some(json!({"criteria":["C1"]}));
        assert_eq!(n.next(0, 1).unwrap().role, "implement");
        n.candidates.push(candidate("b", "delivered"));
        assert_eq!(n.next(5, 1).unwrap().role, "verify");
        assert!(n.tracks[0].last.is_none());
        n.candidates[0].stage = "verified".into();
        assert_eq!(n.next(5, 1).unwrap().role, "critic_tech");
        n.judge(0, vec![], json!({"coverage":["C1"]}), 3);
        assert_eq!(n.tracks[0].last.as_deref(), Some("b"));
        assert_eq!(n.tracks[0].status, "ready");
        assert!(n.next(5, 4).is_none());
        assert_eq!(n.tracks[1].status, "partial");
    }

    #[test]
    fn two_repairs_reject_the_failed_tip_preserve_last_and_move_to_an_isolated_sibling() {
        let mut n = run();
        n.tracks[0].spec = Some(json!({}));
        n.tracks[0].last = Some("a".into());
        n.candidates.push(candidate("a", "reviewed"));
        for (i, id) in ["b", "c", "d"].iter().enumerate() {
            n.candidates.push(candidate(id, "verified"));
            n.judge(
                0,
                vec![Finding {
                    severity: "blocker".into(),
                    status: "open".into(),
                    candidate: id.to_string(),
                    track: "F1".into(),
                    ..Default::default()
                }],
                json!({}),
                1,
            );
            let job = n.next(i as u32 + 1, 2).unwrap();
            assert_eq!(n.tracks[0].last.as_deref(), Some("a"));
            if i < 2 {
                assert_eq!((job.role, job.base), ("fix", id.repeat(40)));
            } else {
                assert_eq!(job.track, "F2");
                assert_eq!(job.base, n.grant.base_sha);
                assert_eq!(n.tracks[0].status, "partial");
                assert!(n.findings.iter().all(|f| f.status == "disputed"));
            }
        }
    }

    #[test]
    fn reserve_stops_edits_but_not_critique_and_does_not_allow_late_completion() {
        let mut n = run();
        n.candidates.push(candidate("b", "verified"));
        assert_eq!(
            n.next(1, n.grant.deadline - n.grant.reserve_ms)
                .unwrap()
                .role,
            "critic_tech"
        );
        assert!(n.next(1, n.grant.deadline).is_none());
        assert!(n
            .tracks
            .iter()
            .all(|t| t.status == "partial" && t.last.is_none()));
    }

    #[test]
    fn discovery_never_restarts_uncertain_work_and_never_selects_an_exhausted_executor() {
        let mut n = run();
        n.tracks.clear();
        n.grant.kind = "descubrimiento".into();
        n.unavailable.push(0);
        assert_eq!(n.next(0, 1).unwrap().executor, 2);
        n.attempts.push(Attempt {
            role: "discover".into(),
            state: "uncertain".into(),
            ..Default::default()
        });
        assert!(n.next(0, 2).is_none());
    }
}

#[test]
fn closing_budget_is_not_spent_on_a_late_edit() {
    let g = Grant {
        deadline: 10_000,
        reserve_ms: 2_000,
        timeout_ms: 4_000,
        ..Default::default()
    };
    for role in ["specify", "discover", "implement", "fix"] {
        assert_eq!(g.until(role, 7_000), 8_000);
    }
    for role in ["verify", "critic_visual", "critic_tech"] {
        assert_eq!(g.until(role, 7_000), 10_000);
    }
    assert_eq!(g.until("implement", 2_000), 6_000);
}
