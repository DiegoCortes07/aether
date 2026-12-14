//! Choosing one message of the conversation, to act on it: a click on it or Alt+M, with what can be done with it on the
//! row over the composer (`answer_actions`). Only what was said can be chosen, the user's messages and AETHER's finished
//! answers: never a card, a draft or a tool.
use super::*;
use crate::tui::answer_actions::Choice;

/// The message chosen, and what it holds that an action needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) struct Picked {
    pub(in crate::tui) text: String,
    user: bool,
    code: bool,
    details: bool,
}

impl Picked {
    /// What can be done with it, in the order it is offered. Nothing that would find nothing to do.
    pub(in crate::tui) fn offers(&self) -> Vec<Choice> {
        if self.user { return vec![Choice::Copy, Choice::Edit]; }
        let mut offers = vec![Choice::Copy, Choice::Quote, Choice::Regenerate];
        if self.code { offers.push(Choice::Code); }
        if self.details { offers.push(Choice::Details); }
        offers
    }
}

impl Panel {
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
        let index = self.log.details.picked?;
        match self.log.entries.get(index)? {
            Entry::User(sent) => Some(Picked { text: sent.text.clone(), user: true, code: false, details: false }),
            Entry::Aether { text, is_final: true } => Some(Picked {
                text: text.clone(),
                user: false,
                code: crate::tui::commands::conversation::last_code_block(text).is_some(),
                details: self.picked_line().is_some(),
            }),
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
        let index = self.log.details.picked?;
        self.rendered_rows();
        let cache = self.rendered.borrow();
        cache.as_ref()?.2.activity.iter().find(|shown| shown.last == index || shown.last + 1 == index).copied()
    }

    /// A click on the row `row` of the conversation: chooses the message there, or lets go of it when it was the one
    /// chosen or there is none. True when that changed something.
    pub(in crate::tui) fn pick(&mut self, row: usize) -> bool {
        let count = self.rendered_rows().len();
        let hit = self.messages().into_iter().find(|block| count.checked_sub(block.up + 1).is_some_and(|first| (first..first + block.rows).contains(&row)));
        let next = hit.map(|block| block.index).filter(|index| self.log.details.picked != Some(*index));
        std::mem::replace(&mut self.log.details.picked, next) != next
    }

    /// Alt+M: the newest message in view, then the one before it each time, brought into view. At the oldest it stays.
    pub(in crate::tui) fn pick_previous(&mut self) -> bool {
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
