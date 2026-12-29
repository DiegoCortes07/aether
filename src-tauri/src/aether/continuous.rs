//! Bounded, local conversation memory. No model call is used to maintain it.
use crate::assistant::{clean, redact};
use crate::persistence::{conversation_memory::ConversationMemory, Memory};

pub(crate) const SUMMARY_CHARS: usize = 2_400;
pub(crate) const PINS_CHARS: usize = 2_400;
const PIN_CHARS: usize = 220;
const MAX_PINS: usize = 10;
const SUMMARY_LINES: usize = 12;
const SEMANTIC_ITEMS: usize = 8;
const SEMANTIC_ITEM_CHARS: usize = 190;
const SEMANTIC_SCAN_CHARS: usize = 16_000;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct PinnedFact { text: String, turn_id: i64 }

/// Keep only pins backed by a copied row. Undo in the child must refer
/// exclusively to the new IDs, not to the source conversation's IDs.
pub(crate) fn branch_pins(json: &str, ids: &std::collections::HashMap<i64, i64>) -> String {
    let mut pins = serde_json::from_str::<Vec<PinnedFact>>(json).unwrap_or_default();
    pins.retain_mut(|pin| {
        let Some(id) = ids.get(&pin.turn_id) else { return false };
        pin.turn_id = *id;
        true
    });
    serde_json::to_string(&pins).unwrap_or_default()
}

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
        // Redact the complete turn before either clipping excerpts or splitting semantic candidates.
        let redacted = redact(input);
        let safe = clean(&redacted, usize::MAX);
        if safe.is_empty() { return; }
        let semantic_input: String = redacted.chars().take(SEMANTIC_SCAN_CHARS).collect();
        let semantic = semantic_facts(&semantic_input);
        let excerpt = if safe.chars().count() > 300 {
            let start: String = safe.chars().take(110).collect();
            let tail = safe.char_indices().rev().nth(179).map_or(0, |(i, _)| i);
            format!("{start} … {}", &safe[tail..])
        } else { safe };
        let newest = format!("{role}: {excerpt}");
        let mut lines: Vec<String> = self.summary.lines().filter(|s| *s != newest).map(str::to_owned).collect();
        for fact in semantic {
            let line = format!("Memory: {}", attributed_candidate(role, &fact));
            if !lines.iter().any(|existing| existing.eq_ignore_ascii_case(&line)) { lines.push(line); }
        }
        lines.push(newest);
        trim_summary(&mut lines);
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
        if !self.summary.is_empty() {
            let excerpts = self.summary.lines().count();
            let facts = self.summary.lines().filter(|l| l.starts_with("Memory: ")).count();
            parts.push(format!("Extractive conversation summary: {excerpts} retained excerpts including {facts} candidates; partial coverage, not an original quotation. Later user corrections supersede conflicting claims. Examples, assistant statements and unattributed candidates are not user preferences.\n{}",
                clean(&self.summary, SUMMARY_CHARS)));
        }
        parts.join("\n")
    }
}

/// Keep short, extractive statements that signal durable intent. This deliberately uses
/// language-neutral list markers and English/Spanish cues rather than a domain taxonomy.
fn semantic_facts(input: &str) -> Vec<String> {
    let mut facts = Vec::new();
    for line in input.lines() {
        let line = line.trim();
        if line.is_empty() || hypothetical_example(line) { continue; }
        if numbered_item(line) {
            push_semantic_fact(&mut facts, line);
        } else {
            for part in line.split(['.', '?', '!', ';']).map(str::trim).filter(|s| !s.is_empty()) {
                if semantic_signal(part) { push_semantic_fact(&mut facts, part); }
            }
        }
        if facts.len() == SEMANTIC_ITEMS { return facts; }
    }
    facts
}

/// A local, conservative screen: examples and hypotheticals are still retained as excerpts,
/// but never promoted to the bounded semantic-candidate list.
fn hypothetical_example(text: &str) -> bool {
    let lower = text.to_lowercase();
    ["for example", "example:", "hypothetical", "might say", "imagine that", "sample user", "por ejemplo", "ejemplo:", "hipotético", "hipotetico", "podría decir", "podria decir", "usuario imaginario"]
        .iter().any(|cue| lower.contains(cue))
}

fn attributed_candidate(role: &str, text: &str) -> String {
    let lower = text.to_lowercase();
    let starts = |cues: &[&str]| cues.iter().any(|cue| lower.starts_with(cue));
    if numbered_item(text) || starts(&["propuesta:", "proposal:"]) {
        return format!("{text} [{role} proposal]");
    }
    if role != "user" { return format!("Assistant statement (not user intent): {text}"); }
    if starts(&["correction:", "corrección:", "correccion:"]) {
        return format!("User correction: {text}");
    }
    if starts(&["pending:", "pendiente:", "next step:", "siguiente paso:"]) {
        return format!("User follow-up: {text}");
    }
    if starts(&["decision:", "decisión:", "preference:", "preferencia:", "decided:", "decidí:", "decidi:"]) {
        return format!("User decision: {text}");
    }
    format!("{text} [user statement]")
}

fn push_semantic_fact(facts: &mut Vec<String>, input: &str) {
    if facts.len() < SEMANTIC_ITEMS {
        let fact = clean(input, SEMANTIC_ITEM_CHARS);
        if !fact.is_empty() && !facts.iter().any(|old| old.eq_ignore_ascii_case(&fact)) {
            facts.push(fact);
        }
    }
}

fn numbered_item(line: &str) -> bool {
    let trimmed = line.trim_start_matches(['-', '*', '•', '+', ' ']);
    let trimmed = trimmed.strip_prefix('(').unwrap_or(trimmed);
    let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && trimmed.chars().nth(digits).is_some_and(|c| matches!(c, '.' | ')' | ':' | ' '))
}

fn semantic_signal(text: &str) -> bool {
    let lower = text.to_lowercase();
    [
        "goal", "objective", "purpose", "aim", "objetivo", "meta", "propósito", "proposito",
        "decision", "decisión", "decidimos", "decidí", "decidi", "decided", "we chose", "elegimos",
        "correction:", "corrección:", "correccion:",
        "agreement", "agreed", "acuerdo", "acordamos", "quedamos en",
        "constraint", "restriction", "must", "cannot", "can't", "should not", "do not", "never", "without", "only",
        "restricción", "restriccion", "límite", "limite", "debe", "no debe", "no usar", "sin conexión", "sin conexion",
        "sin proveedores", "sin dependencias", "sin permisos", "sin acceso", "sin cambios", "sin alterar", "sin modificar",
        "únicamente", "unicamente", "nunca",
        "next step", "pending", "to do", "todo:", "siguiente paso", "pendiente", "queda por", "falta ",
    ].iter().any(|cue| lower.contains(cue))
}

fn trim_summary(lines: &mut Vec<String>) {
    // Older excerpts keep both ends but yield space to semantic candidates and the newest turn.
    let rolling = lines.len().saturating_sub(3);
    for line in lines.iter_mut().skip(2).take(rolling) {
        let chars = line.chars().count();
        if chars > 180 && !line.starts_with("Memory: ") {
            let head: String = line.chars().take(78).collect();
            let tail = line.char_indices().rev().nth(74).map_or(0, |(i, _)| i);
            *line = format!("{head} … {}", &line[tail..]);
        }
    }
    while lines.len() > SUMMARY_LINES || lines.iter().map(|s| s.chars().count() + 1).sum::<usize>() > SUMMARY_CHARS {
        // Keep the opening exchange, semantic facts, and newest turn. Roll excerpts first.
        if let Some(index) = (2..lines.len().saturating_sub(1)).find(|&i| !lines[i].starts_with("Memory: ")) {
            lines.remove(index);
            continue;
        }
        if let Some(index) = (2..lines.len().saturating_sub(1))
            .filter(|&i| lines[i].starts_with("Memory: "))
            .min_by_key(|&i| semantic_priority(&lines[i]))
        {
            lines.remove(index);
            continue;
        }
        break;
    }
}

fn semantic_priority(line: &str) -> u8 {
    let fact = line.strip_prefix("Memory: ").unwrap_or(line).to_lowercase();
    if fact.contains("correction:") || fact.contains("corrección:") || fact.contains("correccion:") { return 2; }
    if ["must", "cannot", "can't", "no ", "never", "without", "debe", "no debe", "no usar", "sin conexión", "sin conexion", "sin proveedores", "sin dependencias", "nunca", "pending", "pendiente", "decision:", "decisión:"]
        .iter().any(|cue| fact.contains(cue)) { 1 } else { 0 }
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
    if conversation.is_some_and(|c| memory.purposes_excluded(c)) { return; }
    let _ = memory.conversation_memory_edit(key(conversation), crate::collector::now_ms(), |row| {
        let mut state = from_row(row);
        state.update(role, text);
        *row = to_row(&state);
    });
}

pub(super) fn prompt_text(memory: &Memory, conversation: Option<&str>) -> String {
    if conversation.is_some_and(|c| memory.purposes_excluded(c)) { return String::new(); }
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
