//! Morning report from persisted facts, not the root worker's summary.
use super::super::{clean_field, status_word, Status, Workbench};
use super::*;
use std::fmt::Write as _;

fn label(state: &str) -> &str {
    match state {
        "ready" => "Listo para revisión",
        "no_gain" => "Experimento sin mejora",
        "infeasible" => "Inviable",
        "blocked" => "Bloqueado",
        "partial" => "Parcial",
        "incomplete" => "Incompleta",
        "implemented_pending_verification" => "Implementada (verificación pendiente)",
        "accepted" => "Aceptado",
        "rejected" => "Descartado",
        "active" => "En curso",
        _ => "Pendiente",
    }
}

fn origin_label(origin: &str) -> &str {
    match origin {
        "discovered" => "descubierta",
        "supervisor_proposed" => "propuesta por Aether",
        "user" | "" => "usuario",
        other => other,
    }
}

fn format_executor(g: &Grant, idx: usize) -> String {
    g.executors
        .get(idx)
        .map(|e| {
            let mut s = e.program.clone();
            if let Some(m) = &e.model {
                s.push_str(&format!(" ({m})"));
            }
            if let Some(p) = &e.profile {
                s.push_str(&format!(" [{p}]"));
            }
            s
        })
        .unwrap_or_else(|| "—".to_owned())
}

fn track_agent(n: &Night, track_id: &str) -> String {
    n.grant
        .allocation
        .iter()
        .find(|a| a.track == track_id)
        .map(|a| format_executor(&n.grant, a.executor))
        .or_else(|| {
            n.attempts
                .iter()
                .rev()
                .find(|a| {
                    a.track == track_id
                        && matches!(a.role.as_str(), "implement" | "fix" | "specify")
                })
                .map(|a| format_executor(&n.grant, a.executor))
        })
        .unwrap_or_else(|| "—".to_owned())
}

fn track_turn_label(n: &Night, t: &Track) -> &'static str {
    if let Some(ts) = n
        .attempts
        .iter()
        .rev()
        .find(|a| a.track == t.id)
        .and_then(|a| a.turn_state)
        .or_else(|| {
            n.candidates
                .iter()
                .rev()
                .find(|c| c.track == t.id)
                .and_then(|c| c.turn_state)
        })
    {
        return ts.label();
    }
    match n
        .attempts
        .iter()
        .rev()
        .find(|a| a.track == t.id)
        .map(|a| a.state.as_str())
    {
        Some("launching" | "running") => TurnState::Running.label(),
        Some("ok") => TurnState::Finished.label(),
        Some("timed_out") => TurnState::TimedOut.label(),
        Some("blocked") => TurnState::Blocked.label(),
        Some("interrupted_clean") => TurnState::Interrupted.label(),
        Some("uncertain") => TurnState::Uncertain.label(),
        _ => "sin turno",
    }
}

fn failure_class_label(fc: FailureClass) -> &'static str {
    match fc {
        FailureClass::TransientInfra => "infra_transitoria",
        FailureClass::ProviderUnavailable => "proveedor_no_disponible",
        FailureClass::QuotaExhausted => "cuota_agotada",
        FailureClass::TaskTimeout => "timeout_tarea",
        FailureClass::AuthOrPermission => "permiso_o_auth",
        FailureClass::CodeOrCheckFailure => "fallo_codigo_o_check",
        FailureClass::InterruptedClean => "interrumpido_limpio",
        FailureClass::Uncertain => "estado_incierto",
    }
}

fn clean_cell(s: &str, max: usize) -> String {
    clean_field(s, max).unwrap_or_default().replace('|', "/")
}

impl Night {
    pub(crate) fn redact_evidence(&self, report: &str) -> String {
        crate::assistant::redact_keeping(report, &|token| {
            token == self.grant.base_sha
                || self.grant.approval_sha.as_deref().is_some_and(|s| {
                    token == s || (s.starts_with(token) && token.len() == 12)
                })
                || self.candidates.iter().any(|c| token == c.sha)
                || self.attempts.iter().any(|a| {
                    token == a.key
                        || token == a.branch
                        || token.strip_prefix("aether-cloud/") == Some(&a.key)
                })
        })
    }

    pub(crate) fn report(&self, w: &Workbench) -> String {
        let g = &self.grant;
        let has_pending_attempt = self
            .attempts
            .iter()
            .any(|a| matches!(a.state.as_str(), "launching" | "running"));
        let can_decide = (w.status.is_final()
            || (!g.cloud && w.status == Status::Paused && !has_pending_attempt))
            && !self.base_moved;

        let mut out = format!(
            "# Encargo {} · {} · {}\n\n{}\n\n{} · {} @ {} · {} de {} iteraciones\n",
            w.id,
            g.kind,
            status_word(w.status),
            g.original,
            w.repo,
            w.base_branch,
            g.base_sha,
            w.iterations,
            g.max_iterations
        );
        let return_note = self
            .return_requested_ms
            .map(|ts| format!(" (regreso solicitado: {ts} ms UTC)"))
            .unwrap_or_default();
        let approval_note = g
            .approval_sha
            .as_deref()
            .map(|s| format!(" · Aprobación: {}", s.chars().take(12).collect::<String>()))
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "Horizonte: {}{} · Ronda: {} · Destino: {}{}",
            g.horizon.label(),
            return_note,
            self.current_round(),
            g.target.label(),
            approval_note
        );
        if self.base_moved {
            out.push_str("\n**base_moved: la rama base se movió. No se ha hecho rebase ni integración automática.**\n");
        }
        let _ = writeln!(
            out,
            "\n{}\n\n|Pista|Origen|Agente|Resultado|Turno|Objetivo|Verificación|Pasadas|Duración (s)|Motivo|\n|---|---|---|---|---|---|---|---:|---:|---|",
            w.summary
                .as_deref()
                .or(w.pause_reason.as_deref())
                .unwrap_or("")
        );
        for t in &self.tracks {
            let _ = writeln!(
                out,
                "|{}|{}|{}|{}|{}|{}|{}|{}/{}|{}|{}|",
                t.id,
                origin_label(&t.origin),
                clean_cell(&track_agent(self, &t.id), 80),
                label(&t.status),
                track_turn_label(self, t),
                t.goal_state.label(),
                t.verification_state.label(),
                t.passes,
                t.budget,
                t.ended_ms.saturating_sub(t.started_ms) / 1000,
                clean_cell(&t.reason, 280)
            );
        }
        for t in &self.tracks {
            let agent = track_agent(self, &t.id);
            let turn = track_turn_label(self, t);
            let _ = writeln!(out, "\n## {} · {}\n{}", t.id, t.title, t.reason);
            let _ = writeln!(
                out,
                "Origen: {} · Agente asignado: {}",
                origin_label(&t.origin),
                agent
            );
            let _ = writeln!(
                out,
                "**Turno:** {} · **Cumplimiento del objetivo:** {} · **Verificación:** {}",
                turn,
                t.goal_state.label(),
                t.verification_state.label()
            );

            let latest_cand = t
                .latest_candidate
                .as_deref()
                .and_then(|id| self.candidates.iter().find(|c| c.track == t.id && c.id == id))
                .or_else(|| self.candidates.iter().rev().find(|c| c.track == t.id));
            let mut verified = t.verified_items.clone();
            let mut pending_verifs = t.pending_verifications.clone();
            if let Some(c) = latest_cand {
                for item in &c.verified_items {
                    if !verified.iter().any(|existing| existing == item) {
                        verified.push(item.clone());
                    }
                }
                for item in &c.pending_verifications {
                    if !pending_verifs.iter().any(|existing| existing == item) {
                        pending_verifs.push(item.clone());
                    }
                }
            }
            if !verified.is_empty() {
                out.push_str("**Verificado:**\n");
                for item in &verified {
                    let _ = writeln!(out, "- {item}");
                }
            }
            if !pending_verifs.is_empty() {
                out.push_str("**Pendiente de verificar:**\n");
                for item in &pending_verifs {
                    let _ = writeln!(out, "- {item}");
                }
            }
            if !t.pending_items.is_empty() {
                out.push_str("**Pendientes detectados:**\n");
                for item in &t.pending_items {
                    let _ = writeln!(out, "- {item}");
                }
            }
            if !t.design_improvements.is_empty() {
                out.push_str("**Mejoras de diseño:**\n");
                for item in &t.design_improvements {
                    let _ = writeln!(out, "- {item}");
                }
            }

            let last = t.last.as_ref().and_then(|id| {
                self.candidates.iter().find(|c| {
                    c.track == t.id
                        && &c.id == id
                        && matches!(c.stage.as_str(), "reviewed" | "accepted")
                })
            });
            if let Some(c) = last {
                let _ = writeln!(
                    out,
                    "Último candidato válido: {} · /diff {}:{}",
                    c.sha, w.id, t.id
                );
                if can_decide && g.cloud && c.stage == "reviewed" {
                    let _ = writeln!(
                        out,
                        "Cloud: /merge {}:{} transfiere el lote a revisión, nunca lo promueve. /discard {}:{} requiere confirmación separada.",
                        w.id, t.id, w.id, t.id
                    );
                    if !pending_verifs.is_empty() {
                        out.push_str("Aviso: quedan verificaciones finales pendientes declaradas.\n");
                    }
                }
                if can_decide && !g.cloud && c.stage == "reviewed" {
                    let _ = writeln!(
                        out,
                        "Decisión escrita: /merge {}:{} o /discard {}:{}",
                        w.id, t.id, w.id, t.id
                    );
                    if !pending_verifs.is_empty() {
                        out.push_str("Aviso: quedan verificaciones finales pendientes declaradas.\n");
                    }
                }
            } else if let Some(c) = latest_cand.filter(|c| !c.sha.is_empty()) {
                let _ = writeln!(
                    out,
                    "Sin candidato acreditado para integrar. Última entrega inspeccionable ({}, {}): /diff {}:{}",
                    c.stage, c.sha, w.id, t.id
                );
            } else {
                out.push_str("Sin candidato acreditado para integrar.\n");
            }
            for (i, description) in t.criteria.iter().enumerate() {
                let state = last
                    .map(|c| match c.goal_state {
                        GoalState::Incomplete => format!("Incompleto · evidencia {}", c.sha),
                        GoalState::ImplementedPendingVerification => {
                            format!("Implementado (verificación pendiente) · evidencia {}", c.sha)
                        }
                        _ => format!("Cumplido · evidencia {}", c.sha),
                    })
                    .unwrap_or_else(|| label(&t.status).to_string());
                let _ = writeln!(out, "- C{}: {} — {}", i + 1, description, state);
            }
            if let Some(spec) = &t.spec {
                let _ = writeln!(out, "Contrato previo: {spec}");
            }
            for c in self.candidates.iter().filter(|c| c.track == t.id) {
                let _ = writeln!(
                    out,
                    "\n### {} · {} · {}\n\n{}\nReceta {} · {}\nAntes: {}\nDespués: {}\nRevisión: {}",
                    c.id, c.sha, c.stage, c.diff_stat, c.recipe_sha, c.checks, c.before, c.after, c.review
                );
            }
            for f in self.findings.iter().filter(|f| f.track == t.id) {
                let _ = writeln!(
                    out,
                    "- {} {} · {} {} ({}) · {} — {} · {} · resuelto por {}",
                    f.candidate,
                    f.id,
                    f.kind,
                    f.severity,
                    f.status,
                    f.criterion,
                    f.evidence,
                    f.suggestion,
                    f.resolved_by.as_deref().unwrap_or("—")
                );
            }
        }
        if !self.round_reviews.is_empty() {
            out.push_str("\n## Revisiones de ronda\n");
            for r in &self.round_reviews {
                let mode = if r.mode.is_empty() {
                    "—"
                } else {
                    r.mode.as_str()
                };
                let _ = writeln!(out, "\n### Ronda {} ({})\n{}", r.round, mode, r.summary);
                if !r.added_tracks.is_empty() {
                    let _ = writeln!(out, "Pistas añadidas: {}", r.added_tracks.join(", "));
                }
                if !r.design_improvements.is_empty() {
                    out.push_str("Mejoras de diseño de ronda:\n");
                    for item in &r.design_improvements {
                        let _ = writeln!(out, "- {item}");
                    }
                }
                for v in &r.track_verdicts {
                    let reason = if v.reason.is_empty() {
                        String::new()
                    } else {
                        format!(" — {}", v.reason)
                    };
                    let _ = writeln!(
                        out,
                        "- {} · acción: {} · objetivo: {} · verificación: {}{}",
                        v.track,
                        v.action,
                        v.goal_state.label(),
                        v.verification_state.label(),
                        reason
                    );
                    if !v.pending_items.is_empty() {
                        let _ = writeln!(out, "  Pendientes: {}", v.pending_items.join("; "));
                    }
                    if !v.pending_verifications.is_empty() {
                        let _ = writeln!(
                            out,
                            "  Pendiente de verificar: {}",
                            v.pending_verifications.join("; ")
                        );
                    }
                    if !v.design_improvements.is_empty() {
                        let _ = writeln!(
                            out,
                            "  Mejoras de diseño: {}",
                            v.design_improvements.join("; ")
                        );
                    }
                }
            }
        }
        let _ = writeln!(
            out,
            "\n## Intentos e incidencias\n\nRecetas: {:?} · benchmark {:?} · visual {:?}\nCuota observada (puntos porcentuales): {:?}; sin lectura: cuota no medible.",
            g.checks, g.benchmark, g.visual, w.quota_spent
        );
        for a in &self.attempts {
            let mut extra = String::new();
            if let Some(ts) = a.turn_state {
                let _ = write!(extra, " · turno: {}", ts.label());
            }
            if let Some(fc) = a.failure_class {
                let _ = write!(extra, " · fallo: {}", failure_class_label(fc));
            }
            let _ = writeln!(
                out,
                "- {} · {} · {}{} · {} ({}) · {} / {} · {} → {} · {} · {} · {}",
                a.track,
                a.role,
                a.state,
                extra,
                g.executors.get(a.executor).map_or("?", |e| &e.program),
                a.version,
                a.branch,
                a.path.display(),
                a.base,
                a.head.as_deref().unwrap_or("—"),
                a.delivery,
                a.ended_ms.saturating_sub(a.started_ms) / 1000,
                a.detail
            );
        }
        for msg in &self.incidents {
            let _ = writeln!(out, "- {msg}");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aether::workbench::{Kind, Limits};
    use serde_json::json;

    #[test]
    fn morning_report_renders_orthogonal_states_round_reviews_and_paused_decisions() {
        let limits = Limits {
            until_return: true,
            max_hours: None,
            ..Limits::default()
        };
        let mut w = Workbench::new(
            "w2",
            None,
            "C:/repo",
            "main",
            "Objetivo global",
            Kind::Goal,
            limits.clone(),
            &[],
            10,
        )
        .unwrap();
        w.status = Status::Paused;
        let args = json!({
            "kind": "pistas",
            "objective": "Dos ideas",
            "plan": ["exportar csv", "panel resumen"],
            "max_ideas": 3,
            "executors": [{"program": "codex", "model": "gpt-5"}, {"program": "claude"}],
            "checks": [["cargo", "test"]]
        });
        let mut n = Night::new(&args, &"a".repeat(40), &limits, 1000, false).unwrap();
        n.grant.approval_sha = Some("0123456789abcdef0123456789abcdef".into());
        n.return_requested_ms = Some(9999);
        n.round = 2;

        // Track F1: reviewed candidate with declared final pending verification -> merge allowed with warning.
        n.tracks[0].status = "ready".into();
        n.tracks[0].goal_state = GoalState::ImplementedPendingVerification;
        n.tracks[0].verification_state = VerificationState::Partial;
        n.tracks[0].verified_items = vec!["cargo test verde".into()];
        n.tracks[0].pending_verifications = vec!["probar exportación en Windows real".into()];
        n.tracks[0].design_improvements = vec!["extraer serializador CSV".into()];
        n.tracks[0].last = Some("c1".into());
        n.tracks[0].latest_candidate = Some("c1".into());
        n.candidates.push(Candidate {
            id: "c1".into(),
            track: "F1".into(),
            attempt: "a1".into(),
            sha: "b".repeat(40),
            stage: "reviewed".into(),
            goal_state: GoalState::ImplementedPendingVerification,
            verification_state: VerificationState::Partial,
            ..Default::default()
        });

        // Track F2: implemented_pending_verification without accredited candidate -> /diff only, never /merge.
        n.tracks[1].status = "implemented_pending_verification".into();
        n.tracks[1].origin = "supervisor_proposed".into();
        n.tracks[1].goal_state = GoalState::Incomplete;
        n.tracks[1].verification_state = VerificationState::Unverified;
        n.tracks[1].pending_items = vec!["falta conectar estado vacío".into()];
        n.tracks[1].pending_verifications = vec!["ejecutar pruebas e2e".into()];
        n.tracks[1].latest_candidate = Some("c2".into());
        n.candidates.push(Candidate {
            id: "c2".into(),
            track: "F2".into(),
            attempt: "a2".into(),
            sha: "d".repeat(40),
            stage: "implemented_pending_verification".into(),
            turn_state: Some(TurnState::EndedWithPending),
            ..Default::default()
        });

        n.attempts.push(Attempt {
            id: "a1".into(),
            track: "F1".into(),
            role: "implement".into(),
            executor: 0,
            state: "ok".into(),
            turn_state: Some(TurnState::Finished),
            ..Default::default()
        });
        n.attempts.push(Attempt {
            id: "a2".into(),
            track: "F2".into(),
            role: "implement".into(),
            executor: 1,
            state: "timed_out".into(),
            turn_state: Some(TurnState::EndedWithPending),
            failure_class: Some(FailureClass::TaskTimeout),
            ..Default::default()
        });
        n.round_reviews.push(RoundReview {
            round: 1,
            attempt: "s1".into(),
            mode: "model".into(),
            summary: "Ronda 1 revisada contra objetivo literal".into(),
            added_tracks: vec!["X1".into()],
            design_improvements: vec!["unificar helpers de formato".into()],
            track_verdicts: vec![TrackVerdict {
                track: "F2".into(),
                goal_state: GoalState::Incomplete,
                verification_state: VerificationState::Unverified,
                action: "continue".into(),
                reason: "quedan pendientes".into(),
                pending_items: vec!["falta conectar estado vacío".into()],
                pending_verifications: vec!["ejecutar pruebas e2e".into()],
                design_improvements: vec![],
            }],
            created_ms: 5000,
        });

        let report = n.report(&w);
        for expected in [
            "Horizonte: hasta que vuelvas (regreso solicitado: 9999 ms UTC) · Ronda: 2 · Destino: local · Aprobación: 0123456789ab",
            "|Pista|Origen|Agente|Resultado|Turno|Objetivo|Verificación|Pasadas|Duración (s)|Motivo|",
            "codex (gpt-5)",
            "propuesta por Aether",
            "Implementada (verificación pendiente)",
            "**Verificado:**",
            "cargo test verde",
            "**Pendiente de verificar:**",
            "probar exportación en Windows real",
            "**Pendientes detectados:**",
            "falta conectar estado vacío",
            "**Mejoras de diseño:**",
            "extraer serializador CSV",
            "Decisión escrita: /merge w2:F1 o /discard w2:F1",
            "Aviso: quedan verificaciones finales pendientes declaradas.",
            "/diff w2:F2",
            "## Revisiones de ronda",
            "### Ronda 1 (model)",
            "Pistas añadidas: X1",
            "unificar helpers de formato",
            "turno: turno cerrado con pendientes",
            "fallo: timeout_tarea",
        ] {
            assert!(report.contains(expected), "missing {expected} in:\n{report}");
        }
        assert!(!report.contains("/merge w2:F2"));

        // Cloud encargos require final status before offering /merge or /discard.
        n.grant.cloud = true;
        let paused_cloud = n.report(&w);
        assert!(!paused_cloud.contains("/merge w2:F1"));
        assert!(!paused_cloud.contains("/discard w2:F1"));
        n.grant.cloud = false;

        // If a running attempt exists on a paused encargo, selective /merge must NOT be offered.
        n.attempts.push(Attempt {
            id: "a3".into(),
            track: "F2".into(),
            role: "implement".into(),
            state: "running".into(),
            ..Default::default()
        });
        let paused_active = n.report(&w);
        assert!(!paused_active.contains("/merge w2:F1"));
    }
}
