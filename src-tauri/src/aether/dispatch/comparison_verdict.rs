//! Pure comparison rules. No score is inferred from file counts, tool output or agent claims.

#[derive(Debug, Clone)]
pub(super) struct CandidateFacts {
    pub(super) verification: String,
    pub(super) full_failure: bool,
    pub(super) acceptance: Option<ReviewOutcome>,
    pub(super) settled_clean: bool,
    pub(super) observable_changes: bool,
    pub(super) base_status_known: bool,
    pub(super) base_conflict: bool,
}

/// Typed seam for the independent acceptance reviewer. Results are valid only for the exact branch HEAD and exact
/// acceptance text they inspected; stale findings are never reused after a mission changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReviewOutcome {
    Meets,
    Mixed,
    DoesNotMeet,
}

impl ReviewOutcome {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Meets => "cumple",
            Self::Mixed => "parcial",
            Self::DoesNotMeet => "no cumple",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AcceptanceAssessment {
    pub head: String,
    pub criteria: String,
    pub outcome: ReviewOutcome,
    pub reasons: Vec<String>,
}

pub(super) fn review_is_current(
    review: &AcceptanceAssessment,
    head: Option<&str>,
    criteria: &str,
) -> bool {
    !criteria.trim().is_empty()
        && head.is_some_and(|head| review.head == head && review.criteria == criteria)
}

pub(super) fn verdict_for(facts: [CandidateFacts; 2]) -> String {
    let [a, b] = facts;
    let usable = |f: &CandidateFacts| {
        f.settled_clean && f.observable_changes && f.base_status_known && !f.base_conflict
    };
    if !usable(&a) || !usable(&b) {
        let reason = if !a.base_status_known || !b.base_status_known {
            "no se pudieron comprobar los conflictos frente a la base"
        } else if a.base_conflict || b.base_conflict {
            "hay conflictos observados frente a la base"
        } else if !a.settled_clean || !b.settled_clean {
            "una misión no está asentada, limpia y sin fallos"
        } else {
            "falta un diff completo y observable en ambas misiones"
        };
        return format!(
            "No hay evidencia suficiente para elegir: {reason}. Revisa ambas candidatas."
        );
    }
    if a.acceptance.is_some() || b.acceptance.is_some() {
        if a.acceptance == Some(ReviewOutcome::Meets)
            && b.acceptance == Some(ReviewOutcome::DoesNotMeet)
            && a.verification != "failed"
            && b.verification != "full_passed"
        {
            return "Prefiero la candidata A: la revisión independiente vigente encontró que cumple los criterios, mientras B no los cumple. Revisa también el diff antes de decidir.".into();
        }
        if b.acceptance == Some(ReviewOutcome::Meets)
            && a.acceptance == Some(ReviewOutcome::DoesNotMeet)
            && b.verification != "failed"
            && a.verification != "full_passed"
        {
            return "Prefiero la candidata B: la revisión independiente vigente encontró que cumple los criterios, mientras A no los cumple. Revisa también el diff antes de decidir.".into();
        }
        return "No hay evidencia suficiente para elegir: la revisión independiente no es concluyente o contradice la verificación observada.".into();
    }
    let settled_full_pass = |f: &CandidateFacts| {
        f.settled_clean && f.observable_changes && f.verification == "full_passed"
    };
    let fresh_full_failure =
        |f: &CandidateFacts| f.settled_clean && f.observable_changes && f.full_failure;
    if settled_full_pass(&a) && fresh_full_failure(&b) {
        return "Prefiero la candidata A: tiene verificación completa aprobada y la B registra un fallo completo vigente. No es un juicio de calidad; faltan criterios evaluados.".into();
    }
    if settled_full_pass(&b) && fresh_full_failure(&a) {
        return "Prefiero la candidata B: tiene verificación completa aprobada y la A registra un fallo completo vigente. No es un juicio de calidad; faltan criterios evaluados.".into();
    }
    let reason = if a.verification == "quick_only" || b.verification == "quick_only" {
        "una verificación rápida no acredita la suite completa"
    } else {
        "la evidencia observable no distingue una opción con seguridad"
    };
    format!("No hay evidencia suficiente para elegir: {reason}. Los criterios de aceptación siguen sin evaluar.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_or_unobserved_verification_never_selects_a_candidate() {
        let verdict = verdict_for([facts("full_passed", true), facts("quick_only", true)]);
        assert!(verdict.contains("No hay evidencia suficiente"), "{verdict}");
        let verdict = verdict_for([facts("full_passed", true), facts("full_passed", false)]);
        assert!(verdict.contains("No hay evidencia suficiente"), "{verdict}");
        let verdict = verdict_for([facts("failed", true), full_failure_facts()]);
        assert!(verdict.contains("No hay evidencia suficiente"), "{verdict}");
    }

    #[test]
    fn a_complete_clean_full_pass_can_be_preferred_over_a_current_full_failure() {
        let verdict = verdict_for([facts("full_passed", true), full_failure_facts()]);
        assert!(verdict.starts_with("Prefiero la candidata A:"), "{verdict}");
        assert!(verdict.contains("verificación completa"), "{verdict}");
    }

    #[test]
    fn comparison_abstains_for_conflicts_failed_missions_or_contrary_current_reviews() {
        let mut conflict = facts("full_passed", true);
        conflict.base_conflict = true;
        assert!(
            verdict_for([facts("full_passed", true), conflict]).contains("conflictos observados")
        );

        let mut failed_mission = facts("full_passed", true);
        failed_mission.settled_clean = false;
        assert!(verdict_for([failed_mission, full_failure_facts()])
            .contains("No hay evidencia suficiente"));

        let mut reviewed_meets_but_failed = full_failure_facts();
        reviewed_meets_but_failed.acceptance = Some(ReviewOutcome::Meets);
        let mut reviewed_fails_but_passed = facts("full_passed", true);
        reviewed_fails_but_passed.acceptance = Some(ReviewOutcome::DoesNotMeet);
        assert!(
            verdict_for([reviewed_meets_but_failed, reviewed_fails_but_passed])
                .contains("contradice")
        );
    }

    #[test]
    fn acceptance_review_is_a_separate_head_and_criteria_keyed_seam() {
        let review = AcceptanceAssessment {
            head: "head-a".into(),
            criteria: "criteria".into(),
            outcome: ReviewOutcome::Meets,
            reasons: vec!["criterio comprobado".into()],
        };
        assert!(review_is_current(&review, Some("head-a"), "criteria"));
        assert!(
            !review_is_current(&review, Some("head-b"), "criteria"),
            "a changed commit invalidates prior review"
        );
        assert!(
            !review_is_current(&review, Some("head-a"), "different criteria"),
            "a changed request invalidates prior review"
        );
        let a = CandidateFacts {
            acceptance: Some(ReviewOutcome::Meets),
            ..facts("unobserved", true)
        };
        let b = CandidateFacts {
            acceptance: Some(ReviewOutcome::DoesNotMeet),
            ..facts("unobserved", true)
        };
        assert!(verdict_for([a, b]).contains("revisión independiente vigente"));
    }

    fn facts(verification: &str, settled_clean: bool) -> CandidateFacts {
        CandidateFacts {
            verification: verification.into(),
            full_failure: false,
            acceptance: None,
            settled_clean,
            observable_changes: true,
            base_status_known: true,
            base_conflict: false,
        }
    }

    fn full_failure_facts() -> CandidateFacts {
        CandidateFacts {
            verification: "failed".into(),
            full_failure: true,
            acceptance: None,
            settled_clean: true,
            observable_changes: true,
            base_status_known: true,
            base_conflict: false,
        }
    }
}
