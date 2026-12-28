//! Opt-in, semantic context from the frame the user saw at Enter, not desktop capture.

use super::{super::{ChatFrame, Entry}, Panel};
use crate::aether::visible_context::ChatView;

impl Panel {
    pub(super) fn chat_view(&self, text: &str) -> Option<ChatView> {
        self.chat_view_with_situation(text, None)
    }

    pub(super) fn chat_view_with_situation(&self, text: &str, situation: Option<crate::aether::visible_context::UiSituation>) -> Option<ChatView> {
        if !asks_about_view(text) { return None; }
        let Some(frame) = self.log.last_view.get() else { return unresolved_deictic_view(self, text); };
        if frame.pushed != self.log.pushed() || frame.offset != self.scroll.get() { return unresolved_deictic_view(self, text); }
        let error = frame.error.and_then(|index| match self.log.entries.get(index)? {
            Entry::Error(text) => Some(crate::assistant::clean(text, 320)),
            _ => None,
        }).filter(|s| !s.is_empty());
        let banner = frame.banner.and_then(|painted| self.note().filter(|text| ChatFrame::banner_key(text) == Some(painted)))
            .map(|text| crate::assistant::clean(text, 160));
        let mut view = ChatView {
            conversation: self._backend.as_ref().and_then(|b| b.aether.conversation_id()),
            busy: self.busy(), queued: self.queue.len(), scrolled: frame.offset > 0, error, banner,
            situation, clarification_needed: false, captured_at: std::time::Instant::now(),
        };
        self.add_visible_chat_state(&mut view);
        view.clarification_needed = is_deictic_view_question(text) && !has_referent(&view, text);
        Some(view)
    }
}

fn unresolved_deictic_view(panel: &Panel, text: &str) -> Option<ChatView> {
    if !is_deictic_view_question(text) { return None; }
    Some(ChatView {
        conversation: panel._backend.as_ref().and_then(|b| b.aether.conversation_id()),
        busy: panel.busy(), queued: panel.queue.len(), scrolled: panel.scroll.get() > 0,
        error: None, banner: None, situation: None, clarification_needed: true,
        captured_at: std::time::Instant::now(),
    })
}

impl Panel {
    fn add_visible_chat_state(&self, view: &mut ChatView) {
        let Some(situation) = view.situation.as_mut() else { return; };
        let progress = self.integration_progress.as_deref().unwrap_or_default();
        if !progress.is_empty() {
            let (done, waiting, running, failed) = progress.iter().fold((0, 0, 0, 0), |mut n, step| {
                use crate::aether::agent_integration::Stage;
                match step.stage {
                    Stage::Done => n.0 += 1,
                    Stage::Waiting | Stage::Pending => n.1 += 1,
                    Stage::Running => n.2 += 1,
                    Stage::Failed | Stage::Partial => n.3 += 1,
                    Stage::Skipped => {}
                }
                n
            });
            let summary = format!("Agent integration: {done} complete, {waiting} waiting, {running} running, {failed} need attention");
            situation.status = Some(match situation.status.take() {
                Some(existing) if !existing.trim().is_empty() => format!("{existing}; {summary}"),
                _ => summary,
            });
        }
        if self.question_keys() != crate::tui::keys::Question::None {
            situation.controls.push("A confirmation card is open; no choice or permission is inferred".into());
            situation.ambiguous = false;
        } else if !view.scrolled {
            if let Some(options) = self.log.open_options() {
                if !options.is_empty() {
                    situation.controls.push(format!("An answer selector has {} options", options.len()));
                    situation.ambiguous = false;
                }
            }
        }
    }
}

fn asks_about_view(text: &str) -> bool {
    // Do not mistake a pasted log, a snippet or "investiga" (contains "ves") for an invitation.
    if text.len() > 512 || text.contains(['\n', '`']) { return false; }
    let lower = text.to_lowercase();
    let words: Vec<_> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |options: &[&str]| words.iter().any(|word| options.contains(word));
    if is_deictic_view_question(text) { return true; }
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

fn is_deictic_view_question(text: &str) -> bool {
    if text.len() > 256 || text.contains(['\n', '`']) { return false; }
    let lower = text.to_lowercase();
    let words: Vec<_> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |options: &[&str]| words.iter().any(|word| options.contains(word));
    if !text.contains(['¿', '?']) && !has(&["mira", "explícame", "explicame", "explica", "ves", "explain", "look"]) {
        return false;
    }
    let target = has(&["esto", "aquí", "aqui", "this", "that"])
        || (has(&["este", "esta", "ese", "esa", "estas", "esas"]) && has(&[
            "error", "mensaje", "agente", "botón", "boton", "opciones", "panel", "misión", "mision", "terminal", "aviso", "vista"]));
    let visual = has(&["rojo", "bloqueado", "bloqueada", "deshabilitado", "deshabilitada", "disabled", "blocked"])
        || lower.contains("no me deja integrar") || lower.contains("estoy viendo")
        || lower.contains("acaba de pasar") || lower.contains("no puedo continuar");
    target || (words.len() <= 10 && visual)
}

fn has_referent(view: &ChatView, text: &str) -> bool {
    use crate::aether::visible_context::ViewKind;
    let lower = text.to_lowercase();
    let mentions = |words: &[&str]| lower.split(|c: char| !c.is_alphanumeric()).any(|w| words.contains(&w));
    let surface = view.situation.as_ref().filter(|s| s.has_data() && !s.ambiguous && !s.stale);
    let diagnostic = view.error.is_some() || view.banner.is_some();
    if mentions(&["opciones", "botón", "boton", "deshabilitado", "disabled"]) {
        return surface.is_some_and(|s| !s.controls.is_empty());
    }
    if mentions(&["agente", "agent"]) { return surface.is_some_and(|s| s.focused_session.is_some()); }
    if mentions(&["terminal"]) { return surface.is_some_and(|s| matches!(s.view, Some(ViewKind::Terminal))); }
    if mentions(&["integrar", "integración", "integracion"]) {
        return diagnostic || surface.is_some_and(|s| matches!(s.view, Some(ViewKind::Integration)));
    }
    if mentions(&["error", "aviso", "rojo", "warning"]) {
        return diagnostic || surface.is_some_and(|s| s.blocker.is_some());
    }
    if view.error.is_some() && view.banner.is_some() && view.error != view.banner { return false; }
    diagnostic || surface.is_some()
}
