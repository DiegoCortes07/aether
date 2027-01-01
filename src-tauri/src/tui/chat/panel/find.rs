//! The chat search of `Ctrl+F` (aether-tui-terminal-manager S14, `keys` rule 22), on the panel's side: the query the
//! key machine holds is handed over after every key (`set_find`); the matches are found in the rows the log draws
//! (`search::hits` over `rendered_rows`, cached for those rows and that query), the view scrolls to the one it is on
//! and the draw lights them (`find_view`). A new query starts at the newest match; Enter and Up go to the older ones,
//! Shift+Enter and Down to the newer ones, wrapping at both ends. Closing it leaves the view where it is.
use super::Panel;
use crate::tui::keys::Dir;
use crate::tui::search::{self, Hit};
use ratatui::text::Line;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

/// The rows the matches were found in, and those matches.
type Found = (Weak<Vec<Line<'static>>>, Rc<Vec<Hit>>);

/// The open search: its query, the match the view is on (counted from the oldest) and the matches of the rows they were
/// found in. The rows are held weakly: their memory stays reserved while the cache names them, so new rows (a new
/// layout, new content) can never be mistaken for them, and their text is not kept alive.
#[derive(Debug, Default)]
pub(super) struct Find {
    query: String,
    current: usize,
    cache: RefCell<Option<Found>>,
}

impl Panel {
    /// The query of the open chat search (`None`: closed), as the key machine holds it. A new query goes to its newest
    /// match; the same one changes nothing. True when what is drawn changed.
    pub(in crate::tui) fn set_find(&mut self, query: Option<&str>) -> bool {
        // Search the original projection, without changing any manually opened section.
        let searching = query.is_some_and(|text| !text.is_empty());
        if self.log.details.searching != searching {
            self.log.details.searching = searching;
            self.rendered.take();
            self.scroll.set(self.scroll.get().min(self.max_scroll()));
        }
        match (query, self.find.as_ref()) {
            (None, None) => false,
            (None, Some(_)) => {
                self.find = None;
                true
            }
            (Some(query), Some(find)) if find.query == query => false,
            (Some(query), _) => {
                self.find = Some(Find { query: query.to_owned(), ..Find::default() });
                let hits = self.find_hits();
                if let Some(last) = hits.len().checked_sub(1) {
                    if let Some(find) = self.find.as_mut() {
                        find.current = last;
                    }
                    self.reveal_row(hits[last].row);
                }
                true
            }
        }
    }

    /// Enter or Up (`Up`: older) and Shift+Enter or Down (`Down`: newer) in the open search: the next match that way,
    /// wrapping, and the view on it. False when there is no search or no match.
    pub(in crate::tui) fn find_step(&mut self, dir: Dir) -> bool {
        let hits = self.find_hits();
        let Some(find) = self.find.as_mut().filter(|_| !hits.is_empty()) else { return false };
        let at = find.current.min(hits.len() - 1);
        find.current = match dir {
            Dir::Up => at.checked_sub(1).unwrap_or(hits.len() - 1),
            Dir::Down => (at + 1) % hits.len(),
        };
        let row = hits[find.current].row;
        self.reveal_row(row);
        true
    }

    /// «N de M» of the open search: the match the view is on (from 1, the oldest) and how many there are; `(0, 0)` with
    /// none. `None` while no search is open.
    pub(in crate::tui) fn find_status(&self) -> Option<(usize, usize)> {
        let find = self.find.as_ref()?;
        let hits = self.find_hits();
        Some(match hits.len() {
            0 => (0, 0),
            total => (find.current.min(total - 1) + 1, total),
        })
    }

    /// What the draw lights: every match and the index of the current one. `None` while no search is open.
    pub(in crate::tui) fn find_view(&self) -> Option<(Rc<Vec<Hit>>, usize)> {
        let find = self.find.as_ref()?;
        Some((self.find_hits(), find.current))
    }

    /// The matches of the open query in the rows drawn now (none without a search), found again only when those rows or
    /// the query changed.
    fn find_hits(&self) -> Rc<Vec<Hit>> {
        let Some(find) = self.find.as_ref() else { return Rc::default() };
        let rows = self.rendered_rows();
        let mut cache = find.cache.borrow_mut();
        match cache.as_ref() {
            Some((found_in, hits)) if Weak::ptr_eq(found_in, &Rc::downgrade(&rows)) => Rc::clone(hits),
            _ => {
                let hits = Rc::new(search::hits(&rows, &find.query));
                *cache = Some((Rc::downgrade(&rows), Rc::clone(&hits)));
                hits
            }
        }
    }

    /// Scrolls the least that brings drawn row `row` into the view: to its top edge when it is above, to its bottom edge
    /// when it is below; a row already in view moves nothing. What the list of orders covers is not in view.
    fn reveal_row(&mut self, row: usize) {
        let total = self.rendered_rows().len();
        let talk = self.clear_rows();
        let scroll = self.scroll.get();
        let bottom = total.saturating_sub(scroll);
        let top = bottom.saturating_sub(talk);
        let wanted = if row < top {
            total.saturating_sub(row + talk)
        } else if row >= bottom {
            total.saturating_sub(row + 1)
        } else {
            return;
        };
        self.scroll_by(wanted as isize - scroll as isize);
    }
}
