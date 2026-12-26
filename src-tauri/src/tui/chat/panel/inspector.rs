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

    /// How far each mission in the conversation has come, by the terminal it runs in: only where exactly one mission
    /// is linked to that terminal, as `mission_for_host`.
    pub(in crate::tui) fn mission_stages(&self) -> Vec<(String, crate::tui::roster::Stage)> {
        use crate::aether::mission_card::Phase;
        self.log.entries.iter().filter_map(|entry| match entry {
            Entry::MissionCard(card) => self.mission_for_host(&card.hosted),
            _ => None,
        }).map(|card| (card.hosted.clone(), crate::tui::roster::Stage { reached: card.phase as u8 + 1, all: Phase::Ready as u8 + 1 })).collect()
    }

    /// The steps of the plan in course that are done, of all of them: what the pinned rows of the chat list. `None`
    /// while nothing runs or there is no plan.
    pub(in crate::tui) fn plan_steps(&self) -> Option<(usize, usize)> {
        use crate::aether::agent_integration::Stage;
        if let Some(steps) = self.integration_progress.as_ref().filter(|steps| !steps.is_empty()) {
            return Some((steps.iter().filter(|step| matches!(step.stage, Stage::Done | Stage::Partial | Stage::Failed | Stage::Skipped)).count(), steps.len()));
        }
        if !(self.busy() || self.asking()) { return None; }
        self.log.progress_plan().filter(|plan| plan.shown()).map(|plan| plan.gone())
    }

    /// The terminal of the mission whose question is said at the row `row` and the cell `x` of the conversation.
    pub(in crate::tui) fn question_host_at(&self, row: usize, x: usize) -> Option<String> {
        let n = self.rendered_rows().len();
        let cached = self.rendered.borrow();
        let link = cached.as_ref()?.2.mission_links.iter().find(|link| link.up + row + 1 == n && link.cells.contains(&x))?;
        match self.log.entries.get(link.index)? {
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
