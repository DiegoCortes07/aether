//! The form of AETHER's questions in the panel: when it is on screen, what sends it and what closes it.
use super::*;
use crate::aether::questionnaire::{Choice, Form, Question, Reply, BETWEEN};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::layout::{Position, Rect};
use ratatui::Terminal;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Holds a form as `Aether` does: it is gone once answered or cancelled, and stays when the answers were refused.
#[derive(Default)]
struct Asking {
    form: Mutex<Option<Form>>,
    answers: Mutex<Vec<(u64, Vec<Reply>, Option<String>)>>,
    said: Mutex<Vec<String>>,
    refuses: AtomicBool,
    card: AtomicBool,
    cancels: AtomicUsize,
}

impl Engine for Asking {
    fn say(&self, text: &str, _: Option<&str>) -> Result<(), String> {
        self.said.lock().unwrap().push(text.to_owned());
        *self.form.lock().unwrap() = None;
        Ok(())
    }
    fn cancel(&self) {
        self.cancels.fetch_add(1, Ordering::SeqCst);
        *self.form.lock().unwrap() = None;
    }
    fn question_expires(&self) -> Option<u64> { self.card.load(Ordering::SeqCst).then_some(u64::MAX) }
    fn waiting_form(&self) -> Option<Form> { self.form.lock().unwrap().clone() }
    fn answer_form(&self, id: u64, replies: &[Reply], session: Option<&str>) -> Result<(), String> {
        self.answers.lock().unwrap().push((id, replies.to_vec(), session.map(str::to_owned)));
        if self.refuses.load(Ordering::SeqCst) { return Err("sin conexión".into()); }
        *self.form.lock().unwrap() = None;
        Ok(())
    }
}

fn question(topic: &str) -> Question {
    let choice = |label: &str| Choice { label: label.into(), detail: String::new() };
    Question { topic: topic.into(), text: format!("¿Qué {topic}?"), choices: vec![choice("Uno"), choice("Dos")], several: false }
}

fn setup(topics: &[&str]) -> (Arc<Asking>, Sender<AetherEvent>, Panel) {
    let engine = Arc::new(Asking::default());
    *engine.form.lock().unwrap() = Some(Form { id: 5, questions: topics.iter().map(|topic| question(topic)).collect() });
    let (tx, rx) = channel();
    let mut panel = Panel::new(engine.clone(), rx);
    panel.poll();
    (engine, tx, panel)
}

const SIZE: (u16, u16) = (100, 40);

fn draw(panel: &Panel) -> String {
    let mut terminal = Terminal::new(TestBackend::new(SIZE.0, SIZE.1)).unwrap();
    terminal.draw(|frame| super::super::render(frame, frame.area(), panel)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..SIZE.1).map(|y| (0..SIZE.0).map(|x| buffer[(x, y)].symbol()).collect::<String>()).collect::<Vec<_>>().join("\n")
}

/// Drawn, and on screen long enough to take keys.
fn ready(panel: &Panel) {
    draw(panel);
    panel.form.as_ref().unwrap().settled();
}

fn press(panel: &mut Panel, code: KeyCode) { panel.form_key(KeyEvent::new(code, KeyModifiers::NONE), Some("radar-1")); }

fn wait_idle(panel: &mut Panel) {
    let start = Instant::now();
    while panel.busy() {
        panel.poll();
        assert!(start.elapsed() < Duration::from_secs(5), "the turn never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
    panel.poll();
}

fn sent(panel: &Panel) -> Vec<String> {
    panel.log().entries().filter_map(|entry| if let Entry::User(sent) = entry { Some(sent.text.clone()) } else { None }).collect()
}

#[test]
fn the_form_the_engine_holds_is_drawn_and_takes_the_keys_once_it_was_seen() {
    let (_, _tx, panel) = setup(&["Alcance"]);
    assert_eq!(panel.form_keys(), crate::tui::chat::FormKeys::None);
    let all = draw(&panel);
    assert!(all.contains("Aether te pregunta") && all.contains("¿Qué Alcance?") && all.contains("Otra respuesta") && all.contains("Decide tú"), "{all}");
    ready(&panel);
    assert_eq!(panel.form_keys(), crate::tui::chat::FormKeys::Open);
}

#[test]
fn the_answers_are_sent_as_one_turn_and_read_as_the_users_message() {
    let (engine, _tx, mut panel) = setup(&["Alcance", "Formato"]);
    ready(&panel);
    press(&mut panel, KeyCode::Char('2'));
    press(&mut panel, KeyCode::Enter);
    assert!(engine.answers.lock().unwrap().is_empty() && !panel.busy(), "nothing is sent before «Enviar»");
    press(&mut panel, KeyCode::Enter);
    assert!(panel.busy());
    assert!(!draw(&panel).contains("Aether te pregunta"), "a running turn hides it");
    wait_idle(&mut panel);
    assert_eq!(*engine.answers.lock().unwrap(), [(5, vec![Reply::Picked(vec![1]), Reply::Picked(vec![0])], Some("radar-1".to_owned()))]);
    assert_eq!(sent(&panel), [format!("Alcance{BETWEEN}Dos\nFormato{BETWEEN}Uno")]);
    assert!(panel.form.is_none() && engine.said.lock().unwrap().is_empty(), "the answers are not a message typed again");
    let all = draw(&panel);
    assert!(all.contains("Alcance   Dos") && all.contains("Formato   Uno"), "in columns: {all}");
}

#[test]
fn answers_the_engine_could_not_take_are_still_there() {
    let (engine, _tx, mut panel) = setup(&["Alcance"]);
    engine.refuses.store(true, Ordering::SeqCst);
    ready(&panel);
    press(&mut panel, KeyCode::Char('2'));
    wait_idle(&mut panel);
    assert!(panel.form.is_some() && draw(&panel).contains("Aether te pregunta"));
    engine.refuses.store(false, Ordering::SeqCst);
    ready(&panel);
    press(&mut panel, KeyCode::Enter);
    wait_idle(&mut panel);
    assert_eq!(engine.answers.lock().unwrap().iter().map(|(_, replies, _)| replies.clone()).collect::<Vec<_>>(), [vec![Reply::Picked(vec![1])], vec![Reply::Picked(vec![1])]]);
    assert!(panel.form.is_none());
}

#[test]
fn ctrl_x_drops_the_questions_and_says_so() {
    let (engine, _tx, mut panel) = setup(&["Alcance"]);
    assert!(panel.escape());
    assert_eq!(engine.cancels.load(Ordering::SeqCst), 1);
    assert_eq!(panel.note.as_deref(), Some(FORM_DROPPED_NOTE));
    panel.poll();
    assert!(panel.form.is_none() && !draw(&panel).contains("Aether te pregunta"));
}

#[test]
fn a_card_of_radars_comes_first_and_writing_a_message_closes_the_form() {
    let (engine, _tx, mut panel) = setup(&["Alcance"]);
    ready(&panel);
    engine.card.store(true, Ordering::SeqCst);
    assert_eq!(panel.form_keys(), crate::tui::chat::FormKeys::None);
    assert!(!draw(&panel).contains("Aether te pregunta"));
    engine.card.store(false, Ordering::SeqCst);
    assert!(draw(&panel).contains("Aether te pregunta"));
    panel.submit("mejor revisa las notas");
    wait_idle(&mut panel);
    assert_eq!(*engine.said.lock().unwrap(), ["mejor revisa las notas"]);
    assert!(panel.form.is_none());
}

#[test]
fn a_click_on_the_form_is_its_own_and_one_over_it_is_the_conversations() {
    let (_, _tx, mut panel) = setup(&["Alcance"]);
    let inner = Rect::new(0, 0, SIZE.0, SIZE.1);
    let all = draw(&panel);
    let row = all.lines().position(|line| line.contains("Otra respuesta")).unwrap() as u16;
    assert!(!panel.form_click(inner, Position::new(10, 1), None));
    panel.form_unseen();
    assert!(!panel.form_click(inner, Position::new(20, row), None), "covered by something else, it takes no click");
    draw(&panel);
    assert!(panel.form_click(inner, Position::new(20, row), None));
    assert_eq!(panel.form_keys(), crate::tui::chat::FormKeys::Taken, "a click gives it the keys at once");
    assert!(draw(&panel).contains("escribe tu respuesta"));
}

/// The list of orders hangs over the conversation that the form leaves, never over the form.
#[test]
fn the_list_of_orders_leaves_the_form_alone() {
    let (_, _tx, panel) = setup(&["Alcance"]);
    let inner = Rect::new(0, 0, SIZE.0, SIZE.1);
    let bare = draw(&panel);
    let mut panel = panel.with_orders(&crate::tui::chat::orders::tests::two());
    panel.orders.toggle();
    let all = draw(&panel);
    let over = panel.orders_area(inner).unwrap();
    let (rows, form) = (all.lines().collect::<Vec<_>>(), bare.lines().position(|row| row.contains("Aether te pregunta")).unwrap());
    assert!(usize::from(over.bottom()) <= form && rows[usize::from(over.bottom()) - 1].contains('╰'), "{all}");
    assert!(rows[form..].iter().copied().eq(bare.lines().skip(form)), "the form is as it was: {all}");
    assert!(!panel.orders_click(inner, Position::new(over.x + 5, form as u16)), "nor does it take a press on it");
    assert!(panel.orders_click(inner, Position::new(over.x + 5, over.y + 1)));
    assert!(panel.orders_area(inner).unwrap().height < over.height, "a press on its header closes it");
}

/// The options and the suggestions of an answer give way to its questions: one thing to answer at a time.
#[test]
fn the_questions_close_the_selector_that_was_open() {
    let (_, tx, mut panel) = setup(&["Alcance"]);
    tx.send(AetherEvent::Options { options: vec!["Publicar".into(), "Esperar".into()] }).unwrap();
    panel.poll();
    assert!(panel.log().open_options().is_some());
    tx.send(AetherEvent::Questions { form: Form { id: 5, questions: vec![question("Alcance")] } }).unwrap();
    panel.poll();
    assert!(panel.log().open_options().is_none());
}
