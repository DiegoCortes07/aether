//! User-initiated Compute. Merely opening the TUI must not contact an executor.
mod author;
mod briefing;
mod compile;
mod continuity;
mod delivery;
mod download;
mod equipos;
mod evidence;
mod github;
mod local_files;
mod machines;
pub(crate) mod measurements;
mod node;
mod notices;
mod ownership;
pub(super) mod pack;
mod placement;
mod private;
mod quarantine;
mod remote;
mod results;
mod snapshot;
mod source;
mod spending;
mod ssh;
mod store;
mod transfers;
mod upload;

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
        if command == "equipos" && matches!(args.trim(), "enviar" | "enviar ayuda" | "enviar help") {
            return Ok(upload::HELP.into());
        }
        let data = self.assistant.memory().and_then(|m| m.live_data_dir())
            .ok_or("Compute necesita una carpeta de datos persistente; no se envió nada")?;
        let mut db = Store::open(&data)?;
        let mut body = match command {
            "compilar" if args.trim_matches(' ') == "recursos" => measurements::summary(&db)?,
            "compilar" => {
                let (folder, args) = compile::folder_prefix(args,selected)?;
                let path = self.compute_folder(folder.ok_or_else(compile::help)?)?;
                let repo = Checkout::new(self.runner.as_ref(), &path);
                let project = db.project(&repo.project_key()?)?;
                if args.split_whitespace().next() == Some("avisar") {
                    let _turn = self.turn.try_lock().map_err(|_| "Hay un turno en curso.")?;
                    if self.pending.try_lock().map_err(|_| "Hay una acción en curso.")?.is_some() {
                        return Err("Resuelve primero la confirmación pendiente.".into());
                    }
                    author::command(&mut db, &project, args["avisar".len()..].trim_start(), now_ms,
                        |sha| ownership::owner(self, &path, sha),
                        |owner, text| self.assistant.execute_approved_compute_notice(
                            &owner.terminal_id, owner.started_ms, &owner.live, text,
                        ).map(|_| ()).map_err(|_| "envío no confirmado".to_owned()))?
                } else {
                    compile::command(&mut db, &repo, &project, args, now_ms)?
                }
            }
            "gasto" => spending::command(&mut db, args, now_ms())?,
            "equipos" => {
                let (folder, args) = compile::folder_prefix(args, selected)?;
                let verb = args.split_whitespace().next();
                if matches!(verb, Some("enviar" | "instantanea" | "permiso" | "proyecto" | "preparar")) {
                    let path = self.compute_folder(folder.ok_or("selecciona un proyecto o usa /equipos @\"ruta absoluta\"")?)?;
                    let repo = Checkout::new(self.runner.as_ref(), &path);
                    let project = db.project(&repo.project_key()?)?;
                    if args == "proyecto" {
                        format!("Identificador de proyecto para la política del nodo: {project}")
                    } else if verb == Some("instantanea") {
                        snapshot::command(&db, &repo, &project, args["instantanea".len()..].trim_start())?
                    } else if verb == Some("enviar") {
                        upload::command(&mut db, &repo, &project, args["enviar".len()..].trim_start(), now_ms, &ssh::request)?
                    } else {
                        equipos::command(&mut db, Some(&project), args, now_ms())?
                    }
                } else {
                    equipos::command(&mut db, None, args, now_ms())?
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
                let inbox = args.split_whitespace().next() == Some("avisos");
                let report = args.trim() == "informe";
                if !inbox && !report && !args.is_empty() {
                    return Err("usa /ausencia [@\"ruta del proyecto\"] [informe | avisos]".into());
                }
                let project = if let Some(folder) = folder {
                    let path = self.compute_folder(folder)?;
                    let repo = Checkout::new(self.runner.as_ref(), &path);
                    Some(db.project(&repo.project_key()?)?)
                } else { None };
                if report {
                    briefing::summary(&db, project.as_deref(), now_ms())?
                } else if inbox {
                    notices::command(&mut db, project.as_deref(), args["avisos".len()..].trim_start())?
                } else {
                    let summary = continuity::absence(&db, project.as_deref(), now_ms())?;
                    let unread = notices::unread(&db, project.as_deref())?;
                    format!("{summary}\nAvisos de Compute sin leer: {unread} · /ausencia avisos · /ausencia informe")
                }
            }
            _ => return Err("orden de Compute desconocida".into()),
        };
        if !db.read_only && db.snapshot(now_ms()).is_err() {
            body.push_str("\nAviso: no se pudo crear la copia diaria del historial. No repitas el envío.");
        }
        Ok(body)
    }
}
