//! User-initiated Compute. Merely opening the TUI must not contact an executor.
mod compile;
mod continuity;
mod delivery;
mod download;
mod equipos;
mod evidence;
mod github;
mod machines;
pub(crate) mod measurements;
mod node;
mod ownership;
pub(super) mod pack;
mod placement;
mod remote;
mod source;
mod spending;
mod ssh;
mod store;
mod transfers;

use super::{workspace, Aether};
use crate::collector::now_ms;
use source::Checkout;
use std::path::{Path, PathBuf};
use store::Store;

impl Aether {
    fn compute_folder(&self, input: &str) -> Result<PathBuf, String> {
        let path = Path::new(input);
        if !path.is_absolute() || input.starts_with("//") || input.starts_with(r"\\") {
            return Err("elige una carpeta de proyecto local con ruta absoluta".into());
        }
        let path = workspace::real_path(path)?;
        self.inside_roots(&path)?;
        Ok(path)
    }

    /// Only the direct chat command has this entry point. A model, startup,
    /// notification or periodic refresh cannot approve a proposal.
    pub(crate) fn compute_command(&self, command: &str, args: &str, selected: Option<&str>) -> Result<String, String> {
        if command == "compilar" && (matches!(args,"ayuda" | "help") || (args.is_empty() && selected.is_none())) {
            return Ok(compile::help());
        }
        if command == "llevar" && matches!(args.trim(), "" | "ayuda" | "help") {
            return Ok(continuity::HELP.into());
        }
        let data = self.assistant.memory().and_then(|m| m.live_data_dir())
            .ok_or("Compute necesita una carpeta de datos persistente; no se envió nada")?;
        let mut db = Store::open(&data)?;
        let mut body = match command {
            "compilar" => {
                let (folder, args) = compile::folder_prefix(args,selected)?;
                let path = self.compute_folder(folder.ok_or_else(compile::help)?)?;
                let repo = Checkout::new(self.runner.as_ref(), &path);
                let project = db.project(&repo.project_key()?)?;
                compile::command(&mut db,&repo,&project,args,now_ms)?
            }
            "gasto" => spending::command(&mut db, args, now_ms())?,
            "equipos" => {
                let (folder, args) = compile::folder_prefix(args, selected)?;
                let project = if matches!(args.split_whitespace().next(), Some("permiso" | "proyecto")) {
                    let path = self.compute_folder(folder.ok_or_else(compile::help)?)?;
                    let repo = Checkout::new(self.runner.as_ref(), &path);
                    Some(db.project(&repo.project_key()?)?)
                } else { None };
                if args == "proyecto" {
                    format!("Identificador de proyecto para la política del nodo: {}", project.ok_or_else(compile::help)?)
                } else {
                    equipos::command(&mut db,project.as_deref(),args,now_ms())?
                }
            }
            "llevar" => {
                let (folder, args) = compile::folder_prefix(args, selected)?;
                let path = self.compute_folder(folder.ok_or(continuity::HELP)?)?;
                let repo = Checkout::new(self.runner.as_ref(), &path);
                let project = db.project(&repo.project_key()?)?;
                continuity::command(&mut db, &repo, &project, args, now_ms, &ssh::request,
                    || ownership::idle(self, &path))?
            }
            "ausencia" => {
                let (folder, args) = compile::folder_prefix(args, selected)?;
                if !args.is_empty() { return Err("usa /ausencia o /ausencia @\"ruta del proyecto\"".into()); }
                let project = if let Some(folder) = folder {
                    let path = self.compute_folder(folder)?;
                    let repo = Checkout::new(self.runner.as_ref(), &path);
                    Some(db.project(&repo.project_key()?)?)
                } else { None };
                continuity::absence(&db, project.as_deref(), now_ms())?
            }
            _ => return Err("orden de Compute desconocida".into()),
        };
        if !db.read_only && db.snapshot(now_ms()).is_err() {
            body.push_str("\nAviso: no se pudo crear la copia diaria del historial. No repitas el envío.");
        }
        Ok(body)
    }
}
