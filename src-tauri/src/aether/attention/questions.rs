//! A chat draft is not authorization. Only the current root turn and an
//! explicitly marked reply in the linked terminal may supply its content.
use super::super::{protocol, screen_prompt};
use crate::assistant::clean;
use crate::model::{self, AgentEvent, Kind};

pub(super) struct Pending {
    pub(super) text: String,
    pub(super) suggestion: String,
    marked: bool,
}

fn restricted(text: &str) -> bool {
    let folded = text.to_lowercase();
    ["permission", "permiso", "trust this", "confianza", "allow access", "approve", "aprobación", "press enter to"]
        .iter().any(|word| folded.contains(word))
}

fn marked_reply(screen: &[String]) -> Option<String> {
    // Never copy an unsubmitted input or a marker left in scrollback above newer text.
    let line = screen.iter().rev().map(|s| s.trim()).find(|s| !s.is_empty())?;
    let body = line.strip_prefix("Respuesta sugerida:").or_else(|| line.strip_prefix("Suggested reply:"))?.trim();
    if restricted(body) || body.chars().count() > protocol::SUGGESTION_CHARS { return None; }
    let reply = body.to_owned();
    (protocol::suggested(std::slice::from_ref(&reply)) == [reply.clone()]).then_some(reply)
}

pub(super) fn pending(events: &[&AgentEvent], state: &str, screen: Option<&[String]>) -> Option<Pending> {
    if matches!(state, "interrupted" | "waiting-permission" | "error") { return None; }
    if screen.is_some_and(|rows| screen_prompt::question(rows).is_some()
        || rows.iter().rev().take(4).any(|s| restricted(s))) { return None; }
    let hint = screen.and_then(marked_reply);
    // A later prompt, tool, or answer supersedes an earlier question even
    // when a subsequent SessionEnd has overwritten the projected state.
    let last = events.iter().rev().copied().find(|e| !matches!(e.kind, Kind::Observation | Kind::SessionEnd | Kind::TurnEnd));
    let message = last.filter(|e| e.kind == Kind::Message && e.tool.is_none()
        && (e.asks || e.text.as_deref().is_some_and(model::asks_user)));
    let waiting = state == "waiting-answer";
    if hint.is_none() && !waiting && !(state == "ended" && message.is_some()) { return None; }
    let text = match message.and_then(|m| m.text.as_deref()) {
        Some(text) if restricted(text) => return None,
        Some(text) if !text.trim().is_empty() => {
            let question = text.lines().rev().find(|line| model::asks_user(line)).unwrap_or(text);
            clean(question, 360)
        }
        _ if waiting || message.is_some() => "El agente espera tu respuesta.".into(),
        _ => "El agente dejó una respuesta sugerida.".into(),
    };
    Some(Pending {
        text, marked: hint.is_some(),
        suggestion: hint.unwrap_or_else(|| "¿Qué opción recomiendas y por qué?".into()),
    })
}

/// Check the live screen again when the user actually submits the draft.
pub(super) fn still_current(events: &[&AgentEvent], state: &str, screen: Option<&[String]>) -> bool {
    let Some(screen) = screen else { return false };
    let Some(question) = pending(events, state, Some(screen)) else { return false };
    if question.marked { return true; }
    let compact = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let needle = compact(&question.text);
    !needle.is_empty() && compact(&screen[screen.len().saturating_sub(20)..].join(" ")).contains(&needle)
}
