//! `/roots` (aether-install-setup S3): the working roots the user can list and, with a yes, add or remove from the input
//! bar, with no model turn and so with no provider configured. The list is read-only; adding is the model's own
//! `add_root` operation (same `root_is_acceptable` gate, same `Op::AddRoot`, same audit row) without its danger phrase; removing is typed-only and exists only
//! here (`Op::RemoveRoot`: the model's tool table does not name it).
use crate::aether::protocol::Call;
use crate::aether::{workspace, Aether, Op, ToolOutcome};
use crate::assistant::clean;
use serde_json::json;

pub(super) const LIST: &str = "list_roots";
pub(super) const ADD: &str = "add_root";
pub(super) const REMOVE: &str = "remove_root";

/// A path in the one spelling roots are compared by: slashes as backslashes, no trailing separator, lower case.
fn same_spelling(path: &str) -> String {
    path.trim().trim_matches('"').replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

impl Aether {
    /// `/roots`: the roots in use, each with whether the folder exists. With none saved, the default one is what is
    /// used (`Assistant::roots`), and the answer says so.
    pub(super) fn list_roots(&self) -> ToolOutcome {
        let saved = self.assistant.memory().is_some_and(|m| !m.aether_roots().is_empty());
        let roots: Vec<_> = self.assistant.roots().into_iter().map(|path| json!({ "exists": std::path::Path::new(&path).is_dir(), "path": path })).collect();
        ToolOutcome::Result(json!({ "state": "roots", "default": !saved, "roots": roots }).to_string())
    }

    /// `/roots add <ruta>`: the model's `add_root` (same `root_is_acceptable` gate, same `Op::AddRoot`, same audit row), but
    /// typed by the user, so the card is the plain one: a «sí» saves it, with no `AUTORIZO PELIGRO` phrase (that one guards
    /// against the model widening its own reach). Refused by the gate before any question: nothing is written.
    pub(super) fn add_root_typed(&self, call: &Call) -> ToolOutcome {
        match workspace::root_is_acceptable(&call.text("path")) {
            Ok(path) => self.ask_op(Op::AddRoot { path: path.to_string_lossy().into_owned() }, vec![]),
            Err(why) => self.refuse(ADD, &why),
        }
    }

    /// `/roots remove <ruta>`: asks, and on the yes forgets that saved root with its audit row. A folder that is not
    /// saved (the default root included, which is never saved) is refused before any question. Only the saved spelling
    /// is removed, however the user typed it, and a root whose folder is gone can still be removed.
    pub(super) fn remove_root(&self, call: &Call) -> ToolOutcome {
        let typed = call.text("path");
        let Some(memory) = self.assistant.memory() else { return self.refuse(REMOVE, "no hay registro de auditoría; no se quita nada sin dejar constancia") };
        let saved = memory.aether_roots();
        match saved.iter().find(|root| same_spelling(root) == same_spelling(&typed)) {
            Some(root) => self.ask_op(Op::RemoveRoot { path: root.clone() }, vec![]),
            None if saved.is_empty() => self.refuse(REMOVE, &format!(
                "«{}» no es una raíz guardada: no hay ninguna y se usa el valor por defecto ({}), que no se quita; /roots add <ruta> guarda otra",
                clean(&typed, 120), clean(&crate::aether::default_root(), 120),
            )),
            None => self.refuse(REMOVE, &format!("«{}» no es una raíz guardada; /roots las lista", clean(&typed, 120))),
        }
    }
}
