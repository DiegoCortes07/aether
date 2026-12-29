//! Opt-in, semantic context from the frame the user saw at Enter, not desktop capture.

use super::{super::{ChatFrame, Entry}, Panel};
use crate::aether::visible_context::{ChatDiag, ChatView, UiSituation, ViewKind};
use std::time::{Duration, Instant};

/// Only structural facts, with no raw output. Only useful for the next question
/// when leaving a full-screen panel to reach the composer.
pub(super) struct Recent {
    situation: UiSituation,
    at: Instant,
    conversation: Option<String>,
    revision: u64,
}

impl Panel {
    pub(in crate::tui) fn remember_surface(&mut self, mut situation: UiSituation) {
        situation.status = Some(format!("Recently closed, NOT the current view. {}", situation.status.take().unwrap_or_default()));
        self.recent_surface = Some(Recent {
            situation, at: Instant::now(), revision: self.log.revision(),
            conversation: self._backend.as_ref().and_then(|b| b.aether.conversation_id()),
        });
    }
}

impl Panel {
    pub(super) fn chat_view(&self, text: &str) -> Option<ChatView> {
        self.chat_view_with_situation(text, None)
    }

    pub(super) fn chat_view_with_situation(&self, text: &str, situation: Option<crate::aether::visible_context::UiSituation>) -> Option<ChatView> {
        if !asks_about_view(text) { return None; }
        let frame = self.log.last_view.get().filter(|f| f.revision == self.log.revision() && f.offset == self.scroll.get());
        let Some(frame) = frame else {
            if situation.as_ref().is_some_and(UiSituation::has_data) {
                let mut view = ChatView {
                    conversation: self._backend.as_ref().and_then(|b| b.aether.conversation_id()),
                    busy: self.busy(), queued: self.queue.len(), scrolled: self.scroll.get() > 0,
                    chat: ChatDiag { busy: self.busy(), queued: self.queue.len(), scrolled: self.scroll.get() > 0, ..Default::default() },
                    situation,
                    ..Default::default()
                };
                view.clarification_needed = is_deictic_view_question(text) && !has_referent(&view, text);
                return Some(view);
            }
            return unresolved_deictic_view(self, text);
        };
        let error = frame.error.and_then(|index| match self.log.entries.get(index)? {
            Entry::Error(text) => Some(crate::assistant::clean(text, 320)),
            _ => None,
        }).filter(|s| !s.is_empty());
        let banner = frame.banner.and_then(|painted| self.note().filter(|text| ChatFrame::banner_key(text) == Some(painted)))
            .map(|text| crate::assistant::clean(text, 160));
        let mut view = ChatView {
            conversation: self._backend.as_ref().and_then(|b| b.aether.conversation_id()),
            busy: self.busy(), queued: self.queue.len(), scrolled: frame.offset > 0,
            error: error.clone(), banner: banner.clone(),
            chat: ChatDiag { busy: self.busy(), queued: self.queue.len(), scrolled: frame.offset > 0, error, banner, ..Default::default() },
            situation,
            ..Default::default()
        };
        if let Some(last) = self.recent_surface.as_ref().filter(|last| last.conversation == view.conversation
            && last.revision == frame.revision && last.at.elapsed() <= Duration::from_secs(30)
            && !view.scrolled && view.error.is_none() && view.banner.is_none()
            && view.situation.as_ref().is_none_or(|s| matches!(s.view, None | Some(ViewKind::Radar | ViewKind::Mission)))
            && !text.to_lowercase().contains("agente")) {
            view.recent_surface = Some(last.situation.clone());
            if view.situation.is_none() {
                view.captured_at = last.at;
                view.situation = Some(last.situation.clone());
            }
        }
        self.add_visible_chat_state(&mut view, frame);
        view.clarification_needed = is_deictic_view_question(text) && !has_referent(&view, text);
        Some(view)
    }
}

fn unresolved_deictic_view(panel: &Panel, text: &str) -> Option<ChatView> {
    if !is_deictic_view_question(text) { return None; }
    Some(ChatView {
        conversation: panel._backend.as_ref().and_then(|b| b.aether.conversation_id()),
        busy: panel.busy(), queued: panel.queue.len(), scrolled: panel.scroll.get() > 0,
        chat: ChatDiag { busy: panel.busy(), queued: panel.queue.len(), scrolled: panel.scroll.get() > 0, ..Default::default() },
        clarification_needed: true,
        ..Default::default()
    })
}

impl Panel {
    /// Extract the current painted chat-pane diagnostics (orthogonal to the active surface).
    pub(in crate::tui) fn chat_diag(&self) -> ChatDiag {
        let mut diag = ChatDiag {
            busy: self.busy(),
            queued: self.queue.len(),
            scrolled: self.scroll.get() > 0,
            ..Default::default()
        };
        let Some(frame) = self.log.last_view.get()
            .filter(|f| f.revision == self.log.revision() && f.offset == self.scroll.get())
        else {
            return diag;
        };
        diag.scrolled = frame.offset > 0;
        diag.error = frame.error.and_then(|index| match self.log.entries.get(index)? {
            Entry::Error(text) => Some(crate::assistant::clean(text, 320)),
            _ => None,
        }).filter(|s| !s.is_empty());
        diag.banner = frame.banner
            .and_then(|painted| self.note().filter(|text| ChatFrame::banner_key(text) == Some(painted)))
            .map(|text| crate::assistant::clean(text, 160));
        self.fill_chat_diag(&mut diag, frame);
        diag
    }

    fn add_visible_chat_state(&self, view: &mut ChatView, frame: ChatFrame) {
        self.fill_chat_diag(&mut view.chat, frame);
    }

    fn fill_chat_diag(&self, diag: &mut ChatDiag, frame: ChatFrame) {
        if let Some((width, height, key)) = frame.progress.filter(|_| self.integration_progress.as_ref().is_some_and(|p| !p.is_empty())) {
            let lines = self.progress_lines(width, height);
            if !lines.is_empty() && key == ChatFrame::progress_key(&lines) {
                let status = lines.iter().take(4).map(ToString::to_string).collect::<Vec<_>>().join(" | ");
                let blocker = lines.iter().map(ToString::to_string)
                    .find(|s| s.contains(['×', '◐', '◌'])).map(|s| crate::assistant::clean(&s, 150));
                diag.integration_progress = Some(crate::assistant::clean(&status, 180));
                diag.integration_blocker = blocker;
            }
        }
        if let Some(Entry::Options { labels, pick: super::super::Pick::Open }) =
            frame.choices.and_then(|index| self.log.entries.get(index)) {
            let controls: Vec<_> = labels.iter().take(4).map(|s| crate::assistant::clean(s, 64)).collect();
            if !controls.is_empty() {
                diag.open_options = controls;
            }
        }
        if self.log.card_waits() {
            if let Some(Entry::Confirm { title, what, danger, answered: None, .. }) =
                frame.confirm.and_then(|index| self.log.entries.get(index)) {
                let kind = if danger.is_empty() { "confirmation" } else { "danger confirmation" };
                diag.open_confirm = Some(format!(
                    "{kind}: {} — {}",
                    crate::assistant::clean(title, 64),
                    crate::assistant::clean(what, 110),
                ));
            }
        }
        if let Some(refusal) = frame.dispatch_refusal.filter(|r| self.dispatch_refusal() == Some(*r)) {
            diag.dispatch_refusal = Some(crate::assistant::clean(refusal, 160));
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
    let lower = text.to_lowercase();
    let mentions = |words: &[&str]| lower.split(|c: char| !c.is_alphanumeric()).any(|w| words.contains(&w));
    let surface = view.situation.as_ref().filter(|s| s.has_data() && !s.ambiguous && !s.stale);
    let recent = view.recent_surface.as_ref().filter(|s| s.has_data() && !s.ambiguous && !s.stale);
    let diagnostic = view.error.is_some() || view.banner.is_some()
        || view.chat.dispatch_refusal.is_some() || view.chat.integration_blocker.is_some();
    if mentions(&["opciones", "botón", "boton", "deshabilitado", "disabled", "confirmación", "confirmacion"]) {
        return !view.chat.open_options.is_empty() || view.chat.open_confirm.is_some()
            || surface.is_some_and(|s| !s.controls.is_empty())
            || recent.is_some_and(|s| !s.controls.is_empty());
    }
    if mentions(&["agente", "agent"]) { return surface.is_some_and(|s| s.focused_session.is_some()); }
    if surface.is_some_and(|s| matches!(s.view, Some(ViewKind::Terminal))) {
        let asks_focus = mentions(&["foco", "teclado", "focus", "keyboard", "scroll"]);
        if asks_focus { return true; }
        if !diagnostic || mentions(&["terminal"]) { return false; }
    } else if mentions(&["terminal"]) {
        return false;
    }
    if mentions(&["integrar", "integración", "integracion"]) {
        return diagnostic
            || view.chat.integration_progress.is_some()
            || surface.is_some_and(|s| matches!(s.view, Some(ViewKind::Integration)))
            || recent.is_some_and(|s| matches!(s.view, Some(ViewKind::Integration)));
    }
    if mentions(&["error", "aviso", "rojo", "warning"]) {
        return diagnostic
            || surface.is_some_and(|s| s.blocker.is_some())
            || recent.is_some_and(|s| s.blocker.is_some());
    }
    if view.error.is_some() && view.banner.is_some() && view.error != view.banner { return false; }
    diagnostic || view.chat.has_data() || surface.is_some() || recent.is_some()
}
