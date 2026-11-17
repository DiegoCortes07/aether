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
    /// `/compact`: one model call summarises the conversation; a new one starts with that summary.
    Compact,
    /// `/export [archivo]`: `None` writes a new file in the exports folder.
    Export(Option<String>),
    /// `/copy [n|código]`.
    Copy(CopyWhat),
    /// `/retry`: the panel's own last message, again.
    Retry,
    /// `/context`: what the model sees now.
    Context,
    /// `/cost` and `/usage` (one command, two names): this process's spend and the quota known.
    Cost,
}

/// What `/copy` takes from AETHER's answers on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CopyWhat {
    /// The `n`-th answer counting from the last (1 is the last).
    Reply(usize),
    /// The last fenced code block of the last answer.
    Code,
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
            "compact" => arg.is_empty().then_some(Conv::Compact),
            "export" if arg.is_empty() => Some(Conv::Export(None)),
            "export" => Some(Conv::Export(Some(arg.trim_matches('"').to_owned()))).filter(|_| !arg.trim_matches('"').trim().is_empty()),
            "copy" if arg.is_empty() => Some(Conv::Copy(CopyWhat::Reply(1))),
            "copy" if ["código", "codigo"].iter().any(|w| arg.to_lowercase() == *w) => Some(Conv::Copy(CopyWhat::Code)),
            "copy" => arg.parse::<usize>().ok().filter(|n| *n > 0).map(|n| Conv::Copy(CopyWhat::Reply(n))),
            "retry" => arg.is_empty().then_some(Conv::Retry),
            "context" => arg.is_empty().then_some(Conv::Context),
            "cost" | "usage" => arg.is_empty().then_some(Conv::Cost),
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
            Conv::Compact => "compact",
            Conv::Export(_) => "export",
            Conv::Copy(_) => "copy",
            Conv::Retry => "retry",
            Conv::Context => "context",
            Conv::Cost => "cost",
        }
    }
}

/// `/cost`: what this process spent, per provider, and the quota the providers report. `deepseek` is the spend log's
/// split per model since this TUI started (`SpendLog::by_model`: only models that answered); `engine` the line of the
/// provider that answers now; `quota` the brief AETHER's world reads (its first line is the model's header and is not
/// shown). DeepSeek's total comes first and each model's row under it, every cost an upper bound. Nothing is invented:
/// a provider that reports nothing is said to, and DeepSeek without calls says it has none.
pub(crate) fn cost_text(deepseek: &[(String, crate::assistant_deepseek::AetherSpend)], engine: &str, quota: Option<&str>) -> (String, String) {
    use crate::assistant_deepseek::AetherSpend;
    let spent = |s: &AetherSpend| {
        let calls = if s.calls == 1 { "1 llamada".to_owned() } else { format!("{} llamadas", s.calls) };
        format!("{calls} · {} tokens de entrada ({} en caché) · {} de salida · ≈ {:.4} US$ como máximo", s.input, s.cache_hit, s.output, s.est_usd)
    };
    let total = deepseek.iter().fold(AetherSpend::default(), |t, (_, s)| AetherSpend {
        calls: t.calls + s.calls, input: t.input + s.input, output: t.output + s.output, cache_hit: t.cache_hit + s.cache_hit, est_usd: t.est_usd + s.est_usd,
    });
    let mut lines = vec!["Desde que abriste esta TUI (no se guarda: cada inicio empieza de cero).".to_owned()];
    if total.calls == 0 {
        lines.push("DeepSeek: ninguna llamada en este proceso todavía.".to_owned());
    } else {
        lines.push(format!("DeepSeek (todos sus modelos juntos): {} (a precios de hora punta)", spent(&total)));
        lines.extend(deepseek.iter().filter(|(_, s)| s.calls > 0).map(|(model, s)| format!("  {}: {}", crate::assistant::clean(model, 60), spent(s))));
    }
    lines.push("AGY, Claude y OpenAI: sin datos en este proceso (no informan tokens ni coste a Radar).".to_owned());
    lines.push(format!("Responde ahora: {}", engine.strip_prefix("Proveedor: ").unwrap_or(engine)));
    match quota.map(|q| q.lines().skip(1).filter(|l| !l.trim().is_empty()).collect::<Vec<_>>()).filter(|l| !l.is_empty()) {
        Some(rows) => {
            lines.push("Cuota (lo que informan los proveedores; sin datos no es cero):".to_owned());
            lines.extend(rows.into_iter().map(|row| format!("  {}", row.trim())));
        }
        None => lines.push("Cuota: sin datos en este proceso.".to_owned()),
    }
    ("Consumo de este proceso".to_owned(), lines.join("\n"))
}

/// The content of the last fenced code block of `text` (`/copy código`, and `Y` in the radar, terminal-manager S5): the
/// lines between a fence of three backticks (with or without a language) and the next line of backticks alone, without
/// either fence, each losing the indent its opening fence had (a block inside a list item loses the item's indent, no
/// more). A line with a language inside a block is content, never its end. A fence left open runs to the end, as
/// Markdown draws it. Blocks with nothing but blanks are passed over; `None` when no block holds anything.
pub(crate) fn last_code_block(text: &str) -> Option<String> {
    let indent = |line: &str| line.len() - line.trim_start_matches(' ').len();
    let mut last = None;
    // The open block: its fence's indent and its lines so far.
    let mut open: Option<(usize, Vec<&str>)> = None;
    for line in text.lines() {
        let bare = line.trim_start_matches(' ');
        open = match open {
            None => bare.starts_with("```").then(|| (indent(line), Vec::new())),
            Some((_, lines)) if bare.starts_with("```") && bare.trim_end().chars().all(|c| c == '`') => {
                let block = lines.join("\n");
                if !block.trim().is_empty() {
                    last = Some(block);
                }
                None
            }
            Some((fence, mut lines)) => {
                lines.push(&line[indent(line).min(fence)..]);
                Some((fence, lines))
            }
        };
    }
    if let Some((_, lines)) = open {
        let block = lines.join("\n");
        if !block.trim().is_empty() {
            last = Some(block);
        }
    }
    last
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
