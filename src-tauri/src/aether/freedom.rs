//! How free Aether is in this chat right now, asked of the gates that will answer and never of the saved switches alone.
//! `/autonomy`, `/status` and the model's world say it with these same lines. It is a notice, not a permission: every call
//! is still checked on its own.
use super::{edit, Aether};
use crate::terminal::protocol::SessionInfo;
use std::path::Path;
use std::sync::atomic::Ordering;

/// Saved switches that decide nothing in this chat: the user's words are enough for what three of them would allow,
/// stopping an agent asks whatever the fourth says, and nothing reads the last one.
pub(crate) const NO_EFFECT: [&str; 4] = ["auto_spawn", "auto_create", "auto_kill", "auto_verify"];

impl Aether {
    /// For the project of the selected session or, with none, the one the conversation is about. `None` in a supervised
    /// host, where the switches do decide.
    pub(crate) fn freedom(&self, session: Option<&str>, terminals: &[SessionInfo]) -> Option<String> {
        self.direct_chat().then(|| self.freedom_in(&self.autonomy_scope(session, |row| self.console_project_folder(row, terminals)), false))
    }

    /// The same for the model, in the turn that runs: about the project this turn is bound to.
    pub(super) fn freedom_of_turn(&self) -> Option<String> {
        self.direct_chat().then(|| self.freedom_in(&self.autonomy_scope(None, |_| None), true))
    }

    fn freedom_in(&self, scope: &edit::Scope, turn: bool) -> String {
        let folder = scope.folder();
        let mut lines: Vec<String> = Vec::new();
        // What the turn that runs closed for itself.
        if self.waits.unasked() && !self.requested_action() { lines.push("Este turno se abrió solo: puedo consultar; para actuar pregunto antes.".into()); }
        if self.web_tainted() { lines.push("Este turno leyó la web: hasta que termine no uso herramientas de este PC. Si lo que pediste las necesita, sigo solo en el turno siguiente.".into()); }
        // A turn goes by what was on when it began: a spoken message opens nothing by itself.
        let unwritten = (turn && !self.turn_edits_frozen()).then(|| "este mensaje no lo escribió el usuario; que lo pida escrito".to_owned());
        lines.push(match self.no_edits(folder).or(unwritten) {
            None => "Lo que me pides lo hago sin volver a preguntar: leer, editar, ejecutar comandos, lanzar agentes y escribirles.".into(),
            Some(why) => format!("Sin preguntar puedo leer, lanzar agentes y escribirles. No edito archivos ni ejecuto comandos: {why}"),
        });
        // The one step of a launch that their words do not settle (`stage_launch`).
        if self.select_launch_model.load(Ordering::SeqCst) { lines.push("Al lanzar un solo agente, tú eliges el modelo en su pantalla.".into()); }
        if let Some(folder) = folder {
            if self.git_folder_allowed(folder).is_err() {
                lines.push(format!("{folder} está fuera de las carpetas de trabajo: añádela con /roots add {folder}"));
            }
            if self.cloud_git_only(Path::new(folder)) {
                lines.push("Las compilaciones y pruebas de este proyecto van fuera de este PC, salvo que pidas hacerlas aquí.".into());
            }
        }
        if let Some(spent) = self.spent_cap(folder) { lines.push(format!("Antes de lanzar un agente pregunto. {spent}")); }
        lines.push("Siempre pregunto antes de cerrar, borrar o reiniciar un agente. Publicar o usar una máquina de pago, solo si lo dices.".into());
        if self.computer.active().is_some() { lines.push("También puedo usar la ventana que abriste con /computer.".into()); }
        let [spawn, create, kill, verify] = NO_EFFECT;
        lines.push(format!("{spawn}, {create}, {kill} y {verify} no cambian nada en este chat."));
        lines.join("\n")
    }

    /// Why an edit or a command would not run in `folder`, and what turns them on.
    fn no_edits(&self, folder: Option<&str>) -> Option<String> {
        let Some(memory) = self.assistant.memory() else { return Some("la memoria no está disponible.".into()) };
        if folder.map_or_else(|| self.edits_enabled(), |folder| self.project_edits_enabled(Path::new(folder))) { return None; }
        let chat = memory.chat_settings();
        let own = folder.and_then(|folder| memory.autonomy_override_for(folder).ok().flatten());
        // `/edits on` turns both on, so the master is named only where it is all that is missing.
        Some(if !chat.enabled && (chat.edits || own.is_some()) { "el interruptor maestro está apagado; enciéndelo con /autonomy set enabled on".into() }
            else if let Some(own) = own {
                format!("este proyecto lo tiene apagado; enciéndelo con /autonomy set {} on --project {}", if own.flags.enabled { "edits" } else { "enabled" }, own.project)
            }
            else { "las ediciones están apagadas; enciéndelas con /edits on".into() })
    }

    fn spent_cap(&self, folder: Option<&str>) -> Option<String> {
        if let Some(folder) = folder { return self.budget_gate(Path::new(folder), true).exceeded; }
        let checks = self.assistant.memory()?.budget_status(None, None, crate::collector::now_ms()).unwrap_or_default();
        crate::persistence::budgets::gate(&checks, "", true).exceeded
    }
}
