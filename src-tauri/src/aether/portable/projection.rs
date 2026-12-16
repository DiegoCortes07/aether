//! Turn-scoped view over the same rows used to build the CLI transcript.
//! Do not recover roles, tools or identifiers by parsing provider/user text.
use super::State;
use crate::aether::{adaptive_history_window, context::Budget, known_sessions::Guests, HISTORY_USER_CHARS_LARGE, PERSISTENT_REPLY_EXTRA_BYTES};
use crate::assistant::clean_keeping_flagged;
use crate::aether::context::Cuts;
use crate::aether::images::ImageInput;
use crate::persistence::{AetherTurn, chat_events::{HistoricalTool, SavedExchange}};
use std::hash::{DefaultHasher, Hash, Hasher};

pub(crate) struct HistoryTurn {
    pub user_id: i64,
    pub user: String,
    pub images: Vec<ImageInput>,
    pub steps: Vec<HistoricalTool>,
    pub assistant: String,
}

#[derive(Default)]
pub(super) struct Index {
    rows: Vec<(i64, u64)>,
    pub saved: Vec<SavedExchange>,
    pub inline: String,
    pub media: Vec<(i64, usize)>,
}

fn fingerprint(role: &str, text: &str) -> u64 {
    let mut hash = DefaultHasher::new();
    (role, text).hash(&mut hash);
    hash.finish()
}

pub(in crate::aether) struct Projection {
    pub context: Vec<(String, String)>,
    pub turns: Vec<HistoryTurn>,
    pub current_images: usize,
    total_messages: usize,
    // Newest clipped pair, counted from the end. Fitting may evict it.
    shortened: Option<usize>,
}

impl Projection {
    /// Allow for repeated JSON escaping, call IDs, role and result blocks.
    /// Never truncate an argument or preserve only half a tool exchange.
    pub fn fit(&mut self, mut bytes: usize) {
        let mut keep = 0;
        for turn in self.turns.iter().rev() {
            let text = serde_json::to_vec(&(&turn.user, &turn.assistant)).unwrap_or_default();
            let pairs = turn.steps.iter().map(|step| {
                320 + 2 * serde_json::to_vec(step).map_or(0, |b| b.len())
            }).sum::<usize>();
            let Some(left) = bytes.checked_sub(128 + text.len() + pairs) else { break; };
            bytes = left;
            keep += 1;
        }
        self.turns.drain(..self.turns.len() - keep);
    }

    pub fn fit_with_notice(&mut self, room: usize) -> String {
        let note = |projection: &Self| Cuts {
            older: projection.total_messages > projection.turns.len() * 2,
            tails: projection.shortened.is_some_and(|index| index < projection.turns.len()),
            ..Cuts::default()
        }.note();
        self.fit(room);
        if note(self).is_empty() { return String::new(); }
        // A notice can displace another pair, even the last shortened pair.
        let reserve = Cuts { older: true, tails: true, ..Cuts::default() }.note().len();
        self.fit(room.saturating_sub(reserve));
        note(self)
    }
}

impl State {
    /// Track IDs before the prompt builder consumes the text. Old conversations
    /// with no provenance still have valid roles. A private turn has no index.
    pub fn index(&self, recent: &[AetherTurn], media: Vec<(i64, usize)>) {
        let mut journal = self.0.lock().unwrap();
        if !journal.pending.as_ref().is_some_and(|f| f.chat.is_some() && !f.volatile) { return; }
        let mut visible: Vec<_> = recent.iter().filter(|r| matches!(r.role.as_str(), "user" | "aether")).collect();
        visible.sort_by_key(|r| r.ts);
        journal.index.rows = visible.iter().map(|r| (r.id, fingerprint(&r.role, &r.text))).collect();
        journal.index.media = media;
    }

    /// Exclude explicit recall, private rows, partial exchanges and any
    /// projection we cannot link back to the original admitted suffix.
    pub fn api_history(&self, history: &[(String, String)], budget: Budget, user_limit: usize, guests: &Guests, images: &[ImageInput]) -> Option<Projection> {
        if !budget.persistent_chat || history.first().is_some_and(|(role, _)| role == "recall") { return None; }
        let journal = self.0.lock().unwrap();
        let index = &journal.index;
        let current_images = images.len().saturating_sub(index.media.len());
        let (window, reply_chars) = adaptive_history_window(budget.history_scale);
        let (memory, suffix) = crate::aether::prompt_history_window(history, window);
        let n = suffix.len() / 2 * 2;
        if n == 0 || n > index.rows.len() { return None; }
        let rows = &index.rows[index.rows.len() - n..];
        let recent = &suffix[suffix.len() - n..];
        if rows.iter().zip(recent).any(|((_, hash), (role, text))| *hash != fingerprint(role, text)) { return None; }
        let mut turns = Vec::with_capacity(n / 2);
        let mut shortened = None;
        let mut extra = PERSISTENT_REPLY_EXTRA_BYTES;
        for (messages, ids) in recent.rchunks_exact(2).zip(rows.rchunks_exact(2)) {
            let [(role, question), (answer_role, answer)] = messages else { return None };
            if role != "user" || answer_role != "aether" { return None; }
            let user_id = ids[0].0;
            let steps = index.saved.iter()
                .find(|item| item.user_turn == user_id && item.answer_turn == ids[1].0)
                .map(|item| item.event.steps.clone()).unwrap_or_default();
            let (user, user_cut) = clean_keeping_flagged(question, user_limit.min(HISTORY_USER_CHARS_LARGE), &|v| guests.keeps(v));
            let (mut assistant, mut reply_cut) = clean_keeping_flagged(answer, reply_chars, &|_| false);
            if answer.len() > assistant.len() && answer.len() - assistant.len() <= extra {
                extra -= answer.len() - assistant.len();
                (assistant, reply_cut) = clean_keeping_flagged(answer, answer.len(), &|_| false);
            }
            if user_cut || reply_cut { shortened.get_or_insert(turns.len()); }
            if user.trim().is_empty() || assistant.trim().is_empty() { return None; }
            let images = index.media.iter().zip(&images[current_images..])
                .filter(|((id, _), _)| *id == user_id).map(|(_, image)| image.clone()).collect();
            turns.push(HistoryTurn { user_id, user, images, steps, assistant });
        }
        turns.reverse();
        // Remove only the suffix generated by this turn, not material that
        // merely resembles it. Keep facts, pins and model transition metadata.
        let memory = memory.strip_suffix(&index.inline).unwrap_or(memory);
        let context = if memory.is_empty() { Vec::new() } else { vec![("memory".into(), memory.to_owned())] };
        let total_messages = history.iter().filter(|(role, _)| role != "memory").count();
        Some(Projection { context, turns, current_images, total_messages, shortened })
    }
}
