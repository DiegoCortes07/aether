//! The turns nobody wrote (`Panel::wake`): the model goes on by itself once nothing of the user's waits.
use super::*;
use crate::aether::questionnaire::{Choice as Answer, Form, Question as Asked};
use crate::aether::{dispatch::worktree_tests::temp_repo, workspace::SystemRunner, Aether};
use crate::assistant::{Assistant, AssistantError, Limits, Provider, ProviderReply};
use crate::monitor::Monitor;
use crate::persistence::{AutonomySettings, Memory};
use crate::store::EventStore;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Mutex;

/// Holds news as `Aether` does: a turn takes one, however it ends.
#[derive(Default)]
struct Working {
    news: AtomicUsize,
    memory: Option<Arc<Memory>>,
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
    fn live_memory(&self) -> Option<Arc<Memory>> { self.memory.clone() }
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
fn it_does_not_wipe_what_a_command_has_just_answered() {
    let (engine, _tx, mut panel) = setup();
    panel.note = Some("Modelo: el de siempre.".into());
    engine.news.store(1, Ordering::SeqCst);
    rest(&mut panel);
    assert_eq!((engine.turns().len(), panel.note.as_deref()), (1, Some("Modelo: el de siempre.")));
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

/// They pick what is on the screen when they press Enter. The turn that opened by itself may end with other options.
#[test]
fn an_option_picked_while_it_works_is_the_one_they_were_reading() {
    let (engine, tx, mut panel) = setup();
    let offers = |labels: [&str; 2]| tx.send(AetherEvent::Options { options: labels.map(str::to_owned).to_vec() }).unwrap();
    offers(["Solo este chat", "Todos"]);
    engine.news.store(1, Ordering::SeqCst);
    engine.busy.store(true, Ordering::SeqCst);
    panel.poll();
    runs(&engine, 1);
    assert_eq!(panel.submit("2"), Submit::Queued);
    offers(["Borrarlo", "Rehacerlo"]);
    engine.busy.store(false, Ordering::SeqCst);
    rest(&mut panel);
    assert_eq!(engine.turns(), [ALONE, "Todos"]);
    let said = panel.log().entries().filter_map(|entry| match entry { Entry::User(said) => Some(said.text.clone()), _ => None }).last();
    assert_eq!(said.as_deref(), Some("Todos"), "nor does it look like the second of the new ones");
}

/// The options stay open while it works by itself, and their labels may read like an order to stop or like a «no».
#[test]
fn an_option_that_reads_like_a_stop_neither_cuts_it_nor_is_lost() {
    for label in ["Cancelar", "Para, y usa la otra rama"] {
        let (engine, tx, mut panel) = setup();
        tx.send(AetherEvent::Options { options: vec!["Seguir".into(), label.into()] }).unwrap();
        engine.news.store(1, Ordering::SeqCst);
        engine.busy.store(true, Ordering::SeqCst);
        panel.poll();
        runs(&engine, 1);
        assert_eq!(panel.submit(label), Submit::Queued);
        assert!(panel.uncancelled(), "{label}");
        engine.busy.store(false, Ordering::SeqCst);
        rest(&mut panel);
        assert_eq!(engine.turns(), [ALONE, label]);
    }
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
fn a_completed_preset_does_not_block_the_next_job_result() {
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let engine = Arc::new(Working { memory: Some(memory.clone()), ..Working::default() });
    let (_tx, rx) = channel();
    let mut panel = Panel::new(engine.clone(), rx);
    panel.run_command("autonomy preset dev");
    assert!(memory.settings().enabled);
    engine.news.store(1, Ordering::SeqCst);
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

/// A model that answers from a script. It is asked no more than the script says.
struct Script { answers: Mutex<VecDeque<String>>, read: Mutex<Vec<String>> }

impl Provider for Script {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "script".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, prompt: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
        self.read.lock().unwrap().push(prompt.to_owned());
        let response = self.answers.lock().unwrap().pop_front().ok_or_else(|| AssistantError::new("script", "nothing else to say"))?;
        Ok(ProviderReply { response, model: "script".into(), usage: None })
    }
}

/// Everything the user is promised, with the app's own engine and panel and a real process; only the model is a script. Its
/// answer does not end the work, the user goes on talking, and when the process falls the chat says why by itself.
#[test]
fn the_whole_chat_goes_on_by_itself_when_the_process_it_left_running_falls() {
    const WHY: &str = "Se cayó: al chat 12 le falta la fecha.";
    let tree = temp_repo();
    let project = &tree.repo;
    // It works until somebody leaves a file next to it.
    std::fs::write(project.join("server.js"), "const fs = require('fs'); console.log('exportando');
setInterval(() => { if (fs.existsSync('fall')) { console.error('chat 12: sin fecha'); process.exit(3); } }, 50);").unwrap();
    let says = |text: &str| serde_json::json!({ "say": text }).to_string();
    let call = serde_json::json!({"calls": [{"tool": "project_process", "args": {"folder": project, "command": "node server.js"}}]}).to_string();
    let model = Arc::new(Script { answers: Mutex::new(VecDeque::from([call, says("Sigue en marcha."), says(WHY)])), read: Mutex::default() });

    let memory = Arc::new(Memory::open_in_memory().unwrap());
    memory.set_settings(&AutonomySettings { enabled: true, edits: true, ..Default::default() }, 1).unwrap();
    memory.aether_add_root(&tree.root.to_string_lossy(), 1).unwrap();
    let assistant = Arc::new(Assistant::new(Arc::new(EventStore::new(100)), model.clone(), None, Limits::default()));
    assistant.set_memory(memory);
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let sink = Arc::new(move |e: &AetherEvent| { let _ = tx.lock().unwrap().send(e.clone()); });
    let aether = Aether::with(assistant, Arc::new(Monitor::new(Arc::new(|_| {}))), sink, Arc::new(SystemRunner), Duration::from_secs(60));
    aether.attach();
    aether.bind_last_conversation("tui");
    let mut panel = Panel::new(aether.clone(), rx);
    panel.set_console_events(aether.console_events());
    let until = |panel: &mut Panel, what: &str, done: &dyn Fn(&Panel) -> bool| {
        let start = Instant::now();
        loop {
            panel.poll();
            if done(panel) { return; }
            assert!(start.elapsed() < Duration::from_secs(20), "{what}: {:?}", panel.log().entries().collect::<Vec<_>>());
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let answered = |panel: &Panel, text: &str| panel.log().entries().any(|entry| matches!(entry, Entry::Aether { text: said, .. } if said.contains(text)));

    panel.submit("Levanta el servidor de este proyecto con node server.js y dime si falla");
    until(&mut panel, "no card", &|panel| !panel.busy() && panel.asking());
    panel.submit("sí");
    until(&mut panel, "it did not start", &|panel| !panel.busy() && !panel.asking() && aether.process_indicator().is_some());
    panel.submit("¿cómo va?");
    until(&mut panel, "no answer while it runs", &|panel| !panel.busy() && answered(panel, "Sigue en marcha."));
    assert_eq!((written(&panel), model.read.lock().unwrap().len()), (3, 2));
    std::fs::write(project.join("fall"), "").unwrap();
    until(&mut panel, "the model never came back", &|panel| !panel.busy() && answered(panel, WHY));
    assert_eq!(written(&panel), 3, "the user wrote nothing else");
    let read = model.read.lock().unwrap().pop().unwrap();
    for part in ["Levanta el servidor de este proyecto", ": terminó con código 3.", "  | chat 12: sin fecha"] { assert!(read.contains(part), "{part}: {read}"); }
    aether.shutdown_processes();
}
