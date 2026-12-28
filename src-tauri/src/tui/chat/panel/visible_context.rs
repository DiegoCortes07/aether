//! Opt-in, semantic context from the frame the user saw at Enter, not desktop capture.

use super::{super::{ChatFrame, Entry}, Panel};
use crate::aether::visible_context::ChatView;

impl Panel {
    pub(super) fn chat_view(&self, text: &str) -> Option<ChatView> {
        if !asks_about_view(text) { return None; }
        let frame = self.log.last_view.get()?;
        if frame.pushed != self.log.pushed() || frame.offset != self.scroll.get() { return None; }
        let error = frame.error.and_then(|index| match self.log.entries.get(index)? {
            Entry::Error(text) => Some(crate::assistant::clean(text, 320)),
            _ => None,
        }).filter(|s| !s.is_empty());
        let banner = frame.banner.and_then(|painted| self.note().filter(|text| ChatFrame::banner_key(text) == Some(painted)))
            .map(|text| crate::assistant::clean(text, 160));
        Some(ChatView {
            conversation: self._backend.as_ref().and_then(|b| b.aether.conversation_id()),
            busy: self.busy(), queued: self.queue.len(), scrolled: frame.offset > 0, error, banner,
        })
    }
}

fn asks_about_view(text: &str) -> bool {
    // Do not mistake a pasted log, a snippet or "investiga" (contains "ves") for an invitation.
    if text.len() > 512 || text.contains(['\n', '`']) { return false; }
    let lower = text.to_lowercase();
    let words: Vec<_> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |options: &[&str]| words.iter().any(|word| options.contains(word));
    if !text.contains(['¿', '?']) && !has(&["ves", "mira", "explica", "dime", "puedes", "can", "explain", "look", "see"]) {
        return false;
    }
    let surface = has(&["pantalla", "interfaz", "visible", "screen", "interface", "tui"]);
    let diagnostic = has(&["error", "errores", "fallo", "falla", "falló", "mensaje", "aviso", "problema", "issue", "warning"]);
    let pointing = has(&["ves", "veo", "viendo", "mira", "aparece", "sale", "muestra", "mostrando", "see", "showing", "displayed"])
        || (has(&["puedes"]) && has(&["ver"]));
    (pointing && (diagnostic || surface)) || (surface && diagnostic)
        || (diagnostic && has(&["significa", "entiendes", "explica", "mean"])
            && has(&["este", "ese", "esta", "esa", "this", "that"]))
}
