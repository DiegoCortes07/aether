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
        if self.horizon == Horizon::UntilReturn {
            return now.saturating_add(self.timeout_ms);
        }
        let deadline = match role {
            "verify" | "critic_tech" | "critic_visual" | "supervise" => self.deadline,
            _ => self.deadline.saturating_sub(self.reserve_ms),
        };
        now.saturating_add(self.timeout_ms).min(deadline)
    }
}

pub(crate) fn is_open_track(status: &str) -> bool {
    matches!(
        status,
        "pending" | "active" | "incomplete" | "implemented_pending_verification"
    )
}

impl Track {
    pub(super) fn close(&mut self, status: &str, reason: &str, now: u64) {
        self.status = status.into();
        self.reason = reason.into();
        self.ended_ms = now;
    }
    pub(crate) fn open(&self) -> bool {
        is_open_track(&self.status)
    }
}

fn verif_rank(v: VerificationState) -> u8 {
    match v {
        VerificationState::Unverified | VerificationState::Failed => 0,
        VerificationState::Partial => 1,
        VerificationState::Verified => 2,
    }
}

fn has_screenshots(c: &Candidate) -> bool {
    let has_path = |v: &Value| {
        v.as_object()
            .and_then(|o| o.get("path"))
            .and_then(|p| p.as_str())
            .is_some_and(|s| !s.is_empty())
    };
    has_path(&c.before) && has_path(&c.after)
}

fn merge_unique(dst: &mut Vec<String>, src: impl IntoIterator<Item = String>) {
    for raw in src {
        let item = raw.trim();
        if !item.is_empty() && !dst.iter().any(|existing| existing == item) {
            dst.push(item.to_owned());
        }
    }
}

fn string_list(val: &Value, key: &str) -> Vec<String> {
    val.get(key)
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.as_str().map(|s| s.trim().to_owned()))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

impl Night {
    pub(crate) fn current_round(&self) -> u32 {
        self.round.max(1)
    }

    pub(crate) fn mark_round_done(&mut self, track_id: &str) {
        if !self.round_done_tracks.iter().any(|id| id == track_id) {
            self.round_done_tracks.push(track_id.to_owned());
        }
    }

    pub(crate) fn pick_executor(
        &self,
        track_id: &str,
        role: &str,
        author: Option<usize>,
        fallback_start: usize,
    ) -> Option<usize> {
        let g = &self.grant;
        let count = g.executors.len();
        if count == 0 {
            return None;
        }
        let allowed = |idx: usize| -> bool {
            idx < count
                && !self.unavailable.contains(&idx)
                && match role {
                    "implement" | "fix" | "verify" => true,
                    "critic_visual" => g.executors[idx].program == "codex",
                    _ => matches!(g.executors[idx].program.as_str(), "claude" | "codex"),
                }
        };
        if role == "fix" {
            if let Some(a) = author {
                if allowed(a) {
                    return Some(a);
                }
            }
        }
        if let Some(assign) = g.allocation.iter().find(|a| a.track == track_id) {
            if role.starts_with("critic") {
                if let Some(c) = assign.critic {
                    if allowed(c) && author != Some(c) {
                        return Some(c);
                    }
                }
            } else if role == "implement" && fallback_start > 0 {
                let rotated = (assign.executor + fallback_start) % count;
                if allowed(rotated) {
                    return Some(rotated);
                }
                if allowed(assign.executor) {
                    return Some(assign.executor);
                }
            } else if allowed(assign.executor) {
                return Some(assign.executor);
            }
        }
        if role.starts_with("critic") {
            if let Some(a) = author {
                let start = (a + 1) % count;
                if let Some(i) = (0..count)
                    .map(|k| (k + start) % count)
                    .find(|&i| i != a && allowed(i))
                {
                    return Some(i);
                }
            }
        }
        let start = fallback_start % count;
        (0..count)
            .map(|k| (k + start) % count)
            .find(|&i| allowed(i))
    }

    pub(super) fn next(&mut self, used: u32, now: u64) -> Option<Step> {
        let horizon = self.grant.horizon;
        let deadline = self.grant.deadline;
        let reserve_ms = self.grant.reserve_ms;
        let max_iterations = self.grant.max_iterations;
        let base_sha = self.grant.base_sha.clone();
        let mode = self.grant.mode.clone();
        let kind = self.grant.kind.clone();
        let max_timeout = self.grant.retry_budget.max_timeout as usize;
        let idea_cap = self.grant.idea_cap() as usize;

        let expired = (horizon == Horizon::Fixed && now >= deadline)
            || self.return_requested_ms.is_some();
        let closing = (horizon == Horizon::Fixed && now.saturating_add(reserve_ms) >= deadline)
            || used >= max_iterations
            || self.return_requested_ms.is_some();

        let close_why = if self.return_requested_ms.is_some() {
            "el usuario volvió"
        } else if horizon == Horizon::Fixed && now >= deadline {
            "plazo agotado"
        } else if used >= max_iterations {
            "límite de iteraciones"
        } else {
            "reserva de cierre"
        };

        // Discovery (D0): retryable on clean interruption, transient/provider/quota failure,
        // or bounded timeout; never retried on uncertain state or auth/permission failure.
        let d0_timeouts = self
            .attempts
            .iter()
            .filter(|a| (a.track == "D0" || a.role == "discover") && a.state == "timed_out")
            .count();
        let can_discover = self.tracks.is_empty()
            && kind == "descubrimiento"
            && !expired
            && !closing
            && self
                .attempts
                .iter()
                .filter(|a| a.track == "D0" || a.role == "discover")
                .all(|a| {
                    a.failure_class != Some(FailureClass::AuthOrPermission)
                        && (a.state == "interrupted_clean"
                            || (a.state == "failed"
                                && (self.unavailable.contains(&a.executor)
                                    || matches!(
                                        a.failure_class,
                                        Some(
                                            FailureClass::ProviderUnavailable
                                                | FailureClass::QuotaExhausted
                                                | FailureClass::TransientInfra
                                        )
                                    )))
                            || (a.state == "timed_out" && d0_timeouts <= max_timeout))
                });
        if can_discover {
            let executor = self.pick_executor("D0", "discover", None, 0)?;
            return Some(Step {
                track: "D0".into(),
                role: "discover",
                base: base_sha,
                executor,
            });
        }

        // Priority 1: in-round finishing steps (verify, critic, fix) for open tracks.
        for i in 0..self.tracks.len() {
            if !self.tracks[i].open() {
                continue;
            }
            let track_id = self.tracks[i].id.clone();
            let category = self.tracks[i].category.clone();
            let passes = self.tracks[i].passes as usize;
            let has_last = self.tracks[i].last.is_some();

            let cand = self
                .candidates
                .iter()
                .rev()
                .find(|c| c.track == track_id)
                .map(|c| {
                    (
                        c.stage.clone(),
                        c.sha.clone(),
                        c.attempt.clone(),
                        c.verification_state,
                        c.evaluated_pending,
                        has_screenshots(c),
                    )
                });
            let Some((stage, c_sha, c_attempt, verif_state, eval_pending, shots)) = cand else {
                continue;
            };
            let author = self
                .attempts
                .iter()
                .find(|a| a.id == c_attempt)
                .map(|a| a.executor);

            match stage.as_str() {
                "delivered" => {
                    if expired {
                        let status = if has_last
                            && matches!(category.as_str(), "visual" | "performance")
                        {
                            "ready"
                        } else {
                            "partial"
                        };
                        self.tracks[i].close(status, close_why, now);
                        continue;
                    }
                    // Mechanical verification does not consume model quota.
                    return Some(Step {
                        track: track_id,
                        role: "verify",
                        base: c_sha,
                        executor: author.unwrap_or(0),
                    });
                }
                "implemented_pending_verification"
                    if verif_state == VerificationState::Unverified =>
                {
                    if expired {
                        self.tracks[i].close("partial", close_why, now);
                        continue;
                    }
                    return Some(Step {
                        track: track_id,
                        role: "verify",
                        base: c_sha,
                        executor: author.unwrap_or(0),
                    });
                }
                "verified" => {
                    if expired {
                        let status = if has_last
                            && matches!(category.as_str(), "visual" | "performance")
                        {
                            "ready"
                        } else {
                            "partial"
                        };
                        self.tracks[i].close(status, close_why, now);
                        continue;
                    }
                    let role = if category == "visual" {
                        "critic_visual"
                    } else {
                        "critic_tech"
                    };
                    let start = author.map_or(0, |a| a + 1);
                    let Some(executor) = self.pick_executor(&track_id, role, author, start) else {
                        self.tracks[i].close(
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
                    return Some(Step {
                        track: track_id,
                        role,
                        base: c_sha,
                        executor,
                    });
                }
                "implemented_pending_verification" if !eval_pending => {
                    if expired {
                        self.tracks[i].close("partial", close_why, now);
                        continue;
                    }
                    let role = if category == "visual" && shots {
                        "critic_visual"
                    } else {
                        "critic_tech"
                    };
                    let start = author.map_or(0, |a| a + 1);
                    let Some(executor) = self.pick_executor(&track_id, role, author, start) else {
                        self.tracks[i].close(
                            "partial",
                            if role == "critic_visual" {
                                "Verificación visual pendiente: sin crítico con imágenes"
                            } else {
                                "sin crítico autorizado disponible para evaluar pendiente"
                            },
                            now,
                        );
                        continue;
                    };
                    return Some(Step {
                        track: track_id,
                        role,
                        base: c_sha,
                        executor,
                    });
                }
                "rejected" => {
                    if expired || closing {
                        let status = if has_last
                            && matches!(category.as_str(), "visual" | "performance")
                        {
                            "ready"
                        } else {
                            "partial"
                        };
                        self.tracks[i].close(status, close_why, now);
                        continue;
                    }
                    let Some(executor) = self.pick_executor(&track_id, "fix", author, passes)
                    else {
                        self.tracks[i].close(
                            "partial",
                            "sin ejecutores autorizados disponibles",
                            now,
                        );
                        continue;
                    };
                    return Some(Step {
                        track: track_id,
                        role: "fix",
                        base: c_sha,
                        executor,
                    });
                }
                _ => {}
            }
        }

        // If expired or closing, close all remaining open tracks cleanly.
        if expired || closing {
            for t in &mut self.tracks {
                if !t.open() {
                    continue;
                }
                let status = if t.last.is_some()
                    && matches!(t.category.as_str(), "visual" | "performance")
                {
                    "ready"
                } else {
                    "partial"
                };
                t.close(status, close_why, now);
            }
            return None;
        }

        // Priority 2: round-robin next open track not yet completed in this round.
        for i in 0..self.tracks.len() {
            if !self.tracks[i].open() {
                continue;
            }
            let track_id = self.tracks[i].id.clone();
            if self.round_done_tracks.iter().any(|id| id == &track_id) {
                continue;
            }
            let category = self.tracks[i].category.clone();
            let status = self.tracks[i].status.clone();
            let has_spec = self.tracks[i].spec.is_some();
            let has_last = self.tracks[i].last.is_some();
            let passes = self.tracks[i].passes as usize;

            let role = if matches!(category.as_str(), "feature" | "performance") && !has_spec {
                "specify"
            } else {
                "implement"
            };
            let latest_non_rejected = self
                .candidates
                .iter()
                .rev()
                .find(|c| c.track == track_id && c.stage != "rejected");
            let author = latest_non_rejected
                .and_then(|c| self.attempts.iter().find(|a| a.id == c.attempt))
                .map(|a| a.executor);
            let Some(executor) = self.pick_executor(&track_id, role, author, passes) else {
                self.tracks[i].close("partial", "sin ejecutores autorizados disponibles", now);
                continue;
            };
            let base = if role == "implement"
                && (mode == "encadenado"
                    || matches!(
                        status.as_str(),
                        "incomplete" | "implemented_pending_verification"
                    )
                    || (mode != "variantes" && has_last))
            {
                latest_non_rejected
                    .map(|c| c.sha.clone())
                    .unwrap_or_else(|| base_sha.clone())
            } else {
                base_sha.clone()
            };
            return Some(Step {
                track: track_id,
                role,
                base,
                executor,
            });
        }

        // Priority 3: round-end autonomous supervision.
        if !self.round_done_tracks.is_empty()
            && self.round_reviews.last().map(|r| r.round) != Some(self.current_round())
            && (self.tracks.iter().any(|t| t.open())
                || (self.tracks.len() < idea_cap && used < max_iterations))
        {
            let executor = self.pick_executor("S0", "supervise", None, 0).unwrap_or(0);
            return Some(Step {
                track: "S0".into(),
                role: "supervise",
                base: base_sha,
                executor,
            });
        }

        None
    }

    pub(super) fn reject(&mut self, i: usize, why: &str, now: u64) {
        let track_id = self.tracks[i].id.clone();
        let max_fixes = self.grant.max_fixes;
        let c = self
            .candidates
            .iter_mut()
            .rev()
            .find(|c| c.track == track_id)
            .expect("candidate under review");
        c.stage = "rejected".into();
        let t = &mut self.tracks[i];
        t.reason = why.into();
        if t.fixes >= max_fixes {
            for f in &mut self.findings {
                if f.track == t.id && f.status == "open" && f.severity == "blocker" {
                    f.status = "disputed".into()
                }
            }
            t.goal_state = GoalState::Incomplete;
            t.close("partial", &format!("límite de correcciones: {why}"), now);
            self.mark_round_done(&track_id);
        } else {
            t.fixes += 1;
        }
    }

    pub(super) fn judge(&mut self, i: usize, findings: Vec<Finding>, review: Value, now: u64) {
        let track_id = self.tracks[i].id.clone();
        let Some(cand_idx) = self.candidates.iter().rposition(|c| {
            c.track == track_id
                && matches!(
                    c.stage.as_str(),
                    "verified" | "implemented_pending_verification"
                )
        }) else {
            return;
        };
        let was_pending_stage =
            self.candidates[cand_idx].stage == "implemented_pending_verification";
        let rev_pending_verifs = string_list(&review, "pending_verifications");
        let rev_pending_items = string_list(&review, "pending_items");
        let rev_design = string_list(&review, "design_improvements");
        let rev_goal_state: Option<GoalState> = review
            .get("goal_state")
            .and_then(|v| serde_json::from_value(v.clone()).ok());

        self.candidates[cand_idx].review = review;
        merge_unique(
            &mut self.candidates[cand_idx].pending_verifications,
            rev_pending_verifs,
        );

        let blocked = findings.iter().any(|f| f.severity == "blocker");
        if blocked {
            self.findings.extend(findings);
            if was_pending_stage {
                self.candidates[cand_idx].evaluated_pending = true;
                self.candidates[cand_idx].goal_state = GoalState::Incomplete;
                self.tracks[i].goal_state = GoalState::Incomplete;
                merge_unique(&mut self.tracks[i].pending_items, rev_pending_items);
                merge_unique(&mut self.tracks[i].design_improvements, rev_design);
                let cand_pv = self.candidates[cand_idx].pending_verifications.clone();
                merge_unique(&mut self.tracks[i].pending_verifications, cand_pv);
            }
            self.reject(i, "hallazgos bloqueantes", now);
            return;
        }

        let cand_id = self.candidates[cand_idx].id.clone();
        for f in &mut self.findings {
            if f.track == track_id && f.status == "open" && f.severity == "blocker" {
                f.status = "fixed".into();
                f.resolved_by = Some(cand_id.clone());
            }
        }
        self.findings.extend(findings);

        let cand_pv = self.candidates[cand_idx].pending_verifications.clone();
        let cand_vi = self.candidates[cand_idx].verified_items.clone();
        merge_unique(&mut self.tracks[i].pending_verifications, cand_pv);
        merge_unique(&mut self.tracks[i].verified_items, cand_vi);
        merge_unique(&mut self.tracks[i].pending_items, rev_pending_items.clone());
        merge_unique(&mut self.tracks[i].design_improvements, rev_design);
        self.tracks[i].latest_candidate = Some(cand_id.clone());

        if was_pending_stage {
            let c = &mut self.candidates[cand_idx];
            c.evaluated_pending = true;
            c.goal_state = GoalState::ImplementedPendingVerification;
            if c.verification_state == VerificationState::Unverified {
                c.verification_state = VerificationState::Partial;
            }
            let vstate = c.verification_state;
            let t = &mut self.tracks[i];
            t.goal_state = GoalState::ImplementedPendingVerification;
            t.verification_state = vstate;
            t.status = "implemented_pending_verification".into();
            t.fixes = 0;
            if t.reason.is_empty() {
                t.reason = "implementación revisada; falta verificación final".into();
            }
            self.mark_round_done(&track_id);
            return;
        }

        let has_pending_items =
            !rev_pending_items.is_empty() || rev_goal_state == Some(GoalState::Incomplete);
        let has_pending_verifs = !self.candidates[cand_idx].pending_verifications.is_empty()
            || rev_goal_state == Some(GoalState::ImplementedPendingVerification);

        if has_pending_items {
            let vstate = if has_pending_verifs {
                VerificationState::Partial
            } else {
                VerificationState::Verified
            };
            let c = &mut self.candidates[cand_idx];
            c.stage = "reviewed".into();
            c.goal_state = GoalState::Incomplete;
            c.verification_state = vstate;
            let t = &mut self.tracks[i];
            t.last = Some(cand_id);
            t.goal_state = GoalState::Incomplete;
            t.verification_state = vstate;
            t.status = "incomplete".into();
            t.fixes = 0;
            t.reason = "revisión sin bloqueantes pero quedan pendientes declarados".into();
            self.mark_round_done(&track_id);
            return;
        }

        let goal_state = if has_pending_verifs {
            GoalState::ImplementedPendingVerification
        } else {
            GoalState::Met
        };
        let vstate = if has_pending_verifs {
            VerificationState::Partial
        } else {
            VerificationState::Verified
        };
        let c = &mut self.candidates[cand_idx];
        c.stage = "reviewed".into();
        c.goal_state = goal_state;
        c.verification_state = vstate;
        let t = &mut self.tracks[i];
        t.last = Some(cand_id);
        t.passes += 1;
        t.fixes = 0;
        t.goal_state = goal_state;
        t.verification_state = vstate;
        t.reason.clear();
        if t.passes >= t.budget {
            let why = if has_pending_verifs {
                "criterios acreditados; falta verificación final declarada"
            } else {
                "criterios acreditados y revisión independiente"
            };
            t.close("ready", why, now);
        }
        self.mark_round_done(&track_id);
    }

    pub(crate) fn apply_supervision(
        &mut self,
        mut review: RoundReview,
        proposed_tracks: Vec<Track>,
        allowed_areas: &std::collections::BTreeSet<super::Area>,
        yolo: bool,
        used: u32,
        now: u64,
    ) {
        for v in &review.track_verdicts {
            let observed_verif = self
                .candidates
                .iter()
                .rev()
                .find(|c| c.track == v.track && c.stage != "rejected")
                .map(|c| c.verification_state);
            let Some(t) = self.tracks.iter_mut().find(|t| t.id == v.track) else {
                continue;
            };
            if !t.open() {
                continue;
            }
            let observed_verif = observed_verif.unwrap_or(t.verification_state);
            let can_update_verif = |proposed: VerificationState, current: VerificationState| -> bool {
                proposed != VerificationState::Unverified
                    && !(current == VerificationState::Failed
                        && matches!(
                            proposed,
                            VerificationState::Partial | VerificationState::Verified
                        ))
                    && !(observed_verif == VerificationState::Failed
                        && matches!(
                            proposed,
                            VerificationState::Partial | VerificationState::Verified
                        ))
                    && verif_rank(proposed) <= verif_rank(observed_verif)
            };
            match v.action.as_str() {
                "continue" | "fix" => {
                    t.status = "incomplete".into();
                    t.goal_state = GoalState::Incomplete;
                    merge_unique(&mut t.pending_items, v.pending_items.clone());
                    merge_unique(&mut t.design_improvements, v.design_improvements.clone());
                    merge_unique(
                        &mut t.pending_verifications,
                        v.pending_verifications.clone(),
                    );
                    if !v.reason.trim().is_empty() {
                        t.reason = v.reason.trim().to_owned();
                    }
                }
                "verify" => {
                    t.status = "implemented_pending_verification".into();
                    t.goal_state = GoalState::ImplementedPendingVerification;
                    if can_update_verif(v.verification_state, t.verification_state) {
                        t.verification_state = v.verification_state;
                    }
                    merge_unique(
                        &mut t.pending_verifications,
                        v.pending_verifications.clone(),
                    );
                    merge_unique(&mut t.design_improvements, v.design_improvements.clone());
                    if !v.reason.trim().is_empty() {
                        t.reason = v.reason.trim().to_owned();
                    }
                }
                "refine" => {
                    if used < self.grant.max_iterations
                        && t.budget < self.grant.max_iterations
                        && self.grant.mode != "variantes"
                    {
                        t.budget += 1;
                        t.status = "active".into();
                        if t.goal_state == GoalState::Pending {
                            t.goal_state = GoalState::InProgress;
                        }
                        merge_unique(&mut t.design_improvements, v.design_improvements.clone());
                        merge_unique(&mut t.pending_items, v.pending_items.clone());
                        if !v.reason.trim().is_empty() {
                            t.reason = v.reason.trim().to_owned();
                        }
                    }
                }
                "close" => {
                    merge_unique(
                        &mut t.pending_verifications,
                        v.pending_verifications.clone(),
                    );
                    merge_unique(&mut t.design_improvements, v.design_improvements.clone());
                    if can_update_verif(v.verification_state, t.verification_state) {
                        t.verification_state = v.verification_state;
                    }
                    if v.goal_state == GoalState::Met {
                        if t.last.is_some()
                            && t.verification_state == VerificationState::Verified
                        {
                            t.goal_state = GoalState::Met;
                        } else if t.last.is_some() {
                            t.goal_state = GoalState::ImplementedPendingVerification;
                        } else if matches!(
                            t.goal_state,
                            GoalState::Pending | GoalState::InProgress
                        ) {
                            t.goal_state = GoalState::Incomplete;
                        }
                    } else if v.goal_state != GoalState::Pending {
                        t.goal_state = v.goal_state;
                    }
                    let final_status = if t.last.is_some() { "ready" } else { "partial" };
                    let reason = if v.reason.trim().is_empty() {
                        "cerrada tras supervisión de ronda"
                    } else {
                        v.reason.trim()
                    };
                    t.close(final_status, reason, now);
                }
                "hold" | "blocked" => {
                    t.goal_state = GoalState::Blocked;
                    let reason = if v.reason.trim().is_empty() {
                        "bloqueada por supervisión de ronda"
                    } else {
                        v.reason.trim()
                    };
                    t.close("blocked", reason, now);
                }
                _ => {}
            }
        }

        let idea_limit = self.grant.idea_cap().min(MAX_PLAN_ITEMS as u32) as usize;
        let area_allowed = |category: &str| -> bool {
            if yolo || allowed_areas.is_empty() {
                return true;
            }
            match category {
                "performance" => allowed_areas.contains(&super::Area::Rendimiento),
                "visual" => allowed_areas.contains(&super::Area::Diseno),
                "feature" | "goal" => allowed_areas.contains(&super::Area::Features),
                "security" => allowed_areas.contains(&super::Area::Seguridad),
                "docs" | "documentation" => allowed_areas.contains(&super::Area::Documentacion),
                "tests" | "testing" => allowed_areas.contains(&super::Area::Pruebas),
                _ => false,
            }
        };

        review.added_tracks.clear();
        let mut next_x = 1usize;
        for mut pt in proposed_tracks {
            if self.tracks.len() >= idea_limit {
                break;
            }
            if pt.title.trim().is_empty() {
                continue;
            }
            if pt.criteria.is_empty() {
                pt.criteria = vec![pt.title.trim().to_owned()];
            }
            if pt.category == "performance" && self.grant.benchmark.is_none() {
                continue;
            }
            if !matches!(pt.category.as_str(), "feature" | "performance" | "visual" | "goal") {
                continue;
            }
            if !area_allowed(&pt.category) {
                continue;
            }
            let norm_title = super::super::fold(pt.title.trim());
            if self
                .tracks
                .iter()
                .any(|existing| super::super::fold(existing.title.trim()) == norm_title)
            {
                continue;
            }
            let id = loop {
                let candidate_id = format!("X{next_x}");
                next_x += 1;
                if !self.tracks.iter().any(|existing| existing.id == candidate_id) {
                    break candidate_id;
                }
            };
            pt.id = id.clone();
            pt.origin = "supervisor_proposed".into();
            pt.status = "pending".into();
            pt.goal_state = GoalState::Pending;
            pt.verification_state = VerificationState::Unverified;
            pt.budget = 1;
            pt.last = None;
            pt.latest_candidate = None;
            pt.passes = 0;
            pt.fixes = 0;
            pt.started_ms = 0;
            pt.ended_ms = 0;
            self.tracks.push(pt);
            review.added_tracks.push(id);
        }

        review.round = self.current_round();
        review.created_ms = now;
        self.round_reviews.push(review);
        self.round = self.current_round() + 1;
        self.round_done_tracks.clear();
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

    #[test]
    fn discovery_retries_interrupted_clean_and_bounded_timeout_but_blocks_auth_and_uncertain() {
        let mut n = run();
        n.tracks.clear();
        n.grant.kind = "descubrimiento".into();
        n.attempts.push(Attempt {
            track: "D0".into(),
            role: "discover".into(),
            state: "interrupted_clean".into(),
            failure_class: Some(FailureClass::InterruptedClean),
            ..Default::default()
        });
        assert_eq!(n.next(0, 1).unwrap().role, "discover");

        n.attempts.push(Attempt {
            track: "D0".into(),
            role: "discover".into(),
            state: "timed_out".into(),
            failure_class: Some(FailureClass::TaskTimeout),
            ..Default::default()
        });
        // Within retry_budget.max_timeout == 1 -> still retryable.
        assert_eq!(n.next(0, 2).unwrap().role, "discover");

        // Second timeout exceeds max_timeout == 1 -> stops retrying.
        n.attempts.push(Attempt {
            track: "D0".into(),
            role: "discover".into(),
            state: "timed_out".into(),
            failure_class: Some(FailureClass::TaskTimeout),
            ..Default::default()
        });
        assert!(n.next(0, 3).is_none());

        // Auth/permission failure must never retry even on first failure.
        let mut auth = run();
        auth.tracks.clear();
        auth.grant.kind = "descubrimiento".into();
        auth.unavailable.push(0);
        auth.attempts.push(Attempt {
            track: "D0".into(),
            role: "discover".into(),
            executor: 0,
            state: "failed".into(),
            failure_class: Some(FailureClass::AuthOrPermission),
            ..Default::default()
        });
        assert!(auth.next(0, 1).is_none());
    }

    #[test]
    fn implemented_pending_verification_runs_critic_without_marking_reviewed_then_supervises() {
        let mut n = run();
        n.tracks[0].category = "visual".into();
        n.tracks[0].status = "implemented_pending_verification".into();
        n.tracks[1].close("ready", "ok", 1);
        n.candidates.push(Candidate {
            id: "c1".into(),
            track: "F1".into(),
            sha: "b".repeat(40),
            stage: "implemented_pending_verification".into(),
            verification_state: VerificationState::Unverified,
            pending_verifications: vec!["captura visual pendiente".into()],
            ..Default::default()
        });

        // Unverified pending candidate runs verify first.
        assert_eq!(n.next(1, 2).unwrap().role, "verify");

        // After partial verification without screenshots, critic_tech still evaluates.
        n.candidates[0].verification_state = VerificationState::Partial;
        let step = n.next(1, 3).unwrap();
        assert_eq!((step.track.as_str(), step.role), ("F1", "critic_tech"));

        // Judge keeps stage != reviewed and does not promote t.last.
        n.judge(
            0,
            vec![],
            json!({
                "audit": "ok",
                "design_improvements": ["ajustar contraste"],
                "pending_verifications": ["revisar en móvil"]
            }),
            4,
        );
        assert_eq!(n.candidates[0].stage, "implemented_pending_verification");
        assert!(n.candidates[0].evaluated_pending);
        assert!(n.tracks[0].last.is_none());
        assert_eq!(n.tracks[0].status, "implemented_pending_verification");
        assert_eq!(
            n.tracks[0].goal_state,
            GoalState::ImplementedPendingVerification
        );
        assert_eq!(n.tracks[0].verification_state, VerificationState::Partial);
        assert!(n.tracks[0].design_improvements.contains(&"ajustar contraste".to_owned()));
        assert!(n.tracks[0].pending_verifications.contains(&"revisar en móvil".to_owned()));

        // Next step is round-end supervision, not an infinite critic loop.
        let sup = n.next(1, 5).unwrap();
        assert_eq!((sup.track.as_str(), sup.role), ("S0", "supervise"));
    }

    #[test]
    fn supervise_fires_at_round_end_and_apply_supervision_advances_rounds_with_bounded_proactive_tracks() {
        let args = json!({
            "kind": "pistas",
            "objective": "Ideas",
            "plan": ["uno", "dos"],
            "max_ideas": 3,
            "executors": [{"program": "codex"}, {"program": "claude"}],
            "checks": [["cargo", "test"]]
        });
        let mut n = Night::new(&args, &"a".repeat(40), &Default::default(), 0, false).unwrap();
        n.tracks[0].spec = Some(json!({}));
        n.tracks[1].spec = Some(json!({}));

        // Complete F1 as ready and F2 as incomplete in Round 1.
        n.candidates.push(candidate("b", "verified"));
        n.judge(0, vec![], json!({"coverage": ["C1"]}), 2);
        assert_eq!(n.tracks[0].status, "ready");

        n.candidates.push(Candidate {
            id: "c".into(),
            sha: "c".repeat(40),
            track: "F2".into(),
            stage: "verified".into(),
            ..Default::default()
        });
        n.judge(
            1,
            vec![],
            json!({"pending_items": ["falta caso borde"], "goal_state": "incomplete"}),
            3,
        );
        assert_eq!(n.tracks[1].status, "incomplete");
        assert_eq!(n.tracks[1].goal_state, GoalState::Incomplete);

        // Both tracks finished Round 1 -> supervise fires!
        let sup = n.next(2, 4).unwrap();
        assert_eq!((sup.track.as_str(), sup.role), ("S0", "supervise"));

        let mut allowed_areas = std::collections::BTreeSet::new();
        allowed_areas.insert(crate::aether::workbench::Area::Features);
        let review = RoundReview {
            mode: "model".into(),
            summary: "Ronda 1 revisada".into(),
            track_verdicts: vec![
                // Closed track F1 must not be reopened.
                TrackVerdict {
                    track: "F1".into(),
                    action: "continue".into(),
                    reason: "no debe reabrir".into(),
                    ..Default::default()
                },
                TrackVerdict {
                    track: "F2".into(),
                    action: "continue".into(),
                    reason: "completar borde".into(),
                    design_improvements: vec!["extraer helper".into()],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let proposed = vec![
            // Disallowed: performance without benchmark.
            Track {
                category: "performance".into(),
                title: "Cachear".into(),
                criteria: vec!["-10%".into()],
                ..Default::default()
            },
            // Disallowed: visual outside allowed_areas (Features only).
            Track {
                category: "visual".into(),
                title: "Pulir tema".into(),
                criteria: vec!["contraste".into()],
                ..Default::default()
            },
            // Allowed: feature within idea_cap (3).
            Track {
                category: "feature".into(),
                title: "Exportar resumen".into(),
                criteria: vec!["genera markdown".into()],
                ..Default::default()
            },
            // Excess beyond idea_cap (3): must be dropped.
            Track {
                category: "feature".into(),
                title: "Cuarta idea fuera de tope".into(),
                criteria: vec!["no cabe".into()],
                ..Default::default()
            },
        ];

        n.apply_supervision(review, proposed, &allowed_areas, false, 2, 5);
        assert_eq!(n.current_round(), 2);
        assert!(n.round_done_tracks.is_empty());
        assert_eq!(n.round_reviews.len(), 1);
        assert_eq!(n.round_reviews[0].round, 1);
        assert_eq!(n.round_reviews[0].added_tracks, vec!["X1"]);
        assert_eq!(n.tracks[0].status, "ready", "closed track stays closed");
        assert_eq!(n.tracks[1].status, "incomplete");
        assert!(n.tracks[1].design_improvements.contains(&"extraer helper".to_owned()));
        assert_eq!(n.tracks.len(), 3);
        assert_eq!(n.tracks[2].id, "X1");
        assert_eq!(n.tracks[2].origin, "supervisor_proposed");

        // Round 2 resumes incomplete F2 on its prior candidate SHA.
        let r2 = n.next(2, 6).unwrap();
        let c_sha = "c".repeat(40);
        assert_eq!(
            (r2.track.as_str(), r2.role, r2.base.as_str()),
            ("F2", "implement", c_sha.as_str())
        );
    }

    #[test]
    fn until_return_horizon_ignores_zero_deadline_and_stops_cleanly_on_return() {
        let limits = crate::aether::workbench::Limits {
            until_return: true,
            max_hours: None,
            ..Default::default()
        };
        let args = json!({
            "kind": "objetivo",
            "objective": "Trabajar hasta volver",
            "executors": [{"program": "claude"}],
            "checks": [["cargo", "test"]]
        });
        let mut n = Night::new(&args, &"a".repeat(40), &limits, 1000, false).unwrap();
        assert_eq!(n.grant.horizon, Horizon::UntilReturn);
        assert_eq!(n.grant.deadline, 0);
        assert_eq!(n.grant.until("implement", 50_000), 50_000 + n.grant.timeout_ms);
        assert_eq!(n.next(0, 999_999_999).unwrap().role, "implement");

        n.return_requested_ms = Some(1_000_000_000);
        assert!(n.next(0, 1_000_000_001).is_none());
        assert_eq!(n.tracks[0].status, "partial");
        assert_eq!(n.tracks[0].reason, "el usuario volvió");
    }

    #[test]
    fn apply_supervision_cannot_fabricate_verified_or_goal_met_on_unverified_tracks() {
        let mut n = run();
        // F1: unverified, no reviewed candidate (last = None).
        n.tracks[0].status = "active".into();
        n.tracks[0].goal_state = GoalState::InProgress;
        n.tracks[0].verification_state = VerificationState::Unverified;

        // F2: partially verified with a reviewed candidate (last = Some).
        n.candidates.push(Candidate {
            id: "c2".into(),
            sha: "b".repeat(40),
            track: "F2".into(),
            stage: "reviewed".into(),
            verification_state: VerificationState::Partial,
            ..Default::default()
        });
        n.tracks[1].status = "incomplete".into();
        n.tracks[1].last = Some("c2".into());
        n.tracks[1].goal_state = GoalState::Incomplete;
        n.tracks[1].verification_state = VerificationState::Partial;

        let review = RoundReview {
            mode: "model".into(),
            summary: "intento de inflar estados".into(),
            track_verdicts: vec![
                TrackVerdict {
                    track: "F1".into(),
                    action: "close".into(),
                    goal_state: GoalState::Met,
                    verification_state: VerificationState::Verified,
                    reason: "afirma verificado sin checks".into(),
                    ..Default::default()
                },
                TrackVerdict {
                    track: "F2".into(),
                    action: "close".into(),
                    goal_state: GoalState::Met,
                    verification_state: VerificationState::Verified,
                    reason: "afirma verificado desde parcial".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        n.apply_supervision(
            review,
            vec![],
            &std::collections::BTreeSet::new(),
            true,
            1,
            10,
        );

        assert_eq!(n.tracks[0].verification_state, VerificationState::Unverified);
        assert_eq!(n.tracks[0].goal_state, GoalState::Incomplete);
        assert_eq!(n.tracks[0].status, "partial");

        assert_eq!(n.tracks[1].verification_state, VerificationState::Partial);
        assert_eq!(
            n.tracks[1].goal_state,
            GoalState::ImplementedPendingVerification
        );
        assert_eq!(n.tracks[1].status, "ready");

        // Failed verification state cannot be overwritten to Partial/Verified via "verify".
        let mut failed_night = run();
        failed_night.tracks[0].status = "incomplete".into();
        failed_night.tracks[0].verification_state = VerificationState::Failed;
        failed_night.candidates.push(Candidate {
            id: "c3".into(),
            sha: "c".repeat(40),
            track: "F1".into(),
            stage: "partial".into(),
            verification_state: VerificationState::Failed,
            ..Default::default()
        });
        let review_failed = RoundReview {
            mode: "model".into(),
            summary: "intento de tapar fallo".into(),
            track_verdicts: vec![TrackVerdict {
                track: "F1".into(),
                action: "verify".into(),
                verification_state: VerificationState::Partial,
                reason: "ignorar fallo".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        failed_night.apply_supervision(
            review_failed,
            vec![],
            &std::collections::BTreeSet::new(),
            true,
            1,
            11,
        );
        assert_eq!(
            failed_night.tracks[0].verification_state,
            VerificationState::Failed
        );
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
