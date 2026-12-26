//! Morning report from persisted facts, not the root worker's summary.
use super::super::{clean_field, status_word, Workbench};
use super::*;
use std::fmt::Write as _;

fn label(state: &str) -> &str {
    match state {
        "ready" => "Listo para revisión",
        "no_gain" => "Experimento sin mejora",
        "infeasible" => "Inviable",
        "blocked" => "Bloqueado",
        "partial" => "Parcial",
        "accepted" => "Aceptado",
        "rejected" => "Descartado",
        "active" => "En curso",
        _ => "Pendiente",
    }
}

impl Night {
    pub(crate) fn redact_evidence(&self, report: &str) -> String {
        crate::assistant::redact_keeping(report, &|token| {
            token == self.grant.base_sha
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
        if self.base_moved {
            out.push_str("\n**base_moved: la rama base se movió. No se ha hecho rebase ni integración automática.**\n");
        }
        let _ = writeln!(
            out,
            "\n{}\n\n|Pista|Resultado|Pasadas|Duración (s)|Motivo|\n|---|---|---:|---:|---|",
            w.summary
                .as_deref()
                .or(w.pause_reason.as_deref())
                .unwrap_or("")
        );
        for t in &self.tracks {
            let _ = writeln!(
                out,
                "|{}|{}|{}/{}|{}|{}|",
                t.id,
                label(&t.status),
                t.passes,
                t.budget,
                t.ended_ms.saturating_sub(t.started_ms) / 1000,
                clean_field(&t.reason, 280)
                    .unwrap_or_default()
                    .replace('|', "/")
            );
        }
        for t in &self.tracks {
            let _ = writeln!(out, "\n## {} · {}\n{}", t.id, t.title, t.reason);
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
                if w.status.is_final() && !self.base_moved && g.cloud && c.stage == "reviewed" {
                    let _=writeln!(out,"Cloud: /merge {}:{} transfiere el lote a revisión, nunca lo promueve. /discard {}:{} requiere confirmación separada.",w.id,t.id,w.id,t.id);
                }
                if w.status.is_final() && !self.base_moved && !g.cloud && c.stage == "reviewed" {
                    let _ = writeln!(
                        out,
                        "Decisión escrita: /merge {}:{} o /discard {}:{}",
                        w.id, t.id, w.id, t.id
                    );
                }
            } else {
                out.push_str("Sin candidato acreditado para integrar.\n")
            }
            for (i, description) in t.criteria.iter().enumerate() {
                let state = last
                    .map(|c| format!("Cumplido · evidencia {}", c.sha))
                    .unwrap_or_else(|| label(&t.status).to_string());
                let _ = writeln!(out, "- C{}: {} — {}", i + 1, description, state);
            }
            if let Some(spec) = &t.spec {
                let _ = writeln!(out, "Contrato previo: {spec}");
            }
            for c in self.candidates.iter().filter(|c| c.track == t.id) {
                let _=writeln!(out,"\n### {} · {} · {}\n\n{}\nReceta {} · {}\nAntes: {}\nDespués: {}\nRevisión: {}",c.id,c.sha,c.stage,c.diff_stat,c.recipe_sha,c.checks,c.before,c.after,c.review);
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
        let _=writeln!(out,"\n## Intentos e incidencias\n\nRecetas: {:?} · benchmark {:?} · visual {:?}\nCuota observada (puntos porcentuales): {:?}; sin lectura: cuota no medible.",g.checks,g.benchmark,g.visual,w.quota_spent);
        for a in &self.attempts {
            let _ = writeln!(
                out,
                "- {} · {} · {} · {} ({}) · {} / {} · {} → {} · {} · {} · {}",
                a.track,
                a.role,
                a.state,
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
