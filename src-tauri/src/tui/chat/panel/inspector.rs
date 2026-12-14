use super::Panel;
use crate::tui::chat::Entry;

/// A bounded read-only summary for the Orbit memory inspector.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::tui) struct InspectorMemory {
    pub(in crate::tui) messages: usize,
    pub(in crate::tui) context_cuts: usize,
    pub(in crate::tui) compactions: usize,
    pub(in crate::tui) facts: Vec<String>,
    pub(in crate::tui) models: Vec<String>,
    pub(in crate::tui) pending: Vec<String>,
}

impl Panel {
    /// Only associate a single card from this chat with an exact host ID.
    pub(in crate::tui) fn mission_for_host(&self, hosted: &str) -> Option<&crate::aether::mission_card::MissionCard> {
        if hosted.is_empty() { return None; }
        let mut cards = self.log.entries.iter().filter_map(|entry| match entry {
            Entry::MissionCard(card) if card.hosted == hosted => Some(card),
            _ => None,
        });
        let first = cards.next()?;
        cards.next().is_none().then_some(first)
    }

    pub(in crate::tui) fn question_host_at(&self, row: usize) -> Option<String> {
        let n = self.rendered_rows().len();
        let cached = self.rendered.borrow();
        let (_, index) = cached.as_ref()?.2.mission_links.iter().find(|(up, _)| *up + row + 1 == n)?;
        match self.log.entries.get(*index)? {
            Entry::MissionCard(card) if card.waiting => Some(card.hosted.clone()),
            _ => None,
        }
    }

    /// The conversation facts already held by this panel; never reads persistence or the filesystem.
    pub(in crate::tui) fn inspector_memory(&self) -> InspectorMemory {
        let mut summary = InspectorMemory {
            messages: self
                .log
                .entries
                .iter()
                .filter(|entry| {
                    matches!(entry, Entry::User(_) | Entry::Aether { is_final: true, .. })
                })
                .count(),
            models: self.model_sequence().to_vec(),
            compactions: self.origins.compactions,
            pending: self.pending_tasks(),
            ..InspectorMemory::default()
        };
        for divider in self.log.entries.iter().filter_map(|entry| match entry {
            Entry::Context(divider) => Some(divider),
            _ => None,
        }) {
            summary.context_cuts += usize::from(divider.cut);
            summary.facts.extend(divider.facts.iter().cloned());
        }
        summary
    }
}
