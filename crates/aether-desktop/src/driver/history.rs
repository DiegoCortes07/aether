//! What the model has been told so far, kept short without breaking the provider's cache at every step: nothing already sent
//! changes, except now and then and a lot at once.
use super::{Role, Turn};
use std::sync::Arc;

/// Past this many images, all but the newest are dropped together.
const IMAGES: usize = 6;
const KEPT_IMAGES: usize = 2;
/// Past this many turns, all but the newest become a list of what was done.
const TURNS: usize = 60;
const KEPT_TURNS: usize = 20;
/// The list remembers this many acts, and every word of the user's.
const DEEDS: usize = 100;

/// How the user's words begin, here and nowhere else: only these lines and the goal give orders.
pub(super) const USER: &str = "user: ";

struct Note {
    /// What is left of the turn when it is condensed.
    digest: Vec<String>,
    /// Its image shows the whole monitor: the one the model's points refer to.
    whole: bool,
}

#[derive(Default)]
pub(super) struct History {
    turns: Vec<Turn>,
    notes: Vec<Note>,
    /// The model still has the last whole image it was sent.
    frame: bool,
}

impl History {
    pub fn turns(&self) -> &[Turn] { &self.turns }
    pub fn has_frame(&self) -> bool { self.frame }

    pub fn user(&mut self, text: String, image: Option<Arc<Vec<u8>>>, whole: bool, digest: Vec<String>) {
        let whole = whole && image.is_some();
        self.frame |= whole;
        self.turns.push(Turn { role: Role::User, text, image });
        self.notes.push(Note { digest, whole });
        self.drop_images();
    }

    pub fn model(&mut self, text: String) {
        if text.trim().is_empty() { return; } // providers refuse an empty turn
        self.turns.push(Turn { role: Role::Model, text, image: None });
        self.notes.push(Note { digest: Vec::new(), whole: false });
    }

    fn drop_images(&mut self) {
        let held: Vec<usize> = (0..self.turns.len()).filter(|&i| self.turns[i].image.is_some()).collect();
        if held.len() <= IMAGES { return; }
        // Two zooms may be newer than the image the points refer to.
        let frame = self.notes.iter().rposition(|n| n.whole);
        for &i in &held[..held.len() - KEPT_IMAGES] {
            if Some(i) == frame { continue; }
            self.turns[i].image = None;
            self.turns[i].text.push_str("\n[older frame]");
        }
    }

    /// Before a new turn. The first one, with the goal, always stays as it was.
    pub fn condense(&mut self) {
        if self.turns.len() <= TURNS { return; }
        let end = self.turns.len() - KEPT_TURNS;
        if self.notes.iter().rposition(|n| n.whole).is_some_and(|i| (1..end).contains(&i)) { self.frame = false; }
        self.turns.drain(1..end);
        let mut lines: Vec<String> = self.notes.drain(1..end).flat_map(|n| n.digest).collect();
        let mut extra = lines.iter().filter(|l| !l.starts_with(USER)).count().saturating_sub(DEEDS);
        lines.retain(|l| l.starts_with(USER) || extra == 0 || { extra -= 1; false });
        self.turns.insert(1, Turn { role: Role::User, text: format!("earlier in this task:\n{}", lines.join("\n")), image: None });
        self.notes.insert(1, Note { digest: lines, whole: false });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> Option<Arc<Vec<u8>>> { Some(Arc::new(vec![1])) }
    fn images(h: &History) -> Vec<usize> { (0..h.turns.len()).filter(|&i| h.turns[i].image.is_some()).collect() }

    #[test]
    fn old_images_go_in_batches_so_that_the_prefix_stays_the_same_in_between() {
        let mut h = History::default();
        let (mut rewrites, mut most) = (0, 0);
        for i in 0..20 {
            let before: Vec<Turn> = h.turns.clone();
            h.user(format!("step {i}"), picture(), true, vec![]);
            h.model("click 1 1".into());
            if h.turns[..before.len()] != before[..] { rewrites += 1; }
            most = most.max(images(&h).len());
        }
        assert_eq!((rewrites, most), (3, 6), "20 images cost three rewrites, not fourteen");
        assert_eq!(h.turns[0].text, "step 0\n[older frame]");
        assert!(h.turns.iter().all(|t| t.text.matches("[older frame]").count() <= 1));
    }

    #[test]
    fn the_image_the_points_refer_to_outlives_newer_zooms() {
        let mut h = History::default();
        h.user("goal".into(), picture(), true, vec![]);
        for _ in 0..6 { h.user("zoom".into(), picture(), false, vec![]); }
        assert_eq!(images(&h), [0, 5, 6]);
        assert!(h.has_frame());
    }

    #[test]
    fn a_long_task_keeps_its_goal_the_users_words_and_a_list_of_what_was_done() {
        let mut h = History::default();
        h.user("goal: paga la luz".into(), picture(), true, vec![]);
        for i in 0..200 {
            h.condense();
            let mut digest = vec![format!("did: click {i} {i}")];
            if i == 3 { digest.push("user: con la tarjeta azul".into()); }
            h.user(format!("turn {i}"), if i == 5 { picture() } else { None }, true, digest);
            h.model("wait 100".into());
            assert!(h.turns.len() <= TURNS + 2);
        }
        assert_eq!(h.turns[0].text, "goal: paga la luz");
        let list = &h.turns[1].text;
        assert!(list.starts_with("earlier in this task:\n") && list.contains("\nuser: con la tarjeta azul\n"));
        assert_eq!(list.matches("did: ").count(), DEEDS);
        assert!(!list.contains("did: click 0 0\n"), "the oldest acts are the ones forgotten");
        assert!(!h.has_frame(), "the last image went with its turn: a new one is needed");
        h.user("now".into(), picture(), true, vec![]);
        assert!(h.has_frame());
    }

    #[test]
    fn a_reply_without_words_leaves_no_turn() {
        let mut h = History::default();
        h.model(" \n".into());
        assert!(h.turns().is_empty());
    }
}
