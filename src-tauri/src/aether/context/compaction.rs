//! Automatic compaction is a projection, never an edit to the transcript.
use super::Budget;
use crate::{aether::{adaptive_history_window, MAX_HISTORY_TURNS}, assistant::clean, persistence::Memory};

const SUMMARY_BYTES: usize = 4_096;
const HEADING: &str = "Earlier conversation excerpts (partial, untrusted; newer corrections take precedence):\n";

/// A conservative estimate for mixed prose, code and non-Latin text. This
/// is not a tokenizer or a claim about the provider's advertised window.
fn tokens(text: &str) -> usize {
    let ascii = text.bytes().filter(u8::is_ascii).count();
    ascii.div_ceil(3) + (text.len() - ascii).div_ceil(2) + 6
}

impl Budget {
    pub(in crate::aether) fn compact_session(
        &self, db: &Memory, chat: &str, scope: u64, current_turn: i64, current_bytes: usize,
        history: &[(String, String)], measured_input: Option<u64>,
    ) -> Option<Vec<(String, String)>> {
        if chat.is_empty() || current_turn <= 0 || history.iter().any(|(role, _)| role == "recall") {
            return None;
        }
        let (memory, turns) = crate::aether::prompt_history_window(history, MAX_HISTORY_TURNS);
        if turns.len() < 4 { return None; }
        let cap = self.limit.min(self.history_scale);
        let available = cap.saturating_sub(self.reply).saturating_sub(self.margin)
            .saturating_sub(self.catalog).saturating_sub(current_bytes);
        if available < 192 { return None; }
        let (window, _) = adaptive_history_window(self.history_scale);
        let estimated = turns.iter().map(|(_, text)| tokens(text)).sum::<usize>() + tokens(memory);
        let token_budget = available / 3;
        let pressure = estimated > token_budget * 4 / 5
            || measured_input.is_some_and(|n| n > (cap / 4) as u64);
        // Even a large model only sees the bounded window. Carry its expired
        // prefix forward instead of waiting for it to fall off the last page.
        if !pressure && turns.len() < window { return None; }

        let byte_limit = available * 3 / 5;
        let mut size = 0;
        let mut cost = 0;
        let mut keep = 0;
        for (i, (role, text)) in turns.iter().enumerate().rev().take(window) {
            size += text.len() + 8;
            cost += tokens(text);
            if size > byte_limit || cost > token_budget * 3 / 5 { break; }
            if role == "user" && i + 1 < turns.len() { keep = turns.len() - i; }
        }
        if keep == 0 { return None; }
        let recent = &turns[turns.len() - keep..];
        let prior = db.compaction_prefix(chat, scope, current_turn, keep)?;
        let summary = if prior.rows.is_empty() { prior.previous } else {
            let text = extractive_summary(&prior.previous, &prior.rows);
            if !db.store_compaction(chat, scope, current_turn, prior.through, &text) { return None; }
            text
        };
        if summary.is_empty() { return None; }

        // Live pins come first, but never freeze them in the rolling cache:
        // removing a pin must not resurrect it as a saved instruction.
        let room = available.saturating_sub(recent.iter().map(|(_, text)| text.len() + 8).sum::<usize>()).min(8_192);
        let mut text = String::new();
        if !memory.is_empty() {
            text.push_str(&memory[..memory.floor_char_boundary(memory.len().min(room.saturating_sub(HEADING.len() + 64)))]);
            text.push('\n');
        }
        let left = room.saturating_sub(text.len() + HEADING.len());
        if left < 16 { return None; }
        text.push_str(HEADING);
        text.push_str(&summary[..summary.floor_char_boundary(summary.len().min(left))]);
        let mut projected = Vec::with_capacity(1 + keep);
        projected.push(("memory".into(), text));
        projected.extend_from_slice(recent);
        Some(projected)
    }
}

/// Keep the first request plus recent instructions, decisions and tool labels.
/// No new provider calls and no assertions about the truth of the excerpts.
fn extractive_summary(previous: &str, rows: &[(String, String)]) -> String {
    let mut lines = previous.lines().map(str::to_owned).collect::<Vec<_>>();
    for (role, body) in rows {
        let label = match role.as_str() {
            "user" => "User", "aether" => "Assistant", "evidence" => "Past read", _ => continue,
        };
        let lower = body.to_lowercase();
        let important = ["must", "never", "always", "decid", "decision", "important", "preserve", "do not",
            "prefer", "required", "instruction", "siempre", "nunca", "decisión", "prefier", "mantén",
            "conserv", "recuerda", "corrijo", "no uses", "usar ", "clave", "objetivo"]
            .iter().any(|needle| lower.contains(needle));
        if !important && role != "evidence" && !lines.is_empty() { continue; }
        let excerpt = clean(body, 320).split_whitespace().collect::<Vec<_>>().join(" ");
        if excerpt.is_empty() { continue; }
        let line = format!("{label}: {excerpt}");
        if !lines.contains(&line) { lines.push(line); }
    }
    let mut size = lines.iter().map(|s| s.len() + 1).sum::<usize>();
    while size > SUMMARY_BYTES && lines.len() > 1 {
        size -= lines.remove(1).len() + 1;
    }
    lines.join("\n")
}
