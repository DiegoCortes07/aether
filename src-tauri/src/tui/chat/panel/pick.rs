//! Choosing one message of the conversation, to act on it: a click on it or Alt+M, with what can be done with it on the
//! row over the composer (`answer_actions`). Only what was said can be chosen, the user's messages and AETHER's finished
//! answers: never a card, a draft or a tool.
use super::*;
use crate::tui::answer_actions::Choice;

/// The message chosen, and what it holds that an action needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) struct Picked {
    pub(in crate::tui) text: String,
    web_question: Option<String>,
    web_latest_answer: bool,
    user: bool,
    code: bool,
    details: bool,
    sections: bool,
}

impl Picked {
    /// What can be done with it, in the order it is offered. Nothing that would find nothing to do.
    pub(in crate::tui) fn offers(&self) -> Vec<Choice> {
        if self.user { return vec![Choice::Copy, Choice::Edit]; }
        let mut offers = Vec::new();
        if self.web_question.is_some() {
            offers.push(Choice::WebSearch);
            if self.web_latest_answer { offers.extend([Choice::WebRetry, Choice::WebSwitch]); }
        }
        offers.extend([Choice::Copy, Choice::Quote, Choice::Regenerate]);
        if self.code { offers.push(Choice::Code); }
        if self.sections { offers.push(Choice::Expand); }
        if self.details { offers.push(Choice::Details); }
        offers
    }
}

impl Panel {
    fn web_question_at(&self, index: usize) -> Option<String> {
        if !matches!(self.log.entries.get(index), Some(Entry::Aether { is_final: true, .. })) { return None; }
        let question = self.log.entries.range(..index).rev().find_map(|entry| match entry {
            Entry::User(sent) => Some(sent.text.as_str()),
            _ => None,
        })?;
        let question = question.strip_prefix(super::VOICE_MARK).unwrap_or(question);
        if question.trim().is_empty() || question.contains("[Imagen #") { return None; }
        Some(question.to_owned())
    }

    /// A picked answer may act only on the exact user text immediately preceding it. Older answers
    /// can prefill a fresh explicit query; they never borrow the conversation's latest question.
    pub(in crate::tui) fn picked_web_question(&self) -> Option<(String, bool)> {
        let index = self.log.details.picked?;
        let latest = self.log.entries.iter().rposition(|entry| matches!(entry, Entry::Aether { is_final: true, .. }))?;
        Some((self.web_question_at(index)?, index == latest))
    }

    /// The messages of the conversation that can be chosen, the newest first.
    fn messages(&self) -> Vec<super::super::Block> {
        self.rendered_rows();
        let mut all: Vec<_> = self.rendered.borrow().as_ref().map(|(_, _, noted)| noted.answers.iter().chain(&noted.asked).copied().collect()).unwrap_or_default();
        all.sort_by_key(|block| block.up);
        all
    }

    fn picked_block(&self) -> Option<super::super::Block> {
        let index = self.log.details.picked?;
        self.messages().into_iter().find(|block| block.index == index)
    }

    pub(in crate::tui) fn picked(&self) -> Option<Picked> {
        self.message_at(self.log.details.picked?)
    }

    pub(in crate::tui) fn action_target(&self) -> Option<Picked> {
        self.message_at(self.log.details.picked.or_else(|| self.hovered_block().map(|block| block.index))?)
    }

    fn message_at(&self, index: usize) -> Option<Picked> {
        match self.log.entries.get(index)? {
            Entry::User(sent) => Some(Picked { text: sent.text.clone(), web_question: None, web_latest_answer: false, user: true, code: false, details: false, sections: false }),
            Entry::Aether { text, is_final: true } => {
                let web_question = self.web_question_at(index);
                let latest = self.log.entries.iter().rposition(|entry| matches!(entry, Entry::Aether { is_final: true, .. })) == Some(index);
                Some(Picked {
                    text: text.clone(), web_question, web_latest_answer: latest,
                    user: false,
                    code: crate::tui::commands::conversation::last_code_block(text).is_some(),
                    details: self.activity_at(index).is_some(),
                    sections: !self.section_ids(index).is_empty(),
                })
            }
            _ => None,
        }
    }

    /// The rows of the message chosen, from the top of the conversation, and whether it is the user's.
    pub(in crate::tui::chat) fn picked_rows(&self) -> Option<(std::ops::Range<usize>, bool)> {
        let block = self.picked_block()?;
        let first = self.rendered_rows().len().checked_sub(block.up + 1)?;
        Some((first..first + block.rows, matches!(self.log.entries.get(block.index), Some(Entry::User(_)))))
    }

    /// The line of the turn of the answer chosen (`Run`): what its details are.
    fn picked_line(&self) -> Option<super::super::Shown> {
        self.activity_at(self.log.details.picked?)
    }

    fn activity_at(&self, index: usize) -> Option<super::super::Shown> {
        self.rendered_rows();
        let cache = self.rendered.borrow();
        cache.as_ref()?.2.activity.iter().find(|shown| shown.last == index || shown.last + 1 == index).copied()
    }

    fn section_ids(&self, index: usize) -> Vec<(usize, usize)> {
        self.rendered_rows();
        let cache = self.rendered.borrow();
        let Some((_, _, noted)) = cache.as_ref() else { return Vec::new() };
        let Some(block) = noted.answers.iter().find(|b| b.index == index) else { return Vec::new() };
        noted.titles.iter().filter(|t| t.up <= block.up && block.up - t.up < block.rows)
            .map(|t| t.id).collect()
    }

    pub(in crate::tui) fn expand_picked(&mut self) {
        let Some(block) = self.picked_block() else { return };
        let ids = self.section_ids(block.index);
        let Some(&(reply, _)) = ids.first() else { return };
        self.keep_row(block.up, 1, true, |panel| {
            let open = &mut panel.log.details.replies[reply];
            let expand = ids.iter().any(|(_, source)| !(open.keep_reading ^ open.toggles.contains(source)));
            for (_, source) in ids {
                if expand == open.keep_reading { open.toggles.remove(&source); }
                else { open.toggles.insert(source); }
            }
        });
    }

    fn answer_at_offset(&self, offset: usize) -> Option<super::super::Block> {
        if offset >= self.view.get().1 { return None; }
        let up = self.scroll.get() + offset;
        self.rendered_rows();
        let cache = self.rendered.borrow();
        cache.as_ref()?.2.answers.iter().find(|b| b.up >= up && b.up - up < b.rows).copied()
    }

    /// A redraw, resize or keyboard scroll can move another answer under a stationary pointer.
    /// Neither the old nor the new one is a click target until the pointer moves again.
    fn hovered_block(&self) -> Option<super::super::Block> {
        let (index, offset) = self.log.details.hovered?;
        self.answer_at_offset(offset).filter(|block| block.index == index)
    }

    pub(in crate::tui) fn hover_answer(&mut self, row: Option<usize>) -> bool {
        let previous = self.hovered_block().map(|block| block.index);
        let next = row.filter(|_| self.log.details.picked.is_none()).and_then(|row| {
            let up = self.rendered_rows().len().checked_sub(row + 1)?;
            let offset = up.checked_sub(self.scroll.get())?;
            Some((self.answer_at_offset(offset)?.index, offset))
        });
        self.log.details.hovered = next;
        previous != next.map(|(index, _)| index)
    }

    /// Borrow the explicit action path for one pointer click only.
    pub(in crate::tui) fn choose_hovered(&mut self) -> bool {
        let Some(block) = self.hovered_block() else { return false };
        self.log.details.hovered = None;
        self.log.details.picked = Some(block.index);
        true
    }

    /// Put a hovered answer's controls in its blank leading row when that row is visible.
    pub(in crate::tui) fn hover_bar(&self, area: ratatui::layout::Rect) -> Option<ratatui::layout::Rect> {
        let block = self.hovered_block()?;
        let rows = self.rendered_rows();
        let row = rows.len().checked_sub(block.up + 2)?;
        if !rows.get(row)?.to_string().trim().is_empty() { return None; }
        let offset = row.checked_sub(self.transcript_top())?;
        (offset < usize::from(area.height)).then(|| ratatui::layout::Rect::new(area.x + 1, area.y + offset as u16, area.width.saturating_sub(1), 1))
    }

    /// A click on the row `row` of the conversation: chooses the message there, or lets go of it when it was the one
    /// chosen or there is none. True when that changed something.
    pub(in crate::tui) fn pick(&mut self, row: usize) -> bool {
        self.log.details.hovered = None;
        let count = self.rendered_rows().len();
        let hit = self.messages().into_iter().find(|block| count.checked_sub(block.up + 1).is_some_and(|first| (first..first + block.rows).contains(&row)));
        let next = hit.map(|block| block.index).filter(|index| self.log.details.picked != Some(*index));
        std::mem::replace(&mut self.log.details.picked, next) != next
    }

    /// Alt+M: the newest message in view, then the one before it each time, brought into view. At the oldest it stays.
    pub(in crate::tui) fn pick_previous(&mut self) -> bool {
        self.log.details.hovered = None;
        let messages = self.messages();
        let (below, height) = (self.scroll.get(), self.view.get().1.max(1));
        let next = match self.picked_block() {
            Some(now) => messages.iter().find(|block| block.up > now.up),
            // Its last row is over the bottom of the view, and its first one under the top.
            None => messages.iter().find(|block| block.up >= below && (block.up + 1).saturating_sub(block.rows) < below + height).or(messages.first()),
        }.copied();
        let Some(next) = next else { return self.log.details.picked.is_some() };
        self.log.details.picked = Some(next.index);
        // Its first row in view, with one row over it.
        let top = below + height - 1;
        if !(below..=top).contains(&next.up) { self.scroll_by(next.up as isize + 1 - top as isize); }
        true
    }

    pub(in crate::tui) fn unpick(&mut self) -> bool { self.log.details.picked.take().is_some() }

    /// Opens or closes the line of the turn of the answer chosen, kept where it is read.
    pub(in crate::tui) fn toggle_picked(&mut self) {
        let Some(line) = self.picked_line() else { return };
        self.keep_row(line.up, 1, true, |panel| { panel.log.toggle_activity(&line); });
    }
}
