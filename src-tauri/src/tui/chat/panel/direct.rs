//! One agent command on the panel's turn thread (aether-tui-terminal-manager S11, S13): the tool call, made through
//! `Engine::direct` (AETHER's own tools, with a separate review for `/merge`), and its answer as what the log shows.
use super::{Effect, Engine, Finished, Request};
use crate::aether::direct::Direct as Ran;
use crate::aether::protocol::Call;
use crate::tui::commands::direct::{profiles_text, refusal, Direct, Key};

#[cfg(test)]
mod tests;

/// `/new` with no folder typed (`@carpeta`, or a directory that exists) and no radar row whose folder is known.
pub(super) const NO_FOLDER: &str = "no sé en qué carpeta iniciarlo: escribe una carpeta que exista (o @carpeta) o selecciona en el radar una sesión de ese proyecto";
/// `/project` with no folder typed and no radar row whose folder is known.
pub(super) const NO_PROJECT: &str = "no sé de qué proyecto: escribe su carpeta o selecciona en el radar una sesión de ese proyecto";

/// `/prs` with no radar row whose folder is known.
const NO_PRS_PROJECT: &str = "sin proyecto seleccionado: selecciona en el radar una sesión del proyecto cuyos PRs quieres ver";

/// Runs `command`; `session` is the radar row selected when it was typed and `profile` the run's default Gentle Shell
/// profile (`/profile`). `Err` is one refusal sentence with the usage. A write that now waits for the user's yes returns
/// nothing more: its card and its question already went out as events.
pub(super) fn run(engine: &dyn Engine, command: Direct, session: Option<String>, profile: Option<String>) -> Result<Finished, String> {
    run_through(engine, command, session, profile, |call| engine.direct(call))
}

/// The commands that do not wait for a running turn: seeing the agents, writing to one, interrupting it, stopping it.
pub(super) fn goes_beside(command: &Direct) -> bool {
    matches!(command, Direct::Agents | Direct::Send { .. } | Direct::Stop { .. } | Direct::Key { key: Key::Interrupt, .. })
}

/// `run` for one of `goes_beside`, while a turn runs.
pub(super) fn run_beside(engine: &dyn Engine, command: Direct) -> Result<Finished, String> {
    run_through(engine, command, None, None, |call| engine.direct_beside(call))
}

fn run_through(engine: &dyn Engine, command: Direct, session: Option<String>, profile: Option<String>, through: impl FnOnce(&Call) -> Result<Ran, String>) -> Result<Finished, String> {
    let name = command.name();
    match &command {
        Direct::Compute { command, args } => {
            let folder = session.as_deref().and_then(|row| engine.session_folder(row));
            let output = engine.compute_command(command, args, folder.as_deref())?;
            return Ok(Finished { output: Some((format!("/{name}"), output)), ..Finished::default() });
        }
        Direct::Open { agent } => {
            let id = engine.resolve_terminal(agent).map_err(|why| refusal(&why, name))?;
            if let Some(shown) = engine.show_terminal(&id).map_err(|why| refusal(&why, name))? {
                let note = format!("Abriendo la terminal t-{id}, que vuelve a estar en el radar.");
                return Ok(Finished { note: Some(note), request: Some(Request::OpenShown(Box::new(shown))), ..Finished::default() });
            }
            return Ok(Finished { note: Some(format!("Abriendo la terminal t-{id}.")), request: Some(Request::OpenTerminal(id)), ..Finished::default() });
        }
        Direct::Watch { agent } => {
            let id = engine.resolve_terminal(agent).map_err(|why| refusal(&why, name))?;
            let note = format!("Vigilo t-{id}: te aviso cuando termine, pida permiso o quede en reposo tras trabajar. /watch off t-{id} deja de vigilarlo.");
            return Ok(Finished { note: Some(note), effect: Some(Effect::Watch(id)), ..Finished::default() });
        }
        _ => {}
    }
    let row_folder = || session.as_deref().and_then(|row| engine.session_folder(row));
    let (command, folder) = match command {
        Direct::New { folder: None, .. } => {
            // The first word may name the folder (an existing directory, absolute or inside the row's project).
            let project = row_folder();
            let command = command.with_typed_folder(project.as_deref(), |dir| dir.is_dir());
            let folder = match command {
                Direct::New { folder: Some(_), .. } => None,
                _ => Some(project.ok_or_else(|| refusal(NO_FOLDER, name))?),
            };
            (command, folder)
        }
        Direct::Project { folder: None } => {
            let folder = row_folder().ok_or_else(|| refusal(NO_PROJECT, name))?;
            (command, Some(folder))
        }
        Direct::Prs => {
            let folder = row_folder().ok_or_else(|| refusal(NO_PRS_PROJECT, name))?;
            (command, Some(folder))
        }
        Direct::Worktrees { repo: None } | Direct::Memory { .. } => {
            let folder = row_folder();
            (command, folder)
        }
        command => (command, None),
    };
    let mut call = command.call(folder.as_deref()).ok_or_else(|| refusal(NO_FOLDER, name))?;
    // The run's default profile goes with a start of Gentle Shell (or a restart) that names none; never with another program.
    if let Some(profile) = profile.as_deref().filter(|_| command.takes_profile()) {
        if call.args.get("profile").is_none() {
            call.args["profile"] = serde_json::json!(profile);
        }
    }
    match through(&call).map_err(|why| refusal(&why, name))? {
        Ran::Answer(answer) => match &command {
            Direct::Integrator => {
                let value: serde_json::Value = serde_json::from_str(&answer).map_err(|_| "No pude leer el estado del integrador.".to_owned())?;
                let body = value["body"].as_str().unwrap_or_default().to_owned();
                Ok(Finished { output: Some(("Integrador".into(), body)), ..Finished::default() })
            }
            Direct::IntegratorPrompt { .. } => {
                let session = serde_json::from_str(&answer).map_err(|_| "No pude leer la terminal del aviso.".to_owned())?;
                Ok(Finished { note: Some("Abriendo el aviso del integrador; la respuesta la das tú.".into()), request: Some(Request::OpenIntegratorPrompt(Box::new(session))), ..Finished::default() })
            }
            Direct::Profile { name: Some(chosen) } => {
                let note = format!("Perfil de /new gentle-shell en esta sesión: {chosen} (no se guarda).");
                Ok(Finished { note: Some(note), effect: Some(Effect::Profile(chosen.clone())), ..Finished::default() })
            }
            Direct::Profile { name: None } => {
                let value = serde_json::from_str(&answer).unwrap_or_default();
                Ok(Finished { output: Some(profiles_text(&value, profile.as_deref())), ..Finished::default() })
            }
            // `/agents` and `/tail` name the terminals this computer named (`/alias`, terminal-manager S8): the names are
            // read here, on the turn thread, from the settings file.
            Direct::Agents | Direct::Tail { .. } => {
                let aliases = crate::tui::settings::saved_aliases();
                command.present_with(&answer, &aliases).map(|output| Finished { output: Some(output), ..Finished::default() })
            }
            _ => command.present(&answer).map(|output| Finished { output: Some(output), ..Finished::default() }),
        },
        Ran::Asked(_) => Ok(Finished::default()),
        Ran::Refused(why) => Err(refusal(&why, name)),
    }
}

#[cfg(test)]
mod compute_tests {
    use super::*;
    use crate::aether;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Probe {
        call: Mutex<Option<(String, String, Option<String>)>>,
        folder: Option<String>,
        agent_calls: Mutex<usize>,
    }

    impl Engine for Probe {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { unreachable!() }
        fn cancel(&self) {}
        fn session_folder(&self, _: &str) -> Option<String> { self.folder.clone() }
        fn direct(&self, _: &aether::protocol::Call) -> Result<aether::direct::Direct, String> {
            *self.agent_calls.lock().unwrap() += 1;
            Err("unexpected agent tool".into())
        }
        fn compute_command(&self, command: &str, args: &str, folder: Option<&str>) -> Result<String, String> {
            *self.call.lock().unwrap() = Some((command.into(), args.into(), folder.map(str::to_owned)));
            Ok("resultado\ncon ID-largo-123".into())
        }
    }

    #[test]
    fn compute_is_direct_preserves_multiline_results_and_passes_only_the_selected_folder() {
        let engine = Probe { folder: Some("C:/selected/project".into()), ..Probe::default() };
        let args = "m-very-long-id\nnota con espacios";
        let result = run(&engine, Direct::Compute { command: "compilar", args: args.into() }, Some("row-1".into()), None).unwrap();
        assert_eq!(result.output, Some(("/compilar".into(), "resultado\ncon ID-largo-123".into())));
        assert_eq!(*engine.call.lock().unwrap(), Some(("compilar".into(), args.into(), Some("C:/selected/project".into()))));
        assert_eq!(*engine.agent_calls.lock().unwrap(), 0);

        let no_project = Probe::default();
        run(&no_project, Direct::Compute { command: "equipos", args: String::new() }, None, None).unwrap();
        assert_eq!(*no_project.call.lock().unwrap(), Some(("equipos".into(), String::new(), None)));
    }
}
