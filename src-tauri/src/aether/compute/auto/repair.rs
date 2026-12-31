//! A failed cloud build is evidence for a new, explicitly selected agent, never an instruction to run it.
use super::{chat::authorized_origin, node, Checkout, Io, Outcome, Phase, Plan, Record, Store, Work};
use crate::aether::compute::compile::storage;

const NOT_FAILED: &str = "elige el ID de una compilación de la nube que terminó con un error, no un plazo vencido ni un trabajo interrumpido";
const CHANGED: &str = "abre la carpeta y la rama originales en el commit de la compilación fallida; no se envió ningún encargo";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Failure {
    id: String,
    spec: String,
    commit: String,
    exit: u8,
}

impl Failure {
    fn from_build(r: &Record) -> Option<Self> {
        let run = &r.plan.run;
        let receipt = r.receipt.as_ref()?;
        let target = node::bound_target(r).ok()?;
        let exit = u8::try_from(receipt["exit_code"].as_u64()?).ok()?;
        if r.phase != Phase::Ended || r.outcome != Some(Outcome::Failed) || r.stop_requested
            || r.handle.as_deref() != Some(r.id()) || receipt["run"] != r.id()
            || receipt["attempt"] != 1 || receipt["epoch"] != run.epoch || receipt["spec_sha"] != target.wire_sha
            || receipt["state"] != "ended" || receipt["outcome"] != "failed" || exit == 0
            || receipt["platform"] != "linux-x64" || receipt["recipe"] != run.recipe.name {
            return None;
        }
        Some(Self { id: r.id().into(), spec: target.wire_sha, commit: run.source_sha.clone(), exit })
    }

    fn check(&self, db: &Store, repo: &Checkout<'_>, r: &Record) -> Result<(), String> {
        let origin = authorized_origin(db, repo.root, &self.id)?;
        if origin.branch != repo.branch() || repo.head()?.0 != self.commit { return Err(CHANGED.into()); }
        node::bound_target(r)?.current(&db.conn, &r.plan.run)?;
        Ok(())
    }

    // These identifiers are local confirmation data, not part of the agent's instructions.
    pub(super) fn reference(&self) -> String { format!("{} · commit {}", self.id, self.commit) }

    pub(super) fn plan(&self, plan: &Plan) -> Result<(), String> {
        if plan.source.commit != self.commit { return Err(CHANGED.into()); }
        Ok(())
    }

    pub(super) fn recheck(&self, db: &Store, repo: &Checkout<'_>, project: &str) -> Result<(), String> {
        let record = db.lookup(project, &self.id)?;
        if Self::from_build(&record).as_ref() != Some(self) { return Err(NOT_FAILED.into()); }
        self.check(db, repo, &record)
    }
}

pub(super) fn invitation(r: &Record) -> String {
    if Failure::from_build(r).is_none() { return String::new(); }
    format!("\nPara encargar una corrección, elige Codex, Claude, Antigravity, OpenCode o Gentle Shell. Dime el agente y el ID de la nube {:.8}. No he enviado ningún encargo.", r.id())
}

// Never pass a line of tool output to another agent. Only reconstruct known diagnostic identifiers.
fn diagnostic(log: &str) -> String {
    for line in log.lines().rev() {
        if let Some(rest) = line.trim().strip_prefix("error[E") {
            if let Some((code, _)) = rest.split_once(']') {
                if code.len() == 4 && code.bytes().all(|c| c.is_ascii_digit()) {
                    return format!("El registro menciona el error de Rust E{code}.");
                }
            }
        }
        if let Some((_, tail)) = line.split_once("scripts/verify.mjs:") {
            let mut parts = tail.split(':');
            if let Some(row) = parts.next().and_then(|n| n.parse::<u16>().ok()).filter(|n| *n > 0) {
                return format!("La traza apunta a scripts/verify.mjs:{row}.");
            }
        }
    }
    "No hay más detalles verificables del error.".into()
}

pub(super) fn request(
    db: &Store, repo: &Checkout<'_>, project: &str, id: &str, agent: &str, io: &Io<'_>,
) -> Result<(Work, Failure), String> {
    if !matches!(agent, "codex" | "claude" | "antigravity" | "opencode" | "gentle-shell") {
        return Err("elige codex, claude, antigravity, opencode o gentle-shell para este fallo".into());
    }
    let r = db.lookup(project, id)?;
    let failure = Failure::from_build(&r).ok_or(NOT_FAILED)?;
    failure.check(db, repo, &r)?;
    let log = storage::log(db, &r, (io.now)(), io.request).unwrap_or_default();
    let task = format!(
        "Investiga el fallo de {} en Linux (salida {}). {} Si identificas la causa, aplica una corrección mínima con pruebas. Si no, explica qué falta. No relances la compilación.",
        r.plan.run.recipe.name, failure.exit, diagnostic(&log),
    );
    Ok((Work::agent(Some(agent), &task)?, failure))
}
