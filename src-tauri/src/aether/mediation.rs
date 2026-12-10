//! Render a model's semantic delegation fields as one guarded terminal input.
use super::protocol::Call;
use crate::assistant::{actions::clean_message, policy::{self, Danger}};

/// Return a normalized tool call, not authorization. Existing handlers still perform every action check.
/// A short literal answer to an agent's question continues to use `text` and the permission gate.
/// Internal/direct launch tools continue accepting `task` (including the absent vs empty distinction).
pub(super) fn prepare(call: &mut Call, user: &str) -> Result<(), String> {
    let field = match call.tool.as_str() {
        "message_agent" => "text",
        "start_agent" | "dispatch_mission" => "task",
        _ => return Ok(()),
    };
    let Some(instruction) = call.args.get("instruction") else {
        let payload = call.text(field);
        // Model-driven follow-ups are tasks unless they are a short direct response.
        // Typed commands do not pass through this adapter.
        if field == "text" && !is_short_answer(&payload) {
            return Err("Para delegar o dar seguimiento usa instruction con un objetivo concreto; text es solo para respuestas directas breves.".into());
        }
        // A standalone first task after clarification can still use the launch tool's task field.
        if !payload.is_empty() && payload == clean_message(user) && has_relay_words(user) {
            return Err("Reformula la petición para el agente con instruction; no reenvíes el turno de chat completo.".into());
        }
        return Ok(());
    };
    if call.args.get(field).is_some_and(|value| !value.is_null() && value.as_str().map_or(true, |s| !s.trim().is_empty())) {
        return Err(format!("Usa instruction o {field}, no ambos."));
    }
    let instruction = instruction.as_object().ok_or("instruction debe ser un objeto.")?;
    let rendered = if let Some(value) = instruction.get("verbatim") {
        let exact = value.as_str().ok_or("verbatim debe ser texto literal.")?;
        if instruction.len() != 1 || exact.is_empty() || !is_quoted(user, exact) || clean_message(exact) != exact || exact.chars().any(char::is_control) {
            return Err("Para verbatim usa únicamente una cita literal del usuario, en una sola línea y sin controles.".into());
        }
        exact.to_owned()
    } else {
        let mut sections = Vec::new();
        for (key, label) in [("objective", "Objetivo"), ("context", "Contexto"), ("constraints", "Restricciones"), ("format", "Entrega")] {
            let text = match instruction.get(key) {
                Some(value) => clean_message(value.as_str().ok_or("Los campos de instruction deben ser texto.")?),
                None => String::new(),
            };
            if text.is_empty() {
                if key == "objective" { return Err("Falta el objetivo concreto de instruction.".into()); }
                continue;
            }
            if text.starts_with(['!', '/']) { return Err("Los campos de instruction no pueden empezar con comandos de terminal.".into()); }
            if text == clean_message(user) && has_relay_words(user) {
                return Err("Extrae un objetivo concreto; no copies todo el turno de chat en objective.".into());
            }
            sections.push(format!("{label}: {text}"));
        }
        sections.join(" | ")
    };
    // Refinement must not hide a risk in the source request. The normal proposal/first-task
    // classifier will still check the exact payload before executing it.
    match policy::danger(user) {
        // If the rendered payload is also denied, let the normal handler record its blocked audit.
        Danger::Deny(why) if !matches!(policy::danger(&rendered), Danger::Deny(_)) => {
            if call.tool == "message_agent" {
                // Keep the source and guidance visible in the short refusal shown in chat.
                return Err(format!("Bloqueado por seguridad en tu petición. Indica solo el encargo. Motivo: {why}"));
            }
            return Err(format!("Bloqueado por seguridad: {why}"));
        }
        Danger::Max(original) if !matches!(policy::danger(&rendered), Danger::Max(rendered) if original.iter().all(|why| rendered.contains(why))) => {
            return Err("La instrucción reformulada debe conservar los riesgos explícitos de la petición.".into());
        }
        _ => {}
    }
    call.args[field] = rendered.into();
    Ok(())
}

fn is_short_answer(text: &str) -> bool {
    let answer = text.trim_matches(['.', '¡', '!', '¿', '?']).to_lowercase();
    matches!(answer.as_str(), "sí" | "si" | "no" | "yes" | "ok" | "okay" | "vale" | "adelante" |
        "continúa" | "continua" | "continue" | "proceed" | "cancel" | "cancela")
}

fn has_relay_words(user: &str) -> bool {
    user.split(|c: char| !c.is_alphabetic()).map(str::to_lowercase).any(|word| {
        matches!(word.as_str(), "dile" | "dígale" | "pídele" | "cuéntale" | "escríbele" | "tell" | "relay")
    })
}

fn is_quoted(user: &str, text: &str) -> bool {
    [('«', '»'), ('“', '”'), ('"', '"'), ('‘', '’'), ('\'', '\''), ('`', '`')]
        .into_iter().any(|(open, close)| user.contains(&format!("{open}{text}{close}")))
}
