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

impl Aether {
    pub(super) fn show_history_window(&self, history: &[(String, String)], kept: usize) {
        self.emit_console_block(|| {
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
