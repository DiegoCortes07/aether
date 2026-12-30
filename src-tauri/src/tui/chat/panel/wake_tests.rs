//! The turns nobody wrote (`Panel::wake`): the model goes on by itself once nothing of the user's waits.
use super::*;
use crate::aether::questionnaire::{Choice as Answer, Form, Question as Asked};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Mutex;

/// Holds news as `Aether` does: a turn takes one, however it ends.
#[derive(Default)]
struct Working {
    news: AtomicUsize,
    /// Every turn it ran, in order: the user's words, or what a turn of its own begins with.
    turns: Mutex<Vec<String>>,
    /// While set, a turn does not end.
    busy: AtomicBool,
    card: AtomicBool,
    form: Mutex<Option<Form>>,
    fails: AtomicBool,
}

const ALONE: &str = "(nobody wrote)";

impl Working {
    fn turn(&self, begins: &str) -> Result<(), String> {
        self.turns.lock().unwrap().push(begins.to_owned());
        while self.busy.load(Ordering::SeqCst) { std::thread::sleep(Duration::from_millis(2)); }
        if self.fails.load(Ordering::SeqCst) { Err("sin conexión".into()) } else { Ok(()) }
    }
    fn turns(&self) -> Vec<String> { self.turns.lock().unwrap().clone() }
}

impl Engine for Working {
    fn say(&self, text: &str, _: Option<&str>) -> Result<(), String> { self.turn(text) }
    fn cancel(&self) { self.busy.store(false, Ordering::SeqCst); }
    fn question_expires(&self) -> Option<u64> { self.card.load(Ordering::SeqCst).then_some(u64::MAX) }
    fn waiting_form(&self) -> Option<Form> { self.form.lock().unwrap().clone() }
    fn wake_due(&self) -> bool { self.news.load(Ordering::SeqCst) > 0 }
    fn wake(&self) -> Result<(), String> {
        self.news.fetch_sub(1, Ordering::SeqCst);
        self.turn(ALONE)
    }
}

fn setup() -> (Arc<Working>, Sender<AetherEvent>, Panel) {
    let engine = Arc::new(Working::default());
    let (tx, rx) = channel();
    let mut panel = Panel::new(engine.clone(), rx);
    panel.poll();
    (engine, tx, panel)
}

/// Waits until the engine runs its turn number `n`.
fn runs(engine: &Working, n: usize) {
    let start = Instant::now();
    while engine.turns().len() < n {
        assert!(start.elapsed() < Duration::from_secs(5), "turn {n} never ran");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Polls until no turn runs and none starts.
fn rest(panel: &mut Panel) {
    let start = Instant::now();
    loop {
        panel.poll();
        if !panel.busy() { return; }
        assert!(start.elapsed() < Duration::from_secs(5), "the turn never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn written(panel: &Panel) -> usize { panel.log().entries().filter(|entry| matches!(entry, Entry::User(_))).count() }

#[test]
fn news_open_a_turn_while_nobody_types_and_show_no_message() {
    let (engine, _tx, mut panel) = setup();
    assert!(!panel.busy() && engine.turns().is_empty(), "nothing arrived");
    engine.news.store(2, Ordering::SeqCst);
    engine.busy.store(true, Ordering::SeqCst);
    assert!(panel.poll() && panel.busy(), "an idle poll is enough");
    engine.busy.store(false, Ordering::SeqCst);
    rest(&mut panel);
    assert_eq!(engine.turns(), [ALONE, ALONE], "one after the other");
    assert_eq!(written(&panel), 0);
}

#[test]
fn what_the_user_typed_meanwhile_goes_first() {
    let (engine, _tx, mut panel) = setup();
    engine.news.store(1, Ordering::SeqCst);
    engine.busy.store(true, Ordering::SeqCst);
    panel.poll();
    runs(&engine, 1);
    // The model works by itself: the user can still write, and is not made to wait behind more news.
    engine.news.store(1, Ordering::SeqCst);
    assert_eq!(panel.submit("¿cómo va?"), Submit::Queued);
    engine.busy.store(false, Ordering::SeqCst);
    rest(&mut panel);
    assert_eq!(engine.turns(), [ALONE, "¿cómo va?", ALONE]);
    assert_eq!(written(&panel), 1);
}

#[test]
fn a_card_and_a_form_hold_it_until_they_are_answered() {
    let (engine, _tx, mut panel) = setup();
    let choice = |label: &str| Answer { label: label.into(), detail: String::new() };
    let asked = Asked { topic: "Alcance".into(), text: "¿Qué exporto?".into(), choices: vec![choice("Uno"), choice("Dos")], several: false };
    engine.card.store(true, Ordering::SeqCst);
    engine.news.store(1, Ordering::SeqCst);
    panel.poll();
    assert!(!panel.busy(), "a card waits");
    engine.card.store(false, Ordering::SeqCst);
    *engine.form.lock().unwrap() = Some(Form { id: 5, questions: vec![asked] });
    panel.poll();
    assert!(!panel.busy() && panel.form.is_some(), "a form waits");
    *engine.form.lock().unwrap() = None;
    rest(&mut panel);
    assert_eq!(engine.turns(), [ALONE]);
}

#[test]
fn the_options_stay_open_and_a_view_that_is_scrolled_up_does_not_move() {
    let (engine, tx, mut panel) = setup();
    for n in 0..80 { tx.send(AetherEvent::Say { text: format!("respuesta {n}"), is_final: true }).unwrap(); }
    tx.send(AetherEvent::Options { options: vec!["En este PC".into(), "En la nube".into()] }).unwrap();
    for _ in 0..10 { panel.poll(); }
    let open = |panel: &Panel| panel.log().open_options().map(<[String]>::len);
    assert_eq!(open(&panel), Some(2));
    panel.view.set((80, 20));
    panel.scroll_by(30);
    let above = panel.scroll.get();
    assert!(above > 0);
    engine.news.store(1, Ordering::SeqCst);
    rest(&mut panel);
    assert_eq!((engine.turns().len(), open(&panel)), (1, Some(2)));
    assert!(panel.scroll.get() >= above, "the rows the user reads stay in view");
    // A message of the user's does close them, and brings the view back to the end.
    panel.submit("en este PC, por favor, y avísame");
    rest(&mut panel);
    assert_eq!((open(&panel), panel.scroll.get()), (None, 0));
}

#[test]
fn one_that_fails_says_so_once() {
    let (engine, _tx, mut panel) = setup();
    engine.fails.store(true, Ordering::SeqCst);
    engine.news.store(1, Ordering::SeqCst);
    rest(&mut panel);
    for _ in 0..5 { panel.poll(); }
    assert_eq!(engine.turns(), [ALONE]);
    let errors = panel.log().entries().filter(|entry| matches!(entry, Entry::Error(why) if why.contains("sin conexión"))).count();
    assert_eq!(errors, 1);
}
