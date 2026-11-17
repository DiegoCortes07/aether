//! The conversation commands on the chat panel (aether-tui-terminal-manager S12). `/reset`, `/resume`, `/rename` and
//! `/undo` read and write the database, so they run on the panel's one turn thread like the agent commands (refused
//! while a turn runs, never queued) and their result lands when `poll` sees the job end: a note, a listing as an
//! `Entry::Output`, for a switch the screen showing the new current conversation (`Effect::Switched`), and for `/undo`
//! the deleted exchange leaving the screen too (`Effect::Undone`). `/undo` is the only one that deletes stored turns.
//!
//! The chat still opens empty (S27 of the earlier feature: «cada vez que abra la sesión de aether, el chat se encuentre
//! vacio»): a conversation's turns are drawn when the user goes back to it with `/resume`, or when the loop calls
//! `show_current`.
use super::{AetherTurn, Effect, Engine, Finished, Panel, BUSY_NOTE};
use crate::tui::commands::conversation::{label, list_text, undone_note, Conv};
use crate::tui::commands::direct::refusal;

/// An engine without conversations (a fake) answering a conversation command.
pub(super) const NO_CONVERSATIONS: &str = "este chat no guarda conversaciones";
const NO_CHAT: &str = "Sin chat no hay conversaciones.";
/// The state a conversation command's job starts in.
const STATE_CONVERSATION: &str = "actuando";

impl Panel {
    /// A conversation command: refused at once without a chat or while a turn runs; otherwise a job on the turn thread.
    pub(super) fn conversation_command(&mut self, command: Conv) {
        let Some(engine) = self.engine.clone() else {
            self.note = Some(NO_CHAT.to_owned());
            return;
        };
        if self.turn.is_some() {
            self.note = Some(BUSY_NOTE.to_owned());
            return;
        }
        self.start(engine, STATE_CONVERSATION, move |engine| run(engine, command));
    }

    /// Shows `turns` instead of what is on screen (the conversation changed): the view at the bottom and no question
    /// waiting (a switch drops it, or refuses while one waits).
    pub(super) fn show_turns(&mut self, turns: &[AetherTurn]) {
        self.log.show_history(turns);
        self.asking = false;
        self.rendered.take();
        self.scroll.set(0);
        self.mark = self.log.pushed();
    }

    /// `/undo` on screen: the deleted exchange leaves the log too, and the note says what was deleted.
    pub(super) fn drop_exchange(&mut self, removed: &[AetherTurn]) {
        let user = removed.iter().find(|t| t.role == "user").map(|t| t.text.as_str()).unwrap_or_default();
        let on_screen = self.log.drop_exchange(user);
        self.rendered.take();
        self.scroll.set(0);
        self.note = Some(undone_note(removed, on_screen));
    }

    /// Draws the last turns of the current conversation, so the chat shows where the user left off. Reads the database
    /// on the calling thread. Nothing calls it at start: the chat opens empty (S27) unless the loop chooses otherwise.
    pub(in crate::tui) fn show_current(&mut self) {
        let Some(engine) = self.engine.clone() else { return };
        if self.turn.is_some() {
            return;
        }
        let turns = engine.current_turns();
        self.show_turns(&turns);
    }
}

/// Runs `command` on the turn thread. `Err` is one refusal sentence with the usage.
fn run(engine: &dyn Engine, command: Conv) -> Result<Finished, String> {
    let name = command.name();
    let refused = |why: String| refusal(&why, name);
    match command {
        Conv::Reset => {
            let new = engine.reset_conversation().map_err(refused)?;
            let note = format!("Conversación nueva ({}): la anterior sigue guardada; /resume la lista.", new.id);
            Ok(Finished { note: Some(note), effect: Some(Effect::Switched(Vec::new())), ..Finished::default() })
        }
        Conv::Resume(None) => {
            let list = engine.conversations().map_err(refused)?;
            Ok(Finished { output: Some(list_text(&list)), ..Finished::default() })
        }
        Conv::Resume(Some(reference)) => {
            let (back, turns) = engine.resume_conversation(&reference).map_err(refused)?;
            let shown = if turns.len() < back.turns { format!("; se muestran los últimos {}", turns.len()) } else { String::new() };
            let note = format!("De vuelta en {} · {} turnos guardados{shown}.", label(&back), back.turns);
            Ok(Finished { note: Some(note), effect: Some(Effect::Switched(turns)), ..Finished::default() })
        }
        Conv::Rename(title) => {
            let renamed = engine.rename_conversation(&title).map_err(refused)?;
            Ok(Finished { note: Some(format!("Conversación renombrada: {}.", label(&renamed))), ..Finished::default() })
        }
        Conv::Undo => {
            let removed = engine.undo_exchange().map_err(refused)?;
            Ok(Finished { effect: Some(Effect::Undone(removed)), ..Finished::default() })
        }
    }
}

#[cfg(test)]
mod tests;
