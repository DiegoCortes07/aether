//! A receipt for the TUI, never a source of prompt content or a second memory.
use super::{Aether, ConsoleMessage};
use std::hash::{DefaultHasher, Hash, Hasher};

pub(crate) struct Window {
    pub turns: Vec<u64>,
    pub facts: Vec<String>,
}

// Align visible turns with the prompt without copying history into the console
// queue. Hidden entries (for instance an options note) still cost a turn.
pub(crate) fn turn_key(user: bool, text: &str) -> u64 {
    let mut hash = DefaultHasher::new();
    user.hash(&mut hash);
    for c in text.trim().chars().take(super::TURN_CHARS) { c.hash(&mut hash); }
    hash.finish()
}

/// How many of the last turns of `older` are in `prompt` too. Told by the user's messages: an answer is kept there without
/// its sources or with its options, so its own text may not match.
fn also_read(older: &[(String, String)], prompt: &str) -> usize {
    let mut read = 0;
    for (n, (role, text)) in older.iter().rev().enumerate() {
        match role.as_str() {
            "aether" => {}
            "user" if prompt.contains(text.trim()) => read = n + 1,
            _ => break,
        }
    }
    read
}

impl Aether {
    /// `prompt` is what the model reads: a turn that is in it, wherever it is (the conversation kept whole in memory
    /// among others), was not left out.
    pub(super) fn show_history_window(&self, history: &[(String, String)], kept: usize, prompt: &str) {
        self.emit_console_block(|| {
            let kept = kept + also_read(&history[..history.len() - kept], prompt);
            let turns = history[history.len() - kept..].iter()
                .map(|(role, text)| turn_key(role == "user", text)).collect();
            ConsoleMessage::Context(Window { turns, facts: self.visible_facts() })
        });
    }

    // Integration seam for continuous memory: expose only display-ready, pinned
    // facts. Do not infer a branch from the radar selection or mine chat prose.
    fn visible_facts(&self) -> Vec<String> {
        let key = self.conversation_key();
        let mut facts = Vec::new();
        if let Some(dest) = self.thread.destination(key.as_ref()) {
            facts.push(format!("repo: {}", dest.label));
        }
        if let Some(focus) = self.thread.focus(key.as_ref()) {
            facts.push(format!("sesión: {}", focus.source));
        }
        facts
    }
}

#[cfg(test)]
mod tests {
    use super::also_read;

    #[test]
    fn a_turn_the_model_reads_in_its_memory_was_not_left_out() {
        let turn = |role: &str, text: &str| (role.to_owned(), text.to_owned());
        let history = [turn("user", "hola"), turn("aether", "Hola."), turn("user", "¿qué hace?"), turn("aether", "Una tienda.\n\nFuentes: 1")];
        assert_eq!(also_read(&history, "[user]\nhola\n[user]\n¿qué hace?\n[aether]\nUna tienda.\n"), 4);
        assert_eq!(also_read(&history, "[user]\n¿qué hace?\n[aether]\nUna tienda.\n"), 2, "what was cut stays cut");
        assert_eq!(also_read(&history, ""), 0);
        assert_eq!(also_read(&[turn("memory", "resumen"), turn("aether", "Hola.")], "resumen"), 0);
    }
}
