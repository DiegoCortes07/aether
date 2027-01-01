use super::session::{Bell, Body, Session};
use super::*;
use crate::aether::tests::{build, Build2};
use crate::persistence::AutonomySettings;
use aether_desktop::driver::{Brain, Event, Reply, Trouble, Turn};
use aether_desktop::{Act, Desk, Fault, Frame, Grid, Hud, Look, Monitor, Outcome, Point, Rect, Signal, Status, View, Window};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

/// A desktop of one quiet screen that remembers what was done to it.
#[derive(Clone, Default)]
pub(super) struct Fake(Arc<Inner>);
#[derive(Default)]
struct Inner {
    acts: Mutex<Vec<String>>,
    huds: Mutex<Vec<Hud>>,
    dead: AtomicBool,
    ended: AtomicUsize,
    /// The next acts wait for the user's own yes.
    delicate: AtomicBool,
    next: Mutex<Option<Status>>,
}

impl Fake {
    fn acts(&self) -> Vec<String> { lock(&self.0.acts).clone() }
}

impl Desk for Fake {
    fn look(&self, ask: &Look) -> Result<Frame, Fault> {
        let rect = Rect { left: 0, top: 0, right: 1000, bottom: 1000 };
        let view = View { id: 1, monitor: 0, source: rect, width: ask.max_width.min(1000), height: ask.max_height.min(1000), layout: 7 };
        Ok(Frame { view, jpeg: vec![0xff, 0xd8, 0xff], foreground: None, changed: true })
    }
    fn act(&self, act: &Act<Point>, _layout: u64, approved: bool) -> Result<Outcome, Fault> {
        let status = if let Some(status) = lock(&self.0.next).take() { status }
        else if self.0.delicate.load(Ordering::SeqCst) && !approved { Status::Review("Enviar el mensaje".into()) } else {
            lock(&self.0.acts).push(aether_desktop::grammar::describe(act));
            Status::Done
        };
        Ok(Outcome { status, changed: true, settled: true, ms: 1, window: "notepad.exe · secreto.txt".into() })
    }
    fn wait_change(&self, _ms: u32) -> Result<bool, Fault> { Ok(false) }
    fn windows(&self) -> Result<Vec<Window>, Fault> { Ok(Vec::new()) }
    fn monitors(&self) -> Result<Vec<Monitor>, Fault> { Ok(Vec::new()) }
    fn hud(&self, hud: &Hud) { lock(&self.0.huds).push(hud.clone()); }
}
impl Body for Fake {
    fn arm(&self) {}
    fn abandon(&self) {}
    fn installed(&self, _name: &str) -> bool { false }
    fn alive(&self) -> bool { !self.0.dead.load(Ordering::SeqCst) }
    fn end(&self) { self.0.ended.fetch_add(1, Ordering::SeqCst); }
}

/// Says each of its replies once and then waits to be cut, as a model that is thinking.
struct Script { replies: Mutex<VecDeque<&'static str>>, asked: Mutex<Vec<String>> }
impl Script {
    fn new(replies: &[&'static str]) -> Arc<Self> { Arc::new(Self { replies: Mutex::new(replies.iter().copied().collect()), asked: Mutex::default() }) }
}
impl Brain for Script {
    fn name(&self) -> String { "de prueba".into() }
    fn grid(&self) -> Grid { Grid::Thousand }
    fn image(&self) -> (u32, u32, u8) { (800, 600, 50) }
    fn reply(&self, _system: &str, turns: &[Turn], cut: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<Reply, Trouble> {
        lock(&self.asked).push(turns.iter().map(|t| t.text.clone()).collect::<Vec<_>>().join("\n"));
        let Some(text) = lock(&self.replies).pop_front() else {
            while !cut.load(Ordering::SeqCst) { std::thread::sleep(Duration::from_millis(5)); }
            return Err(Trouble { code: "cancelled".into(), message: String::new() });
        };
        on_text(text);
        Ok(Reply { text: text.into(), input_tokens: 10, output_tokens: 5 })
    }
}

type Said = Arc<Mutex<Vec<String>>>;

fn session(fake: Fake, brain: Option<Arc<dyn Brain>>, ledger: Option<mpsc::Sender<crate::persistence::AuditEntry>>) -> (Arc<Session>, Said) {
    let said = Said::default();
    let sink = said.clone();
    (Session::new(Arc::new(Bell::default()), Box::new(fake), brain, Duration::from_secs(60), true, Box::new(move |t: &str| lock(&sink).push(t.into())), ledger, Arc::default()), said)
}

pub(super) fn open_fake(fake: Fake) -> (Arc<Session>, Said) { session(fake, None, None) }

fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "never happened: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_command_of_two_words_is_something_to_do_and_a_lone_word_is_an_order() {
    for (words, meaning) in [
        ("", Words::Status), ("off", Words::Off), ("on", Words::On(None)), ("on 45m", Words::On(Some(45))), ("on 2h", Words::On(Some(120))),
        ("on 0", Words::BadTime), ("on 9h", Words::BadTime), ("on mañana", Words::BadTime), ("para", Words::Stop), ("para la música", Words::Goal("para la música")),
        ("Pausa", Words::Pause), ("motor haiku", Words::Motor("haiku")), ("connect codex", Words::Connect("codex")),
        ("conecta el bluetooth", Words::Goal("conecta el bluetooth")), ("abrir spotify", Words::Goal("abrir spotify")), ("spotify", Words::Unknown),
        ("window pick actions", Words::Window), ("models", Words::Window), ("model opus", Words::Window), ("allow 1234", Words::Window),
    ] {
        assert_eq!(Words::of(words), meaning, "{words}");
    }
    assert!(connects("connect claude") && !connects("connect") && !connects("conecta el bluetooth"));
}

#[test]
fn a_task_acts_tells_the_user_and_leaves_an_audit_without_titles_or_text() {
    let fake = Fake::default();
    let (tx, rows) = mpsc::channel();
    let (session, said) = session(fake.clone(), Some(Script::new(&["click 500 500\ntype clave-secreta\n", "done Ya está el correo.\n"])), Some(tx));
    session.hear("escribe la clave-secreta en el bloc", false);
    until("the task ends", || !session.working());
    assert_eq!(fake.acts(), ["clic", "escribe 13 caracteres"]);
    assert_eq!(*lock(&said), ["Ya está el correo."]);
    let rows: Vec<_> = rows.try_iter().collect();
    assert_eq!(rows.len(), 2);
    for row in &rows {
        assert_eq!((row.action_kind.as_str(), row.execution_status.as_str()), (AUDIT_ACT, "ok"));
        assert!(row.payload.contains("notepad.exe"), "{}", row.payload);
        for secret in ["secret", "clave", "bloc"] { assert!(!row.payload.contains(secret), "{}", row.payload); }
    }
}

#[test]
fn a_refused_shortcut_never_becomes_a_second_attempt_by_the_model() {
    let fake = Fake::default();
    *lock(&fake.0.next) = Some(Status::Refused("ventana protegida".into()));
    let script = Script::new(&["type hola\n", "done Pegado\n"]);
    let (session, said) = session(fake.clone(), Some(script.clone()), None);
    session.hear("pega", false);
    until("refusal is reported", || !lock(&said).is_empty());
    assert!(lock(&said)[0].contains("ventana protegida"));
    assert!(lock(&script.asked).is_empty() && fake.acts().is_empty());
}

#[test]
fn an_uncertain_shortcut_gives_the_model_context_before_it_acts() {
    let fake = Fake::default();
    *lock(&fake.0.next) = Some(Status::Failed("no fue posible comprobarlo".into()));
    let script = Script::new(&["done visible: Se ve el pie de página.\n"]);
    let (session, said) = session(fake.clone(), Some(script.clone()), None);
    session.hear("baja", false);
    until("result is reported", || !lock(&said).is_empty());
    assert!(lock(&script.asked)[0].contains("unconfirmed"));
    assert!(lock(&said)[0].contains("pie de página") && fake.acts().is_empty());
}

#[test]
fn words_said_while_it_works_correct_the_task_and_words_said_after_it_begin_another_with_its_context() {
    let script = Script::new(&["click 500 500\n"]);
    let (session, said) = session(Fake::default(), Some(script.clone()), None);
    session.hear("abre el primer archivo de la lista", false);
    until("the model thinks again", || lock(&script.asked).len() == 2);
    lock(&script.replies).push_back("done visible: Abrí el segundo.\n");
    session.hear("no, el segundo", true);
    until("the task ends", || !session.working());
    assert!(lock(&script.asked).last().unwrap().contains("no, el segundo"));
    assert_eq!(session.take_speech(), ["Abrí el segundo."], "asked aloud, answered aloud");
    lock(&script.replies).push_back("done Y el tercero.\n");
    session.hear("ahora el que sigue en la lista", false);
    until("the second task ends", || lock(&said).len() == 2);
    let asked = lock(&script.asked).last().unwrap().clone();
    assert!(asked.contains("ahora el que sigue en la lista") && asked.contains("Abrí el segundo."), "{asked}");
    assert!(asked.contains("context only: - «abre el primer archivo") && asked.contains("goal: ahora el que sigue en la lista"), "{asked}");
    assert_eq!(asked.lines().filter(|line| line.starts_with("goal:")).count(), 1);
}

#[test]
fn a_stop_ends_the_task_and_not_the_session_and_a_kill_ends_both() {
    let fake = Fake::default();
    let script = Script::new(&[]);
    let (session, said) = session(fake.clone(), Some(script.clone()), None);
    assert!(!session.halt(), "nothing to stop");
    session.hear("busca los correos de ayer", false);
    until("the model is asked", || !lock(&script.asked).is_empty());
    assert_eq!(session.mark(), Mark::Acting);
    assert!(session.halt());
    until("the task ends", || !session.working());
    assert!(session.live() && session.mark() == Mark::Ready);
    assert_eq!(*lock(&said), ["Detenido."]);
    lock(&script.replies).push_back("done Se ven los correos de hoy.\n");
    session.hear("ahora los de hoy por favor", false);
    until("it works again", || lock(&said).len() == 2);
    session.control().signal(Signal::Kill);
    assert_eq!(session.keep(), None, "the user ended it: nothing to explain");
    session.close();
    assert!(!session.live() && fake.0.ended.load(Ordering::SeqCst) == 1);
}

#[test]
fn the_chat_sees_what_a_task_did_when_the_model_is_asked_again_and_never_while_an_act_runs() {
    let script = Script::new(&[]);
    let (session, _said) = session(Fake::default(), Some(script.clone()), None);
    {
        let _lent = session.lend("codex").ok().unwrap();
        assert_eq!(session.progress(), None, "what an agent does is for that agent to tell");
    }
    assert_eq!(session.progress(), None, "nothing at rest");
    session.hear("busca los correos de ayer", false);
    until("the model is asked", || !lock(&script.asked).is_empty());
    let shown = || session.progress().unwrap();
    assert_eq!(shown(), Progress { state: Mark::Acting, paused: false, trail: Trail::default() });

    let acted = |what: &str, window: &str, status| session.note(&Event::Acted { what: what.into(), window: window.into(), status, ms: 1 });
    session.note(&Event::Acting { what: "clic".into() });
    acted("clic", "msedge.exe · Banco de Ana", Status::Done);
    acted("clic", "msedge.exe · Banco de Ana", Status::Done);
    acted("escribe 13 caracteres", "notepad.exe · secreto.txt", Status::Failed("no pudo".into()));
    acted("abre spotify", "", Status::Done);
    assert_eq!(shown().trail, Trail::default(), "a row that changed now would pass for what the act did");
    session.note(&Event::Thinking);
    let step = |what: &str, app: &str, done, times| Step { what: what.into(), app: app.into(), done, times };
    let trail = shown().trail;
    assert_eq!((trail.acts, trail.undone), (4, 1));
    // The program and never the title of its window.
    assert_eq!(trail.steps, [step("clic", "Edge", true, 2), step("escribe 13 caracteres", "Notepad", false, 1), step("abre spotify", "", true, 1)]);
    acted("baja", "msedge.exe · Banco de Ana", Status::Done);
    session.note(&Event::Thinking);
    assert_eq!((shown().trail.acts, shown().trail.steps.len(), shown().trail.steps[0].app.as_str()), (5, 3, "Notepad"), "the newest ones, and all of them counted");

    session.note(&Event::Held);
    assert_eq!((shown().state, shown().paused), (Mark::Held, false));
    session.note(&Event::Freed);
    session.pause();
    assert_eq!((shown().state, shown().paused), (Mark::Held, true));
    session.resume();
    until("the model is asked again", || lock(&script.asked).len() == 2);
    session.note(&Event::Ask("¿Cuál de las dos?".into()));
    assert_eq!(shown().state, Mark::Asking);

    assert!(session.halt());
    until("the task ends", || !session.working());
    assert_eq!(session.progress(), None);
    let over = session.take_over();
    assert_eq!((over.len(), over[0].trail.acts, over[0].trail.undone), (1, 5, 1));
    assert!(session.take_over().is_empty(), "each one is told once");
}

/// docs/aether-desktop.md: «Dice en qué programa, nunca qué texto escribió ni el título de la ventana».
#[test]
fn what_a_task_did_never_says_the_title_of_the_window_it_went_to() {
    let script = Script::new(&[]);
    let (session, _said) = session(Fake::default(), Some(script.clone()), None);
    session.hear("busca los correos de ayer", false);
    until("the model is asked", || !lock(&script.asked).is_empty());
    let kept = |what: &str, window: &str, done: bool| {
        let status = if done { Status::Done } else { Status::Failed("no pudo".into()) };
        session.note(&Event::Acted { what: what.into(), window: window.into(), status, ms: 1 });
        session.note(&Event::Thinking);
        session.progress().unwrap().trail.steps.back().unwrap().what.clone()
    };
    for (what, window, done, said) in [
        ("pasa a Banco de Ana", "msedge.exe · Banco de Ana", true, "pasa a Edge"),
        ("pasa a Fotos de Ana", "explorer.exe · Fotos de Ana", true, "pasa al Explorador de archivos"),
        ("pasa a secreto.txt", "", false, "pasa a otra ventana"),
        ("abre C:\\Users\\ana\\secreto.txt", "", false, "abre un programa"),
        ("abre https://banco.example/ana", "", false, "abre un programa"),
        ("abre Google Chrome", "chrome.exe · Banco de Ana", true, "abre Google Chrome"),
    ] {
        assert_eq!(kept(what, window, done), said);
    }
}

#[test]
fn a_session_whose_hands_die_ends_and_says_so() {
    let fake = Fake::default();
    let (session, _) = open_fake(fake.clone());
    fake.0.dead.store(true, Ordering::SeqCst);
    assert!(session.keep().unwrap().contains("fallo"));
}

// ---------- the engine around it ----------

/// An engine with fake hands and a session open in it.
fn opened(fake: &Fake) -> Build2 {
    let b = build(vec![], AutonomySettings::default());
    let hands = fake.clone();
    *lock(&b.aether().pilot.start) = Some(Arc::new(move |_| Ok(Box::new(hands.clone()) as Box<dyn Body>)));
    assert_eq!(b.aether().pilot_command("on 5m").as_deref(), Some(OPENING));
    until("the session opens", || b.aether().pilot_live());
    b
}

#[test]
fn only_the_user_opens_it_never_in_read_only_host_and_only_once() {
    let b = build(vec![], AutonomySettings::default());
    assert!(b.aether().run_op(&Op::Pilot(Box::new(Request { goal: None, minutes: 5, voice: false, guessed: None })), false).is_err(), "never without the user's yes");
    assert!(!b.aether().pilot_live());
    b.aether().restrict_fixture(true);
    assert_eq!(b.aether().pilot_command("on").as_deref(), Some(PLAN));
    b.aether().restrict_fixture(false);
    // No model that sees: a task cannot start, and says what to do about it.
    assert!(b.aether().pilot_command("abre el correo de ayer").unwrap().contains("/computer connect"));
    assert!(!b.aether().pilot_live() && b.aether().pilot_tools().is_empty());

    let b = opened(&Fake::default());
    assert!(b.aether().pilot_command("on").unwrap().contains("Ya está abierto"));
    assert!(b.aether().computer_command("window 5").contains("/computer off"), "one of the two at a time");
}

#[test]
fn opening_a_terminal_from_chat_enters_the_desktop_request_path() {
    let b = build(vec![], AutonomySettings::default());
    let answer = b.aether().pilot_chat("abre una terminal", false).expect("explicit shell request is routed to desktop");
    assert!(answer.contains("/computer connect"), "without a connected desktop brain, the existing request path explains how to connect: {answer}");
    assert!(!b.aether().pilot_live(), "routing a request does not open a session or bypass consent");

    let fake = Fake::default();
    let script = Script::new(&["open terminal\n", "done La consola está abierta.\n"]);
    let b = ready(&fake, &script);
    let asked = b.aether().say("abre una terminal").unwrap().reply;
    assert!(asked.contains("controlar tu ratón y tu teclado") && asked.contains("abre una terminal"), "{asked}");
    assert_eq!(cards(&b), 1);
    assert!(lock(&script.asked).is_empty() && fake.acts().is_empty());
    b.aether().say("okey").unwrap();
    until("shell task ends", || !fake.acts().is_empty() && !b.aether().pilot_working());
    assert_eq!(fake.acts(), ["abre terminal"]);
    assert!(!b.aether().pilot_hears("abre cmd", false), "a short follow-up still needs a card");
    b.aether().say("abre cmd").unwrap();
    assert_eq!(cards(&b), 2);
    b.aether().say("no").unwrap();
    assert_eq!(fake.acts(), ["abre terminal"]);
}

#[test]
fn every_stop_of_the_user_closes_it() {
    let stops: [(&str, fn(&Aether)); 4] = [
        ("off", |a| assert!(a.pilot_command("off").unwrap().contains("cerrado"))),
        ("parar todo", |a| { a.stop_all(); }),
        ("read-only access", |a| { a.restrict_fixture(true); }),
        ("the keys", |a| a.pilot.live().unwrap().control().signal(Signal::Kill)),
    ];
    for (name, stop) in stops {
        let fake = Fake::default();
        let b = opened(&fake);
        stop(b.aether());
        assert!(!b.aether().pilot_live(), "{name}");
        until(name, || fake.0.ended.load(Ordering::SeqCst) > 0);
        assert_eq!(b.aether().pilot_command("off"), None, "{name}: nothing left to close");
    }
}

#[test]
fn a_stop_while_it_opens_leaves_no_hands_behind() {
    let fake = Fake::default();
    let b = build(vec![], AutonomySettings::default());
    let (gate, wait) = mpsc::channel::<()>();
    let (hands, wait) = (fake.clone(), Mutex::new(wait));
    *lock(&b.aether().pilot.start) = Some(Arc::new(move |_| { let _ = lock(&wait).recv(); Ok(Box::new(hands.clone()) as Box<dyn Body>) }));
    b.aether().pilot_command("on");
    b.aether().stop_all();
    gate.send(()).unwrap();
    until("the hands are put away", || fake.0.ended.load(Ordering::SeqCst) == 1);
    assert!(!b.aether().pilot_live());
}

#[test]
fn a_voice_never_approves_and_the_keyboard_does() {
    let b = opened(&Fake::default());
    let session = b.aether().pilot.live().unwrap();
    let asked = { let session = session.clone(); std::thread::spawn(move || session.ask("Enviar el correo", Duration::from_secs(10))) };
    until("it asks", || session.control().reviewing());
    std::thread::sleep(Duration::from_millis(400));
    assert!(b.aether().pilot_hears("sí", true));
    assert!(session.control().reviewing(), "a spoken yes is not an approval");
    assert!(b.aether().pilot_hears("si", false));
    assert!(asked.join().unwrap());
    let asked = { let session = session.clone(); std::thread::spawn(move || session.ask("Borrar el archivo", Duration::from_secs(10))) };
    until("it asks again", || session.control().reviewing());
    assert!(b.aether().pilot_hears("no", true), "a spoken no is enough");
    assert!(!asked.join().unwrap());
}

#[test]
fn without_a_session_the_words_are_the_chats() {
    let b = build(vec![], AutonomySettings::default());
    assert!(!b.aether().pilot_hears("abre el correo", false));
    assert!(!b.aether().pilot_halt());
    assert_eq!(b.aether().pilot_command(""), None);
}

/// An engine with fake hands and a model, and nothing open.
fn ready(fake: &Fake, script: &Arc<Script>) -> Build2 {
    let b = build(vec![], AutonomySettings::default());
    let hands = fake.clone();
    *lock(&b.aether().pilot.start) = Some(Arc::new(move |_| Ok(Box::new(hands.clone()) as Box<dyn Body>)));
    *lock(&b.aether().pilot.brain) = Some(script.clone());
    b
}
fn cards(b: &Build2) -> usize { b.sent().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count() }

/// A task under way, for the tests of the chat: hands that only remember and a model that gives `replies` and then thinks.
pub(crate) fn at_work(aether: &Aether, goal: &str, replies: &[&'static str]) {
    let script = Script::new(replies);
    *lock(&aether.pilot.start) = Some(Arc::new(|_| Ok(Box::new(Fake::default()) as Box<dyn Body>)));
    *lock(&aether.pilot.brain) = Some(script.clone());
    assert_eq!(aether.pilot_command(goal).as_deref(), Some(OPENING));
    until("the model thinks", || lock(&script.asked).len() > replies.len());
}

/// The open desktop asks for a yes, as it does for an agent that comes back after a stop; the thread ends with the answer.
pub(crate) fn asks(aether: &Aether) -> std::thread::JoinHandle<bool> {
    let session = aether.pilot.live().expect("a session is open");
    session.rearm();
    let asked = std::thread::spawn(move || session.ask("Enviar el correo", Duration::from_secs(10)));
    until("it asks", || aether.pilot_asks());
    asked
}

#[test]
fn a_task_cut_because_the_control_closed_still_leaves_what_it_did() {
    let b = build(vec![], AutonomySettings::default());
    at_work(b.aether(), "escribe la clave-secreta en el bloc", &["click 500 500\n"]);
    assert!(b.aether().pilot_take_over().is_empty(), "it goes on");
    assert!(b.aether().pilot_command("off").is_some() && !b.aether().pilot_live());
    let over = Mutex::new(Vec::new());
    until("it is told", || { lock(&over).extend(b.aether().pilot_take_over()); !lock(&over).is_empty() });
    let over = over.into_inner().unwrap();
    assert_eq!((over.len(), over[0].trail.acts), (1, 1));
}

#[test]
fn asked_in_ones_own_words_it_shows_a_card_and_an_okey_starts_it() {
    let fake = Fake::default();
    let script = Script::new(&["click 500 500\n", "done Spotify está abierto | Suena tu lista.\n"]);
    let b = ready(&fake, &script);
    let asked = b.aether().say("abre spotify y pon mi lista de favoritos").unwrap().reply;
    assert!(asked.contains("controlar tu ratón y tu teclado") && asked.contains("mi lista de favoritos"), "{asked}");
    assert_eq!(cards(&b), 1);
    assert!(!b.aether().pilot_live() && lock(&script.asked).is_empty() && fake.acts().is_empty(), "nothing before the yes");
    b.aether().say("okey").unwrap();
    until("the task ends", || fake.acts() == ["clic"] && !b.aether().pilot_working());
    assert!(lock(&script.asked)[0].contains("abre spotify y pon mi lista de favoritos"));

    // The task is over: the chat is the chat again, and one more thing for the desktop needs no other card.
    assert!(b.aether().pilot_live() && !b.aether().pilot.live().unwrap().listens());
    assert!(!b.aether().pilot_hears("cómo va la misión de ayer", false));
    lock(&script.replies).push_back("click 500 500\n");
    lock(&script.replies).push_back("done Se ve WhatsApp | El mensaje figura enviado.\n");
    assert!(b.aether().pilot_hears("abre whatsapp y mandale un hola a Ana", false));
    until("the second one ends", || lock(&script.asked).len() == 4 && !b.aether().pilot_working());
    assert_eq!(cards(&b), 1);
}

#[test]
fn a_no_to_the_card_leaves_the_desktop_alone_and_the_same_words_again_are_for_the_chat() {
    let (fake, script) = (Fake::default(), Script::new(&[]));
    let b = ready(&fake, &script);
    let words = "usa mi computador para ordenar las fotos";
    b.aether().say(words).unwrap();
    assert_eq!(cards(&b), 1);
    assert_eq!(b.aether().say("no").unwrap().reply, "Cancelado. Si era para el chat, envíalo otra vez.");
    std::thread::sleep(Duration::from_millis(100));
    assert!(!b.aether().pilot_live() && lock(&script.asked).is_empty());
    assert_eq!(b.aether().pilot_chat(words, false), None, "for the chat's model");
    assert!(b.aether().pilot_chat(words, false).is_some(), "only once: later it can be for the desktop again");
}

#[test]
fn a_task_does_not_make_the_next_message_an_order_unless_it_can_be_nothing_else() {
    let (fake, script) = (Fake::default(), Script::new(&["done visible: Spotify abierto.\n"]));
    let b = ready(&fake, &script);
    b.aether().say("abre spotify").unwrap();
    b.aether().say("okey").unwrap();
    until("the task ends", || lock(&script.asked).len() == 1 && !b.aether().pilot_working());
    for text in ["haz scroll infinito en la lista", "arregla el bug al usar el mouse en la tabla", "manda los datos a discord"] {
        assert!(!b.aether().pilot_hears(text, false), "{text}");
    }
    assert!(!b.aether().pilot_working() && lock(&script.asked).len() == 1);
    // It may be for the desktop: it asks.
    b.aether().say("mandale un mensaje a Ana por whatsapp").unwrap();
    assert_eq!(cards(&b), 2);
}

#[test]
fn without_a_model_that_sees_it_is_for_the_agents_and_the_chat_goes_on() {
    let b = opened(&Fake::default());
    let session = b.aether().pilot.live().unwrap();
    assert!(!session.listens());
    for text in ["cómo va la misión", "abre spotify", "para"] { assert!(!b.aether().pilot_hears(text, false), "{text}"); }
    assert!(!session.working());
    let said = b.aether().pilot_command("on").unwrap();
    assert!(said.contains("agentes conectados") && !session.listens(), "{said}");
}

#[test]
fn the_user_can_give_an_open_session_another_time() {
    let b = opened(&Fake::default());
    let session = b.aether().pilot.live().unwrap();
    assert!(session.left() <= Duration::from_secs(5 * 60));
    assert!(b.aether().pilot_command("on").unwrap().contains("Ya está abierto: quedan 5 min"));
    assert!(b.aether().pilot_command("on 1h").unwrap().contains("quedan 60 min"));
    assert!(session.left() > Duration::from_secs(59 * 60));
    assert!(b.aether().pilot_command("on 9h").unwrap().contains("de 1 minuto a 120"), "a time that cannot be is said");
    assert!(session.left() > Duration::from_secs(59 * 60));
}

#[test]
fn what_the_user_says_while_an_agent_waits_at_the_door_is_not_lost_nor_a_yes() {
    let b = opened(&Fake::default());
    let session = b.aether().pilot.live().unwrap();
    let door = |session: &Arc<Session>| { let session = session.clone(); std::thread::spawn(move || session.admit("Dejar que «codex» entre", Duration::from_secs(10))) };
    let asked = door(&session);
    until("it asks", || session.control().reviewing());
    assert!(!b.aether().pilot_hears("cómo va la misión de ayer", false), "that is for the chat");
    assert!(!asked.join().unwrap() && !session.has_guest());
    let asked = door(&session);
    until("it asks again", || session.control().reviewing());
    std::thread::sleep(Duration::from_millis(400));
    assert!(b.aether().pilot_hears("sí", false));
    assert!(asked.join().unwrap() && session.has_guest());
    assert!(b.aether().pilot_hears("para", false), "a stop reaches an agent that is only thinking");
    assert!(!session.has_guest());
}

#[test]
fn asked_aloud_the_card_opens_too_and_a_spoken_yes_does_not_start_it() {
    let (fake, script) = (Fake::default(), Script::new(&[]));
    let b = ready(&fake, &script);
    b.aether().say_scoped("abre whatsapp", true, None).unwrap();
    assert_eq!(cards(&b), 1);
    b.aether().say_scoped("sí", true, None).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert!(!b.aether().pilot_live() && fake.acts().is_empty(), "approving needs the keyboard");
    b.aether().say("okey").unwrap();
    until("it works", || b.aether().pilot_working());
    assert!(b.aether().pilot_listens_aloud(), "what was asked aloud goes on aloud");
}

#[test]
fn the_control_asked_for_alone_stays_open_for_whatever_comes() {
    let (fake, script) = (Fake::default(), Script::new(&[]));
    let b = ready(&fake, &script);
    b.aether().say("quiero usar el computer use").unwrap();
    b.aether().say("dale").unwrap();
    until("it opens", || b.aether().pilot_live());
    let session = b.aether().pilot.live().unwrap();
    assert!(session.listens(), "from here on the words are for the desktop");
    assert!(!b.aether().pilot_listens_aloud(), "typing never opens the microphone");
    b.aether().pilot_hears("busca los correos de ayer", true);
    assert!(b.aether().pilot_listens_aloud());
}

#[test]
fn a_request_that_cannot_start_says_why_instead_of_asking() {
    let b = build(vec![], AutonomySettings::default());
    let said = b.aether().say("abre spotify").unwrap().reply;
    assert!(said.contains("No puedo usar tu computador ahora") && said.contains("/computer connect"), "{said}");
    assert_eq!(cards(&b), 0);
}

#[test]
fn the_audit_of_a_session_says_nothing_of_what_was_asked() {
    let request = Request { goal: Some("escribe hola a Ana".into()), minutes: 5, voice: false, guessed: None };
    assert_eq!(request.audit_payload(), r#"{"minutes":5,"task":true}"#);
    let parts = request.parts();
    assert!(parts.iter().any(|p| p.text.contains("escribe hola a Ana")), "the user reads it before the yes");
    assert!(request.summary().contains("5 minutos"));
}
