//! Automatic compaction is a projection, never an edit to the transcript.
use super::{pressure, retrieval, synthesis::{self, Synthesizer}, work_state::{Row, WorkState, SCHEMA_VERSION}, Budget};
use crate::{aether::{adaptive_history_window, MAX_HISTORY_TURNS}, assistant::clean, persistence::Memory};

const SUMMARY_BYTES: usize = 4_096;
const BATCH_ROWS: usize = 2_000;
const MAX_BATCHES: usize = 5;
const RECALL_ROWS: usize = 600;
const HEADING: &str = "Earlier conversation excerpts (partial, untrusted; newer corrections take precedence):\n";

/// A conservative estimate for mixed prose, code and non-Latin text. This
/// is not a tokenizer or a claim about the provider's advertised window.
pub(super) fn tokens(text: &str) -> usize {
    let ascii = text.bytes().filter(u8::is_ascii).count();
    ascii.div_ceil(3) + (text.len() - ascii).div_ceil(2) + 6
}

impl Budget {
    #[cfg_attr(not(test), allow(dead_code))] // the call site uses `compact_session_with`
    pub(in crate::aether) fn compact_session(
        &self, db: &Memory, chat: &str, scope: u64, current_turn: i64, current_bytes: usize,
        history: &[(String, String)], measured_input: Option<u64>,
    ) -> Option<Vec<(String, String)>> {
        self.compact_session_with(db, chat, scope, current_turn, current_bytes, history, measured_input, None)
    }

    #[allow(clippy::too_many_arguments)]
    /// `compact_session`, with an optional synthesizer for the AI synthesis block (only used while the setting is active).
    pub(in crate::aether) fn compact_session_with(
        &self, db: &Memory, chat: &str, scope: u64, current_turn: i64, current_bytes: usize,
        history: &[(String, String)], measured_input: Option<u64>, synth: Option<&dyn Synthesizer>,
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
        if !pressure && turns.len() < window {
            // Skip redundant pre-compaction WorkState::Resume injection when `<purpose_index>` is already injected.
            if self.has_purpose_index { return None; }
            // Even a short chat can change subjects. Only an explicit, matched return needs
            // the status labels here. Leave every recent pair and every pinned fact in place.
            let question = db.turn_text(chat, current_turn)?;
            if retrieval::intent(&question) != retrieval::Intent::Resume { return None; }
            let occupied = history.iter().map(|(_, s)| s.len() + 8).sum::<usize>();
            let room = available.saturating_sub(occupied + 8).min(8_192usize.saturating_sub(memory.len() + 1)).min(3_072);
            if room < 256 { return None; }
            let state = derive_work_state(db, chat, scope, current_turn)?;
            let rows = db.recall_rows(chat, current_turn, RECALL_ROWS);
            let resume = retrieval::resume(&question, &state, &rows);
            if !resume.matched() { return None; }
            let note = resume.state.render(room);
            if note.is_empty() { return None; }
            let mut projected = history.to_vec();
            if let Some((_, text)) = projected.first_mut().filter(|(role, _)| role == "memory") {
                text.push('\n');
                text.push_str(&note);
            } else {
                projected.insert(0, ("memory".into(), note));
            }
            return Some(projected);
        }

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
        // The derived state and the evidence for this request share at most half of what the excerpts could use.
        let shared = left / 2;
        let state = derive_work_state(db, chat, scope, current_turn);
        let state_budget = (room / 3).min(3_072).min(shared);
        // Measured input includes the whole request, not just its history.
        // Compare with the whole window (the same 3-byte token estimate) and
        // never weaken the pressure signalled by the current projection.
        let measured = measured_input.and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
        let level = pressure::level(estimated, token_budget).max(pressure::level(measured, cap / 3));
        let (rendered, evidence) = state.as_ref().map(|state| {
            let question = db.turn_text(chat, current_turn).unwrap_or_default();
            let intent = retrieval::intent(&question);
            let skip = level == pressure::Level::Critical && intent == retrieval::Intent::General;
            let rows = if skip { Vec::new() }
                else if intent == retrieval::Intent::Resume { db.recall_rows(chat, current_turn, RECALL_ROWS + keep) }
                else { db.recall_rows(chat, prior.through + 1, RECALL_ROWS) };
            let resume = (intent == retrieval::Intent::Resume).then(|| retrieval::resume(&question, state, &rows));
            let view = resume.as_ref().map_or(state, |r| &r.state);
            let rendered = if view.is_empty() { String::new() } else { view.render(state_budget) };
            let max = (room / 5).min(2_048).min(shared.saturating_sub(rendered.len()));
            let evidence = if skip { String::new() }
                else if let Some(resume) = resume { resume.evidence(max, prior.through) }
                else { retrieval::prepare(&question, state, &rows, max) };
            (rendered, evidence)
        }).unwrap_or_default();
        for block in [&rendered, &evidence] {
            if !block.is_empty() { text.push_str(block); if !block.ends_with('\n') { text.push('\n'); } }
        }
        let left = room.saturating_sub(text.len() + HEADING.len());
        // The synthesis block takes at most half of what remains, so the excerpts always keep a share of the room.
        let synthesis = synthesis::block(db, chat, scope, level, prior.through, state.as_ref(), synth, (left / 2).min(3_072));
        text.push_str(&synthesis);
        let left = room.saturating_sub(text.len() + HEADING.len());
        // A tiny room spent on state and evidence still compacts; only the excerpts are left out.
        if left >= 16 {
            text.push_str(HEADING);
            text.push_str(&summary[..summary.floor_char_boundary(summary.len().min(left))]);
        } else if text.trim().is_empty() {
            return None;
        }
        let mut projected = Vec::with_capacity(1 + keep);
        projected.push(("memory".into(), text));
        projected.extend_from_slice(recent);
        Some(projected)
    }
}

/// The work state of the rows before the current turn, extended from the stored one (or rebuilt from the first
/// row when none is valid). A failed store only costs the next call a longer read; it never blocks the projection.
fn derive_work_state(db: &Memory, chat: &str, scope: u64, current_turn: i64) -> Option<WorkState> {
    let target = db.recall_rows(chat, current_turn, 1).first()?.id;
    let mut state = db.work_state_load(chat, scope, SCHEMA_VERSION)
        .and_then(|(_, json)| WorkState::from_json(&json))
        .filter(|s| s.through_turn <= target).unwrap_or_else(WorkState::new);
    let mut advanced = false;
    let mut revision = None;
    for _ in 0..MAX_BATCHES {
        if state.through_turn >= target { break; }
        let (rows, found) = db.memory_rows(chat, scope, state.through_turn, target, BATCH_ROWS)?;
        let Some(last) = rows.last().map(|r| r.id) else { break };
        let batch: Vec<Row> = rows.iter().map(|r| Row { id: r.id, role: &r.role, text: &r.text }).collect();
        state.update(&batch);
        advanced = true;
        // A full batch ends before `target`: the revision must describe the row it actually reached.
        revision = if last == target { Some(found) } else { db.memory_rows(chat, scope, last, last, 1).map(|(_, r)| r) };
    }
    if advanced {
        if let Some(revision) = revision {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            db.work_state_store(chat, scope, SCHEMA_VERSION, &state.to_json(), &revision, now);
        }
    }
    Some(state)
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
