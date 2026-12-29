//! User-typed commands only: the chat asks for the same work through `auto`, with a card of its own.
//! No implicit publication and no "try it locally" on executor failure.
use super::{
    evidence::{CheckStatus, FailureKind, Platform},
    github::{self, Remote, Request},
    node, remote::Action, source::Checkout, ssh, transfers,
    store::{Outcome, Phase, Record, Store},
};

#[cfg(test)]
mod tests;
mod cards;
pub(super) mod resources;
mod preflight;
pub(super) mod storage;
mod absence;
pub(super) use absence::absence;
pub(super) mod analysis;

const HELP: &str = concat!(
    "Trabajos de este proyecto · /compilar full [SHA completo] [en github [desde <rama>]] prepara Windows y Linux.\n",
    "/compilar full|release [SHA completo] en <equipo> propone una receta Linux.\n",
    "/compilar buscar <SHA completo> [página] localiza trabajos anteriores del proyecto; no requiere que el objeto siga local.\n",
    "/compilar ver <id> · actualizar <id> · recoger <id> <huella> [windows|linux|todos] · cancelar <id> <huella> · cerrar <id> <huella> · entrega <id>\n",
    "/compilar comprobar <id> <huella> <usuario> equipo consulta por SSH la preparación de una propuesta Linux, sin compilar.\n",
    "/compilar comprobar <id> <huella> <usuario-gh> <sin-pago|bloqueo-cero> inspecciona una propuesta GitHub (solo lectura, no la inicia).\n",
    "/compilar espacio <id> <huella> <usuario> equipo consulta por SSH el almacenamiento de un intento Linux terminado. No borra nada.\n",
    "/compilar archivos <id> comprueba las copias locales sin conectarse.\n",
    "/compilar entrega <id> archivos exige además las diez copias locales íntegras de Windows y Linux. No integra.\n",
    "/compilar recursos resume mediciones anteriores de este PC, sin distinguir proyectos. Con <id> muestra las mediciones de ese trabajo sin conectarse.\n",
    "/compilar avisar <id> prepara un aviso de fallos nuevos para la misión local; pide confirmación.\n",
    "/compilar destinos [full|release] compara equipos sin conectarse."
);
const FOLDER: &str = "selecciona un proyecto en el radar o escribe /compilar @\"ruta absoluta del proyecto\" full";
const LOCAL: &str = "Compute no ejecuta pruebas en este PC ni lo usa como alternativa; conserva el flujo local habitual para una petición explícita";
const ORIGIN: &str = "el origin actual no coincide con el destino de la solicitud; no se accedió a GitHub";

/// Only an explicit leading @ overrides the selection. Quotes here delimit
/// a path, not a shell string; backslashes in a Windows path remain literal.
pub(super) fn folder_prefix<'a>(args: &'a str, selected: Option<&'a str>) -> Result<(Option<&'a str>, &'a str), String> {
    if args.chars().any(char::is_control) { return Err(FOLDER.into()); }
    let args = args.trim();
    let Some(path) = args.strip_prefix('@') else { return Ok((selected, args)) };
    let (dir, rest) = if let Some(q) = path.strip_prefix('"') {
        q.split_once('"').ok_or(FOLDER)?
    } else {
        path.split_once(char::is_whitespace).unwrap_or((path,""))
    };
    if dir.trim().is_empty() || dir.contains('"')
        || (path.starts_with('"') && !rest.is_empty() && !rest.starts_with(char::is_whitespace)) {
        return Err(FOLDER.into());
    }
    Ok((Some(dir), rest.trim()))
}

pub(super) fn help() -> String {
    format!("{HELP}\n{FOLDER}.\n/equipos: servidores y permisos · /gasto: límites de Compute · /cost: modelos")
}

pub(super) fn command(
    db: &mut Store, repo: &Checkout<'_>, project: &str, args: &str, now: impl Fn() -> u64,
) -> Result<String, String> {
    if args.len() > 512 || args.chars().any(char::is_control) { return Err(HELP.into()); }
    let words = args.split_whitespace().collect::<Vec<_>>();
    let (record, note) = match words.as_slice() {
        [] | ["lista"] => return cards::list(db, project, now()),
        ["ayuda"] | ["help"] => return Ok(help()),
        ["recursos"] => return super::measurements::summary(db),
        ["recursos", id] => return resources::summary(db, &db.lookup(project, id)?),
        ["destinos"] => return super::placement::summary(db, project, "full", now()),
        ["destinos", level] => return super::placement::summary(db, project, level, now()),
        ["aquí" | "aqui"] | ["full", "aquí" | "aqui"] => return Err(LOCAL.into()),
        [level @ ("full" | "release"), tail @ ..] => {
            let (explicit, target, branch_hint) = match tail {
                [] => (None, "github", None),
                [sha] => (Some(*sha), "github", None),
                ["en", target] => (None, *target, None),
                [sha, "en", target] => (Some(*sha), *target, None),
                ["en", "github", "desde", branch] => (None, "github", Some(*branch)),
                [sha, "en", "github", "desde", branch] => (Some(*sha), "github", Some(*branch)),
                _ => return Err(HELP.into()),
            };
            if matches!(target, "aquí" | "aqui" | "pc" | "local") { return Err(LOCAL.into()); }
            let commit = repo.select(explicit)?;
            let r = if target == github::DESTINATION {
                if *level != "full" { return Err("en GitHub usa full: incluye pruebas y release".into()); }
                let src = repo.github_from(&commit, branch_hint)?;
                github::propose(db,project,&commit,&src,now())?
            } else {
                node::propose(db,project,&commit,level,target,now())?
            };
            (r, String::new())
        }
        ["archivos", id] => return super::local_files::summary(db, project, id),
        ["entrega", id] => return super::delivery::summary(db, repo, project, id),
        ["entrega", id, "archivos"] => return super::delivery::with_files(db, repo, project, id),
        ["buscar", commit] => return cards::search_commit(db, project, commit, None, now()),
        ["buscar", commit, page] => return cards::search_commit(db, project, commit, Some(page), now()),
        ["ver", id] => (db.lookup(project,id)?, String::new()),
        ["cerrar", id, challenge] => {
            let r = db.lookup(project,id)?;
            if r.plan.run.destination != github::DESTINATION { return Err(HELP.into()); }
            (github::close_incomplete(db, &r, challenge, now())?, String::new())
        }
        [verb, id, tail @ ..] => {
            let r = db.lookup(project, id)?;
            let args = (*verb, tail);
            let linux = if r.plan.run.destination == github::DESTINATION { None } else { Some(node::target(&r)?) };
            if let ("cancelar", [challenge]) = args {
                if r.phase == Phase::Proposed && *challenge == r.challenge() {
                    let cancelled = db.request_stop(&r, now())?;
                    return cards::show(db, &cancelled, now());
                }
            }
            if let Some(target) = linux {
                let action = match args {
                    ("espacio",[key,user,"equipo"]) if *user == target.user => {
                        return storage::inspect(db, &r, key, now(), &ssh::request);
                    }
                    ("comprobar",[key,user,"equipo"]) if *user == target.user => {
                        repo.select(Some(&r.plan.run.source_sha))?;
                        return preflight::inspect(db, &r, key, now, &ssh::request);
                    }
                    ("confirmar",[key,user,"equipo"]) if *user == target.user => {
                        repo.select(Some(&r.plan.run.source_sha))?;
                        Action::Start(key)
                    }
                    ("recoger",[key,selection @ ..]) if match selection {
                        [] | ["todos"] => true,
                        ["windows" | "windows-x64"] => r.plan.run.recipe.name == aether_run::windows_release::RECIPE,
                        ["linux" | "linux-x64"] => r.plan.run.recipe.name == "release",
                        _ => false,
                    } => {
                        transfers::collect(db,&r,key,now())?;
                        return cards::show(db,&r,now());
                    }
                    ("actualizar",[]) => Action::Status,
                    ("cancelar",[key]) => Action::Stop(key),
                    _ => return Err("revisa la orden exacta y la cuenta SSH en /compilar ver <id>".into()),
                };
                let updated = node::execute(db,&r,action,&now,ssh::request)?;
                return cards::show(db,&updated,now());
            }
            let src = github::source(&r)?;
            if !repo.slug()?.eq_ignore_ascii_case(&src.slug) { return Err(ORIGIN.into()); }
            match args {
                ("comprobar", [challenge, login, policy @ ("sin-pago" | "bloqueo-cero")]) => {
                    repo.select(Some(&r.plan.run.source_sha))?;
                    return github::preflight_check(repo.runner, db, &r, challenge, login, policy, now);
                }
                ("confirmar", [challenge, login, policy]) => {
                    repo.select(Some(&r.plan.run.source_sha))?;
                    (github::launch(repo.runner, db, &r, challenge, login, policy, &now)?, String::new())
                }
                ("actualizar", []) => github::refresh(repo.runner, db, &r, Request::Status, &now)?,
                ("cancelar", [challenge]) => (github::cancel(repo.runner, db, &r, challenge, &now)?, String::new()),
                ("recoger", [challenge, selection @ ..]) => {
                    let platform = match selection {
                        [] | ["todos"] => None,
                        ["windows" | "windows-x64"] => Some(Platform::WindowsX64),
                        ["linux" | "linux-x64"] => Some(Platform::LinuxX64),
                        _ => return Err(HELP.into()),
                    };
                    github::refresh(repo.runner, db, &r, Request::Collect(challenge, platform), &now)?
                }
                _ => return Err(HELP.into()),
            }
        }
        _ => return Err(HELP.into()),
    };
    let mut output = cards::show(db,&record,now())?;
    if !note.is_empty() { output.push('\n'); output.push_str(&note); }
    Ok(output)
}
