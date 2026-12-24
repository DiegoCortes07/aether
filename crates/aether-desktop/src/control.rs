//! What the user wants right now, as every loop that moves the hands must see it: their words, their hand on the mouse, a
//! pause, a stop, an approval. One per session. Whoever acts looks here before each act; whoever listens (the hotkeys, the
//! chat, the voice) only writes here.
use crate::Signal;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// An approval this soon after the question appeared answers something else the user was typing.
const TOO_SOON: Duration = Duration::from_millis(350);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The task ends; the session stays open.
    Halted,
    /// The session ends.
    Killed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision { Approved, Denied, TimedOut, Stopped(Stop) }

#[derive(Default)]
struct Inner {
    stop: Option<Stop>,
    human: bool,
    paused: bool,
    words: VecDeque<String>,
    /// When the question was asked, and its answer.
    review: Option<(Instant, Option<bool>)>,
}

#[derive(Default)]
pub struct Control {
    inner: Mutex<Inner>,
    wake: Condvar,
    /// Raised by anything that makes the reply in flight out of date. The driver lowers it when it has read the reason.
    cut: AtomicBool,
}

impl Control {
    fn lock(&self) -> MutexGuard<'_, Inner> { self.inner.lock().unwrap_or_else(|e| e.into_inner()) }

    fn change(&self, cut: bool, change: impl FnOnce(&mut Inner)) {
        let mut inner = self.lock();
        change(&mut inner);
        if cut { self.cut.store(true, Ordering::SeqCst); }
        drop(inner);
        self.wake.notify_all();
    }

    /// What the hook or a hotkey saw. `Talk` is not for the hands: the caller handles it.
    pub fn signal(&self, signal: Signal) {
        match signal {
            Signal::Human => self.change(true, |i| i.human = true),
            Signal::Released => self.change(false, |i| i.human = false),
            Signal::Halt => self.stop(Stop::Halted),
            Signal::Kill => self.stop(Stop::Killed),
            Signal::Approve => self.decide(true),
            Signal::Deny => self.decide(false),
            Signal::Talk => {}
        }
    }

    /// The user's words for the task in hand: a correction, an answer, more detail.
    pub fn say(&self, text: &str) {
        let text = text.trim();
        if !text.is_empty() { self.change(true, |i| i.words.push_back(text.to_owned())); }
    }
    pub fn take_words(&self) -> Vec<String> { self.lock().words.drain(..).collect() }

    pub fn pause(&self) { self.change(true, |i| i.paused = true); }
    pub fn resume(&self) { self.change(false, |i| i.paused = false); }
    pub fn paused(&self) -> bool { self.lock().paused }

    /// A killed session never comes back to halted.
    pub fn stop(&self, stop: Stop) {
        self.change(true, |i| if i.stop != Some(Stop::Killed) { i.stop = Some(stop) });
    }
    pub fn stopped(&self) -> Option<Stop> { self.lock().stop }

    /// Before a new task: forgets the last one's stop, pause and words, never a kill.
    pub fn begin(&self) {
        self.change(false, |i| {
            if i.stop == Some(Stop::Halted) { i.stop = None; }
            i.paused = false;
            i.words.clear();
            i.review = None;
        });
        self.cut.store(false, Ordering::SeqCst);
    }

    /// Whether the hands must be still now.
    pub fn held(&self) -> bool { let i = self.lock(); i.human || i.paused || i.stop.is_some() }

    pub fn cut(&self) -> &AtomicBool { &self.cut }
    pub fn is_cut(&self) -> bool { self.cut.load(Ordering::SeqCst) }
    /// Call it before reading the reasons, so that one that arrives meanwhile raises it again.
    pub fn lower_cut(&self) { self.cut.store(false, Ordering::SeqCst); }

    /// Waits until the hands may move, the task is stopped or the time runs out. Returns whether they may move.
    pub fn wait_free(&self, limit: Duration) -> bool {
        let inner = self.lock();
        let (inner, _) = self.wake.wait_timeout_while(inner, limit, |i| i.stop.is_none() && (i.human || i.paused)).unwrap_or_else(|e| e.into_inner());
        inner.stop.is_none() && !inner.human && !inner.paused
    }

    /// Waits for the end of the session. Returns whether it came within the limit.
    pub fn wait_killed(&self, limit: Duration) -> bool {
        let inner = self.lock();
        let (inner, _) = self.wake.wait_timeout_while(inner, limit, |i| i.stop != Some(Stop::Killed)).unwrap_or_else(|e| e.into_inner());
        inner.stop == Some(Stop::Killed)
    }

    /// Waits for the user's words, a stop or the end of the time.
    pub fn wait_words(&self, limit: Duration) -> Vec<String> {
        let inner = self.lock();
        let (mut inner, _) = self.wake.wait_timeout_while(inner, limit, |i| i.stop.is_none() && i.words.is_empty()).unwrap_or_else(|e| e.into_inner());
        inner.words.drain(..).collect()
    }

    pub fn reviewing(&self) -> bool { matches!(self.lock().review, Some((_, None))) }

    /// The user's own answer to the review on screen. Ignored when nothing waits, and when it comes too soon to be one.
    pub fn decide(&self, approved: bool) {
        self.change(false, |i| {
            if let Some((asked, answer @ None)) = &mut i.review {
                if !approved || asked.elapsed() >= TOO_SOON { *answer = Some(approved); }
            }
        });
    }

    /// Opens a review and waits for the user. No answer is a no.
    pub fn review(&self, limit: Duration) -> Decision {
        self.change(false, |i| i.review = Some((Instant::now(), None)));
        let inner = self.lock();
        let (mut inner, _) = self.wake.wait_timeout_while(inner, limit, |i| i.stop.is_none() && matches!(i.review, Some((_, None)))).unwrap_or_else(|e| e.into_inner());
        let answer = inner.review.take().and_then(|(_, answer)| answer);
        match (inner.stop, answer) {
            (Some(stop), _) => Decision::Stopped(stop),
            (None, Some(true)) => Decision::Approved,
            (None, Some(false)) => Decision::Denied,
            (None, None) => Decision::TimedOut,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn later(ms: u64, control: &Arc<Control>, act: impl FnOnce(&Control) + Send + 'static) -> std::thread::JoinHandle<()> {
        let control = control.clone();
        std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(ms)); act(&control) })
    }

    #[test]
    fn the_users_hand_holds_the_agent_until_it_lets_go() {
        let c = Arc::new(Control::default());
        assert!(!c.held() && !c.is_cut());
        c.signal(Signal::Human);
        assert!(c.held() && c.is_cut());
        assert!(!c.wait_free(Duration::from_millis(20)));
        let t = later(30, &c, |c| c.signal(Signal::Released));
        assert!(c.wait_free(Duration::from_secs(5)));
        t.join().unwrap();
    }

    #[test]
    fn a_pause_outlasts_the_users_hand_and_ends_only_when_asked() {
        let c = Control::default();
        c.pause();
        c.signal(Signal::Human);
        c.signal(Signal::Released);
        assert!(c.held());
        c.resume();
        assert!(!c.held());
    }

    #[test]
    fn a_new_task_forgets_a_halt_but_never_a_kill() {
        let c = Control::default();
        c.say("viejo");
        c.signal(Signal::Halt);
        assert_eq!(c.stopped(), Some(Stop::Halted));
        c.begin();
        assert_eq!((c.stopped(), c.take_words(), c.is_cut()), (None, vec![], false));
        c.signal(Signal::Kill);
        c.signal(Signal::Halt);
        c.begin();
        assert_eq!(c.stopped(), Some(Stop::Killed));
        assert!(c.held() && !c.wait_free(Duration::from_secs(5)), "it returns at once");
    }

    #[test]
    fn words_arrive_in_order_and_wake_whoever_asked() {
        let c = Arc::new(Control::default());
        c.say("  no, el otro ");
        c.say("   ");
        c.say("el de abajo");
        assert!(c.is_cut());
        assert_eq!(c.wait_words(Duration::from_secs(5)), ["no, el otro", "el de abajo"]);
        let t = later(20, &c, |c| c.say("ese"));
        assert_eq!(c.wait_words(Duration::from_secs(5)), ["ese"]);
        t.join().unwrap();
    }

    #[test]
    fn only_a_deliberate_answer_to_a_question_on_screen_approves() {
        let c = Arc::new(Control::default());
        c.signal(Signal::Approve);
        assert_eq!(c.review(Duration::from_millis(20)), Decision::TimedOut, "an approval from before the question is not one");
        let t = later(10, &c, |c| c.signal(Signal::Approve));
        assert_eq!(c.review(Duration::from_millis(120)), Decision::TimedOut, "too soon to have read it");
        t.join().unwrap();
        let t = later(450, &c, |c| c.signal(Signal::Approve));
        assert_eq!(c.review(Duration::from_secs(5)), Decision::Approved);
        t.join().unwrap();
        let t = later(10, &c, |c| c.signal(Signal::Deny));
        assert_eq!(c.review(Duration::from_secs(5)), Decision::Denied);
        t.join().unwrap();
        let t = later(10, &c, |c| c.signal(Signal::Halt));
        assert_eq!(c.review(Duration::from_secs(5)), Decision::Stopped(Stop::Halted));
        t.join().unwrap();
        assert!(!c.reviewing());
    }
}
