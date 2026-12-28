//! Entry and revalidation: the only grant is the one on the written card.
use super::{trees, Night};
use crate::aether::{
    protocol::Call,
    workbench::{self as wb, Kind, Limits, Status, Workbench, WorkbenchOp},
    Aether, Op, ToolOutcome,
};
use crate::persistence::Memory;
use std::path::Path;

pub(in crate::aether) fn card(w: &Workbench) -> String {
    let n = w.night.as_ref().expect("structured workbench");
    format!("Encargo {} · {} · {}\nIndependencia de AETHER: {}.\n{}\nPara ajustar estos términos, rechaza y crea otro encargo.",w.id,w.repo,w.base_branch,wb::describe(&w.limits),n.card())
}

impl Aether {
    pub(in crate::aether) fn night_start(
        &self,
        memory: &Memory,
        call: &Call,
        repo: &Path,
        base: &str,
        limits: Limits,
    ) -> Result<ToolOutcome, String> {
        let now = crate::collector::now_ms();
        let sha = trees::tip(repo, base)?;
        let git_only = crate::aether::cloud_policy::git_only(Some(memory), repo);
        let scope = if call.args["cloud"] == true {
            self.night_scope(repo, base, &sha).map_err(|e| {
                if git_only {
                    format!("git-only: host externo no autorizado. {e}")
                } else {
                    e
                }
            })?
        } else {
            serde_json::Value::Null
        };
        let mut args = call.args.clone();
        if let Some(original) = self.workbenches.original() {
            if self.user_cut.load(std::sync::atomic::Ordering::SeqCst) != 0
                || crate::assistant::redact(&original) != original
            {
                return Err("El encargo se cortó o incluye material sensible. Envía solo la petición completa sin credenciales.".into());
            }
            args["objective"] = serde_json::Value::String(original);
        } else if !cfg!(test) {
            return Err("Falta el mensaje original del usuario".into());
        }
        let mut n = Night::new(
            &args,
            &sha,
            &limits,
            now,
            git_only && scope["external"] != true,
        )?;
        n.grant.scope = scope;
        let kind = if n.grant.kind == "mejora" {
            Kind::Improve
        } else {
            Kind::Goal
        };
        let mut w = Workbench::new(
            &crate::aether::dispatch::tools::new_shortid(),
            self.conversation_key(),
            &repo.to_string_lossy(),
            base,
            &n.grant.original,
            kind,
            limits,
            &n.grant.plan,
            now,
        )?;
        n.grant.approval_sha = Some(n.grant.compute_approval_sha(
            &w.repo,
            &w.base_branch,
            &w.limits,
        ));
        w.night = Some(n);
        {
            let _held = self.workbenches.hold();
            for mut stale in memory
                .workbenches_active()?
                .into_iter()
                .filter(|s| s.status == Status::PendingApproval && s.conversation == w.conversation)
            {
                stale.cancel()?;
                if !self.store(memory, &stale) {
                    return Err("no se pudo reemplazar la solicitud anterior".into());
                }
            }
            memory.workbench_create(&w, "aether", now)?;
        }
        Ok(self.ask_op(
            Op::Workbench(Box::new(WorkbenchOp::Night {
                id: w.id.clone(),
                card: card(&w),
                revision: 0,
            })),
            vec![],
        ))
    }

    pub(in crate::aether) fn night_confirm(
        &self,
        memory: &Memory,
        id: &str,
        asked: &str,
        revision: u64,
    ) -> Result<String, String> {
        let _held = self.workbenches.hold();
        let mut w = memory.workbench_load(id)?.ok_or("encargo desconocido")?;
        let n = w.night.as_ref().ok_or("sin contrato nocturno")?;
        let now = crate::collector::now_ms();
        let repo = Path::new(&w.repo);
        self.mission_repo_allowed(repo)?;
        if !n.grant.target.is_local() {
            return Err(
                "Compute 3.1: la delegación a nodos remotos aún no está habilitada; no se inició el encargo".into(),
            );
        }
        if n.integration.is_some()
            || n.tracks.iter().any(|t| t.status == "accepted")
            || n.candidates.iter().any(|c| c.stage == "accepted")
        {
            return Err(
                "ya hay pistas aceptadas o una integración registrada; no se puede reanudar este encargo".into(),
            );
        }
        if n.attempts
            .iter()
            .any(|a| matches!(a.state.as_str(), "launching" | "running"))
        {
            return Err(
                "el intento anterior aún no se ha detenido; espera la reconciliación".into(),
            );
        }
        let expected_sha = n
            .grant
            .compute_approval_sha(&w.repo, &w.base_branch, &w.limits);
        if n.revision != revision
            || card(&w) != asked
            || n.grant.approval_sha.as_deref() != Some(expected_sha.as_str())
            || n.base_moved
            || (n.grant.horizon == super::Horizon::Fixed
                && now.saturating_add(n.grant.reserve_ms) >= n.grant.deadline)
            || (n.grant.cloud
                && self.night_scope(repo, &w.base_branch, &n.grant.base_sha)? != n.grant.scope)
            || (crate::aether::cloud_policy::git_only(Some(memory), repo)
                && n.grant.scope["external"] != true)
            || trees::tip(repo, &w.base_branch)? != n.grant.base_sha
        {
            return Err(
                "la base, política, vigencia o autorización cambió; no se inició el encargo".into(),
            );
        }
        if w.status == Status::PendingApproval {
            w.approve(now)?
        } else {
            w.resume()?
        }
        w.needs_decision = false;
        memory.night_save(&mut w, now)?;
        self.write_report(memory, &w);
        #[cfg(not(test))]
        if let Err(e) = super::daemon::launch(memory) {
            super::daemon::pause_unconfirmed(self, memory, &mut w)
                .map_err(|why| format!("{e}: {why}"))?;
            return Err(format!("encargo en pausa: {e}"));
        }
        Ok(format!(
            "Encargo {id} en cola. Puedes cerrar la TUI, pero mantén el equipo encendido.{}",
            self.report_line(id)
        ))
    }
}
