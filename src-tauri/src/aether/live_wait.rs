//! Ephemeral evidence from the current drawing, not events. A dialog disappearing
//! cannot grant permission, resolve a hook, prove a turn ended or authorize input.
use crate::assistant::actions::echo::drawn_end;
use crate::pty_wait;
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Need { Permission, Answer }

impl Need {
    pub(crate) fn label(self) -> &'static str {
        match self { Self::Permission => "permiso", Self::Answer => "respuesta" }
    }
}

/// Never put terminal text in background notices or carry it into another poll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Prompt {
    pub need: Need,
    fingerprint: u64,
}

pub(super) fn current<'a>(program: &str, rows: &'a [String]) -> &'a [String] {
    let rows = super::first_task::current_input(program, drawn_end(rows));
    pty_wait::after_composer(&rows[rows.len().saturating_sub(20)..])
}

pub(super) fn detect(program: &str, rows: &[String]) -> Option<Prompt> {
    pty_wait::agent_of(program)?;
    let rows = current(program, rows);
    if rows.is_empty() { return None; }
    let need = if super::screen_prompt::question(rows).is_some() || pty_wait::permission_line(rows, true).is_some() {
        Need::Permission
    } else if answer_dialog(rows) {
        Need::Answer
    } else {
        return None;
    };
    // The question/options, not blank padding or the whole scrollback.
    let mut id = std::collections::hash_map::DefaultHasher::new();
    for row in rows.iter().rev().map(|s| s.trim()).filter(|s| !s.is_empty()).take(8) {
        row.hash(&mut id);
    }
    Some(Prompt { need, fingerprint: id.finish() })
}

fn answer_dialog(rows: &[String]) -> bool {
    // The host can lose spaces. Require a question/choice AND the controls
    // for a reply; neither prose nor a numbered list is a modal by itself.
    let lines: Vec<String> = rows.iter().map(|s| s.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect()).collect();
    let controls = lines.iter().rev().take(4).any(|s| {
        ["entertoconfirm", "entertoselect", "entertosubmit", "entertoanswer", "enterconfirm",
         "enterselect", "entersubmit", "enterparaconfirmar", "enterparaseleccionar"]
            .iter().any(|word| s.contains(word))
    });
    controls && lines.iter().any(|s| {
        s.contains('?') && !s.starts_with("?for") ||
        ["chooseanoption", "selectanoption", "typeyouranswer", "enteryouranswer", "eligeunaopción", "escribeturespuesta"]
            .iter().any(|word| s.contains(word))
    })
}

#[cfg(test)]
mod tests;
