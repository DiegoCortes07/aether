use super::super::details::Title;
use super::Panel;

impl Panel {
    /// An underline belongs to the frame, never to the rows owned by a selection.
    pub(in crate::tui::chat) fn focused_detail(&self) -> Option<usize> {
        let id = self.log.details.focus?;
        self.rendered.borrow().as_ref()?.2.titles.iter().find(|t| t.id == id).map(|t| t.up)
    }

    /// Alt+S walks titles in reading order; Alt+O also works without first selecting one.
    pub(in crate::tui) fn detail_key(&mut self, advance: bool) {
        if self.find.is_some() { return; }
        self.rendered_rows();
        let below = self.scroll.get();
        let above = below + self.view.get().1;
        let title = {
            let cache = self.rendered.borrow();
            let Some((_, _, noted)) = cache.as_ref() else { return };
            let titles = &noted.titles;
            let visible = |t: &Title| (below..above).contains(&t.up);
            let focused = titles.iter().position(|t| Some(t.id) == self.log.details.focus && visible(t));
            match focused {
                Some(i) if advance => titles.get(i.wrapping_sub(1)).or_else(|| titles.last()),
                Some(i) => titles.get(i),
                None => titles.iter().rev().find(|t| visible(t)).or_else(|| titles.iter().rev().find(|t| t.up < above)).or_else(|| titles.first()),
            }.copied()
        };
        if let Some(title) = title { self.select_detail(title, !advance); }
    }

    /// The same logical row used by selection, even after wrapping or scrolling: a title of an answer, or the line of a
    /// turn, which opens what Ctrl+O opens.
    pub(in crate::tui) fn click_detail(&mut self, row: usize) -> bool {
        if self.find.is_some() { return false; }
        let Some(up) = self.rendered_rows().len().checked_sub(row + 1) else { return false };
        let (title, line) = self.rendered.borrow().as_ref().map(|(_, _, noted)| (
            noted.titles.iter().find(|t| up <= t.up && t.up - up < t.height).copied(),
            noted.activity.iter().find(|shown| shown.up == up).copied(),
        )).unwrap_or_default();
        match (title, line) {
            (Some(title), _) => self.select_detail(title, true),
            (None, Some(line)) => self.keep_row(line.up, 1, true, |panel| { panel.log.toggle_activity(&line); }),
            (None, None) => return false,
        }
        true
    }

    fn select_detail(&mut self, title: Title, toggle: bool) {
        self.log.details.focus = Some(title.id);
        // The sources of an answer open and close with the rest of the line of their turn.
        let line = self.rendered.borrow().as_ref().and_then(|(_, _, noted)| noted.activity.iter().find(|shown| shown.sources == Some(title.id)).copied());
        self.keep_row(title.up, title.height, toggle, |panel| match line {
            Some(line) => { panel.log.toggle_activity(&line); }
            None => {
                let (reply, source) = title.id;
                let toggles = &mut panel.log.details.replies[reply].toggles;
                if !toggles.remove(&source) { toggles.insert(source); }
            }
        });
    }

    /// Runs `change` (when `toggle`), which opens or closes what the row `up` rows above the newest one heads, and keeps
    /// that row where it was read; `height` is how many rows it is.
    pub(super) fn keep_row(&mut self, up: usize, height: usize, toggle: bool, change: impl FnOnce(&mut Self)) {
        let (total, view, clear) = (self.rendered_rows().len(), self.view.get().1.max(1), self.clear_rows());
        let row = total - 1 - up;
        // The row after the last one in view: with the oldest one below the list of orders, the view starts before any row.
        let end = total.saturating_sub(self.scroll.get()).max(clear);
        if toggle {
            change(self);
            self.rendered.take();
        }
        // Everything above the title is unchanged. Keep it in place, unless it
        // would be off screen or there would be no room for its first detail.
        let end = if row >= end || row + view < end { row + clear }
            else if toggle { end.max((row + height + 1).min(row + clear)) }
            else { end };
        let next = self.rendered_rows().len().saturating_sub(end);
        self.scroll_by(next as isize - self.scroll.get() as isize);
    }
}
