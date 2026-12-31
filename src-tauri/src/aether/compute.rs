//! User-initiated Compute. Merely opening the TUI must not contact an executor.
pub(crate) mod attach;
mod author;
pub(super) mod auto;
mod briefing;
mod compile;
mod continuity;
mod controller;
mod delivery;
mod download;
mod equipos;
mod evidence;
pub(crate) mod fleet;
mod github;
mod local_files;
mod loss;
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
mod vitals;
pub(crate) mod vm;

use super::{workspace, Aether};
use crate::collector::now_ms;
use source::Checkout;
use std::path::{Path, PathBuf};
use store::Store;

/// A local selection, not an authority. Recheck the complete run and its project on Enter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CloudTab {
    pub agent: String,
    pub machine: String,
    pub root: PathBuf,
    pub run: String,
}

impl Aether {
    /// The project may be a working root itself. That is refused elsewhere because an agent there would see
    /// every project at once; Compute only takes the Git repository of the folder, which `Checkout` requires.
    fn compute_folder(&self, input: &str) -> Result<PathBuf, String> {
        let path = Path::new(input);
        if !path.is_absolute() || input.starts_with("//") || input.starts_with(r"\\") {
            return Err("elige una carpeta de proyecto local con ruta absoluta".into());
        }
        let path = workspace::real_path(path)?;
        let root = path.is_dir() && self.roots().iter()
            .any(|r| workspace::real_path(Path::new(r)).is_ok_and(|r| r == path));
        if !root { self.inside_roots(&path)?; }
        Ok(path)
    }

    /// Only the direct chat command has this entry point. What a model may ask for is `auto::chat`, where nothing starts
    /// without a typed yes. Startup, a notification or a periodic refresh cannot approve a proposal.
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
                if verb == Some("conectar") {
                    let line = vm::pasted(args).ok_or("Pega la línea completa que muestra el instalador: empieza por «aether-vm1:» y termina en «:fin».")?;
                    vm::connect(&mut db, &line, now_ms(), &ssh::request)?
                } else if matches!(verb, Some("enviar" | "instantanea" | "instalador" | "permiso" | "proyecto" | "preparar" | "perdida")) {
                    let path = self.compute_folder(folder.ok_or("selecciona un proyecto o usa /equipos @\"ruta absoluta\"")?)?;
                    let repo = Checkout::new(self.runner.as_ref(), &path);
                    let project = db.project(&repo.project_key()?)?;
                    if args == "proyecto" {
                        format!("Identificador de proyecto para la política del nodo: {project}")
                    } else if verb == Some("instalador") {
                        let another = match args["instalador".len()..].trim() {
                            "" => false,
                            "nuevo" => true,
                            _ => return Err("Usa /equipos instalador, o /equipos instalador nuevo para otra máquina.".into()),
                        };
                        vm::installer(&db, &repo, &project, another)?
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
                let path = folder.map(|f| self.compute_folder(f)).transpose()?;
                let project = if let Some(root) = path.as_deref() {
                    let repo = Checkout::new(self.runner.as_ref(), root);
                    let key = repo.project_key()?;
                    if inbox {
                        Some(db.project(&key)?)
                    } else if let Some(project) = db.find_project(&key)? {
                        Some(project)
                    } else {
                        let local = ownership::local_absence(self, Some(root));
                        return Ok(format!("Ausencia · sin historial de Compute en el proyecto seleccionado.\n{local}\n{}", briefing::SCOPED_COSTS));
                    }
                } else { None };
                if inbox {
                    notices::command(&mut db, project.as_deref(), args["avisos".len()..].trim_start())?
                } else {
                    let local = ownership::local_absence(self, path.as_deref());
                    return Ok(briefing::overview(&db, project.as_deref(), now_ms(), report, &local));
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
