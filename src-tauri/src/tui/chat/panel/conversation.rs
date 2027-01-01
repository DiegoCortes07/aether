//! The conversation commands on the chat panel (aether-tui-terminal-manager S12). `/reset`, `/resume`, `/rename`,
//! `/undo`, `/compact` (one model call) and `/export` (a new file) read and write the database, so they run on the
//! panel's one turn thread like the agent commands (refused while a turn runs, never queued) and their result lands when
//! `poll` sees the job end: a note, a listing as an `Entry::Output`, for a switch the screen showing the new current
//! conversation (`Effect::Switched`), and for `/undo` the deleted exchange leaving the screen too (`Effect::Undone`).
//! `/undo` is the only one that deletes stored turns. `/copy` (the screen, handed to the loop as `Request::Copy`),
//! `/retry` (the panel's own last message, through `submit`), `/context` (reads like `/status`) and `/cost` / `/usage`
//! (the shared spend log and quota brief, memory only) answer at once.
//!
//! Startup and `/resume` draw the saved conversation without dispatching another turn.
use super::super::UsageCard;
use super::{export, AetherTurn, Effect, Engine, Finished, Panel, Request, Submit, BUSY_NOTE};
use crate::aether::{HISTORY_TURNS, HISTORY_USER_CHARS_LARGE, TURN_CHARS, USER_CHARS, USER_CHARS_LARGE};
use crate::assistant::clean;
use crate::tui::commands::conversation::{label, last_code_block, list_text, undone_note, Conv, CopyWhat};
use crate::tui::commands::direct::refusal;
use std::path::PathBuf;

/// An engine without conversations (a fake) answering a conversation command.
pub(super) const NO_CONVERSATIONS: &str = "este chat no guarda conversaciones";
const NO_CHAT: &str = "Sin chat no hay conversaciones.";
const NO_EXPORTS: &str = "Sin la carpeta de datos de Aether no hay dónde exportar.";
const NO_REPLY: &str = "no hay ninguna respuesta de AETHER en pantalla que copiar";
const NO_CODE: &str = "la última respuesta de AETHER no tiene ningún bloque de código";
const NOTHING_SENT: &str = "todavía no enviaste ningún mensaje en esta conversación";
const RETRY_QUESTION: &str = "hay una pregunta esperando tu respuesta: respóndela o pulsa Ctrl+X antes de reenviar nada";
const NOTHING_TO_EXPORT: &str = "esta conversación no tiene turnos guardados: no hay nada que exportar";
/// The state a conversation command's job starts in; `/compact`'s is a model call.
const STATE_CONVERSATION: &str = "actuando";
const STATE_SUMMARY: &str = "pensando";

/// What `/export` takes from the UI thread to its job: the default folder and the provider line of its header.
struct ExportJob {
    dir: PathBuf,
    engine: String,
}

impl Panel {
    /// A conversation command. `/copy`, `/retry` and `/context` answer at once on the UI thread (they read the screen,
    /// resend through `submit`, or read like `/status`); the rest are refused at once without a chat or while a turn
    /// runs, and otherwise run as a job on the turn thread.
    pub(super) fn conversation_command(&mut self, command: Conv, session: Option<&str>) {
        match command {
            Conv::Copy(what) => return self.copy_command(what),
            Conv::Retry => return self.retry_command(session),
            Conv::Context => return self.context_command(session),
            Conv::Cost => return self.cost_command(),
            _ => {}
        }
        let Some(engine) = self.engine.clone() else {
            self.note = Some(NO_CHAT.to_owned());
            return;
        };
        if self.turn.is_some() {
            self.note = Some(BUSY_NOTE.to_owned());
            return;
        }
        let export = match (&command, &self.exports) {
            (Conv::Export(_), None) => {
                self.note = Some(NO_EXPORTS.to_owned());
                return;
            }
            (Conv::Export(_), Some(dir)) => Some(ExportJob { dir: dir.clone(), engine: self.engine_line() }),
            _ => None,
        };
        let state = if command == Conv::Compact { STATE_SUMMARY } else { STATE_CONVERSATION };
        self.start(engine, state, move |engine| run(engine, command, export));
    }

    /// `/cost` and `/usage`: what this process spent (the spend log the DeepSeek provider of this chat writes to, read
    /// whole, per model, plus a rollup per provider). Memory only: no request is made.
    fn cost_command(&mut self) {
        let (Some(spend), Some(_)) = (self.spend.clone(), self.quota.clone()) else {
            self.note = Some("Sin chat no hay consumo que mostrar.".to_owned());
            return;
        };
        let card = UsageCard::build(&spend.by_model(0), &spend.usage_log().by_provider(0), &self.engine_line());
        self.note = None;
        self.print_usage(card);
    }

    /// `/copy [n|código]`: one of AETHER's answers on screen (or the last code block of the last one) goes to the loop
    /// as `Request::Copy`. Works without a chat too: it only reads the screen.
    fn copy_command(&mut self, what: CopyWhat) {
        let replies = self.log.replies();
        let taken = match what {
            CopyWhat::Reply(n) => match replies.get(n - 1) {
                Some(text) => {
                    let chars = text.chars().count();
                    let which = if n == 1 { "la última respuesta de AETHER".to_owned() } else { format!("la respuesta {n} contando desde la última") };
                    Ok((text.to_string(), format!("Copiando {which} ({chars} caracteres).")))
                }
                None if replies.is_empty() => Err(NO_REPLY.to_owned()),
                None => Err(format!("solo hay {} respuestas de AETHER en pantalla", replies.len())),
            },
            CopyWhat::Code => match replies.first() {
                None => Err(NO_REPLY.to_owned()),
                Some(reply) => match last_code_block(reply) {
                    Some(code) => {
                        let lines = code.lines().count();
                        let unit = if lines == 1 { "línea" } else { "líneas" };
                        Ok((code, format!("Copiando el último bloque de código de la última respuesta ({lines} {unit}).")))
                    }
                    None => Err(NO_CODE.to_owned()),
                },
            },
        };
        self.note = Some(match taken {
            Ok((text, note)) => {
                self.requests.push(Request::Copy(text));
                note
            }
            Err(why) => refusal(&why, "copy"),
        });
    }

    /// `/retry`: sends the panel's own last message of this conversation again, as a new turn (nothing is deleted;
    /// `/undo` first to replace the last exchange). Refused while a turn runs or a question waits, whose answer the
    /// resent words would otherwise be. An answer to a question is never that message (`submit_scoped`).
    fn retry_command(&mut self, session: Option<&str>) {
        if self.engine.is_none() {
            self.note = Some("Sin chat no hay mensaje que reenviar.".to_owned());
            return;
        }
        if self.turn.is_some() {
            self.note = Some(BUSY_NOTE.to_owned());
            return;
        }
        if self.question_waits() {
            self.note = Some(refusal(RETRY_QUESTION, "retry"));
            return;
        }
        let Some(text) = self.last_submitted.clone() else {
            self.note = Some(refusal(NOTHING_SENT, "retry"));
            return;
        };
        self.written = self.last_written.clone();
        if self.submit_with_origin(&text, self.last_images.clone(), session, None) == Submit::Sent {
            self.note = Some(format!("Reenviado: «{}».", clean(&text, 60)));
        }
    }

    /// `/context`: what the model sees on the next turn: the provider and model, the current conversation and how much
    /// of it a prompt carries, the radar's selected session and a waiting question. Reads like `/status`.
    fn context_command(&mut self, session: Option<&str>) {
        let Some(engine) = self.engine.clone() else {
            self.note = Some("Sin chat no hay contexto que mostrar.".to_owned());
            return;
        };
        let mut lines = vec![self.engine_line()];
        match engine.conversation() {
            Ok(c) => {
                lines.push(format!("Conversación: {} · {} turnos guardados", label(&c), c.turns));
                // The base window is model-specific. A complete reply can also fit in spare space.
                let (chars, history_turns, turn_chars) = engine.context_limits().unwrap_or_else(|| {
                    let chars = engine.message_chars().unwrap_or(USER_CHARS);
                    if chars >= USER_CHARS_LARGE {
                        (chars, crate::aether::MAX_HISTORY_TURNS, crate::aether::MAX_HISTORY_TURN_CHARS)
                    } else {
                        (chars, HISTORY_TURNS, TURN_CHARS)
                    }
                });
                let history_chars = chars.min(HISTORY_USER_CHARS_LARGE);
                lines.push(format!(
                    "Al modelo van, en cada paso de un turno: los últimos {} de esos turnos (hasta {history_turns}; los tuyos hasta {history_chars} caracteres, los de AETHER hasta {turn_chars} o completos si queda espacio), tu mensaje (hasta {chars} caracteres con este motor, con sus saltos de línea) y lo que Radar observa en ese momento (agentes, alertas, proyectos y cuota)",
                    c.turns.min(history_turns),
                ));
                lines.push("Todos los motores, incluido el local, guardan el historial del chat en este equipo. Si cambias de proveedor, puede recibir contexto de los mensajes anteriores.".to_owned());
            }
            Err(why) => lines.push(format!("Conversación: {why}")),
        }
        lines.push(match session {
            Some(row) => format!("Sesión seleccionada en el radar: {} (va como contexto, nunca como orden)", clean(row, 80)),
            None => "Sesión seleccionada en el radar: ninguna".to_owned(),
        });
        lines.push(self.question_line());
        lines.extend(self.autonomy_details(session));
        lines.push(engine.last_chat_run().map_or_else(
            || "Última respuesta: todavía no hay datos locales".to_owned(),
            |run| format!("Última respuesta según el adaptador: {run}"),
        ));
        self.note = None;
        self.print(("Contexto".to_owned(), lines.join("\n")));
    }

    /// Shows `turns` instead of what is on screen (the conversation changed): the view at the bottom, no question
    /// waiting (a switch drops it, or refuses while one waits) and nothing for `/retry` (that message was another
    /// conversation's).
    pub(super) fn show_turns(&mut self, turns: &[AetherTurn]) {
        self.origins = Default::default();
        self.log.show_history(turns);
        self.recent_surface = None;
        if let Some(bridge) = self.ui_bridge() {
            bridge.clear_conversation();
        }
        self.arrivals.clear();
        self.last_submitted = None;
        self.last_images.clear();
        self.last_written = None;
        self.told_reader = None;
        self.asking = false;
        self.question = None;
        self.rendered.take();
        self.scroll.set(0);
        self.mark = self.log.pushed();
    }

    /// `/undo` on screen: the deleted exchange leaves the log too, and the note says what was deleted and restored.
    pub(super) fn drop_exchange(&mut self, removed: &[AetherTurn], restored_files: &[PathBuf]) {
        let user = removed.iter().find(|t| t.role == "user").map(|t| t.text.as_str()).unwrap_or_default();
        let on_screen = self.log.drop_exchange(user);
        self.recent_surface = None;
        self.origins = Default::default();
        self.arrivals.clear();
        self.rendered.take();
        self.scroll.set(0);
        let mut note = undone_note(removed, on_screen);
        if !restored_files.is_empty() {
            let names: Vec<String> = restored_files
                .iter()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .collect();
            note.push_str(&format!(" Archivos restaurados: {}.", names.join(", ")));
        }
        self.note = Some(note);
    }

    /// Draws the last turns of the current conversation, so the chat shows where the user left off. Reads the database
    /// on the calling thread, once when the terminal opens. Never resubmits a message or pending action.
    pub(in crate::tui) fn show_current(&mut self) {
        let Some(engine) = self.engine.clone() else { return };
        if self.turn.is_some() {
            return;
        }
        let turns = engine.current_turns();
        self.show_turns(&turns);
    }
}

/// Runs `command` on the turn thread (`export` is `Some` for `/export`). `Err` is one refusal sentence with the usage.
fn run(engine: &dyn Engine, command: Conv, export: Option<ExportJob>) -> Result<Finished, String> {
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
        Conv::Tree(reference) => {
            let current = engine.conversation().map_err(refused)?;
            let branches = engine.related_conversations(reference.as_deref().unwrap_or(&current.id)).map_err(refused)?;
            let mut lines = Vec::new();
            for node in branches {
                let prefix = "  ".repeat(node.depth.min(16));
                let edge = if node.depth == 0 { "" } else { "↳ " };
                let from = match (node.parent, node.message) {
                    (Some(id), Some(n)) => format!(" · desde {id}, mensaje {n}"),
                    _ => String::new(),
                };
                let here = if node.conversation.current { " · actual" } else { "" };
                lines.push(format!("{prefix}{edge}{}{from}{here}", label(&node.conversation)));
            }
            lines.push("/resume <id> abre esa rama sin cambiar las demás.".into());
            Ok(Finished { output: Some(("Árbol de conversaciones".into(), lines.join("\n"))), ..Finished::default() })
        }
        Conv::Fork(None) => {
            let turns = engine.fork_messages().map_err(refused)?;
            if turns.is_empty() { return Err(refusal("esta conversación no tiene mensajes guardados", name)); }
            let lines = turns.iter().enumerate().map(|(i, turn)| format!("{}. {}: {}", i + 1, turn.role, clean(&turn.text, 100))).collect::<Vec<_>>();
            Ok(Finished { output: Some(("Mensajes para bifurcar".into(), lines.join("\n"))), ..Finished::default() })
        }
        Conv::Fork(Some(number)) => {
            let turns = engine.fork_messages().map_err(refused)?;
            let Some(turn) = turns.get(number - 1) else {
                return Err(refusal(&format!("elige un número entre 1 y {} después de /fork", turns.len()), name));
            };
            let (child, turns) = engine.fork_conversation(turn.id).map_err(refused)?;
            Ok(Finished { note: Some(format!("Rama nueva: {}; el origen sigue guardado (/tree).", label(&child))), effect: Some(Effect::Switched(turns)), ..Finished::default() })
        }
        Conv::Clone => {
            let (child, turns) = engine.clone_conversation().map_err(refused)?;
            Ok(Finished { note: Some(format!("Conversación clonada en {}; el origen sigue guardado (/tree).", label(&child))), effect: Some(Effect::Switched(turns)), ..Finished::default() })
        }
        Conv::Rename(title) => {
            let renamed = engine.rename_conversation(&title).map_err(refused)?;
            Ok(Finished { note: Some(format!("Conversación renombrada: {}.", label(&renamed))), ..Finished::default() })
        }
        Conv::Undo => {
            let undone = engine.undo_exchange_with_files().map_err(refused)?;
            Ok(Finished { effect: Some(Effect::Undone(undone.turns, undone.restored_files)), ..Finished::default() })
        }
        Conv::Compact => {
            let done = engine.compact_conversation().map_err(refused)?;
            let note = format!(
                "Resumida con el modelo ({}): sigues en {}, que empieza con ese resumen; {} sigue guardada (/resume).",
                done.engine, label(&done.new), label(&done.old),
            );
            Ok(Finished { note: Some(note), effect: Some(Effect::Compacted(done.turns)), ..Finished::default() })
        }
        Conv::Export(typed) => {
            let job = export.ok_or_else(|| refusal(NO_EXPORTS, name))?;
            let (conversation, turns) = engine.export_conversation().map_err(refused)?;
            if turns.is_empty() { return Err(refusal(NOTHING_TO_EXPORT, name)); }
            let now = crate::collector::now_ms();
            let text = export::markdown(&conversation, &turns, &job.engine, now);
            let path = export::write(&job.dir, typed.as_deref(), &conversation, &text, now).map_err(|why| refusal(&why, name))?;
            let note = format!("Exportada {} ({} turnos) a {}", label(&conversation), turns.len(), path.display());
            Ok(Finished { note: Some(note), ..Finished::default() })
        }
        Conv::Copy(_) | Conv::Retry | Conv::Context | Conv::Cost => unreachable!("answered on the UI thread"),
    }
}

#[cfg(test)]
mod tests;
