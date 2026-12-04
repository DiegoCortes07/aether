//! `/mcp` (C6 T3 S5), on the panel's side. Typed by the user, so no model call and no confirmation: it is the only way
//! `enabled` changes (`/mcp enable|disable`), and no tool of AETHER reaches it.
//!
//! - `/mcp` lists the configured servers: enabled or disabled, running, down or not started yet, and the tools of the
//!   ones that run, plus the file's path and its error when it is invalid. It never starts a server.
//! - `/mcp enable|disable <nombre>` writes `enabled` into `mcp-servers.json` (audited as `mcp_config`); disabling stops it.
//! - `/mcp restart <nombre>` stops and starts an enabled server and says the tools it found, or why it failed.
use super::{commands, Panel};
use crate::aether::McpOverview;

const NO_ENGINE: &str = "AETHER no está disponible: /mcp no puede consultar los servidores MCP.";

enum Parsed<'a> {
    Show,
    Enable(&'a str),
    Disable(&'a str),
    Restart(&'a str),
}

fn parse(arg: &str) -> Option<Parsed<'_>> {
    let words: Vec<&str> = arg.split_whitespace().collect();
    match words.as_slice() {
        [] => Some(Parsed::Show),
        ["enable", name] => Some(Parsed::Enable(name)),
        ["disable", name] => Some(Parsed::Disable(name)),
        ["restart", name] => Some(Parsed::Restart(name)),
        _ => None,
    }
}

/// The text of bare `/mcp`.
fn table(overview: &McpOverview) -> String {
    let path = overview.path.as_ref().map_or_else(|| "(sin carpeta de datos)".to_owned(), |p| p.display().to_string());
    let mut lines = vec![format!("Configuración: {path}")];
    if let Some(error) = &overview.error {
        lines.push(format!("Error en la configuración (ningún servidor puede iniciarse hasta que la arregles): {error}"));
        return lines.join("\n");
    }
    if overview.servers.is_empty() {
        lines.push("No hay servidores MCP configurados. Edita el archivo (mira docs/aether-mcp.md): los servidores nuevos empiezan deshabilitados.".to_owned());
        return lines.join("\n");
    }
    for s in &overview.servers {
        let state = match (s.enabled, s.alive, s.crashed) {
            (false, _, _) => "deshabilitado".to_owned(),
            (true, true, _) => "habilitado · vivo".to_owned(),
            (true, false, true) => format!("habilitado · caído (/mcp restart {})", s.name),
            (true, false, false) => format!("habilitado · sin iniciar (/mcp restart {} lo inicia)", s.name),
        };
        let tools = if !s.alive { String::new() } else if s.tools.is_empty() { " · sin herramientas".to_owned() } else { format!(" · {} herramientas: {}", s.tools.len(), s.tools.join(", ")) };
        lines.push(format!("  {} · {state}{tools}", s.name));
        if !s.description.is_empty() { lines.push(format!("    {}", s.description)); }
    }
    lines.join("\n")
}

impl Panel {
    pub(super) fn mcp_command(&mut self, arg: &str) {
        let Some(parsed) = parse(arg) else {
            self.note = Some(commands::direct::usage_note("mcp"));
            return;
        };
        let Some(engine) = self.engine.clone() else {
            self.note = Some(NO_ENGINE.to_owned());
            return;
        };
        match parsed {
            Parsed::Show => match engine.mcp_overview() {
                Some(overview) => { self.note = None; self.print(("MCP".to_owned(), table(&overview))); }
                None => self.note = Some(NO_ENGINE.to_owned()),
            },
            Parsed::Enable(name) | Parsed::Disable(name) => {
                let on = matches!(parsed, Parsed::Enable(_));
                self.note = Some(engine.mcp_set_enabled(name, on).unwrap_or_else(|why| format!("No cambié nada: {why}")));
            }
            Parsed::Restart(name) => {
                self.note = Some(match engine.mcp_restart(name) {
                    Ok(tools) if tools.is_empty() => format!("«{name}» reiniciado: no lista herramientas."),
                    Ok(tools) => format!("«{name}» reiniciado: {} herramientas ({}).", tools.len(), tools.join(", ")),
                    Err(why) => format!("No pude reiniciar «{name}»: {why}"),
                });
            }
        }
    }
}
