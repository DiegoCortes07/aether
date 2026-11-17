//! One agent command on the panel's turn thread (aether-tui-terminal-manager S11): the tool call, made through
//! `Engine::direct` (AETHER's own tools, no model call), and its answer as what the log shows.
use super::{Engine, Finished, Request};
use crate::aether::direct::Direct as Ran;
use crate::tui::commands::direct::{refusal, Direct};

#[cfg(test)]
mod tests;

/// `/new` with no `@carpeta` and no radar row whose folder is known.
pub(super) const NO_FOLDER: &str = "no sé en qué carpeta iniciarlo: escribe @carpeta o selecciona en el radar una sesión de ese proyecto";

/// Runs `command`; `session` is the radar row selected when it was typed. `Err` is one refusal sentence with the usage.
/// A write that now waits for the user's yes returns nothing more: its card and its question already went out as events.
pub(super) fn run(engine: &dyn Engine, command: Direct, session: Option<String>) -> Result<Finished, String> {
    let name = command.name();
    if let Direct::Open { agent } = &command {
        let id = engine.resolve_terminal(agent).map_err(|why| refusal(&why, name))?;
        return Ok(Finished { note: Some(format!("Abriendo la terminal t-{id}.")), request: Some(Request::OpenTerminal(id)), ..Finished::default() });
    }
    let folder = match &command {
        Direct::New { folder: None, .. } => Some(session.as_deref().and_then(|row| engine.session_folder(row)).ok_or_else(|| refusal(NO_FOLDER, name))?),
        _ => None,
    };
    let call = command.call(folder.as_deref()).ok_or_else(|| refusal(NO_FOLDER, name))?;
    match engine.direct(&call).map_err(|why| refusal(&why, name))? {
        Ran::Answer(answer) => command.present(&answer).map(|output| Finished { output: Some(output), ..Finished::default() }),
        Ran::Asked(_) => Ok(Finished::default()),
        Ran::Refused(why) => Err(refusal(&why, name)),
    }
}
