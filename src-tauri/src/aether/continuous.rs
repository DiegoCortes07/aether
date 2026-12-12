//! Bounded, local conversation memory. No model call is used to maintain it.
use crate::assistant::{clean, redact};
use crate::persistence::{conversation_memory::ConversationMemory, Memory};

pub(crate) const SUMMARY_CHARS: usize = 2_400;
pub(crate) const PINS_CHARS: usize = 2_400;
const PIN_CHARS: usize = 220;
const MAX_PINS: usize = 10;
const SUMMARY_LINES: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct PinnedFact { text: String, turn_id: i64 }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PinResult { NotPin, Saved, Removed, Full }

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ContinuousMemory {
    pub(crate) summary: String,
    pins: Vec<PinnedFact>,
}

impl ContinuousMemory {
    pub(super) fn edit_pin(&mut self, text: &str, turn_id: i64) -> PinResult {
        match self.unpin_from_message(text) {
            PinResult::NotPin => self.pin_from_message(text, turn_id),
            result => result,
        }
    }

    /// Keep the thread's opening exchange and roll the remaining excerpts forward.
    /// Take both ends: the conclusion of a long reply often falls outside ordinary history.
    pub(crate) fn update(&mut self, role: &str, input: &str) {
        let safe = clean(input, usize::MAX);
        if safe.is_empty() { return; }
        let excerpt = if safe.chars().count() > 300 {
            let start: String = safe.chars().take(110).collect();
            let tail = safe.char_indices().rev().nth(179).map_or(0, |(i, _)| i);
            format!("{start} … {}", &safe[tail..])
        } else { safe };
        let newest = format!("{role}: {excerpt}");
        let mut lines: Vec<_> = self.summary.lines().filter(|s| *s != newest).collect();
        lines.push(&newest);
        while lines.len() > SUMMARY_LINES || lines.iter().map(|s| s.chars().count() + 1).sum::<usize>() > SUMMARY_CHARS {
            lines.remove(2);
        }
        self.summary = lines.join("\n");
    }

    /// Explicit chat syntax: `Fijar: <fact>`. Redact the entire value before clipping or storing it.
    pub(crate) fn pin_from_message(&mut self, message: &str, turn_id: i64) -> PinResult {
        let Some((prefix, value)) = message.trim().split_once(':') else { return PinResult::NotPin };
        if !prefix.trim().eq_ignore_ascii_case("fijar") { return PinResult::NotPin; }
        let redacted = redact(value.trim());
        if redacted.chars().count() > PIN_CHARS { return PinResult::Full; }
        let safe = clean(&redacted, PIN_CHARS);
        if safe.is_empty() { return PinResult::NotPin; }
        if self.pins.iter().any(|pin| pin.text.eq_ignore_ascii_case(&safe)) { return PinResult::Saved; }
        if self.pins.len() >= MAX_PINS { return PinResult::Full; }
        self.pins.push(PinnedFact { text: safe, turn_id });
        PinResult::Saved
    }

    pub(crate) fn undo_turns(&mut self, turn_ids: &[i64]) {
        self.pins.retain(|pin| !turn_ids.contains(&pin.turn_id));
    }

    pub(crate) fn unpin_from_message(&mut self, message: &str) -> PinResult {
        let Some((prefix, value)) = message.trim().split_once(':') else { return PinResult::NotPin };
        if !prefix.trim().eq_ignore_ascii_case("desfijar") { return PinResult::NotPin; }
        let safe = clean(&redact(value.trim()), PIN_CHARS);
        let before = self.pins.len();
        self.pins.retain(|pin| !pin.text.eq_ignore_ascii_case(&safe));
        if before == self.pins.len() { PinResult::NotPin } else { PinResult::Removed }
    }

    fn pins_text(&self) -> String {
        self.pins.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n")
    }

    pub(crate) fn prompt_text(&self) -> String {
        let mut parts = Vec::new();
        let pins = self.pins_text();
        if !pins.is_empty() { parts.push(format!("Pinned facts (user-saved):\n{}", clean(&pins, PINS_CHARS))); }
        if !self.summary.is_empty() { parts.push(format!("Extractive conversation summary:\n{}", clean(&self.summary, SUMMARY_CHARS))); }
        parts.join("\n")
    }
}

fn key(key: Option<&str>) -> &str { key.unwrap_or("legacy") }

pub(super) fn pin_status(memory: &Memory, conversation: Option<&str>, message: &str) -> PinResult {
    state(memory, conversation).edit_pin(message, i64::MIN)
}

pub(super) fn pin_message(memory: &Memory, conversation: Option<&str>, message: &str, turn_id: i64) -> Result<(), String> {
    memory.conversation_memory_edit(key(conversation), crate::collector::now_ms(), |row| {
        let mut state = from_row(row);
        let result = state.edit_pin(message, turn_id);
        if matches!(result, PinResult::Saved | PinResult::Removed) { *row = to_row(&state); }
    })
}

pub(super) fn record(memory: &Memory, conversation: Option<&str>, role: &str, text: &str) {
    if role != "user" && role != "aether" { return; }
    let _ = memory.conversation_memory_edit(key(conversation), crate::collector::now_ms(), |row| {
        let mut state = from_row(row);
        state.update(role, text);
        *row = to_row(&state);
    });
}

pub(super) fn prompt_text(memory: &Memory, conversation: Option<&str>) -> String {
    state(memory, conversation).prompt_text()
}

pub(super) fn rebuild(memory: &Memory, conversation: &str, turns: &[crate::persistence::AetherTurn]) {
    let _ = memory.conversation_memory_edit(conversation, crate::collector::now_ms(), |row| {
        let mut state = from_row(row);
        state.summary.clear();
        for turn in turns { state.update(&turn.role, &turn.text); }
        *row = to_row(&state);
    });
}

pub(super) fn remove_undone_pins(memory: &Memory, conversation: &str, turn_ids: &[i64]) {
    let _ = memory.conversation_memory_edit(conversation, crate::collector::now_ms(), |row| {
        let mut state = from_row(row);
        state.undo_turns(turn_ids);
        *row = to_row(&state);
    });
}

fn state(memory: &Memory, conversation: Option<&str>) -> ContinuousMemory {
    let row = memory.conversation_memory(key(conversation));
    from_row(&row)
}

fn from_row(row: &ConversationMemory) -> ContinuousMemory {
    let pins = serde_json::from_str(&row.pins).unwrap_or_default();
    ContinuousMemory { summary: row.summary.clone(), pins }
}

fn to_row(state: &ContinuousMemory) -> ConversationMemory {
    ConversationMemory { summary: state.summary.clone(), pins: serde_json::to_string(&state.pins).unwrap_or_default() }
}

#[cfg(test)]
#[path = "continuous_tests.rs"]
mod tests;
