//! The conversation commands of the input bar (aether-tui-terminal-manager S12): what the user typed, and the words of
//! what they show. Parsing and wording only: the chat panel runs them (`chat::panel::conversation`) against AETHER's
//! conversations (`aether::conversation`). Every refusal ends with the command's usage, taken from `COMMANDS`.
use super::direct::usage_note;
use crate::aether::conversation::Conversation;

/// One conversation command, parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Conv {
    /// `/reset`: a new conversation.
    Reset,
    /// `/resume` alone lists (`None`); `/resume <n|id>` goes back to one.
    Resume(Option<String>),
    /// `/rename <título>`.
    Rename(String),
    /// `/undo`: the last exchange goes, from storage and from the screen.
    Undo,
}

impl Conv {
    /// The command `word` with what was typed after it. `None` when `word` is not a conversation command;
    /// `Some(Err(note))` when it is one and its arguments do not fit (the note is the usage).
    pub(crate) fn parse(word: &str, arg: &str) -> Option<Result<Conv, String>> {
        let arg = arg.trim();
        let parsed = match word {
            "reset" => arg.is_empty().then_some(Conv::Reset),
            "resume" if arg.is_empty() => Some(Conv::Resume(None)),
            "resume" => (!arg.contains(char::is_whitespace)).then(|| Conv::Resume(Some(arg.to_owned()))),
            "rename" => (!arg.is_empty()).then(|| Conv::Rename(arg.to_owned())),
            "undo" => arg.is_empty().then_some(Conv::Undo),
            _ => return None,
        };
        Some(parsed.ok_or_else(|| usage_note(word)))
    }

    /// The word of the table this command is.
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Conv::Reset => "reset",
            Conv::Resume(_) => "resume",
            Conv::Rename(_) => "rename",
            Conv::Undo => "undo",
        }
    }
}

/// `/undo`'s answer: what went, in one sentence (the user's line, shortened, and how many lines of AETHER's).
pub(crate) fn undone_note(removed: &[crate::persistence::AetherTurn], on_screen: bool) -> String {
    let user = removed.iter().find(|t| t.role == "user").map(|t| crate::assistant::clean(&t.text, 60)).unwrap_or_default();
    let answers = removed.iter().filter(|t| t.role != "user").count();
    let what = match answers {
        0 => format!("tu mensaje «{user}», que no tenía respuesta,"),
        1 => format!("tu mensaje «{user}» y la respuesta de AETHER"),
        n => format!("tu mensaje «{user}» y las {n} líneas de AETHER que lo siguieron"),
    };
    let screen = if on_screen { "" } else { " (no estaba en pantalla)" };
    format!("Deshecho: borré {what} de esta conversación{screen}.")
}

/// `2026-11-17 10:20 UTC` for a time in ms; «sin fecha» for none.
pub(crate) fn when(ms: u64) -> String {
    if ms == 0 { return "sin fecha".to_owned(); }
    let full = crate::assistant::fmt_utc(ms);
    format!("{} UTC", &full[..16.min(full.len())])
}

/// `«title» (id)`.
pub(crate) fn label(c: &Conversation) -> String {
    format!("«{}» ({})", c.title, c.id)
}

/// `/resume` alone: the stored conversations, the most recently used first, numbered as `/resume <n>` takes them.
pub(crate) fn list_text(list: &[Conversation]) -> (String, String) {
    if list.is_empty() {
        return ("Conversaciones".into(), "No hay conversaciones guardadas todavía. Escribe a AETHER, o /reset empieza una nueva.".into());
    }
    let mut lines: Vec<String> = list.iter().enumerate().map(|(i, c)| {
        let turns = if c.turns == 1 { "1 turno".to_owned() } else { format!("{} turnos", c.turns) };
        let current = if c.current { " · actual" } else { "" };
        format!("{}. «{}» · {} · {} · {turns}{current}", i + 1, c.title, c.id, when(c.updated_at))
    }).collect();
    lines.push("/resume <n> o /resume <id> vuelve a una; /reset empieza otra; /rename <título> nombra la actual.".into());
    (format!("Conversaciones ({})", list.len()), lines.join("\n"))
}

#[cfg(test)]
mod tests;
