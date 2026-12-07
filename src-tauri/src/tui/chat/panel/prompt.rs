//! `/prompt` and the user's own commands (aether-tui-terminal-manager S14), on the panel's side. The files live in the
//! data root `/export` already uses (the folder of `exports`, next to the database); `tui::prompts` reads, writes and
//! names them.
//!
//! - `/prompt` lists the saved prompts and the user's own commands, with their folders and the files that are ignored.
//! - `/prompt <nombre>` leaves the prompt's text for the loop to put into the input (`Request::Fill`); nothing is sent.
//! - `/prompt guardar <nombre>` saves the last message the user sent, which the loop hands over from the input's history.
//! - `/<nombre> [args]` of a file `commands/<nombre>.md` sends its text, every `$ARGUMENTS` replaced by `args`, as the
//!   user's own message through the very path of Enter (`submit_scoped`: the radar row, the queue, plan mode). One level
//!   only: the text is a message, so one that starts with `/` or `!` runs no command and no shell. A built-in always
//!   wins: such a file is never read (`commands::find` first) and `/prompt` lists it as ignored.
use super::{Panel, Request, Submit};
use crate::tui::commands;
use crate::tui::prompts;
use std::path::PathBuf;

/// What `/prompt` says without the data root (no chat was assembled).
pub(super) const NO_ROOT: &str = "Sin la carpeta de datos de Aether no hay prompts ni comandos propios.";
const PRIVATE_OR_PENDING: &str = "No guardé el prompt: el último mensaje es de API directa o aún no tiene un proveedor confirmado.";
const PRIVATE_RESEARCH: &str = "No guardé el prompt: la última consulta web contiene datos no aptos para enviar.";
/// The word of `/prompt guardar <nombre>`.
const SAVE: &str = "guardar";

impl Panel {
    /// The data root of this chat: the folder `exports` lives in. `None` without a chat.
    pub(in crate::tui) fn data_root(&self) -> Option<PathBuf> {
        self.exports.as_ref().and_then(|exports| exports.parent()).map(PathBuf::from)
    }

    /// Tests only: this chat's data root is `root` (a temporary folder), as an assembled chat's is the database's folder.
    #[cfg(test)]
    pub(in crate::tui) fn with_data_root(mut self, root: &std::path::Path) -> Self {
        self.exports = Some(root.join(crate::tui::assistant::EXPORTS));
        self
    }

    /// The user's own commands (S14): the valid names of the `commands` folder that no built-in has. Empty without a
    /// data root. Reads the folder: the loop asks at most once a second.
    pub(in crate::tui) fn own_commands(&self) -> Vec<String> {
        self.data_root().map(|root| prompts::listing(&root.join(prompts::COMMANDS), |name| commands::find(name).is_some()).names).unwrap_or_default()
    }

    /// `/prompt [nombre | guardar <nombre>]` (S14). `last_sent` is the newest line of the input's history (the loop's);
    /// `None` when there is none, or the command did not come from the input.
    pub(in crate::tui) fn prompt_command(&mut self, arg: &str, last_sent: Option<&str>) {
        let Some(root) = self.data_root() else {
            self.note = Some(NO_ROOT.to_owned());
            return;
        };
        let words: Vec<&str> = arg.split_whitespace().collect();
        match words.as_slice() {
            [] => self.list_prompts(&root),
            [SAVE, name] => self.save_prompt(&root, name, last_sent),
            [name] if *name != SAVE => self.use_prompt(&root, name),
            _ => self.note = Some(commands::direct::usage_note("prompt")),
        }
    }

    fn list_prompts(&mut self, root: &std::path::Path) {
        let (prompt_dir, command_dir) = (root.join(prompts::PROMPTS), root.join(prompts::COMMANDS));
        let saved = prompts::listing(&prompt_dir, |_| false);
        let own = prompts::listing(&command_dir, |name| commands::find(name).is_some());
        let names = |names: &[String]| if names.is_empty() { "ninguno".to_owned() } else { names.join(", ") };
        let mut lines = vec![
            format!("Prompts guardados: {}", names(&saved.names)),
            "  /prompt <nombre> lo pone en la entrada · /prompt guardar <nombre> guarda tu último mensaje (no con API directa)".to_owned(),
            format!("  Carpeta: {}", prompt_dir.display()),
            format!("Comandos propios: {}", names(&own.names.iter().map(|n| format!("/{n}")).collect::<Vec<_>>())),
            format!("  /<nombre> [texto] envía el archivo como tu mensaje; {} se cambia por el texto", prompts::ARGUMENTS),
            format!("  Carpeta: {}", command_dir.display()),
        ];
        let ignored: Vec<String> = saved.ignored.iter().chain(&own.ignored).map(|(file, why)| format!("{} ({why})", crate::tui::radar::clean(file, 60))).collect();
        if !ignored.is_empty() {
            lines.push(format!("Ignorados: {}", ignored.join(", ")));
        }
        lines.push("Los nombres: de 1 a 40 letras minúsculas, números, «-» o «_». Para cambiar o borrar uno, edita o borra su archivo.".to_owned());
        self.note = None;
        self.print(("Prompts y comandos propios".to_owned(), lines.join("\n")));
    }

    fn use_prompt(&mut self, root: &std::path::Path, name: &str) {
        if let Err(why) = prompts::valid_name(name) {
            self.note = Some(why);
            return;
        }
        self.note = Some(match prompts::read(&root.join(prompts::PROMPTS), name) {
            Ok(text) if text.trim().is_empty() => format!("El prompt «{name}» está vacío: no hay nada que poner en la entrada."),
            Ok(text) => {
                self.requests.push(Request::Fill(text));
                format!("Prompt «{name}» en la entrada: edítalo y pulsa Enter para enviarlo.")
            }
            Err(why) => format!("No pude usar el prompt «{name}»: {why}. /prompt lista los guardados."),
        });
    }

    fn save_prompt(&mut self, root: &std::path::Path, name: &str, last_sent: Option<&str>) {
        if let Err(why) = prompts::valid_name(name) {
            self.note = Some(why);
            return;
        }
        let Some(text) = last_sent.filter(|text| !text.trim().is_empty()) else {
            self.note = Some("No hay ningún mensaje tuyo en el historial que guardar: envía uno primero.".to_owned());
            return;
        };
        if crate::aether::Aether::research_refusal(text).is_some() {
            self.note = Some(PRIVATE_RESEARCH.into());
            return;
        }
        if self._backend.is_some() && self.last_input_origin.as_ref().and_then(|origin| origin.get()) != Some(&true) {
            self.note = Some(PRIVATE_OR_PENDING.into());
            return;
        }
        self.note = Some(match prompts::save(&root.join(prompts::PROMPTS), name, text) {
            Ok(path) => format!("Guardé tu último mensaje como el prompt «{name}» ({}). /prompt {name} lo pone en la entrada.", path.display()),
            Err(why) => format!("No guardé el prompt «{name}»: {why}."),
        });
    }

    /// `/<nombre> [args]` when `commands/<nombre>.md` is one of the user's own commands (S14): its text, `$ARGUMENTS`
    /// replaced, goes as the user's message through `submit_scoped`. False when there is no such command (the caller
    /// then says the command is unknown); a built-in's name is never one.
    pub(super) fn user_command(&mut self, word: &str, arg: &str, session: Option<&str>) -> bool {
        if commands::find(word).is_some() || prompts::valid_name(word).is_err() {
            return false;
        }
        let Some(root) = self.data_root() else { return false };
        let dir = root.join(prompts::COMMANDS);
        if !prompts::listing(&dir, |name| commands::find(name).is_some()).names.iter().any(|name| name == word) {
            return false;
        }
        let text = match prompts::read(&dir, word) {
            Ok(text) => prompts::expand(&text, arg),
            Err(why) => {
                self.note = Some(format!("No pude usar /{word}: {why}."));
                return true;
            }
        };
        self.note = match self.submit_scoped(&text, session) {
            Submit::Sent | Submit::Queued => None,
            Submit::Empty => Some(format!("/{word} no tiene texto que enviar: no envié nada.")),
            Submit::Unavailable => Some(format!("Sin chat no hay AETHER a quien enviar /{word}.")),
        };
        true
    }
}
