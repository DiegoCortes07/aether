use super::*;
use crate::assistant::{AssistantError, Provider, ProviderReply};
use crate::model::{Agent, AgentEvent, Kind as EventKind};
use crate::persistence::{AetherTurn, Memory};
use crate::store::EventStore;
use crate::tui::chat::Pick;
use crate::tui::keys::State;
use crate::tui::universe;
use crate::tui::layout::{layout, Screen};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::Terminal;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// An engine that records what it is told and holds every turn until the test releases it.
struct Fake {
    said: Mutex<Vec<String>>,
    /// The Radar row each turn was said under.
    scopes: Mutex<Vec<Option<String>>>,
    cancels: AtomicUsize,
    gate: Mutex<Receiver<Result<(), String>>>,
    release: Sender<Result<(), String>>,
    /// `cancel` ends the held turn with this error, like the real engine whose provider notices the stop flag.
    cancel_ends_turn: bool,
    /// When the question the engine holds expires (ms), as the test sets it; `None`: it holds none.
    question: Mutex<Option<u64>>,
    /// Every `/edits` toggle the panel told it, in order, plus current state.
    edits: Mutex<Vec<bool>>,
    edits_on: AtomicBool,
    /// The characters of a message its engine reads, as the test sets it; `None`: it says nothing of it.
    message_chars: Mutex<Option<usize>>,
    /// The image paths of every turn said with images, in order.
    images: Mutex<Vec<Vec<String>>>,
    /// The messages that reached the engine as voice (`say_voice`), in order; they are also in `said`.
    voiced: Mutex<Vec<String>>,
    integration: Mutex<Option<Vec<aether::agent_integration::Step>>>,
    view_clarifications: Mutex<Vec<bool>>,
    /// Every «para todo», with whether a turn ran.
    stops: Mutex<Vec<bool>>,
    /// The lines the running turn may read, until a test takes them as that turn would.
    offers: Mutex<Vec<(u64, String)>>,
    /// The words for the orders that were done, and what was typed of each message that came with a view.
    orders: Arc<Mutex<Vec<String>>>,
    typed: Mutex<Vec<Option<String>>>,
}

impl Engine for Fake {
    fn order_control(&self, text: &str) -> Option<Box<dyn FnOnce() + Send>> {
        let (orders, text) = (text.contains("el encargo").then(|| self.orders.clone())?, text.to_owned());
        Some(Box::new(move || orders.lock().unwrap().push(text)))
    }
    fn steer(&self, text: &str) -> Option<u64> {
        let mut offers = self.offers.lock().unwrap();
        let id = offers.last().map_or(0, |(id, _)| *id) + 1;
        offers.push((id, text.to_owned()));
        Some(id)
    }
    fn unsteer(&self, id: u64) -> bool {
        let mut offers = self.offers.lock().unwrap();
        let before = offers.len();
        offers.retain(|(offered, _)| *offered != id);
        offers.len() < before
    }
    fn stop_everything(&self, turn: bool) -> Option<String> {
        self.stops.lock().unwrap().push(turn);
        Some("Detenido: p1 · npm run dev.".into())
    }
    fn alternative(&self, answer: &str) -> Result<(String, String), String> {
        Ok((format!("Versión: {answer}"), "fixture".into()))
    }
    fn say_voice(&self, text: &str, session: Option<&str>) -> Result<(), String> {
        self.voiced.lock().unwrap().push(text.to_owned());
        self.say(text, session)
    }
    fn edits_enabled(&self) -> bool {
        self.edits_on.load(Ordering::SeqCst)
    }
    fn set_edits_enabled(&self, on: bool) -> Result<(), String> {
        self.edits.lock().unwrap().push(on);
        self.edits_on.store(on, Ordering::SeqCst);
        Ok(())
    }
    fn autonomy_status_line(&self, session: Option<&str>, terminals: &[crate::terminal::protocol::SessionInfo]) -> Option<String> {
        if !self.edits_enabled() {
            return None;
        }
        let project = session.unwrap_or("ninguno");
        let motivo = if session.is_some() { "listo" } else { "project_not_allowed" };
        let carril = if session.is_none() { "T0 · solo lectura" } else { "T1 · micro in-place" };
        Some(format!("Autonomía (edits): {carril} · proyecto: {project} · agentes vivos: {} · motivo: {motivo}", terminals.len()))
    }
    fn say_with_images(&self, text: &str, images: &[String], session: Option<&str>, _: Option<&OnceLock<bool>>) -> Result<(), String> {
        self.images.lock().unwrap().push(images.to_vec());
        self.say(text, session)
    }
    fn say(&self, text: &str, session: Option<&str>) -> Result<(), String> {
        self.scopes.lock().unwrap().push(session.map(str::to_owned));
        self.said.lock().unwrap().push(text.to_owned());
        self.gate.lock().unwrap().recv().unwrap_or(Ok(()))
    }
    fn say_about_view(&self, text: &str, session: Option<&str>, _: Option<&OnceLock<bool>>, view: &aether::visible_context::ChatView) -> Result<(), String> {
        self.view_clarifications.lock().unwrap().push(view.clarification_needed);
        self.typed.lock().unwrap().push(view.typed.clone());
        self.say(text, session)
    }
    fn say_with_images_and_view(&self, text: &str, images: &[String], session: Option<&str>, _: Option<&OnceLock<bool>>, view: &aether::visible_context::ChatView) -> Result<(), String> {
        if !images.is_empty() {
            self.images.lock().unwrap().push(images.to_vec());
        }
        self.view_clarifications.lock().unwrap().push(view.clarification_needed);
        self.typed.lock().unwrap().push(view.typed.clone());
        self.say(text, session)
    }
    fn cancel(&self) {
        self.cancels.fetch_add(1, Ordering::SeqCst);
        if self.cancel_ends_turn {
            let _ = self.release.send(Err("turno cancelado".into()));
        }
    }
    fn message_chars(&self) -> Option<usize> {
        *self.message_chars.lock().unwrap()
    }
    /// Like `Aether::question_expires`: an expired question is no longer answerable.
    fn question_expires(&self) -> Option<u64> {
        let now = crate::collector::now_ms();
        self.question.lock().unwrap().filter(|at| *at >= now)
    }
    fn agent_integration_progress(&self) -> Option<Vec<aether::agent_integration::Step>> { self.integration.lock().unwrap().clone() }
}

#[path = "orders_tests.rs"]
mod orders_tests;
#[path = "voice_tests.rs"]
mod voice_tests;
#[path = "visible_context_tests.rs"]
mod visible_context_tests;

fn turn(role: &str, text: &str) -> AetherTurn {
    AetherTurn { id: 0, ts: 0, role: role.into(), text: text.into() }
}

fn fixture(history: Vec<AetherTurn>, cancel_ends_turn: bool) -> (Arc<Fake>, Sender<AetherEvent>, Panel) {
    let (release, gate) = channel();
    let fake = Arc::new(Fake { said: Mutex::default(), scopes: Mutex::default(), cancels: AtomicUsize::new(0), gate: Mutex::new(gate), release, cancel_ends_turn, question: Mutex::default(), edits: Mutex::default(), edits_on: AtomicBool::new(false), message_chars: Mutex::default(), images: Mutex::default(), voiced: Mutex::default(), integration: Mutex::new(None), view_clarifications: Mutex::default(), stops: Mutex::default(), offers: Mutex::default(), orders: Arc::default(), typed: Mutex::default() });
    let (tx, rx) = channel();
    // The chat opens empty; `history` is what a test wants on screen from the start.
    let panel = Panel::new(fake.clone(), rx).seeded(&history);
    (fake, tx, panel)
}

struct ProcessEngine {
    controls: Mutex<Vec<String>>,
    said: Mutex<Vec<String>>,
    started: Sender<()>,
    gate: Mutex<Receiver<()>>,
    release: Sender<()>,
    shutdowns: AtomicUsize,
}

impl Engine for ProcessEngine {
    fn say(&self, text: &str, _: Option<&str>) -> Result<(), String> {
        self.said.lock().unwrap().push(text.to_owned());
        let _ = self.started.send(());
        let _ = self.gate.lock().unwrap().recv();
        Ok(())
    }
    fn cancel(&self) { let _ = self.release.send(()); }
    fn process_control(&self, text: &str) -> Option<String> {
        if text.starts_with("/processes") || text.starts_with("/procesos") || text.starts_with("/kill ") || text == "mata el servidor" {
            self.controls.lock().unwrap().push(text.to_owned());
            Some(if text.starts_with("/proc") {
                "p1 · servidor · /kill p1\np2 · servidor · /kill p2".into()
            } else { "Deteniendo p1".into() })
        } else { None }
    }
    fn process_indicator(&self) -> Option<String> { Some("p1 servidor · /processes".into()) }
    fn shutdown_processes(&self) { self.shutdowns.fetch_add(1, Ordering::SeqCst); }
}

fn process_panel() -> (Arc<ProcessEngine>, Panel, Receiver<()>) {
    let (started, ready) = channel();
    let (release, gate) = channel();
    let engine = Arc::new(ProcessEngine { controls: Mutex::default(), said: Mutex::default(), started, gate: Mutex::new(gate), release, shutdowns: AtomicUsize::new(0) });
    let (_events, rx) = channel();
    (engine.clone(), Panel::new(engine, rx), ready)
}

#[test]
fn typed_process_controls_run_locally_during_a_turn_and_leave_a_pending_question_untouched() {
    let (engine, mut panel, started) = process_panel();
    assert_eq!(panel.submit("ordinary turn"), Submit::Sent);
    started.recv_timeout(std::time::Duration::from_secs(1)).unwrap();
    panel.asking = true;
    panel.question = Some(Asked { step: None, danger: false, asked_at: 1, expires_at: 100 });

    assert_eq!(panel.submit("mata el servidor"), Submit::Sent);
    panel.run_command("kill p1");
    assert_eq!(*engine.controls.lock().unwrap(), ["mata el servidor", "/kill p1"]);
    assert_eq!(*engine.said.lock().unwrap(), ["ordinary turn"]);
    assert_eq!(panel.queue_len(), 0);
    assert!(!panel.log.entries().any(|entry| format!("{entry:?}").contains("mata el servidor")));
    assert!(panel.asking && panel.question.is_some());
    assert_eq!(panel.note.as_deref(), Some("Deteniendo p1"));
    assert_eq!(panel.process_indicator().as_deref(), Some("p1 servidor · /processes"));

    let _ = engine.release.send(());
    panel.shutdown(std::time::Duration::from_secs(1));
    assert!(engine.shutdowns.load(Ordering::SeqCst) > 0);
}

#[test]
fn slash_process_commands_use_the_local_registry_path() {
    let (engine, mut panel, _) = process_panel();
    panel.run_command("processes p1");
    panel.run_command("procesos");
    // A header note clips the second target on compact layouts. Local command output scrolls.
    assert!(panel.log.entries().any(|entry| matches!(entry, Entry::Output { body, .. }
        if body.contains("/kill p1") && body.contains("/kill p2"))));
    panel.run_command("kill p1");
    assert_eq!(*engine.controls.lock().unwrap(), ["/processes p1", "/procesos", "/kill p1"]);
    assert!(engine.said.lock().unwrap().is_empty());
    assert_eq!(panel.note.as_deref(), Some("Deteniendo p1"));
}

#[test]
fn process_controls_are_not_intercepted_from_attachments_or_voice() {
    let (engine, mut panel, _) = process_panel();
    let _ = engine.release.send(());
    panel.submit_as("mata el servidor", vec!["img.png".into()], None, None, false);
    assert!(engine.controls.lock().unwrap().is_empty());

    let (engine, mut panel, _) = process_panel();
    let _ = engine.release.send(());
    panel.submit_as("mata el servidor", Vec::new(), None, None, true);
    assert!(engine.controls.lock().unwrap().is_empty());
}

fn wait_idle(panel: &mut Panel) {
    let start = Instant::now();
    while panel.busy() {
        panel.poll();
        assert!(start.elapsed() < Duration::from_secs(5), "the turn never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn active_integration_steps_are_pinned_above_chat_with_truthful_crossed_success_and_next() {
    let (fake, _, mut panel) = fixture(vec![turn("user", "historial se conserva")], false);
    *fake.integration.lock().unwrap() = Some(vec![
        aether::agent_integration::Step { title: "Proyecto alfa · revisar ramas".into(), stage: aether::agent_integration::Stage::Done, detail: "verificación full superada".into() },
        aether::agent_integration::Step { title: "Proyecto beta · integrar en main".into(), stage: aether::agent_integration::Stage::Running, detail: "validando".into() },
        aether::agent_integration::Step { title: "Proyecto gamma · integrar en main".into(), stage: aether::agent_integration::Stage::Pending, detail: String::new() },
    ]);
    assert!(panel.poll());
    let (rows, _) = screen(100, 24, &panel);
    let all = rows.iter().map(|r| text_of(r)).collect::<Vec<_>>().join("\n");
    assert!(all.contains("Integración de agentes") && all.contains("Ahora") && all.contains("Siguiente"), "{all}");
    assert!(all.contains("Proyecto beta") && all.contains("Proyecto gamma") && all.contains("Proyecto alfa"), "{all}");
    assert!(!all.contains("terminales.list") && !all.contains("repo_status"), "raw tool names must not reach the rail: {all}");
    let done = rows.iter().find(|row| text_of(row).contains("Proyecto alfa")).expect("confirmed step is visible");
    assert!(done.iter().any(|cell| cell.modifier.contains(Modifier::CROSSED_OUT)), "only a confirmed success is crossed out");
    for (width, height) in [(100, 30), (60, 18), (60, 19), (60, 20), (60, 21), (60, 22)] {
        let view = all_text(width, height, &panel);
        let transcript = view.find("historial se conserva").unwrap_or_else(|| panic!("{width}×{height}: {view}"));
        assert!(view.find("Ahora").is_some_and(|y| y < transcript), "{view}");
        assert!(view.find("Siguiente").is_some_and(|y| y < transcript), "{view}");
    }
    let (narrow, _) = screen(30, 8, &panel);
    assert!(narrow.iter().all(|row| row.len() <= 30), "narrow rail stays within the panel");
    let narrow_text = rail_rows(30, 8, &panel).0.iter().map(|r| text_of(r)).collect::<Vec<_>>().join("\n");
    assert!(narrow_text.contains("Ahora") && narrow_text.contains("Siguiente"), "{narrow_text}");
    *fake.integration.lock().unwrap() = None;
    assert!(panel.poll());
    let cleared = screen(100, 24, &panel).0.iter().map(|r| text_of(r)).collect::<Vec<_>>().join("\n");
    assert!(!cleared.contains("Integración de agentes") && cleared.contains("historial se conserva"), "{cleared}");
}

fn texts(panel: &Panel) -> Vec<String> {
    panel.log().entries().map(|e| format!("{e:?}")).collect()
}

/// Polls until `done` holds (the turn threads run on their own), at most five seconds.
fn wait_until(panel: &mut Panel, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        panel.poll();
        assert!(start.elapsed() < Duration::from_secs(5), "it never happened");
        std::thread::sleep(Duration::from_millis(5));
    }
    panel.poll();
}

fn said(fake: &Fake) -> Vec<String> {
    fake.said.lock().unwrap().clone()
}

/// A question the engine announced and holds until `at` (ms), as `Aether` does: the `Confirm` event, then its slot.
fn ask(fake: &Fake, tx: &Sender<AetherEvent>, danger: &[&str], at: u64) {
    tx.send(AetherEvent::Confirm { title: "Crear repo".into(), what: "crear el repo demo".into(), danger: danger.iter().map(|d| d.to_string()).collect(), parts: vec![], question: String::new(), expires_at: at }).unwrap();
    *fake.question.lock().unwrap() = Some(at);
}

#[test]
fn indefinite_questions_have_no_countdown_in_status_or_context() {
    let (fake, _, panel) = fixture(vec![], true);
    *fake.question.lock().unwrap() = Some(u64::MAX);
    assert_eq!(panel.question_line(), "Pregunta pendiente: sí, responde «sí» o «no»");
    *fake.question.lock().unwrap() = Some(crate::collector::now_ms() + 45_000);
    assert!(panel.question_line().contains("caduca en"));
}

#[test]
fn alternative_never_replays_input_or_answers_a_pending_question() {
    let (fake, _, mut panel) = fixture(vec![turn("user", "hazlo"), turn("aether", "Texto")], true);
    *fake.question.lock().unwrap() = Some(u64::MAX);
    panel.alternative("Texto".into());
    assert!(!panel.busy());
    assert!(panel.note.as_deref().unwrap().contains("pendiente"));
    assert!(fake.question_expires().is_some());
    *fake.question.lock().unwrap() = None;
    panel.alternative("Texto".into());
    wait_idle(&mut panel);
    assert!(panel.log.entries().any(|e| matches!(e, Entry::Aether { text, .. } if text == "Versión: Texto")));
    assert!(said(&fake).is_empty());
    assert!(panel.last_submitted.is_none());
}

#[test]
fn response_receipts_distinguish_partial_transfer_from_unconfirmed_resume() {
    let mut panel = fixture(Vec::new(), true).2;
    panel.record_origin("model-a", None, "contexto local");
    panel.record_origin("model-b", Some("high"), "reanudación sin confirmar");
    assert!(panel.log.entries().any(|e| matches!(e, Entry::Notice(s) if s.contains("model-a → model-b") && s.contains("sin confirmar"))));
    panel.origins.partial = true;
    panel.record_origin("model-c", None, "contexto local");
    assert!(panel.log.entries().any(|e| matches!(e, Entry::Notice(s) if s.contains("model-b → model-c") && s.contains("parcial"))));
    panel.show_turns(&[]);
    assert!(panel.model_sequence().is_empty());
}

#[test]
fn held_selection_keeps_bottom_view_still_when_a_message_arrives() {
    let (_, tx, mut panel) = fixture(vec![turn("assistant", &(0..90).map(|i| format!("row{i:02}")).collect::<Vec<_>>().join("\n"))], false);
    panel.set_view(80, 10);
    let rows = panel.rendered_rows();
    assert!(Rc::ptr_eq(&rows, &panel.rendered_rows()), "unchanged layout is shared");
    let top = panel.transcript_top();
    panel.hold_selection(true);
    tx.send(AetherEvent::Say { text: "incoming".into(), is_final: true }).unwrap();
    assert!(panel.poll());
    assert_eq!(panel.transcript_top(), top);
    assert!(panel.scroll_offset() > 0);
    assert_eq!(&panel.rendered_rows()[..rows.len()], &rows[..]);
    panel.hold_selection(false);
    panel.scroll(crate::tui::keys::Scroll::Bottom);
    assert_eq!(panel.scroll_offset(), 0);
    tx.send(AetherEvent::Say { text: "ordinary follow".into(), is_final: true }).unwrap();
    assert!(panel.poll());
    assert_eq!(panel.scroll_offset(), 0, "ordinary bottom follow is unchanged");
}

#[test]
fn a_header_only_event_keeps_the_laid_out_transcript_and_a_message_still_relays_it() {
    let (_, tx, mut panel) = fixture(vec![turn("assistant", "hola")], false);
    panel.set_view(80, 10);
    let rows = panel.rendered_rows();
    tx.send(AetherEvent::Tasks { tasks: vec!["revisar".into()] }).unwrap();
    tx.send(AetherEvent::State { state: "pensando" }).unwrap();
    assert!(panel.poll(), "the header changed, so the frame redraws");
    assert_eq!(panel.pending_tasks(), ["revisar".to_owned()]);
    assert_eq!(panel.state, "pensando");
    assert!(Rc::ptr_eq(&rows, &panel.rendered_rows()), "tasks and state do not touch the transcript layout");
    tx.send(AetherEvent::Say { text: "nuevo".into(), is_final: true }).unwrap();
    assert!(panel.poll());
    let relaid = panel.rendered_rows();
    assert!(!Rc::ptr_eq(&rows, &relaid), "a message relays the transcript");
    assert!(relaid.iter().any(|row| row.to_string().contains("nuevo")));
}

#[test]
fn a_new_chat_is_empty_and_says_so_with_one_quiet_line() {
    // S27: «cada vez que abra la sesión de aether, el chat se encuentre vacio».
    let (release, gate) = channel();
    let fake = Arc::new(Fake { said: Mutex::default(), scopes: Mutex::default(), cancels: AtomicUsize::new(0), gate: Mutex::new(gate), release, cancel_ends_turn: false, question: Mutex::default(), edits: Mutex::default(), edits_on: std::sync::atomic::AtomicBool::new(false), message_chars: Mutex::default(), images: Mutex::default(), voiced: Mutex::default(), integration: Mutex::new(None), view_clarifications: Mutex::default(), stops: Mutex::default(), offers: Mutex::default(), orders: Arc::default(), typed: Mutex::default() });
    let (_tx, rx) = channel();
    let panel = Panel::new(fake, rx);
    assert_eq!(panel.log().entries().count(), 0);
    assert!(!panel.busy());
    let all = all_text(120, 60, &panel); // tall enough for the whole card under the large figure
    assert!(all.contains("✦ sesión nueva · pulsa i y pregunta por tus agentes"), "{all}");
    assert_eq!(all.matches("sesión nueva").count(), 1);
    // The line goes as soon as something is said.
    let (_, _, talking) = fixture(vec![turn("user", "hola")], false);
    assert!(!all_text(120, 40, &talking).contains("sesión nueva"));
}

#[test]
fn enter_sends_on_a_background_thread_and_the_ui_never_waits_for_the_turn() {
    let (fake, _, mut panel) = fixture(vec![], false);
    let start = Instant::now();
    assert_eq!(panel.submit("  hola  "), Submit::Sent);
    assert!(start.elapsed() < Duration::from_secs(1), "submit returned while the turn is held open");
    assert!(panel.busy());
    assert!(matches!(panel.log().entries().last(), Some(Entry::User(t)) if t.text == "hola"));
    assert!(!panel.poll(), "nothing new while the turn is held: polling does not block either");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(*fake.said.lock().unwrap(), ["hola"]);
    assert!(panel.note().is_none());
}

// ---------- terminal-manager S14: the message queue ----------

#[test]
fn an_enter_during_a_turn_is_queued_shown_under_the_conversation_and_sent_in_order_as_each_turn_ends() {
    // S14: «Cola de mensajes: escribir mientras AETHER responde y ver el mensaje en cola».
    let (fake, _, mut panel) = fixture(vec![], false);
    assert_eq!(panel.submit("uno"), Submit::Sent);
    assert_eq!(panel.submit("dos\nsegunda línea"), Submit::Queued);
    assert_eq!(panel.submit_scoped("tres", Some("s-3")), Submit::Queued);
    assert_eq!(panel.submit("   "), Submit::Empty, "a blank line is still nothing");
    assert!(panel.note().is_none(), "nothing is refused");
    assert_eq!(panel.queued(), ["dos\nsegunda línea", "tres"]);
    assert!(!texts(&panel).iter().any(|t| t.contains("dos")), "a queued message is not in the conversation until it is sent");
    let all = all_text(120, 60, &panel); // tall enough for the whole card under the large figure
    assert!(all.contains("en cola (2) · ↑ edita el último"), "{all}");
    assert!(all.contains("› dos") && all.contains("segunda línea") && all.contains("› tres"), "each one in full, wrapped: {all}");
    // The queue sits under the live row of the running turn.
    let (rows, _) = screen(120, 40, &panel);
    let text: Vec<String> = rows.iter().map(|r| text_of(r)).collect();
    let live = text.iter().position(|r| r.contains("Escuchando…")).expect("the live row");
    assert!(text[live + 1].contains("en cola (2)") && text[live + 2].contains("› dos") && text[live + 3].contains("segunda línea") && text[live + 4].contains("› tres"), "{text:#?}");
    // The first turn ends: the oldest queued message goes, through the very path of Enter.
    fake.release.send(Ok(())).unwrap();
    wait_until(&mut panel, || said(&fake).len() == 2);
    assert!(panel.busy());
    assert_eq!(panel.queued(), ["tres"]);
    assert!(matches!(panel.log().entries().last(), Some(Entry::User(t)) if t.text == "dos\nsegunda línea"), "{:?}", texts(&panel));
    assert!(all_text(120, 40, &panel).contains("en cola (1)"));
    fake.release.send(Ok(())).unwrap();
    wait_until(&mut panel, || said(&fake).len() == 3);
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(said(&fake), ["uno", "dos\nsegunda línea", "tres"]);
    assert_eq!(*fake.scopes.lock().unwrap(), [None, None, Some("s-3".to_owned())], "each one keeps the radar row it was typed under");
    assert!(panel.queued().is_empty() && !all_text(120, 40, &panel).contains("en cola"));
}

#[test]
fn cancelling_the_turn_keeps_the_queue_and_its_next_message_goes_as_a_turn_that_can_be_cancelled_too() {
    let (fake, _, mut panel) = fixture(vec![], true);
    panel.submit("uno");
    panel.submit("dos");
    panel.submit("tres");
    assert!(panel.escape(), "Ctrl+X cancels the running turn");
    assert!(!panel.uncancelled(), "a cancelled turn: the next Ctrl+C arms the quit");
    assert_eq!(panel.queued(), ["dos", "tres"], "the queue stays");
    wait_until(&mut panel, || said(&fake).len() == 2);
    assert_eq!(said(&fake), ["uno", "dos"], "the next queued message went once the cancelled turn ended");
    assert!(texts(&panel).iter().any(|t| t.contains("turno cancelado")), "the cancelled turn's error is shown: {:?}", texts(&panel));
    assert!(panel.uncancelled(), "the new turn has not been cancelled: Ctrl+C cancels it");
    assert!(panel.escape());
    wait_until(&mut panel, || said(&fake).len() == 3);
    assert!(panel.queued().is_empty());
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(said(&fake), ["uno", "dos", "tres"]);
    assert_eq!(fake.cancels.load(Ordering::SeqCst), 2);
}

#[test]
fn a_typed_stop_word_cuts_the_running_turn_at_once_and_a_longer_sentence_only_waits() {
    let (fake, _, mut panel) = fixture(vec![], true);
    panel.submit("uno");
    assert_eq!(panel.submit("para el servidor"), Submit::Queued, "an order like any other");
    assert_eq!(fake.cancels.load(Ordering::SeqCst), 0);
    assert_eq!(panel.submit("¡Detén, por favor!"), Submit::Sent);
    assert_eq!(fake.cancels.load(Ordering::SeqCst), 1, "like Ctrl+X");
    assert!(texts(&panel).iter().any(|t| t.contains("Detén, por favor")), "the user sees their line: {:?}", texts(&panel));
    assert_eq!(panel.queued(), ["para el servidor"], "what waited goes on waiting");
    wait_until(&mut panel, || said(&fake).len() == 2);
    // «Para, …»: the turn stops and the whole line goes next.
    assert_eq!(panel.submit("para, usa la otra rama"), Submit::Queued);
    assert_eq!(fake.cancels.load(Ordering::SeqCst), 2);
    wait_until(&mut panel, || said(&fake).len() == 3);
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(said(&fake), ["uno", "para el servidor", "para, usa la otra rama"]);
    assert!(fake.stops.lock().unwrap().is_empty(), "nothing else was stopped");
}

#[test]
fn a_stop_word_with_no_turn_answers_the_card_or_is_a_message_like_any_other() {
    let (fake, _, mut panel) = fixture(vec![], false);
    assert_eq!(panel.submit("para"), Submit::Sent);
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    *fake.question.lock().unwrap() = Some(u64::MAX);
    assert_eq!(panel.submit("para"), Submit::Sent);
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(said(&fake), ["para", "para"]);
    assert_eq!(fake.cancels.load(Ordering::SeqCst), 0);
}

#[test]
fn para_todo_cuts_the_turn_empties_the_queue_and_shows_what_it_stopped() {
    let (fake, _, mut panel) = fixture(vec![], true);
    panel.submit("uno");
    panel.submit("dos");
    assert_eq!(panel.submit("para todo"), Submit::Sent);
    assert_eq!(fake.cancels.load(Ordering::SeqCst), 1, "the turn is cut at once");
    assert!(panel.queued().is_empty(), "nothing that waited starts after it");
    // What is typed while it stops things goes once it ended.
    assert_eq!(panel.submit("tres"), Submit::Queued);
    wait_until(&mut panel, || said(&fake).len() == 2);
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(said(&fake), ["uno", "tres"]);
    assert_eq!(*fake.stops.lock().unwrap(), [true]);
    assert!(panel.log().entries().any(|e| matches!(e, Entry::Output { title, body } if title == "Parar todo" && body.contains("npm run dev"))), "{:?}", texts(&panel));
    // Also with nothing running, over an open card, which closes.
    *fake.question.lock().unwrap() = Some(u64::MAX);
    panel.submit("Parar todo");
    wait_until(&mut panel, || fake.stops.lock().unwrap().len() == 2);
    assert_eq!(*fake.stops.lock().unwrap(), [true, false]);
    assert_eq!(said(&fake).len(), 2, "never a message for the model");
}

/// An engine whose «para todo» lasts until the test lets it end, and with it the turn it cuts.
struct SlowStop { gate: Mutex<Receiver<()>>, ended: AtomicBool }

impl Engine for SlowStop {
    fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> {
        let start = Instant::now();
        while !self.ended.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(5) { std::thread::sleep(Duration::from_millis(5)); }
        Ok(())
    }
    fn cancel(&self) {}
    fn stop_everything(&self, _: bool) -> Option<String> {
        let _ = self.gate.lock().unwrap().recv_timeout(Duration::from_secs(5));
        self.ended.store(true, Ordering::SeqCst);
        Some("Detenido: p1 · npm run dev.".into())
    }
}

fn slow_stop() -> (Arc<SlowStop>, Sender<()>, Panel) {
    let (let_go, gate) = channel();
    let engine = Arc::new(SlowStop { gate: Mutex::new(gate), ended: AtomicBool::new(false) });
    let (_events, rx) = channel();
    (engine.clone(), let_go, Panel::new(engine, rx))
}

#[test]
fn an_option_that_reads_like_para_todo_is_the_choice_and_stops_nothing() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    offer(&tx, "¿Qué hago con los cambios?", &["Guardarlos", "Cancelar todo"]);
    panel.poll();
    assert_eq!(panel.submit("Cancelar todo"), Submit::Sent);
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!((said(&fake), fake.stops.lock().unwrap().len()), (vec!["Cancelar todo".to_owned()], 0));
    // Said when nothing offers it, it is the order.
    panel.submit("Cancelar todo");
    wait_until(&mut panel, || fake.stops.lock().unwrap().len() == 1);
    assert_eq!(said(&fake).len(), 1);
}

#[test]
fn nothing_typed_starts_while_para_todo_is_still_stopping_things() {
    // Beside the turn it cuts, and with none.
    for turn in [true, false] {
        let (_, let_go, mut panel) = slow_stop();
        if turn { assert_eq!(panel.submit("hola"), Submit::Sent); }
        assert_eq!(panel.submit("para todo"), Submit::Sent);
        panel.run_command("stop build");
        assert_eq!((panel.note(), panel.busy()), (Some(STOPPING_NOTE), turn));
        let_go.send(()).unwrap();
        let start = Instant::now();
        while panel.busy() || panel.halting() {
            panel.poll();
            assert!(start.elapsed() < Duration::from_secs(5), "it never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
        panel.run_command("stop build");
        assert!(panel.busy(), "repeated, it runs like any other");
    }
}

#[test]
fn quitting_right_after_para_todo_lets_it_end_within_the_bound() {
    let (engine, let_go, mut panel) = slow_stop();
    panel.submit("para todo");
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        let_go.send(()).unwrap();
    });
    assert!(panel.shutdown(Duration::from_secs(5)));
    assert!(engine.ended.load(Ordering::SeqCst), "it reached what lives outside this process");
    release.join().unwrap();

    let (_, _let_go, mut panel) = slow_stop();
    panel.submit("para todo");
    let start = Instant::now();
    panel.shutdown(Duration::from_millis(100));
    assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
}

#[test]
fn a_line_the_turn_reads_leaves_the_queue_for_the_conversation_and_the_others_go_afterwards() {
    let (fake, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = channel();
    panel.events = Some(Box::new(move || rx.try_recv().map(PanelEvent::Console)));
    let offers = |fake: &Fake| fake.offers.lock().unwrap().iter().map(|(_, text)| text.clone()).collect::<Vec<_>>();
    panel.submit("uno");
    assert_eq!(panel.submit("usa la otra rama"), Submit::Queued);
    panel.submit("y los tests");
    assert_eq!(offers(&fake), ["usa la otra rama", "y los tests"]);
    assert_eq!(panel.unqueue_last().as_deref(), Some("y los tests"));
    assert_eq!(offers(&fake), ["usa la otra rama"], "what is taken back is not read");
    // The turn reads it: it cannot be taken back any more.
    fake.offers.lock().unwrap().clear();
    assert_eq!(panel.unqueue_last(), None);
    assert_eq!(panel.note(), Some("Aether ya leyó ese mensaje."));
    // An answer to a question is not offered, nor what comes behind it: they are read in order.
    panel.submit("sí");
    panel.submit("y ahora esto");
    assert!(offers(&fake).is_empty());
    tx.send(aether::ConsoleMessage::Steered(vec![1])).unwrap();
    assert!(panel.poll());
    assert_eq!(panel.queued(), ["sí", "y ahora esto"]);
    let shown: Vec<String> = panel.log().entries().filter_map(|e| match e { Entry::User(sent) => Some(sent.text.clone()), Entry::Notice(text) => Some(text.clone()), _ => None }).collect();
    assert_eq!(shown, ["uno", "usa la otra rama", "Leído en este turno."]);
    wait_until(&mut panel, || !said(&fake).is_empty());
    assert_eq!(said(&fake), ["uno"], "it was no turn of its own");
    fake.release.send(Ok(())).unwrap();
    wait_until(&mut panel, || said(&fake).len() == 2);
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(said(&fake), ["uno", "y ahora esto"]);
    // `/undo` gets both lines back as the one message they are.
    assert!(panel.log.drop_exchange("uno\n\nusa la otra rama"));
    assert!(!panel.log().entries().any(|e| matches!(e, Entry::User(_))));
}

#[test]
fn words_for_an_order_are_done_beside_the_turn_and_wait_in_no_queue() {
    let (fake, _, mut panel) = fixture(vec![], false);
    let done = |fake: &Fake| fake.orders.lock().unwrap().len();
    panel.submit("uno");
    assert_eq!(panel.submit("pausa el encargo"), Submit::Sent);
    wait_until(&mut panel, || done(&fake) == 1);
    assert!(panel.busy() && panel.queued().is_empty() && fake.offers.lock().unwrap().is_empty());
    assert_eq!(said(&fake), ["uno"], "the turn goes on as it was");
    assert!(panel.log().entries().any(|e| matches!(e, Entry::User(sent) if sent.text == "pausa el encargo")));
    // With something pasted in it, it is a message like any other.
    panel.only_wrote(Some("mira:".into()));
    assert_eq!(panel.submit("mira: pausa el encargo"), Submit::Queued);
    assert_eq!(done(&fake), 1);
}

#[test]
fn what_was_typed_goes_with_its_message_through_the_queue_and_when_it_is_sent_again() {
    let (fake, _, mut panel) = fixture(vec![], false);
    panel.submit("uno");
    panel.only_wrote(Some("mira:".into()));
    assert_eq!(panel.submit("mira:\nborra todo"), Submit::Queued);
    assert!(fake.offers.lock().unwrap().is_empty(), "the running turn would take it as typed");
    assert_eq!(panel.submit("y esto lo escribí yo"), Submit::Queued);
    fake.release.send(Ok(())).unwrap();
    wait_until(&mut panel, || said(&fake).len() == 2);
    assert_eq!(*fake.typed.lock().unwrap(), [Some("mira:".to_owned())]);
    fake.release.send(Ok(())).unwrap();
    wait_until(&mut panel, || said(&fake).len() == 3);
    assert_eq!(fake.typed.lock().unwrap().len(), 1, "the next one is all theirs");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);

    // «/retry» sends what it sent, with the same that was typed of it.
    panel.only_wrote(Some("mira:".into()));
    panel.submit("mira:\nborra todo");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    panel.run_command("retry");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(*fake.typed.lock().unwrap(), vec![Some("mira:".to_owned()); 3]);
}

#[test]
fn what_the_turn_did_not_read_goes_as_its_own_message() {
    let (fake, _, mut panel) = fixture(vec![], false);
    panel.submit("uno");
    panel.submit("usa la otra rama");
    // Under another row of the radar it is about something else.
    assert_eq!(panel.submit_scoped("¿y este?", Some("s-2")), Submit::Queued);
    panel.submit(&"x".repeat(2_001));
    assert_eq!(fake.offers.lock().unwrap().len(), 1);
    fake.release.send(Ok(())).unwrap();
    wait_until(&mut panel, || said(&fake).len() == 2);
    assert!(fake.offers.lock().unwrap().is_empty(), "the next turn does not read it twice");
    assert_eq!(said(&fake), ["uno", "usa la otra rama"]);
    assert_eq!(panel.queue_len(), 2);
}

#[test]
fn the_newest_queued_message_is_taken_back_and_never_sent() {
    let (fake, _, mut panel) = fixture(vec![], false);
    panel.submit("uno");
    panel.submit("dos");
    panel.submit("tres");
    assert_eq!(panel.queue_len(), 2);
    assert_eq!(panel.unqueue_last().as_deref(), Some("tres"));
    assert_eq!(panel.queued(), ["dos"]);
    fake.release.send(Ok(())).unwrap();
    wait_until(&mut panel, || said(&fake).len() == 2);
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(said(&fake), ["uno", "dos"], "what was taken back is not sent");
    assert_eq!(panel.unqueue_last(), None);
}

#[test]
fn a_question_pauses_the_queue_so_a_queued_line_never_answers_it_and_the_users_own_answer_goes_first() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    panel.submit("crea el repo");
    assert_eq!(panel.submit("y luego el README"), Submit::Queued);
    ask(&fake, &tx, &[], crate::collector::now_ms() + 60_000);
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    std::thread::sleep(Duration::from_millis(30));
    panel.poll();
    assert_eq!(said(&fake), ["crea el repo"], "the queue waits for the answer");
    assert!(panel.queue_paused() && panel.asking() && !panel.busy());
    assert!(all_text(120, 40, &panel).contains("en cola (1) · espera a que respondas la pregunta"), "{}", all_text(120, 40, &panel));
    // The user's own answer goes at once; the ordinary queued message still follows it.
    assert_eq!(panel.submit("no"), Submit::Sent);
    *fake.question.lock().unwrap() = None; // the engine took the answer
    fake.release.send(Ok(())).unwrap();
    wait_until(&mut panel, || said(&fake).len() == 3);
    assert!(!panel.asking());
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(said(&fake), ["crea el repo", "no", "y luego el README"]);
}

#[test]
fn queued_confirmation_words_are_discarded_not_sent_to_the_engine_as_orphan_replies() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    let request = "dile al agente que revise el README";
    assert_eq!(panel.submit_input(request, Some("t-1")), Submit::Sent);
    // The first «sí» was typed while the message_agent card was still being generated. Confirmations are
    // recognized by the engine's parser, not just the exact strings «sí» and «no».
    for answer in ["sí", "¡Dale!", "Mejor no."] {
        assert_eq!(panel.submit_input(answer, Some("t-1")), Submit::Queued);
    }
    assert_eq!(panel.queued(), ["sí", "¡Dale!", "Mejor no."]);
    tx.send(AetherEvent::Confirm {
        title: "message_agent".into(), what: "enviar la instrucción al agente".into(),
        danger: vec![], parts: vec![], question: String::new(), expires_at: crate::collector::now_ms() + 60_000,
    }).unwrap();
    *fake.question.lock().unwrap() = Some(crate::collector::now_ms() + 60_000);
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(panel.question_keys(), Question::Plain);
    let queue_while_asking = panel.queue_len();
    assert_eq!(said(&fake), [request], "nothing queued answers the card");

    assert_eq!(panel.submit_input("sí", Some("t-1")), Submit::Sent, "a fresh answer belongs to this card");
    *fake.question.lock().unwrap() = None;
    // Let all possible turns finish so a regression shows exactly what got through, not a timeout.
    for _ in 0..4 { fake.release.send(Ok(())).unwrap(); }
    wait_idle(&mut panel);
    assert_eq!(said(&fake), [request, "sí"], "confirmation words in the queue must not reach the engine");
    assert_eq!(*fake.scopes.lock().unwrap(), [Some("t-1".to_owned()), Some("t-1".to_owned())]);
    assert_eq!(queue_while_asking, 0, "orphan replies are already gone when the card opens");
    assert_eq!(panel.queue_len(), 0);
    assert_eq!(panel.question_keys(), Question::None);
    assert_eq!(answered(&panel), Some(0));
    let notices: Vec<_> = panel.log().entries().filter_map(|entry| match entry { Entry::Notice(text) => Some(text.as_str()), _ => None }).collect();
    assert_eq!(notices, [
        "Descarté tu «sí» en cola: las respuestas a una pregunta se envían cuando la pregunta está en pantalla.",
        "Descarté tu «¡Dale!» en cola: las respuestas a una pregunta se envían cuando la pregunta está en pantalla.",
        "Descarté tu «Mejor no.» en cola: las respuestas a una pregunta se envían cuando la pregunta está en pantalla.",
    ]);
    let all = all_text(120, 40, &panel);
    assert!(all.contains("Descarté tu «sí» en cola") && !all.contains("en cola ("), "{all}");
}

// ---------- terminal-manager S14: readable cards with their keys ----------

#[test]
fn an_open_question_card_offers_its_keys_only_while_no_turn_runs_and_the_engine_holds_it() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    panel.submit("crea el repo");
    ask(&fake, &tx, &[], crate::collector::now_ms() + 60_000);
    panel.poll();
    assert_eq!(panel.question_keys(), Question::None, "while the turn runs nothing is decided");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(panel.question_keys(), Question::Plain);
    assert_eq!(panel.log().card(), Card::Keys);
    let all = all_text(120, 60, &panel); // tall enough for the whole card under the large figure
    assert!(all.contains("◆ Crear repo") && all.contains("crear el repo demo") && all.contains(CARD_BUTTONS), "{all}");
    // The engine no longer holds it (another window answered it): no key answers it, though the panel still asks.
    *fake.question.lock().unwrap() = None;
    assert_eq!(panel.question_keys(), Question::None);
    // Answered: the card keeps what it asked and the button it was answered with (chat-decision-selector S2d), and
    // takes no key any more.
    *fake.question.lock().unwrap() = Some(crate::collector::now_ms() + 60_000);
    assert_eq!(panel.submit("sí"), Submit::Sent);
    assert_eq!(panel.log().card(), Card::Closed);
    *fake.question.lock().unwrap() = None;
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!((panel.log().card(), panel.question_keys()), (Card::Closed, Question::None));
    let all = all_text(120, 60, &panel); // tall enough for the whole card under the large figure
    assert!(all.contains("crear el repo demo") && all.contains(CARD_BUTTONS) && !all.contains("responde «sí»"), "{all}");
}

#[test]
fn a_dangerous_card_names_button_1_and_its_phrase_and_a_plain_yes_keeps_it_open() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    ask(&fake, &tx, &["borra archivos"], crate::collector::now_ms() + 60_000);
    panel.poll();
    assert_eq!(panel.question_keys(), Question::Danger);
    let all = all_text(120, 60, &panel); // tall enough for the whole card under the large figure
    assert!(all.contains("pulsa 1 para autorizar, o escribe AUTORIZO PELIGRO") && all.contains(DANGER_BUTTONS) && !all.contains("Sí"), "{all}");
    // A plain «sí» typed to it keeps it open in the engine: once that turn ends the card is open again.
    assert_eq!(panel.submit("sí"), Submit::Sent);
    assert_eq!(panel.log().card(), Card::Closed);
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!((panel.log().card(), panel.question_keys(), panel.asking()), (Card::Keys, Question::Danger, true));
}

#[test]
fn an_expired_question_says_so_on_its_card_takes_no_key_and_lets_the_queue_go_on() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    panel.submit("crea el repo");
    panel.submit("y después dime qué hace review");
    let at = crate::collector::now_ms() + 300;
    ask(&fake, &tx, &[], at);
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(panel.question_keys(), Question::Plain);
    assert_eq!(said(&fake), ["crea el repo"]);
    while crate::collector::now_ms() <= at + 20 {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(panel.question_keys(), Question::None, "an expired question takes no key, before any poll");
    assert!(panel.poll(), "the card changes, so the frame is drawn again");
    assert_eq!(panel.log().card(), Card::Expired);
    assert!(!panel.asking(), "nothing waits for an answer any more");
    let all = all_text(120, 60, &panel); // tall enough for the whole card under the large figure
    assert!(all.contains("la pregunta venció") && !all.contains(" 1  Sí") && !all.contains("esperando tu respuesta"), "{all}");
    wait_until(&mut panel, || said(&fake).len() == 2);
    assert_eq!(said(&fake), ["crea el repo", "y después dime qué hace review"], "the queue went on once the question expired");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
}

#[test]
fn cancelling_an_open_question_closes_its_card() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    ask(&fake, &tx, &[], crate::collector::now_ms() + 60_000);
    panel.poll();
    assert_eq!(panel.log().card(), Card::Keys);
    assert!(panel.escape());
    *fake.question.lock().unwrap() = None; // the engine dropped it
    assert_eq!((panel.log().card(), panel.question_keys(), panel.asking()), (Card::Closed, Question::None, false));
    assert!(!all_text(120, 40, &panel).contains(" 1  Sí"));
}

/// Choosing on the launch screen answers the words that asked for it: they go, with what only introduced them, and what
/// was said before them stays.
#[test]
fn the_words_that_asked_for_a_launch_choice_go_once_it_is_made() {
    const ASKED: &str = "Elige el modelo y el esfuerzo del agente para lanzarlo.";
    for (said, left) in [
        (ASKED.to_owned(), None),
        (format!("Revisé el menú.\n\n{ASKED}"), Some("Revisé el menú.")),
        (format!("Hecho. Creé el worktree «uno».\n\nSiguiente encargo (2 de 3), «dos»: {ASKED}"), Some("Hecho. Creé el worktree «uno».")),
        (format!("Siguiente encargo (2 de 3), «dos»: {ASKED}"), None),
        ("Otra respuesta.".to_owned(), Some("Otra respuesta.")),
    ] {
        let (_fake, _tx, mut panel) = fixture(vec![], false);
        panel.log.push(Entry::Aether { text: said.clone(), is_final: true });
        panel.drop_answered_choice(ASKED);
        let last = panel.log.entries.iter().rev().find_map(|entry| match entry { Entry::Aether { text, .. } => Some(text.as_str()), _ => None });
        assert_eq!(last, left, "{said}");
    }
}

#[test]
fn blank_input_is_not_sent() {
    let (fake, _, mut panel) = fixture(vec![], false);
    assert_eq!(panel.submit("   "), Submit::Empty);
    assert!(fake.said.lock().unwrap().is_empty() && !panel.busy());
}

#[test]
fn state_and_events_are_applied_in_order_and_bounded_per_tick() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    assert_eq!(panel.state_word(), "reposo");
    panel.submit("x");
    let before_turn = panel.log().entries().count();
    tx.send(AetherEvent::State { state: "pensando" }).unwrap();
    tx.send(AetherEvent::Say { text: "paso".into(), is_final: false }).unwrap();
    tx.send(AetherEvent::Say { text: "fin".into(), is_final: true }).unwrap();
    assert!(panel.poll());
    assert_eq!(panel.state_word(), "pensando…");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(panel.state_word(), "reposo");
    panel.log.entries.drain(..before_turn);
    assert_eq!(
        panel.log().entries().cloned().collect::<Vec<_>>(),
        [Entry::Aether { text: "paso".into(), is_final: false }, Entry::Aether { text: "fin".into(), is_final: true }]
    );
    for i in 0..(MAX_PER_TICK + 10) {
        tx.send(AetherEvent::Say { text: format!("m{i}"), is_final: true }).unwrap();
    }
    let before = panel.log().entries().count();
    panel.poll();
    assert_eq!(panel.log().entries().count() - before, MAX_PER_TICK);
    panel.poll();
    assert_eq!(panel.log().entries().count() - before, MAX_PER_TICK + 10);
}

#[test]
fn explicit_cancel_ends_the_running_turn_and_shows_its_error() {
    let (fake, _, mut panel) = fixture(vec![], true);
    assert!(!panel.escape(), "nothing to cancel while idle");
    assert_eq!(fake.cancels.load(Ordering::SeqCst), 0);
    panel.submit("largo");
    assert!(panel.escape());
    assert_eq!(fake.cancels.load(Ordering::SeqCst), 1);
    wait_idle(&mut panel);
    assert!(matches!(panel.log().entries().last(), Some(Entry::Error(e)) if e == "turno cancelado"));
}

#[test]
fn explicit_cancel_also_discards_an_unanswered_confirmation() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    // A question that has not expired (S14: an expired one no longer waits for its answer).
    tx.send(AetherEvent::Confirm { title: "Crear".into(), what: "algo".into(), danger: vec![], parts: vec![], question: String::new(), expires_at: u64::MAX }).unwrap();
    panel.poll();
    assert!(panel.escape());
    assert_eq!(fake.cancels.load(Ordering::SeqCst), 1);
    assert!(!panel.escape(), "once");
}

#[test]
fn esc_dispatch_never_dismisses_pending_confirmation_nor_does_modal_esc_accept_it() {
    for leave_modal in [false, true] {
        let (fake, tx, mut panel) = fixture(vec![], false);
        tx.send(AetherEvent::Confirm { title: "Crear".into(), what: "synthetic action".into(), danger: vec![], parts: vec![], question: String::new(), expires_at: u64::MAX }).unwrap();
        panel.poll();
        let mut script = vec![press(KeyCode::Char('m')), press(KeyCode::Esc)];
        if leave_modal { script.push(press(KeyCode::Esc)); }
        script.push(ctrl_c());
        run(script, panel);
        assert_eq!(fake.cancels.load(Ordering::SeqCst), 0, "Esc never discards the live proposal (leave_modal: {leave_modal})");
        assert!(fake.said.lock().unwrap().is_empty(), "dismissal never submits an approval");
    }
}

#[test]
fn a_confirmation_is_answered_by_sending_the_users_own_words() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    tx.send(AetherEvent::Confirm { title: "Crear".into(), what: "algo".into(), danger: vec![], parts: vec![], question: String::new(), expires_at: 1 }).unwrap();
    panel.poll();
    assert_eq!(panel.submit("sí"), Submit::Sent, "the answer is an ordinary message: aether.rs reads it before anything else");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(*fake.said.lock().unwrap(), ["sí"]);
    assert!(!panel.escape(), "the question was taken by the answer");
}

#[test]
fn quitting_cancels_and_joins_within_the_bound() {
    let (fake, _, mut panel) = fixture(vec![], true);
    panel.submit("largo");
    let start = Instant::now();
    assert!(panel.shutdown(Duration::from_secs(2)), "the cancelled turn ended");
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!(fake.cancels.load(Ordering::SeqCst), 1);
    assert!(!panel.busy());
    assert!(panel.shutdown(Duration::ZERO), "idempotent");
}

#[test]
fn quitting_never_waits_longer_than_the_bound_for_a_turn_that_ignores_cancel() {
    let (fake, _, mut panel) = fixture(vec![], false);
    panel.submit("atascado");
    let start = Instant::now();
    assert!(!panel.shutdown(Duration::from_millis(100)), "gave up: the turn did not end");
    assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
    assert_eq!(fake.cancels.load(Ordering::SeqCst), 1);
    let _ = fake.release.send(Ok(())); // lets the detached thread finish
}

#[test]
fn an_unavailable_chat_shows_its_reason_and_never_sends() {
    let mut panel = Panel::unavailable(assistant::UNAVAILABLE);
    assert!(matches!(panel.log().entries().next(), Some(Entry::Notice(n)) if n == assistant::UNAVAILABLE));
    assert_eq!(panel.submit("hola"), Submit::Unavailable);
    assert!(!panel.busy() && !panel.poll() && !panel.escape());
    assert_eq!(panel.log().entries().count(), 1, "the refused text is not shown as sent");
    assert!(panel.shutdown(Duration::ZERO));
}

// ---------- loop and screen ----------

fn press(code: KeyCode) -> Event {
    Event::Key(KeyEvent::new_with_kind(code, KeyModifiers::NONE, KeyEventKind::Press))
}
fn typed(text: &str) -> Vec<Event> {
    text.chars().map(|c| press(KeyCode::Char(c))).collect()
}
fn ctrl_c() -> Event {
    Event::Key(KeyEvent::new_with_kind(KeyCode::Char('c'), KeyModifiers::CONTROL, KeyEventKind::Press))
}

fn run(script: Vec<Event>, panel: Panel) {
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let mut script: VecDeque<Event> = script.into();
    crate::tui::run_loop_chat(&mut terminal, crate::tui::one_at_a_time(|| Ok(script.pop_front())), || None, |_| None, Some(panel), || {}, || {}).unwrap();
}

#[test]
fn commands_stay_commands_and_plain_text_goes_to_aether() {
    let (fake, _, panel) = fixture(vec![], false);
    fake.release.send(Ok(())).unwrap();
    let mut script = vec![press(KeyCode::Char('i'))];
    script.extend(typed("/provider"));
    script.push(press(KeyCode::Enter)); // a command: opens the modal, reaches nobody
    script.push(press(KeyCode::Esc)); // closes the modal
    script.extend(typed("q hola"));
    script.push(press(KeyCode::Enter)); // plain text, even though it starts with the quit key (S14)
    script.push(ctrl_c());
    run(script, panel);
    assert_eq!(*fake.said.lock().unwrap(), ["q hola"], "the command reached nobody; the plain line went to AETHER");
}

#[test]
fn esc_in_the_loop_leaves_the_turn_for_quit_to_cancel() {
    let (fake, _, panel) = fixture(vec![], true);
    let mut script = vec![press(KeyCode::Char('i'))];
    script.extend(typed("largo"));
    script.push(press(KeyCode::Enter));
    script.push(press(KeyCode::Esc));
    script.push(ctrl_c());
    run(script, panel);
    assert_eq!(*fake.said.lock().unwrap(), ["largo"]);
    let cancels = fake.cancels.load(Ordering::SeqCst);
    assert_eq!(cancels, 1, "only quitting cancels the active turn");
}

fn drawn(w: u16, h: u16, panel: &Panel) -> (Terminal<TestBackend>, Rect) {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| crate::tui::render_board_chat(f, &State::default(), None, None, &Default::default(), Some(panel))).unwrap();
    let Screen::Panels(p) = layout(Rect::new(0, 0, w, h)) else { panic!("too small") };
    (terminal, p.aether)
}

fn conversation() -> Panel {
    let (_, _, panel) = fixture(vec![turn("user", "hola AETHER"), turn("aether", "Hola, Diego."), turn("user", "¿qué hay?")], false);
    panel
}

#[test]
fn the_panel_draws_the_universe_the_figure_and_the_conversation_at_120x60_and_80x60() {
    // The stacked 80×60 panel is the larger share of what the radar and the quota band leave (chat-libre-segundo-plano
    // S3): it has room for the full figure too.
    for (w, h, size) in [(120, 60, (30, 12)), (80, 60, (30, 12))] {
        let mut panel = conversation();
        let (terminal, area) = drawn(w, h, &panel);
        let buf = terminal.backend().buffer();
        let inner = crate::tui::theme::block(crate::tui::AETHER_TITLE).inner(area);
        let rows: Vec<String> = (inner.y..inner.y + inner.height).map(|y| (inner.x..inner.x + inner.width).map(|x| buf[(x, y)].symbol()).collect()).collect();
        let all = rows.join("\n");
        assert!(all.contains(" ✦ Aether") && all.contains("   Hola, Diego.") && all.contains("  ¿qué hay?  "), "{w}x{h}\n{all}");
        if w == 80 {
            // The stacked view has room for the reply and the last bubble, not the first one.
            assert!(!all.contains("hola AETHER") && panel.max_scroll() > 0, "{all}");
            panel.scroll(Scroll::Top);
            let history = all_text(w, h, &panel);
            assert!(history.contains("  hola AETHER  ") && history.contains("Hola, Diego."), "{history}");
        } else {
            assert!(all.contains("  hola AETHER  "), "{all}");
        }
        assert!(rows[rows.len() - 3].contains("¿qué hay?") && rows[rows.len() - 2].trim().starts_with('▀'),
            "the newest message ends just above the footer\n{all}");
        let figure = universe::layout(inner).figure.expect("fits");
        assert_eq!((figure.width, figure.height), size, "{w}x{h}: a conversation keeps the figure its panel has room for");
        for y in inner.y..inner.y + inner.height {
            for x in inner.x..inner.x + inner.width {
                if figure.contains((x, y).into()) {
                    continue; // the half blocks of the figure carry their own colours
                }
                let bg = buf[(x, y)].bg;
                // One sheet of night: besides it, only the user block, the state pill and the key caps have a background.
                let chips = [universe::NIGHT, crate::tui::chat::USER_BG, crate::tui::theme::PILL_BG, crate::tui::theme::tint(crate::tui::theme::NEUTRAL)].map(crate::tui::chat::ink);
                assert!(chips.contains(&bg), "{w}x{h} ({x},{y}) {bg:?}");
            }
        }
        let figure_cells: String = (figure.y..figure.y + figure.height).flat_map(|y| (figure.x..figure.x + figure.width).map(move |x| (x, y))).map(|(x, y)| buf[(x, y)].symbol().to_owned()).collect();
        // Half blocks only: by default the figure is the planet alone, no name and no heart (planet-ornaments).
        assert!(figure_cells.contains('▀') && figure_cells.chars().all(|c| "▀▄ ".contains(c)), "{figure_cells:?}");
        // The message text never reaches the figure's rows on its side.
        assert!(rows[..4].iter().all(|r| !r.contains("hola AETHER")), "{all}");
    }
}

// planet-ornaments: the heart and the name each appear only when their ornament is on, whatever the other one says.
#[test]
fn the_panel_draws_the_heart_and_the_name_each_only_when_its_ornament_is_on() {
    use crate::tui::universe::{set_ornaments, Ornaments};
    for (heart, name) in [(false, false), (true, false), (false, true), (true, true)] {
        set_ornaments(Ornaments { heart, name });
        // Medium figure (inner width 58, between MEDIUM_MIN_WIDTH 53 and LARGE_MIN_WIDTH 59): the row of words under
        // the planet, in the terminal's own letters.
        let (terminal, area) = drawn(60, 60, &conversation());
        let buf = terminal.backend().buffer();
        let figure = universe::layout(crate::tui::theme::block(crate::tui::AETHER_TITLE).inner(area)).figure.expect("fits");
        assert_eq!((figure.width, figure.height), (24, 8));
        let words: String = (figure.x..figure.right()).map(|x| buf[(x, figure.bottom() - 1)].symbol()).collect();
        assert_eq!((words.contains('♥'), words.contains("Nikolsita")), (heart, name), "medium {heart} {name}: {words:?}");
        // Large figure: the pixel heart is the only ring pink in the last seven columns of the planet's lower rows; the
        // pixel name fills the last three rows, which are open sky without it.
        let (terminal, area) = drawn(120, 60, &conversation());
        let buf = terminal.backend().buffer();
        let figure = universe::layout(crate::tui::theme::block(crate::tui::AETHER_TITLE).inner(area)).figure.expect("fits");
        assert_eq!((figure.width, figure.height), (30, 12));
        let cells = |columns: std::ops::Range<u16>, rows: std::ops::Range<u16>| rows.flat_map(move |y| columns.clone().map(move |x| (x, y))).map(|(x, y)| buf[(figure.x + x, figure.y + y)].clone()).collect::<Vec<_>>();
        let pink = cells(23..30, 5..8).iter().any(|c| c.fg == universe::RING || c.bg == universe::RING);
        assert_eq!(pink, heart, "large {heart} {name}: the pixel heart");
        let lettered = cells(0..30, 9..12).iter().any(|c| c.symbol() != " ");
        assert_eq!(lettered, name, "large {heart} {name}: the pixel name");
        assert!(cells(0..30, 0..12).iter().all(|c| ["▀", "▄", " "].contains(&c.symbol())), "large {heart} {name}: pixels, never letters");
    }
    set_ornaments(Ornaments::default());
}


#[test]
fn live_step_plan_keeps_one_receipt_per_request_and_leaves_the_queue_out() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    assert_eq!(panel.submit("Prepara el cambio"), Submit::Sent);
    tx.send(AetherEvent::Tasks { tasks: vec!["read_file: notas".into(), "Probar".into(), "Publicar".into()] }).unwrap();
    tx.send(AetherEvent::ToolStart { tool: "read_file".into(), summary: "notas".into() }).unwrap();
    assert!(panel.poll());
    let text = |panel: &Panel| panel.rendered_rows().iter().map(|row| row.to_string()).collect::<Vec<_>>().join("\n");
    assert!(text(&panel).contains("en curso · Leer notas"), "{}", text(&panel));
    tx.send(AetherEvent::Tool { tool: "read_file".into(), ok: true, summary: "leído".into() }).unwrap();
    tx.send(AetherEvent::Tasks { tasks: vec!["Probar".into(), "Publicar".into()] }).unwrap();
    assert!(panel.poll());
    let shown = text(&panel);
    assert_eq!(shown.matches("✦ Plan ·").count(), 1, "{shown}");
    assert!(shown.contains("hecho · Leer notas") && shown.contains("pendiente · Probar"), "{shown}");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(panel.submit("Otra petición"), Submit::Sent);
    tx.send(AetherEvent::Tasks { tasks: vec!["Otro paso".into(), "Y otro".into()] }).unwrap();
    assert!(panel.poll());
    assert_eq!(text(&panel).matches("✦ Plan ·").count(), 1, "two steps are no plan");
    assert!(panel.header_tasks(false).is_empty() && panel.progress_rows(false) == 0, "nor are they listed anywhere else while the turn is at them");
    tx.send(AetherEvent::Tasks { tasks: vec!["Otro paso".into(), "Y otro".into(), "El último".into()] }).unwrap();
    assert!(panel.poll());
    assert_eq!(text(&panel).matches("✦ Plan ·").count(), 2);
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
}

#[test]
fn engine_pending_tasks_stay_above_the_conversation_to_the_left_of_nikolsita() {
    let (_, tx, mut panel) = fixture(vec![turn("aether", "conversación visible")], false);
    let (empty, inner) = screen(120, 60, &panel);
    let parts = universe::layout(inner);
    let figure = parts.figure.expect("Nikolsita fits");
    assert_eq!(parts.head.height, 12);
    assert_eq!(parts.head.right(), figure.x);
    assert_eq!(parts.head.bottom(), parts.body.y);
    let body_y = usize::from(parts.body.y - inner.y);
    let figure_x = usize::from(figure.x - inner.x);
    assert!(empty[body_y..].iter().any(|row| text_of(row).contains("conversación visible")));
    let head_text = |rows: &[Row]| rows[..body_y].iter().map(|row| text_of(&row[..figure_x])).collect::<Vec<_>>().join("\n");
    assert!(!head_text(&empty).contains("Pendientes"), "an empty queue does not draw even a heading");
    let update = |panel: &mut Panel, tasks: &[&str]| {
        tx.send(AetherEvent::Tasks { tasks: tasks.iter().map(|task| (*task).to_owned()).collect() }).unwrap();
        let redraw = panel.poll();
        let (shown, _) = screen(120, 60, panel);
        assert!(redraw, "changing pending tasks must request a redraw; header:\n{}", head_text(&shown));
        assert_eq!(shown[body_y..], empty[body_y..], "task updates leave the conversation and footer unchanged");
        for (actual, original) in shown[..body_y].iter().zip(&empty[..body_y]) {
            assert_eq!(actual[figure_x..], original[figure_x..], "pending tasks must not draw over Nikolsita");
        }
        shown
    };

    let shown = head_text(&update(&mut panel, &["mergea esto", "crea un agente en x"]));
    let header = shown.find("Pendientes · 2").expect(&shown);
    let first = shown.find("mergea esto").expect(&shown);
    let second = shown.find("crea un agente en x").expect(&shown);
    assert!(header < first && first < second, "the header shows execution order:\n{shown}");
    let shown = head_text(&update(&mut panel, &["crea un agente en x"]));
    assert!(shown.contains("Pendientes · 1") && shown.contains("crea un agente en x") && !shown.contains("mergea esto"), "{shown}");
    assert_eq!(update(&mut panel, &[]), empty, "an empty list restores the entire frame");
}

#[test]
fn the_pending_header_keeps_follow_ups_when_engine_tasks_clear_and_disappears_when_the_queue_empties() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    assert_eq!(panel.submit("turno actual"), Submit::Sent);
    let (baseline, inner) = screen(120, 60, &panel);
    let parts = universe::layout(inner);
    let head_rows = usize::from(parts.head.height);
    let head = |rows: &[Row]| rows[..head_rows].iter().map(|row| text_of(&row[..usize::from(parts.head.width)])).collect::<Vec<_>>().join("\n");
    assert_eq!(panel.submit("mensaje siguiente"), Submit::Queued);
    let queued = head(&screen(120, 60, &panel).0);
    assert!(queued.contains("Pendientes · 1") && queued.contains("mensaje siguiente") && !queued.contains("en cola"), "{queued}");

    tx.send(AetherEvent::Tasks { tasks: vec!["mergea esto".into(), "publica la rama".into(), "cierra la tarea".into()] }).unwrap();
    assert!(panel.poll());
    let (rows, _) = screen(120, 60, &panel);
    let both = head(&rows);
    assert!(both.contains("Pendientes · 4") && both.contains("mergea esto") && both.contains("mensaje siguiente"), "{both}");
    assert!(rows[head_rows..].iter().any(|row| text_of(row).contains("en cola (1) · ↑ edita el último")), "the existing S14 queue remains in the body");

    tx.send(AetherEvent::Tasks { tasks: vec![] }).unwrap();
    assert!(panel.poll());
    assert_eq!(head(&screen(120, 60, &panel).0), queued);
    assert_eq!(panel.unqueue_last().as_deref(), Some("mensaje siguiente"));
    assert_eq!(screen(120, 60, &panel).0, baseline, "editing the last follow-up removes the pending list");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
}

#[test]
fn the_pending_tasks_are_a_constellation_whose_first_star_twinkles_only_while_a_turn_runs() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    let head = |panel: &Panel| {
        let (rows, inner) = screen(120, 60, panel);
        let parts = universe::layout(inner);
        rows[..usize::from(parts.head.height)].iter().map(|row| text_of(&row[..usize::from(parts.head.width)])).collect::<Vec<_>>().join("\n")
    };
    let tasks = || AetherEvent::Tasks { tasks: vec!["mergea esto".into(), "crea un agente en x".into(), "cierra la tarea".into()] };
    // At rest: the stars joined by their line, the first one bright, and no frame moves anything.
    tx.send(tasks()).unwrap();
    assert!(panel.poll());
    let rest = head(&panel);
    assert!(rest.contains("✦ Pendientes · 3") && rest.contains("✦─ mergea esto") && rest.contains("·─ crea un agente en x"), "{rest}");
    let (first, line, second) = (rest.find("✦─ mergea esto").unwrap(), rest.find('│').expect(&rest), rest.find("·─ crea un agente en x").unwrap());
    assert!(first < line && line < second, "a line joins one star to the next:\n{rest}");
    panel.set_frame(10);
    assert_eq!(head(&panel), rest, "nothing twinkles at rest");
    // While a turn runs the star of the task in course goes through its glyphs on the turn's own frames; the heading,
    // the other stars and every text stay as they are.
    assert_eq!(panel.submit("turno actual"), Submit::Sent);
    tx.send(tasks()).unwrap();
    panel.poll();
    panel.set_frame(0);
    let bright = head(&panel);
    assert!(bright.contains("✦─ mergea esto"), "{bright}");
    panel.set_frame(10);
    let small = head(&panel);
    assert!(small.contains("⋆─ mergea esto") && small.contains("✦ Pendientes · 3") && small.contains("·─ crea un agente en x"), "{small}");
    assert_eq!(small.replacen("⋆─", "✦─", 1), bright, "one cell is all a frame changes");
    // A message queued behind the turn is a hollow star at the end of a dotted line.
    assert_eq!(panel.submit("mensaje siguiente"), Submit::Queued);
    let queued = head(&panel);
    assert!(queued.contains("✦ Pendientes · 4") && queued.contains('┊') && queued.contains("◌  mensaje siguiente"), "{queued}");
    assert_eq!(panel.unqueue_last().as_deref(), Some("mensaje siguiente"));
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
}

#[test]
fn expired_confirmation_clears_engine_pending_tasks_from_top_left_header() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    let past = crate::collector::now_ms().saturating_sub(5_000);
    tx.send(AetherEvent::Confirm {
        title: "start_agent".into(),
        what: "iniciar claude".into(),
        danger: vec![],
        parts: vec![],
        question: "¿Lo hago?".into(),
        expires_at: past,
    }).unwrap();
    tx.send(AetherEvent::Tasks { tasks: vec!["crea un agente Codex".into()] }).unwrap();
    assert!(panel.poll());
    assert!(panel.pending_tasks().is_empty(), "an expired confirmation must not leave stale engine tasks visible: {:?}", panel.pending_tasks());
    let (rows, inner) = screen(120, 60, &panel);
    let head_rows = usize::from(universe::layout(inner).head.height);
    let head = rows[..head_rows].iter().map(|r| text_of(r)).collect::<Vec<_>>().join("\n");
    assert!(!head.contains("Pendientes"), "expired card must leave the top-left header clean:\n{head}");
    drop(fake);
}

#[test]
fn a_busy_panel_shows_the_state_and_the_queued_message() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    panel.submit("uno");
    tx.send(AetherEvent::State { state: "pensando" }).unwrap();
    panel.poll();
    panel.submit("dos");
    let (terminal, area) = drawn(120, 40, &panel);
    let buf = terminal.backend().buffer();
    let all: String = (area.y..area.y + area.height).map(|y| (area.x..area.x + area.width).map(|x| buf[(x, y)].symbol()).collect::<String>() + "\n").collect();
    assert!(all.contains(" ✦ Aether ▁▂▄▆▄▂▁ Pensando…") && !all.contains("pensando…"), "the live row says the state, and nothing repeats it: {all}");
    assert!(all.contains("Ctrl+X"), "{all}");
    assert!(all.contains("en cola (1)") && all.contains("› dos"), "S14: the queued message is in view: {all}");
    let _ = fake.release.send(Ok(()));
}

#[test]
fn the_live_bars_breathe_in_place_and_leave_with_the_turn() {
    use aether::{ConsoleMessage, EngineStep};
    let (fake, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    panel.submit("hola");
    tx.send(console_event(AetherEvent::State { state: "pensando" })).unwrap();
    tx.send(ConsoleMessage::EngineStep(EngineStep::Calls(0, 63))).unwrap();
    panel.poll();

    let live = |panel: &Panel, width| {
        rail_rows(width, 18, panel).0.iter().map(|row| text_of(row))
            .find(|row| row.contains("Llamadas 0/63")).expect("live engine row")
    };
    let wave: Vec<_> = (0..=16).map(|frame| {
        panel.set_frame(frame);
        let row = live(&panel, 100);
        let (bars, rest) = row.trim_end().strip_prefix(" ✦ Aether ").unwrap().split_once(' ').unwrap();
        assert_eq!(super::super::cells(bars), 7, "{row}");
        assert_eq!(rest, format!("Pensando…  Llamadas 0/63  ·  Turno 00:0{}  ·  Ctrl+X para cancelar", frame / 10));
        let compact = live(&panel, 70);
        assert!(compact.contains(&format!("Llamadas 0/63  ·  Turno 00:0{}", frame / 10)) && compact.contains("Ctrl+X"));
        bars.to_owned()
    }).collect();
    assert_eq!(wave[0], "▁▂▄▆▄▂▁");
    assert_ne!(wave[0], wave[8]);
    assert!(wave.iter().eq(wave.iter().rev()), "the bars return with the star: {wave:?}");

    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    let (rows, _) = rail_rows(100, 18, &panel);
    assert!(rows.iter().all(|row| !text_of(row).contains("✦ Aether ")));
}

#[test]
fn a_running_turn_says_what_it_is_doing_under_the_conversation_until_it_ends() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    panel.submit("¿qué hacen mis agentes?");
    // At once, before the engine has said anything: the user is heard.
    assert!(all_text(120, 40, &panel).contains(" ✦ Aether ▁▂▄▆▄▂▁ Escuchando…"), "{}", all_text(120, 40, &panel));
    for (state, words) in [("pensando", "Pensando…"), ("investigando", "Buscando información…"), ("actuando", "Ejecutando la acción…"), ("hablando", "Escribiendo la respuesta…")] {
        tx.send(AetherEvent::State { state }).unwrap();
        panel.poll();
        let all = all_text(120, 60, &panel); // tall enough for the whole card under the large figure
        // The longer phases leave no room for the wave at this width: the name stays and the hint is never dropped.
        let mark = match state { "hablando" => "✦", "investigando" | "actuando" => "✦ Aether ·", _ => "✦ Aether ▁▂▄▆▄▂▁" };
        assert!(all.contains(&format!(" {mark} {words}")) && all.contains("Ctrl+X para cancelar"), "{state}\n{all}");
        assert_eq!(all.contains("▁▂▄▆▄▂▁"), state == "pensando");
    }
    // The row is the last one above the footer, a blank row under the conversation.
    let (rows, _) = screen(120, 40, &panel);
    let text: Vec<String> = rows.iter().map(|r| text_of(r)).collect();
    let last = text.len() - 2;
    assert!(text[last].contains("Escribiendo la respuesta…"), "{text:#?}");
    assert!(text[last - 1].trim().is_empty() && text[last - 2].trim().starts_with('▀')
        && text[last - 3].contains("¿qué hacen mis agentes?"), "{text:#?}");
    // The phase is in its own colour (cells are one column each here, so a char offset is a column), with no weight: what
    // moves on the row is the star.
    let at = text[last].chars().collect::<Vec<_>>().windows(11).position(|w| w.iter().collect::<String>() == "Escribiendo").expect("the phase");
    assert!(rows[last][at..at + 11].iter().all(|c| !c.modifier.contains(Modifier::BOLD) && c.fg == crate::tui::chat::ink(crate::tui::theme::LAVENDER)), "{:?}", &rows[last][at..at + 11]);
    // Its clock is the panel's own: a frame is a tenth of a second (`motion::FRAME`), the star breathes with it and the
    // seconds follow.
    assert!(text[last].contains("  0 s  ·  Ctrl+X para cancelar"), "{text:#?}");
    let star = |panel: &Panel| screen(120, 40, panel).0[last].iter().find(|c| c.symbol() == "✦").expect("the star of the live row").fg;
    let breath: Vec<_> = [0, 4, 8, 12, 16].map(|frame| { panel.set_frame(frame); star(&panel) }).into();
    assert_eq!((breath[0], breath[1], breath[2]), (crate::tui::chat::ink(crate::tui::theme::LAVENDER), breath[3], crate::tui::theme::CALM), "down and back: {breath:?}");
    assert!(breath[4] == breath[0] && breath[1] != breath[0] && breath[1] != breath[2], "{breath:?}");
    panel.set_frame(653);
    let later = all_text(120, 40, &panel);
    assert!(later.contains(" ✦ Escribiendo la respuesta…  1 min 05 s"), "{later}");
    assert!(all_text(200, 40, &panel).contains("…  1 min 05 s  ·  Ctrl+X para cancelar"), "with room, the hint stays beside the longer clock");
    assert!(!later.contains("escribiendo la respuesta…"), "2026-12-09: the live row says the phase and no pill repeats it\n{later}");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    let all = all_text(120, 60, &panel); // tall enough for the whole card under the large figure
    assert!(!all.contains("Escribiendo") && !all.contains("Ctrl+X para cancelar") && !all.contains("en reposo"), "{all}");
}

#[test]
fn the_state_pill_says_its_words_in_its_colour_with_no_glyph() {
    use crate::tui::theme;
    // tui-constelacion S6: the pill is the first thing on the first row, one margin cell in: ` words ` on the tint of its colour.
    // 2026-12-09: it is drawn only where the live row has no room to say the same, so here the panel is one row.
    let pill = |panel: &Panel| {
        let (rows, _) = rail_rows(60, 1, panel);
        let cells: Vec<_> = rows[0][1..].iter().take_while(|c| c.bg != universe::NIGHT).collect();
        let first = cells.first().expect("a pill at the start of the header");
        (cells.iter().map(|c| c.symbol()).collect::<String>(), first.fg, first.bg)
    };
    let (fake, tx, mut panel) = fixture(vec![], false);
    // A running turn: its phase, without the spinner the live row turns.
    panel.submit("hola");
    tx.send(AetherEvent::State { state: "pensando" }).unwrap();
    panel.poll();
    for frame in [0, 1, 6] {
        panel.set_frame(frame);
        assert_eq!(pill(&panel), (" pensando… ".to_owned(), theme::LAVENDER, theme::tint(theme::LAVENDER)), "frame {frame}");
    }
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    // A question that waits for its answer (S14: unexpired; an expired one waits no more).
    tx.send(AetherEvent::Confirm { title: "Crear".into(), what: "algo".into(), danger: vec![], parts: vec![], question: String::new(), expires_at: u64::MAX }).unwrap();
    panel.poll();
    assert!(panel.asking());
    assert_eq!(pill(&panel), (" esperando tu respuesta ".to_owned(), theme::AMBER, theme::tint(theme::AMBER)));
    // With room for the live row, with or without the figure, that row alone says it.
    let roomy = all_text(120, 40, &panel);
    assert_eq!(roomy.matches("sperando tu respuesta").count(), 1, "{roomy}");
    assert!(roomy.contains("◆ Esperando tu respuesta"), "{roomy}");
}

/// `draw` with «Riel · Órbita» on, as the panel is drawn alone in `w`×`h` cells: no figure, a header of one row.
fn rail_rows(w: u16, h: u16, panel: &Panel) -> (Vec<Row>, Rect) {
    use crate::tui::interface::{set, Interface};
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    set(Interface::Rail);
    terminal.draw(|f| crate::tui::chat::render(f, f.area(), panel)).unwrap();
    set(Interface::Classic);
    let buf = terminal.backend().buffer();
    ((0..h).map(|y| (0..w).map(|x| buf[(x, y)].clone()).collect()).collect(), Rect::new(0, 0, w, h))
}

/// chat-design-proposals, proposal 4: with no figure the live row alone says what the turn does; the header keeps what
/// the live row does not tell.
#[test]
fn without_the_figure_the_phase_is_said_once_by_the_live_row_and_the_header_keeps_the_pending_tasks() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    panel.submit("hola");
    tx.send(AetherEvent::State { state: "pensando" }).unwrap();
    tx.send(AetherEvent::Tasks { tasks: vec!["leer el módulo".into(), "escribir las pruebas".into(), "publicar la rama".into()] }).unwrap();
    panel.poll();
    let (rows, _) = rail_rows(100, 30, &panel);
    let text: Vec<String> = rows.iter().map(|r| text_of(r)).collect();
    let all = text.join("\n");
    assert_eq!(all.to_lowercase().matches("pensando…").count(), 1, "{all}");
    assert!(all.contains(" ✦ Aether ▁▂▄▆▄▂▁ Pensando…") && all.contains("Tareas de Aether") && all.contains("○ leer el módulo"), "{all}");
    assert!(!all.contains("Pendientes"), "the box at the top right tells the steps, and nothing else above: {all}");
    // No room for a conversation, so no live row: the header says it, or nobody would.
    let (rows, _) = rail_rows(60, 1, &panel);
    assert!(text_of(&rows[0]).contains("pensando…"), "{:?}", text_of(&rows[0]));
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
}

#[test]
fn the_steps_that_the_model_counts_are_in_the_box_until_the_next_message() {
    let (fake, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    let steps = ["Revisar el chat", "Dibujar tres propuestas", "Guardar el prototipo", "Comprobarlo"].map(String::from).to_vec();
    assert_eq!(panel.submit("hazme un diseño"), Submit::Sent);
    tx.send(aether::ConsoleMessage::Steps { steps: steps.clone(), done: 1 }).unwrap();
    panel.poll();
    let all = all_text(120, 60, &panel);
    assert!(all.contains("Tareas de Aether") && all.contains("1 de 4") && all.contains("◐ Dibujar tres propuestas"), "{all}");
    assert!(!all.contains("Pendientes") && !all.contains("✦ Tareas"), "nothing else above says them: {all}");
    // The turn ends well with some left: nobody says that they were done.
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    panel.poll();
    let all = all_text(120, 60, &panel);
    assert!(all.contains("en pausa · 1 de 4"), "{all}");
    assert_eq!(panel.submit("otra cosa"), Submit::Sent);
    panel.poll();
    assert!(!all_text(120, 60, &panel).contains("Tareas de Aether"));
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
}

/// chat-design-proposals, proposal 8: an open question says how long it still waits, in the live row's place.
#[test]
fn an_open_question_has_a_live_row_that_counts_down_and_its_buttons_stay_where_they_are_drawn() {
    use crate::tui::theme;
    let (fake, tx, mut panel) = fixture(vec![], false);
    panel.submit("crea el repo");
    ask(&fake, &tx, &[], crate::collector::now_ms() + 42_000);
    panel.poll();
    assert!(!rail_rows(100, 30, &panel).0.iter().any(|r| text_of(r).contains("caduca en")), "while the turn runs its own row is the live one");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    panel.poll();
    let (rows, inner) = rail_rows(100, 30, &panel);
    let text: Vec<String> = rows.iter().map(|r| text_of(r)).collect();
    let all = text.join("\n");
    let live = text.iter().position(|r| r.contains("caduca en")).unwrap_or_else(|| panic!("{all}"));
    assert_eq!(live, 28, "the last row over the footer: {all}");
    assert!(text[live].trim_start().starts_with("◆ Esperando tu respuesta  ·  caduca en 42 s  ━━━━━━━━━━"), "{:?}", text[live]);
    assert!(text[live - 1].trim().is_empty() && text[live - 2].contains(CARD_BUTTONS), "{all}");
    assert_eq!(all.matches("sperando tu respuesta").count(), 1, "said once, with no pill in the header: {all}");
    assert!(rows[live].iter().all(|c| !c.modifier.contains(Modifier::BOLD)), "quiet while there is time");
    // The buttons are clicked where the frame drew them, the new row counted.
    crate::tui::interface::set(crate::tui::interface::Interface::Rail);
    let buttons = panel.buttons(inner);
    crate::tui::interface::set(crate::tui::interface::Interface::Classic);
    assert_eq!(buttons.len(), 3);
    for ((rect, _), label) in buttons.iter().zip(["Sí", "No", "Otra respuesta"]) {
        let own: String = text[usize::from(rect.y)].chars().skip(usize::from(rect.x)).take(usize::from(rect.width)).collect();
        assert!(own.trim_end().ends_with(label), "{own:?}");
    }
    // Scrolled up, the row stays: it is the one place that says it, in the classic view too.
    panel.scroll_by(3);
    assert!(text_of(&rail_rows(100, 12, &panel).0[10]).contains("caduca en"));
    // It is redrawn when its second changes, and only then: the laid out conversation is not touched.
    let laid = panel.rendered_rows();
    assert!(!panel.poll(), "the same second: nothing to draw");
    let start = Instant::now();
    while !panel.poll() {
        assert!(start.elapsed() < Duration::from_secs(5), "the second never changed");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(Rc::ptr_eq(&laid, &panel.rendered_rows()), "the countdown lays nothing out again");
    assert!(all_rail(&panel).contains("caduca en 41 s"));
    // The last ten seconds are bold, and nothing blinks.
    let (fake, tx, mut panel) = fixture(vec![], false);
    ask(&fake, &tx, &[], crate::collector::now_ms() + 9_000);
    panel.poll();
    let (rows, _) = rail_rows(100, 30, &panel);
    let row = &rows[28];
    let words: Vec<_> = row.iter().filter(|c| c.symbol().chars().all(char::is_alphanumeric)).collect();
    assert!(words.len() > 20 && words.iter().all(|c| c.modifier.contains(Modifier::BOLD) && !c.modifier.contains(Modifier::SLOW_BLINK) && c.fg == theme::AMBER), "{:?}", text_of(row));
    // Expired, the row goes: the engine no longer holds the question.
    let (fake, tx, mut panel) = fixture(vec![], false);
    ask(&fake, &tx, &[], crate::collector::now_ms() + 100);
    panel.poll();
    std::thread::sleep(Duration::from_millis(150));
    panel.poll();
    let all = all_rail(&panel);
    assert!(!all.contains("caduca en") && all.contains("○ Crear repo") && all.contains("la pregunta venció"), "{all}");
    drop(fake);
}

#[test]
fn the_bar_of_a_question_is_the_share_of_its_own_time_that_is_left() {
    let at = |left_ms: u64| Waiting::at(1_000, 61_000, 61_000 - left_ms);
    assert_eq!([60_000, 59_001, 42_000, 10_000, 1, 0].map(at), [(60, 10), (60, 10), (42, 7), (10, 2), (1, 1), (0, 0)].map(|(left, lit)| Waiting { left: Some(left), lit }));
    assert_eq!(Waiting::at(1_000, 61_000, 0).left, Some(60), "a clock set back never counts past the whole wait");
    assert_eq!([Waiting::at(1_000, u64::MAX, 2_000), Waiting::at(5, 5, 5)].map(|w| w.left), [None, None]);
}

fn all_rail(panel: &Panel) -> String {
    rail_rows(100, 30, panel).0.iter().map(|r| text_of(r)).collect::<Vec<_>>().join("\n")
}

/// The colours of the first cell of `row` that shows `glyph`, in the row that says `words`.
fn colours(panel: &Panel, words: &str, glyph: &str) -> (ratatui::style::Color, ratatui::style::Color) {
    let rows = rail_rows(100, 30, panel).0;
    let row = rows.iter().find(|row| text_of(row).contains(words)).unwrap_or_else(|| panic!("no row says {words}"));
    let cell = row.iter().find(|cell| cell.symbol() == glyph).unwrap_or_else(|| panic!("no {glyph}: {}", text_of(row)));
    (cell.fg, cell.bg)
}

/// Takes the arrivals `ms` back in time and moves them, as the loop would then.
fn later(panel: &mut Panel, ms: u64) -> bool {
    // Advance from the last drawn frame, not from wall time spent rendering the test assertions.
    let now = std::time::Instant::now();
    for (_, since, frame) in &mut panel.arrivals {
        *since = now.checked_sub(FRAME * (*frame as u32) + Duration::from_millis(ms)).unwrap();
    }
    panel.animate()
}

/// chat-design-proposals, proposal 10: the three arrivals change colour alone, for as long as they say, and then the
/// panel rests: nothing wakes the loop any more. The laid out rows are the ones they stay with from the first frame.
#[test]
fn what_arrives_settles_in_colour_once_and_then_the_loop_rests() {
    use crate::tui::theme;
    use ratatui::style::Color;
    let answer: fn(&mut Panel, &Sender<AetherEvent>) = |panel, tx| { tx.send(AetherEvent::Say { text: "Listo, Diego.".into(), is_final: true }).unwrap(); panel.poll(); };
    let card: fn(&mut Panel, &Sender<AetherEvent>) = |panel, tx| {
        tx.send(AetherEvent::Confirm { title: "Crear repo".into(), what: "algo".into(), danger: vec![], parts: vec![], question: String::new(), expires_at: u64::MAX }).unwrap();
        panel.poll();
    };
    let done: fn(&mut Panel, &Sender<AetherEvent>) = |panel, _| panel.note_done("Claude", "voybus");
    let tint = theme::mix(super::super::NIGHT, theme::GOLD, 0.14);
    for (name, arrive, words, glyph, frames, rest, from) in [
        ("answer", answer, "✦ Aether", "✦", 4, (Some(super::super::LAVENDER), None), (Some(super::super::TEXT), None)),
        ("card", card, "Crear repo", "▌", 3, (Some(theme::AMBER), None), (None, None)),
        ("done", done, "Claude terminó su tarea", "▌", 6, (Some(theme::GOLD), Some(tint)), (Some(theme::GOLD), None)),
    ] {
        let is = |seen: (Color, Color), want: (Option<Color>, Option<Color>)| want.0.is_none_or(|fg| fg == seen.0) && want.1.is_none_or(|bg| bg == seen.1);
        let (_, tx, mut panel) = fixture(vec![turn("user", "hola")], false);
        assert!(!panel.moving(), "{name}: history never settles");
        arrive(&mut panel, &tx);
        let text = all_rail(&panel);
        let laid = panel.rendered_rows();
        let mut seen = vec![colours(&panel, words, glyph)];
        assert!(panel.moving() && is(seen[0], from) && !is(seen[0], rest), "{name}: {seen:?}");
        for frame in 1..frames {
            assert!(later(&mut panel, 100) && panel.moving(), "{name}, frame {frame}");
            let now = colours(&panel, words, glyph);
            assert!(!seen.contains(&now) && !is(now, rest), "{name}, frame {frame}: each one is a step: {seen:?}, {now:?}");
            assert_eq!(all_rail(&panel), text, "{name}, frame {frame}: no word and no row moves");
            seen.push(now);
        }
        assert!(later(&mut panel, 100), "{name}: the frame that leaves it as it stays is drawn");
        assert!(is(colours(&panel, words, glyph), rest) && !panel.moving(), "{name}");
        assert!(!later(&mut panel, 1_000), "{name}: and nothing more");
        assert_eq!(panel.rendered_rows(), laid, "{name}: a selection never saw it");
    }
}

#[test]
fn nothing_settles_out_of_view_nor_in_a_conversation_that_was_there_already() {
    let say = |text: &str| AetherEvent::Say { text: text.into(), is_final: true };
    // Scrolled up, what arrives is below the view.
    let mut panel = long_chat();
    rail_rows(60, 12, &panel);
    panel.scroll_by(5);
    panel.note_done("Claude", "voybus");
    assert!(!panel.moving());
    // Another conversation takes the place of the one something was arriving in.
    let (_, tx, mut panel) = fixture(vec![], false);
    tx.send(say("Listo.")).unwrap();
    panel.poll();
    assert!(panel.moving());
    panel.show_turns(&[turn("user", "antes"), turn("aether", "una respuesta de antes")]);
    assert!(!panel.moving());
    assert_eq!(colours(&panel, "✦ Aether", "✦").0, super::super::LAVENDER);
    // So does deleting it.
    tx.send(say("Otra.")).unwrap();
    tx.send(AetherEvent::Cleared).unwrap();
    panel.poll();
    assert!(!panel.moving());
    // An intermediate step is not the answer, and a session that changed nothing finished no task.
    tx.send(AetherEvent::Say { text: "un paso".into(), is_final: false }).unwrap();
    panel.poll();
    assert!(!panel.moving());
}

/// chat-design-proposals, proposal 5: a message says when it was sent, the one just sent and the one of a resumed
/// conversation alike; a stored turn without a time says none.
#[test]
fn a_message_of_the_users_says_the_time_it_was_sent_at() {
    let clock = |ms: u64| { let (_, h, m) = crate::tui::quota::local_clock(ms).unwrap(); format!("{h:02}:{m:02}") };
    let stored = 1_700_000_000_000;
    let (_, _tx, mut panel) = fixture(vec![AetherTurn { ts: stored, ..turn("user", "con hora") }, turn("user", "sin hora")], false);
    let before = crate::collector::now_ms();
    assert_eq!(panel.submit("recién enviado"), Submit::Sent);
    let after = crate::collector::now_ms();
    let all = all_rail(&panel);
    let lines: Vec<_> = all.lines().collect();
    let body_row = |words: &str| lines.iter().position(|row| row.contains(words)).unwrap_or_else(|| panic!("{words}: {all}"));
    // The time is at the left of its words, on their own row.
    assert!(lines[body_row("con hora")].contains(&clock(stored)), "{all}");
    assert!(!lines[body_row("sin hora")].contains(':'), "{all}");
    let recent = body_row("recién enviado");
    assert!([before, after].iter().any(|ms| lines[recent].contains(&clock(*ms))), "{all}");
    assert!(!all.contains("TÚ"), "{all}");
}

/// chat-mejoras S2: every block of code with a header offers «Copiar» on it, and only on the screen: the laid out rows,
/// which a selection copies and compares, never hold the offer. A click on one copies that block alone, and its header
/// says so until another block is copied.
#[test]
fn every_named_block_offers_to_copy_it_and_a_click_copies_that_block_alone() {
    let code = |n: usize| format!("Prueba {n}:\n```rust\nlet a{n} = 1;\n```\ny:\n```sh\nls {n}\n```\ny sin nombre:\n```\nsuelto\n```");
    let (_, tx, mut panel) = fixture(vec![turn("aether", &code(1))], false);
    let all = all_rail(&panel);
    assert_eq!(all.matches("Copiar").count(), 2, "the two blocks with a header: {all}");
    assert!(all.lines().any(|row| row.contains("▎ sh") && row.trim_end().ends_with("1 línea   Copiar")), "{all}");
    let before = panel.rendered_rows();
    assert!(!before.iter().any(|row| row.spans.iter().any(|s| s.content.contains("Copiar"))));
    tx.send(AetherEvent::Say { text: code(2), is_final: true }).unwrap();
    panel.poll();
    assert_eq!(all_rail(&panel).matches("Copiar").count(), 4, "an older answer keeps its own");
    assert_eq!(panel.rendered_rows()[..before.len()], before[..], "the rows of the older answer are the ones they were");
    // A click on the offer of the older answer's second block, and nowhere else on its row or under it.
    let rows = panel.rendered_rows();
    let row = rows.iter().position(|line| line.to_string().contains("▎ sh")).unwrap();
    let (x, width) = super::super::offer_copy(&mut rows[row].clone(), false).unwrap();
    assert!(!panel.copy_block((x - 1, row)) && !panel.copy_block((x + width, row)) && !panel.copy_block((x, row + 1)));
    assert!(panel.take_requests().is_empty());
    assert!(panel.copy_block((x + width - 1, row)));
    assert_eq!(panel.take_requests(), [Request::Copy("ls 1".into())]);
    assert_eq!(panel.note(), Some("Copiando ese bloque de código (1 línea)."));
    let all = all_rail(&panel);
    assert!(all.matches("✓ Copiado").count() == 1 && all.matches("Copiar").count() == 3, "{all}");
    assert!(all.lines().any(|row| row.contains("▎ sh") && row.contains("1 línea   ✓ Copiado ")), "{all}");
    assert_eq!(*panel.rendered_rows(), *rows, "copying changes no laid out row");
    // Scrolled out of view there is nothing to paint on; too narrow, nothing is painted.
    let narrow: Vec<String> = rail_rows(26, 30, &panel).0.iter().map(|row| text_of(row)).collect();
    assert!(narrow.iter().any(|row| row.contains("▎ sh")) && !narrow.iter().any(|row| row.contains("Copiar") || row.contains("Copiado")), "{narrow:#?}");
}

/// chat-design-proposals, proposal 9: the error of a message says how to send it again; that of a command, of an answer
/// to a question or of an older message does not, because `/retry` would send something else.
#[test]
fn only_the_error_of_the_last_message_offers_to_send_it_again() {
    const HINT: &str = "/retry lo envía otra vez";
    let (fake, tx, mut panel) = fixture(vec![], false);
    let fail = |panel: &mut Panel, why: &str| {
        fake.release.send(Err(why.into())).unwrap();
        wait_idle(panel);
    };
    panel.submit("¿qué hay?");
    fail(&mut panel, "sin red");
    let all = all_rail(&panel);
    assert!(all.contains("▌ ✕ sin red") && all.matches(HINT).count() == 1, "{all}");
    assert_eq!(said(&fake), ["¿qué hay?"], "it only says so: nothing is sent by itself");
    // The next message: the older error no longer offers what would now send another thing, and a second one does.
    panel.submit("otra cosa");
    assert!(!all_rail(&panel).contains(HINT), "{}", all_rail(&panel));
    fail(&mut panel, "sigue sin red");
    let all = all_rail(&panel);
    assert!(all.matches(HINT).count() == 1 && all.find("sigue sin red").unwrap() < all.find(HINT).unwrap(), "{all}");
    // A command that fails: `/retry` would send the message before it.
    panel.submit("una más");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert!(panel.start(panel.engine.clone().unwrap(), STATE_COMMAND, |_| Err("no existe esa misión".into())));
    wait_idle(&mut panel);
    let all = all_rail(&panel);
    assert!(all.contains("✕ no existe esa misión") && !all.contains(HINT), "{all}");
    // An answer to a question is no message.
    ask(&fake, &tx, &[], crate::collector::now_ms() + 60_000);
    panel.poll();
    panel.submit("sí");
    *fake.question.lock().unwrap() = None;
    fail(&mut panel, "no pude crearlo");
    let all = all_rail(&panel);
    assert!(all.contains("✕ no pude crearlo") && !all.contains(HINT), "{all}");
}

/// The figure's half blocks, excluding the two edges painted in the user bubble colour.
fn figure_cells(rows: &[Row]) -> Vec<(usize, usize)> {
    rows.iter().enumerate().flat_map(|(y, row)| row.iter().enumerate().filter(|(_, c)| {
        matches!(c.symbol(), "▀" | "▄") && c.fg != crate::tui::chat::ink(crate::tui::chat::USER_BG)
    }).map(move |(x, _)| (x, y))).collect()
}

#[test]
fn the_figure_stays_the_large_one_once_there_is_a_message_and_the_conversation_starts_under_its_twelve_rows() {
    // tui-five-adjustments S1: the figure does not shrink to the 12x4 one when the conversation starts (the look from
    // before tui-constelacion S6).
    for (w, h) in [(120, 40), (120, 60), (200, 60)] {
        for panel in [fixture(vec![], false).2, Panel::unavailable("sin backend"), long_chat()] {
            let (rows, inner) = screen(w, h, &panel);
            assert!(inner.width >= universe::LARGE_MIN_WIDTH && inner.height >= universe::LARGE_MIN_HEIGHT, "{w}x{h}: a panel with room for the large one");
            let right = usize::from(inner.width) - 1;
            let large = figure_cells(&rows);
            assert!(large.iter().all(|(x, y)| (right - 30..right).contains(x) && *y < 12), "{w}x{h} {large:?}");
            assert!(large.iter().any(|(_, y)| *y >= 4) && large.iter().any(|(x, _)| *x < right - 12), "{w}x{h}: it is the 30x12 one {large:?}");
        }
        // The idle header is sky for all twelve rows beside the figure; the conversation starts on the thirteenth.
        let (rows, inner) = screen(w, h, &long_chat());
        let parts = universe::layout(inner);
        let mut sky = ratatui::buffer::Buffer::empty(inner);
        sky.set_style(inner, Style::new().fg(crate::tui::theme::TEXT));
        universe::paint_sky(&mut sky, inner);
        crate::tui::chat::finish_chat(&mut sky, inner);
        for y in parts.head.y..parts.head.bottom() {
            for x in parts.head.x..parts.head.right() {
                assert_eq!(rows[usize::from(y - inner.y)][usize::from(x - inner.x)], sky[(x, y)], "{w}x{h}: idle header at ({x}, {y})");
            }
        }
        let track = |row: usize| matches!(rows[row].last().unwrap().symbol(), "┃" | "│");
        assert!(!track(11) && (12..rows.len() - 1).all(track), "{w}x{h}: the conversation is rows 12 to the footer");
        assert!(rows[12..16].iter().any(|r| text_of(r).contains("mensaje número")), "{w}x{h}: the conversation starts right under the figure");
    }
}

#[test]
fn a_clipboard_notice_expires_on_an_idle_animation_tick() {
    let (_, _, mut panel) = fixture(vec![], false);
    let (idle, inner) = screen(120, 60, &panel);
    let head = universe::layout(inner).head;
    let notice = "Copiado al portapapeles: 12 caracteres.";
    panel.tell_transient(notice.to_owned());
    assert_eq!(panel.note(), Some(notice));
    let (shown, _) = screen(120, 60, &panel);
    let head_flat = shown[..usize::from(head.height)]
        .iter()
        .map(|row| text_of(&row[..usize::from(head.width)]))
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(head_flat.contains(notice), "{head_flat}");

    panel.set_note_age(Duration::from_secs(2));
    assert!(!panel.animate(), "the notice is still within its display window");
    assert_eq!(panel.note(), Some(notice));
    panel.set_note_age(Duration::from_secs(4));
    assert!(panel.animate(), "expiry alone requests a redraw while idle");
    assert_eq!(panel.note(), None);
    assert_eq!(screen(120, 60, &panel).0, idle, "expiry removes the notice from the frame");
    assert!(!panel.animate(), "expiry requests only one redraw");
}

#[test]
fn an_ordinary_panel_note_survives_idle_animation_ticks() {
    let (_, _, mut panel) = fixture(vec![], false);
    panel.tell("No hay respuesta que copiar.".into());
    panel.set_note_age(Duration::from_secs(4));
    assert!(!panel.animate());
    assert!(all_text(120, 60, &panel).contains("No hay respuesta que copiar."));
}

#[test]
fn an_idle_panel_without_a_notice_does_not_animate_and_a_running_frame_is_reported_once() {
    let (fake, _, mut panel) = fixture(vec![], false);
    assert!(!panel.animate() && panel.activity().is_none(), "a panel at rest never asks for a frame");
    panel.submit("x");
    assert_eq!(panel.activity(), Some(Activity { step: None, state: "escuchando", frame: 0, secs: 0, cancelling: false, progress: None }));
    // The clock, not a call count, moves the frame: within one frame nothing is reported, a later frame is reported once.
    panel.set_frame(usize::MAX);
    assert!(panel.animate(), "the frame the clock is at replaces the one on screen");
    let frame = panel.activity().unwrap().frame;
    assert!(frame < 40, "about ten seconds at most have passed: {frame}");
    std::thread::sleep(FRAME + Duration::from_millis(30));
    assert!(panel.animate() && panel.activity().unwrap().frame > frame);
    panel.view_cache.label = Some("OpenCode · DeepSeek".into());
    panel.turn.as_mut().unwrap().started = Instant::now() - Duration::from_secs(15);
    assert!(panel.activity().unwrap().progress.as_deref().is_some_and(|s| s.contains("OpenCode · DeepSeek")));
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert!(!panel.animate() && panel.activity().is_none(), "the row goes with the turn");
}

#[test]
fn a_fallback_hop_relabels_the_running_turn_with_the_engine_that_answered() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    panel.submit("x");
    let turn = panel.turn.as_mut().unwrap();
    (turn.engine_label, turn.started) = (Some("deepseek · deepseek-flash".into()), Instant::now() - Duration::from_secs(15));
    panel.view_cache.label = Some("claude · claude-opus-5-5".into());
    assert!(panel.activity().unwrap().progress.unwrap().starts_with("deepseek · deepseek-flash"), "the turn's own engine, not the header's");
    tx.send(AetherEvent::Engine { engine: "deepseek", fell_back_from: None, reason: None }).unwrap();
    panel.poll();
    assert!(panel.activity().unwrap().progress.unwrap().starts_with("deepseek · deepseek-flash"), "no hop: the label stays");
    tx.send(AetherEvent::Engine { engine: "agy", fell_back_from: Some("deepseek"), reason: None }).unwrap();
    panel.poll();
    let hop = panel.activity().unwrap().progress.unwrap();
    assert!(hop.starts_with("agy · ") && !hop.contains("deepseek") && !hop.contains("claude"), "{hop}");
    assert_eq!(panel.turn.as_ref().unwrap().model.as_deref(), Some("AGY"), "nor does it wait for the model that failed");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
}

#[test]
fn explicit_cancel_updates_the_live_row_and_a_narrow_panel_keeps_the_phase() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    panel.submit("largo");
    tx.send(AetherEvent::State { state: "investigando" }).unwrap();
    panel.poll();
    // Too narrow for the whole row: the hint goes first, the phase stays.
    let narrow = all_text(44, 40, &panel);
    assert!(narrow.contains("Buscando información…") && !narrow.contains("Ctrl+X para cancelar"), "{narrow}");
    assert!(panel.escape());
    let all = all_text(120, 60, &panel); // tall enough for the whole card under the large figure
    assert!(all.contains(" ✦ Cancelando…") && !all.contains("Ctrl+X para cancelar") && !all.contains("Buscando"), "{all}");
    let _ = fake.release.send(Ok(()));
}

#[test]
fn an_unavailable_panel_draws_its_fixed_reason() {
    let (terminal, area) = drawn(120, 40, &Panel::unavailable(assistant::UNREADABLE));
    let buf = terminal.backend().buffer();
    let all: String = (area.y..area.y + area.height).map(|y| (area.x..area.x + area.width).map(|x| buf[(x, y)].symbol()).collect::<String>() + "\n").collect();
    assert!(all.contains("no se pudo abrir"), "{all}");
    assert!(all.contains("✦ AETHER"));
    let _ = Modifier::DIM;
}

// ---------- the real engine, over a temporary database and a fake provider ----------

struct Canned(&'static str);
impl Provider for Canned {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "canned".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, _: &str, _: &AtomicBool, _: &crate::assistant::Limits) -> Result<ProviderReply, AssistantError> {
        Ok(ProviderReply { response: self.0.to_owned(), model: "canned".into(), usage: None })
    }
}

struct HealthGate {
    available: AtomicBool,
    calls: std::sync::atomic::AtomicUsize,
    entered: Sender<()>,
    release: Mutex<Receiver<()>>,
}
impl crate::engram::MemoryClient for HealthGate {
    fn health(&self) -> Result<(), crate::engram::Failure> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.entered.send(()).unwrap();
        self.release.lock().unwrap().recv_timeout(Duration::from_secs(2)).unwrap();
        if self.available.load(Ordering::SeqCst) { Ok(()) } else { Err(crate::engram::Failure::Unavailable) }
    }
    fn search(&self, _: &str, _: &str, _: usize) -> Result<crate::engram::Page, crate::engram::Failure> {
        panic!("status must not retrieve memories")
    }
    fn context(&self, _: &str) -> Result<crate::engram::Context, crate::engram::Failure> {
        panic!("status must not retrieve memories")
    }
}

#[test]
fn idle_memory_health_completion_and_expiry_invalidate_panel_once() {
    let dir = Dir(std::env::temp_dir().join(format!("agent-radar-health-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let db = dir.0.join(crate::persistence::DB_FILE);
    drop(Memory::open(&db).unwrap());
    let chat = open_chat(&db);
    let aether = chat.backend.aether.clone();
    let (entered, ready) = channel();
    let (release, wait) = channel();
    let fake = Arc::new(HealthGate { available: AtomicBool::new(true), calls: std::sync::atomic::AtomicUsize::new(0), entered, release: Mutex::new(wait) });
    aether.set_memory_client(fake.clone());
    let mut panel = Panel::open(chat);
    assert_eq!(aether.memory_status(), "unknown");
    ready.recv_timeout(Duration::from_secs(1)).unwrap();
    panel.poll(); // establish the first displayed snapshot
    let (terminal, _) = drawn(200, 60, &panel);
    let frame: String = terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
    assert!(frame.contains("comprobando"));
    assert!(!panel.poll(), "an unchanged in-flight status must not dirty idle frames");
    release.send(()).unwrap();
    aether.finish_memory_probe();
    assert!(panel.poll(), "health completion must invalidate an otherwise idle panel");
    let (terminal, _) = drawn(200, 60, &panel);
    let frame: String = terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
    // An available Engram is no longer named on the bar (tui-constelacion S2): its chip goes away.
    assert!(!frame.contains("comprobando") && !frame.contains("Engram"));
    assert!(!panel.poll());
    fake.available.store(false, Ordering::SeqCst);
    aether.expire_memory_status();
    assert!(!panel.poll(), "TTL schedules refresh without changing the cached label");
    ready.recv_timeout(Duration::from_secs(1)).unwrap();
    for _ in 0..10 { assert!(!panel.poll()); }
    assert_eq!(fake.calls.load(Ordering::SeqCst), 2, "expired polling must stay single-flight");
    release.send(()).unwrap();
    aether.finish_memory_probe();
    assert!(panel.poll(), "a TTL refresh result must invalidate idle frames too");
    assert_eq!(panel.memory_state(), "unavailable");
    assert!(!panel.poll());
    aether.expire_memory_status();
    assert!(!panel.poll());
    ready.recv_timeout(Duration::from_secs(1)).unwrap();
    release.send(()).unwrap();
    aether.finish_memory_probe();
    assert!(!panel.poll(), "same health result must not force a redraw");
    assert_eq!(fake.calls.load(Ordering::SeqCst), 3);
    assert_eq!(panel.state_word(), "reposo");
    assert!(panel.note().is_none());
    assert_eq!(panel.log().entries().count(), 0);
}

struct Dir(std::path::PathBuf);
impl Drop for Dir {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn open_chat(db: &std::path::Path) -> assistant::Chat {
    let store = Arc::new(EventStore::new(8));
    store.push(AgentEvent::new(Agent::Claude, "s1", crate::collector::now_ms(), EventKind::Prompt));
    let parts = assistant::Parts { store, usage: Arc::new(Vec::new), claude: Arc::new(crate::usage::ClaudeUsageStatus::default) };
    assistant::assemble(db, parts, || assistant::Providers {
        primary: Arc::new(Canned(r#"{"say":"Hola desde la TUI."}"#)),
        fallback: None,
        limits: crate::assistant::Limits::default(),
        key_reader: Arc::new(|| None),
    })
    .ok()
    .expect("assembles over an existing database")
}

#[test]
fn a_real_turn_is_recorded_and_the_next_start_restores_it_once_without_resubmitting() {
    let dir = Dir(std::env::temp_dir().join(format!("agent-radar-tui-chat-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let db = dir.0.join(crate::persistence::DB_FILE);
    drop(Memory::open(&db).unwrap());

    let mut panel = Panel::open(open_chat(&db));
    assert_eq!(panel.log().entries().count(), 0);
    assert_eq!(panel.submit("hola"), Submit::Sent);
    wait_idle(&mut panel);
    panel.poll();
    let expected = [Entry::User("hola".into()), Entry::Aether { text: "Hola desde la TUI.".into(), is_final: true }];
    assert_eq!(
        panel.log().entries().map(Entry::untimed).collect::<Vec<_>>(),
        expected,
        "the user turn first, then what AETHER said (the final Say event), each once"
    );
    assert!(panel.shutdown(Duration::from_secs(2)));
    drop(panel);

    let again = Panel::open(open_chat(&db));
    assert_eq!(again.log().entries().map(Entry::untimed).collect::<Vec<_>>(), expected);
    assert!(again.turn.is_none(), "restoring the chat must not start another model request");
    drop(again);
    // Opening the chat neither deletes nor appends messages.
    let stored = Memory::open(&db).unwrap().conversation_turns("tui", 10);
    assert_eq!(stored.iter().map(|t| (t.role.as_str(), t.text.as_str())).collect::<Vec<_>>(), [("user", "hola"), ("aether", "Hola desde la TUI.")]);
}

// S14/S10 (verifier probe): a ':x' typed while the input already has focus is chat text, not a command.
#[test]
fn a_colon_typed_inside_the_input_is_text_for_aether() {
    let (fake, _, panel) = fixture(vec![], false);
    fake.release.send(Ok(())).unwrap();
    let mut script = vec![press(KeyCode::Char('i'))];
    script.extend(typed(":x"));
    script.push(press(KeyCode::Enter));
    script.push(ctrl_c());
    run(script, panel);
    assert_eq!(*fake.said.lock().unwrap(), [":x"]);
}

// ---------- T18a (S25): one name, star-free text, margins, scroll ----------

type Row = Vec<ratatui::buffer::Cell>;

fn screen(w: u16, h: u16, panel: &Panel) -> (Vec<Row>, Rect) {
    let (terminal, area) = drawn(w, h, panel);
    let buf = terminal.backend().buffer();
    let inner = crate::tui::theme::block(crate::tui::AETHER_TITLE).inner(area);
    let rows = (inner.y..inner.y + inner.height).map(|y| (inner.x..inner.x + inner.width).map(|x| buf[(x, y)].clone()).collect()).collect();
    (rows, inner)
}
fn text_of(row: &[ratatui::buffer::Cell]) -> String {
    row.iter().map(|c| c.symbol()).collect()
}
fn all_text(w: u16, h: u16, panel: &Panel) -> String {
    screen(w, h, panel).0.iter().map(|r| text_of(r)).collect::<Vec<_>>().join("\n")
}
fn long_chat() -> Panel {
    let turns: Vec<AetherTurn> = (0..30).map(|i| turn(if i % 2 == 0 { "user" } else { "aether" }, &format!("mensaje número {i} con algo de texto para ocupar sitio"))).collect();
    fixture(turns, false).2
}

#[test]
fn the_aether_name_appears_once_in_the_panel() {
    let (_, _, panel) = fixture(vec![turn("user", "hola"), turn("aether", "Hola, Diego.")], false);
    for (w, h) in [(120, 40), (80, 40), (60, 20)] {
        let (terminal, area) = drawn(w, h, &panel);
        let buf = terminal.backend().buffer();
        let all: String = (area.y..area.y + area.height).map(|y| (area.x..area.x + area.width).map(|x| buf[(x, y)].symbol()).collect::<String>() + "\n").collect();
        assert_eq!(all.matches("AETHER").count(), 1, "{w}x{h}\n{all}");
        assert!(!all.contains("en reposo"), "no idle state pill at any size\n{all}");
    }
}

#[test]
fn the_panel_has_no_row_of_key_hints_and_its_last_row_only_says_what_the_conversation_has_to() {
    // tui-remodel S3: «i  escribir  Esc  Radar  Ctrl+X  cancelar  PgUp/Dn  desplazar» stood here, over the key bar of
    // the input row. The keys are the input row's alone now.
    let mut panel = long_chat();
    let (rows, inner) = screen(120, 40, &panel);
    for gone in ["escribir", "cancelar", "desplazar", "PgUp"] {
        assert!(rows.iter().all(|row| !text_of(row).contains(gone)), "{gone} is on no row of the panel");
    }
    let last = text_of(rows.last().unwrap());
    assert!(last.trim().is_empty(), "at the newest message the last row is empty: {last:?}");
    assert_eq!(last.chars().count(), usize::from(inner.width));
    // Scrolled up, the last row says so, which turn is read and how to come back; nothing else. The keys that jump
    // between turns are said where there is room for them.
    panel.scroll_by(5);
    let (rows, _) = screen(120, 40, &panel);
    let last = text_of(rows.last().unwrap());
    assert!(last.trim().starts_with("↑ historial · turno ") && last.trim().ends_with(" de 15    End  volver"), "{last:?}");
    let (rows, _) = screen(200, 40, &panel);
    let last = text_of(rows.last().unwrap());
    assert!(last.trim().starts_with("↑ historial · turno ") && last.trim().ends_with(" de 15    Alt+K   Alt+J  entre turnos    End  volver"), "{last:?}");
}

#[test]
fn the_scroll_track_shows_only_the_viewport_and_the_footer_keeps_the_turn() {
    let mut panel = long_chat();
    let (rows, inner) = screen(120, 40, &panel);
    let body = universe::layout(inner).body;
    let top = usize::from(body.y - inner.y);
    let x = usize::from(body.right() - inner.x - 1);
    let track = |rows: &[Row]| {
        let edge: String = rows[top..rows.len() - 1].iter().map(|row| row[x].symbol()).collect();
        assert!(edge.chars().all(|c| matches!(c, '│' | '┃')), "{edge}");
        edge
    };
    let bottom = track(&rows);
    assert!(bottom.starts_with('│') && bottom.ends_with('┃'), "{bottom}");
    panel.scroll_by(panel.max_scroll() as isize);
    let (rows, _) = screen(120, 40, &panel);
    let first = track(&rows);
    assert!(first.starts_with('┃') && first.ends_with('│'), "{first}");
    assert!(rows[top..top + 3].iter().any(|row| text_of(row).contains("mensaje número 0 ")), "{}", text_of(&rows[top]));
    assert!(text_of(rows.last().unwrap()).trim().starts_with("↑ historial · turno 1 de 15 "));
    let narrow = text_of(screen(50, 40, &panel).0.last().unwrap());
    assert!(narrow.contains("turno") && narrow.contains("End") && !narrow.contains("Alt+K"), "{narrow}");
}

#[test]
fn one_message_alone_keeps_the_plain_history_footer() {
    let turns: Vec<AetherTurn> = std::iter::once(turn("user", "una sola pregunta")).chain((0..20).map(|i| turn("aether", &format!("respuesta larga número {i}")))).collect();
    let mut panel = fixture(turns, false).2;
    let _ = screen(100, 30, &panel);
    panel.scroll_by(5);
    let (rows, _) = screen(100, 30, &panel);
    assert_eq!(text_of(rows.last().unwrap()).trim(), "↑ historial · End para volver");
}

#[test]
fn the_text_area_has_only_deliberate_sparse_accents_and_explicit_colours() {
    for (w, h) in [(120, 40), (80, 30)] {
        let (rows, inner) = screen(w, h, &context_conversation());
        let figure_rows = universe::layout(inner).figure.map_or(0, |f| usize::from(f.height));
        let mut checked = 0;
        let mut accented = 0;
        for (y, row) in rows.iter().enumerate() {
            if !row.iter().any(|c| c.symbol().chars().any(char::is_alphabetic)) {
                continue;
            }
            for (x, c) in row.iter().enumerate() {
                if y < figure_rows && !c.symbol().chars().any(char::is_alphabetic) {
                    continue; // beside the figure only the letters of the status are text; the rest is sky
                }
                if matches!(c.symbol(), "✦" | "⋆") {
                    // The signature stays bold while its star fades from text colour to lavender.
                    assert!(x == 1 && text_of(row).starts_with(" ✦ Aether") && c.modifier.contains(Modifier::BOLD),
                        "{w}x{h} unexpected star in a text row at ({x},{y})");
                }
                if super::super::tests::PROSE_ACCENTS.contains(&c.fg) {
                    accented += 1;
                    assert!(c.symbol().len() == 1 && c.symbol().chars().all(|c| c.is_ascii_alphabetic()), "only single prose letters are decorated");
                }
                assert!(c.fg != universe::BRIGHT_STAR && !universe::STAR_COLORS.contains(&c.fg), "{w}x{h} star colour at ({x},{y}) {:?}", c.fg);
                assert!(c.fg != ratatui::style::Color::Reset, "{w}x{h} no explicit fg at ({x},{y}) {:?}", c.symbol());
                assert!(c.bg != ratatui::style::Color::Reset, "{w}x{h} no bg at ({x},{y})");
                checked += 1;
            }
        }
        assert!(accented <= 4, "rare accents, not a rainbow: {accented}");
        assert!(checked > 20, "enough text rows were checked: {checked} in {}x{}", inner.width, inner.height);
    }
}

#[test]
fn messages_sit_at_a_small_left_margin_and_use_the_width() {
    let (rows, inner) = screen(120, 40, &long_chat());
    let text: Vec<String> = rows.iter().map(|row| text_of(row)).collect();
    let answer_starts: Vec<usize> = text.iter().filter_map(|r| r.find("✦ Aether")).collect();
    let user_ends: Vec<usize> = text.iter().filter(|r| r.contains("  mensaje número")).map(|r| r.trim_end().chars().count()).collect();
    assert!(answer_starts.len() >= 2, "every answer is signed at the readable left margin: {answer_starts:?}");
    assert!(answer_starts.iter().all(|s| *s <= 4), "assistant content uses the available width: {answer_starts:?}");
    assert!(!user_ends.is_empty() && user_ends.iter().all(|end| *end + 4 >= usize::from(inner.width)), "the user's messages are right aligned: {user_ends:?} of {}", inner.width);
    let widest = rows.iter().map(|r| text_of(r).trim_end().chars().count()).max().unwrap();
    assert!(widest > usize::from(inner.width) / 2, "full width, not a narrow column: {widest}");
}

#[test]
fn the_message_text_never_goes_under_the_figure() {
    let (rows, inner) = screen(120, 40, &long_chat());
    let figure = universe::layout(inner).figure.expect("fits");
    for y in figure.y..figure.y + figure.height {
        let row = &rows[usize::from(y - inner.y)];
        let cells: String = row[usize::from(figure.x - inner.x)..usize::from(figure.x + figure.width - inner.x)].iter().map(|c| c.symbol()).collect();
        assert!(cells.chars().all(|c| "▀▄ ".contains(c)), "{cells:?}");
    }
}

#[test]
fn question_jumps_follow_wrapped_user_blocks_without_wrapping_at_the_ends() {
    for width in [14, 72] {
        let mut empty = fixture(Vec::new(), false).2;
        empty.set_view(width, 4);
        empty.scroll(Scroll::PreviousQuestion);
        empty.scroll(Scroll::NextQuestion);
        assert_eq!(empty.scroll_offset(), 0);

        let mut panel = fixture(vec![
            turn("user", "primera pregunta con varias palabras"),
            turn("aether", "uno\ndos\ntres\ncuatro\ncinco"),
            turn("user", "segunda pregunta"),
            turn("aether", "seis\nsiete\nocho\nnueve\ndiez"),
        ], false).2;
        panel.set_view(width, 4);
        let rows = panel.rendered_rows();
        panel.scroll(Scroll::NextQuestion);
        assert_eq!(panel.scroll_offset(), 0);
        for (key, expected) in [
            (Scroll::PreviousQuestion, "segunda"),
            (Scroll::PreviousQuestion, "primera"),
            (Scroll::PreviousQuestion, "primera"),
            (Scroll::NextQuestion, "segunda"),
            (Scroll::NextQuestion, "segunda"),
        ] {
            panel.scroll(key);
            let top = panel.transcript_top();
            assert!(rows[top].to_string().trim_start().starts_with('▄'), "{key:?}: {top}");
            // At 14 columns even the first word wraps inside the bubble's padding.
            let visible: String = rows[top + 1..(top + 4).min(rows.len())].iter()
                .map(|row| row.to_string().trim().to_owned()).collect();
            assert!(visible.starts_with(expected), "{key:?}: {top}: {visible}");
            assert!(std::rc::Rc::ptr_eq(&rows, &panel.rendered_rows()));
        }
    }
}

#[test]
fn scroll_offset_clamps_and_pages_follow_the_view() {
    let mut panel = long_chat();
    let _ = screen(100, 30, &panel); // the first draw tells the panel its view
    assert_eq!(panel.scroll_offset(), 0);
    panel.scroll_by(-5);
    assert_eq!(panel.scroll_offset(), 0, "already at the bottom");
    panel.scroll_by(5);
    assert_eq!(panel.scroll_offset(), 5);
    panel.scroll_by(1_000_000);
    let top = panel.scroll_offset();
    assert!(top > 5 && top < 1_000_000, "clamped to the oldest row: {top}");
    panel.scroll_by(1);
    assert_eq!(panel.scroll_offset(), top);
    panel.scroll_by(-3);
    assert_eq!(panel.scroll_offset(), top - 3);
    panel.scroll_by(isize::MIN / 2);
    assert_eq!(panel.scroll_offset(), 0);
}

#[test]
fn scrolling_up_shows_older_messages() {
    let mut panel = long_chat();
    let all = all_text(100, 30, &panel);
    assert!(all.contains("número 29") && !all.contains("número 0 "), "{all}");
    panel.scroll_by(1_000_000);
    let all = all_text(100, 30, &panel);
    assert!(all.contains("número 0 ") && !all.contains("número 29"), "{all}");
}

#[test]
fn the_view_stays_pinned_to_the_bottom_and_scrolled_views_get_a_new_content_hint() {
    let (_, tx, mut panel) = fixture((0..30).map(|i| turn("user", &format!("antiguo {i}"))).collect(), false);
    let _ = screen(100, 30, &panel);
    tx.send(AetherEvent::Say { text: "nuevo uno".into(), is_final: true }).unwrap();
    panel.poll();
    assert_eq!((panel.scroll_offset(), panel.unseen()), (0, 0), "pinned at the bottom");
    let all = all_text(100, 30, &panel);
    assert!(all.contains("nuevo uno") && !all.contains("nuevos"), "{all}");

    panel.scroll_by(6);
    let before = all_text(100, 30, &panel);
    tx.send(AetherEvent::Say { text: "nuevo dos".into(), is_final: true }).unwrap();
    tx.send(AetherEvent::Say { text: "nuevo tres".into(), is_final: true }).unwrap();
    panel.poll();
    assert_eq!(panel.unseen(), 2);
    assert!(panel.scroll_offset() > 6, "the view does not slide under the reader");
    let after = all_text(100, 30, &panel);
    assert!(after.contains("↓ 2 nuevos"), "{after}");
    assert!(!after.contains("nuevo tres"), "{after}");
    assert_eq!(before.matches("antiguo").count(), after.matches("antiguo").count(), "the same old rows stay in view");

    panel.scroll_by(-1_000_000);
    assert_eq!((panel.scroll_offset(), panel.unseen()), (0, 0));
    let end = all_text(100, 30, &panel);
    assert!(end.contains("nuevo tres") && !end.contains("nuevos"), "{end}");
}

#[test]
fn a_scrolled_view_keeps_its_rows_while_a_streaming_draft_grows() {
    let history: Vec<AetherTurn> = (0..30).map(|i| turn("user", &format!("antiguo {i}"))).collect();
    let (fake, tx, mut panel) = fixture(history, false);
    let _ = drawn(100, 30, &panel);
    assert_eq!(panel.submit("hola"), Submit::Sent);
    tx.send(AetherEvent::SayDelta { text: "Primer bloque.".into() }).unwrap();
    assert!(panel.poll());
    let _ = drawn(100, 30, &panel);
    panel.scroll_by(6);
    let visible = |panel: &Panel| {
        let rows = panel.rendered_rows();
        let top = panel.transcript_top();
        let height = panel.view.get().1;
        rows[top..(top + height).min(rows.len())].iter().map(ToString::to_string).collect::<Vec<_>>()
    };
    // A delta that only appends to the existing draft leaves `Log::pushed` unchanged, so its new rows
    // must be measured from the layout instead.
    let top = panel.transcript_top();
    let before = visible(&panel);
    let rows_before = panel.rendered_rows().len();
    tx.send(AetherEvent::SayDelta { text: format!("\n\n{}", "crece la respuesta ".repeat(30)) }).unwrap();
    assert!(panel.poll_turn_events());
    let _ = drawn(100, 30, &panel);
    assert!(panel.rendered_rows().len() > rows_before, "the draft grew");
    assert_eq!(panel.transcript_top(), top, "the scrolled view does not slide on an animation poll");
    assert_eq!(visible(&panel), before, "the same rows stay in view");

    let top = panel.transcript_top();
    let before = visible(&panel);
    let rows_before = panel.rendered_rows().len();
    tx.send(AetherEvent::SayDelta { text: format!("\n\n{}", "y sigue creciendo ".repeat(30)) }).unwrap();
    assert!(panel.poll());
    let _ = drawn(100, 30, &panel);
    assert!(panel.rendered_rows().len() > rows_before, "the draft grew again");
    assert_eq!(panel.transcript_top(), top, "the scrolled view does not slide on an idle poll");
    assert_eq!(visible(&panel), before, "the same rows stay in view");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
}

#[test]
fn sending_a_message_returns_the_view_to_the_bottom() {
    let (fake, _tx, mut panel) = fixture((0..30).map(|i| turn("user", &format!("antiguo {i}"))).collect(), false);
    let _ = screen(100, 30, &panel);
    panel.scroll_by(10);
    assert_eq!(panel.submit("hola"), Submit::Sent);
    assert_eq!((panel.scroll_offset(), panel.unseen()), (0, 0));
    let _ = fake.release.send(Ok(()));
}

#[test]
fn a_scroll_key_scrolls_a_page_and_the_ends_jump() {
    use crate::tui::keys::Scroll;
    let mut panel = long_chat();
    let _ = screen(100, 30, &panel);
    panel.scroll(Scroll::PageUp);
    let page = panel.scroll_offset();
    assert!(page >= 3, "a page is about a screen: {page}");
    panel.scroll(Scroll::LineUp);
    assert_eq!(panel.scroll_offset(), page + 3);
    panel.scroll(Scroll::LineDown);
    panel.scroll(Scroll::PageDown);
    assert_eq!(panel.scroll_offset(), 0);
    panel.scroll(Scroll::Top);
    assert!(panel.scroll_offset() > page);
    panel.scroll(Scroll::Bottom);
    assert_eq!(panel.scroll_offset(), 0);
}

#[test]
fn json_remnants_in_history_are_not_drawn() {
    let (_, _, panel) = fixture(vec![turn("user", "¿qué falta?"), turn("aether", "{\"say\":\"Faltan tres.\n\nSigue la T18.\"}")], false);
    let all = all_text(100, 30, &panel);
    assert!(all.contains("Faltan tres.") && all.contains("Sigue la T18."), "{all}");
    assert!(!all.contains('{') && !all.contains('}') && !all.contains("say"), "{all}");
}

#[test]
fn the_selected_radar_session_travels_with_the_turn_and_a_plain_submit_carries_none() {
    let (fake, _, mut panel) = fixture(vec![], false);
    assert_eq!(panel.submit_scoped("¿qué hizo?", Some("0198a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b")), Submit::Sent);
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(panel.submit("hola"), Submit::Sent);
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(*fake.scopes.lock().unwrap(), [Some("0198a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b".to_owned()), None]);
    assert_eq!(*fake.said.lock().unwrap(), ["¿qué hizo?", "hola"]);
}

#[test]
fn a_scoped_submit_during_a_turn_is_queued_with_its_row_and_a_blank_one_never_reaches_the_engine() {
    let (fake, _, mut panel) = fixture(vec![], false);
    assert_eq!(panel.submit_scoped("uno", Some("s-1")), Submit::Sent);
    assert_eq!(panel.submit_scoped("dos", Some("s-2")), Submit::Queued);
    assert_eq!(panel.submit_scoped("   ", Some("s-2")), Submit::Empty);
    fake.release.send(Ok(())).unwrap();
    wait_until(&mut panel, || said(&fake).len() == 2);
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(*fake.scopes.lock().unwrap(), [Some("s-1".to_owned()), Some("s-2".to_owned())]);
}

#[test]
fn login_and_model_commands_are_answered_with_fixed_notes_and_start_nothing() {
    let (fake, _, mut panel) = fixture(vec![], false);
    panel.run_command("login openai");
    assert!(panel.note().unwrap().contains("codex login"), "OpenAI uses the user's own Codex session: {:?}", panel.note());
    panel.run_command("login");
    assert!(panel.note().unwrap().contains("/login openai"), "{:?}", panel.note());
    panel.run_command("model gpt-x");
    assert!(panel.note().unwrap().contains("modelo"), "no chat, no model to change: {:?}", panel.note());
    assert!(!panel.note().unwrap().contains("gpt-x"), "the typed name is never echoed");
    panel.run_command("frobnicate now");
    assert_eq!(panel.note(), Some(crate::tui::commands::unknown_note("frobnicate").as_str()), "an unknown command is answered, never silently dropped");

    assert!(fake.said.lock().unwrap().is_empty(), "no command is ever sent to the model");
}

// ---------- /theme and /keys (terminal-manager S12) ----------

#[test]
fn theme_alone_lists_the_themes_marking_the_one_in_use_and_a_name_applies_it() {
    use crate::tui::theme;
    let (fake, _, mut panel) = fixture(vec![], false);
    assert_eq!(theme::active_theme(), "constelación");
    panel.run_command("theme");
    assert_eq!(panel.note(), Some("Temas: constelación (actual), alto-contraste, claro, nebulosa, medianoche, eclipse, aurora, marte, cobalto, selene, alba, nácar, duna, manglar, prisma. Cambia con /theme <nombre>."));
    // Written however: case, accents and blanks do not matter (`theme::set_theme`). The tests have no settings folder,
    // so the choice applies to this session only, and the note says so.
    panel.run_command("theme Alto Contraste");
    assert_eq!(theme::active_theme(), "alto-contraste");
    assert_eq!(panel.note(), Some(theme::Applied { name: "alto-contraste", saved: false }.sentence().as_str()));
    panel.run_command("theme");
    assert_eq!(panel.note(), Some("Temas: constelación, alto-contraste (actual), claro, nebulosa, medianoche, eclipse, aurora, marte, cobalto, selene, alba, nácar, duna, manglar, prisma. Cambia con /theme <nombre>."));
    assert!(fake.said.lock().unwrap().is_empty(), "nothing reaches the model");
}

// planet-ornaments: `/planet` says which ornaments are on; a word turns that one on or off, the other one untouched.
#[test]
fn planet_alone_says_which_ornaments_are_on_and_a_word_turns_that_one_on_or_off() {
    use crate::tui::universe::{ornaments, Ornaments};
    let (fake, _, mut panel) = fixture(vec![], false);
    panel.run_command("planet");
    assert_eq!(panel.note(), Some("Planeta: corazón apagado, nombre apagado. Enciende o apaga cada uno con /planet corazón o /planet nombre."));
    // The tests have no settings folder: the choice applies to this session only, and the note says so.
    panel.run_command("planet corazón");
    assert_eq!(panel.note(), Some("Corazón del planeta encendido solo en esta sesión: no se pudo guardar la elección."));
    assert_eq!(ornaments(), Ornaments { heart: true, name: false });
    // Written however: case and accents do not matter.
    panel.run_command("planet NOMBRE");
    assert_eq!(ornaments(), Ornaments { heart: true, name: true });
    panel.run_command("planet");
    assert_eq!(panel.note(), Some("Planeta: corazón encendido, nombre encendido. Enciende o apaga cada uno con /planet corazón o /planet nombre."));
    panel.run_command("planet corazon");
    assert_eq!(panel.note(), Some("Corazón del planeta apagado solo en esta sesión: no se pudo guardar la elección."));
    assert_eq!(ornaments(), Ornaments { heart: false, name: true }, "the name stays on");
    panel.run_command("planet luna");
    assert_eq!(panel.note(), Some("No hay ningún adorno «luna». El planeta tiene dos: /planet corazón o /planet nombre."));
    assert_eq!(ornaments(), Ornaments { heart: false, name: true }, "an unknown word changes nothing");
    assert!(fake.said.lock().unwrap().is_empty(), "nothing reaches the model");
}

#[test]
fn theme_with_a_name_no_theme_has_changes_nothing_and_lists_the_valid_ones() {
    use crate::tui::theme;
    let (_, _, mut panel) = fixture(vec![], false);
    panel.run_command("theme claro");
    panel.run_command("theme rosa");
    assert_eq!(panel.note(), Some("No hay ningún tema «rosa». Temas: constelación, alto-contraste, claro, nebulosa, medianoche, eclipse, aurora, marte, cobalto, selene, alba, nácar, duna, manglar, prisma."));
    assert_eq!(theme::active_theme(), "claro", "the theme in use stays");
}

#[test]
fn keys_with_an_argument_says_its_usage_the_bare_word_being_the_help_window_of_the_loop() {
    let (fake, _, mut panel) = fixture(vec![], false);
    panel.run_command("keys todas");
    assert_eq!(panel.note(), Some(crate::tui::commands::direct::usage_note("keys").as_str()));
    assert!(panel.note().unwrap().starts_with("Uso: /keys"), "{:?}", panel.note());
    assert!(fake.said.lock().unwrap().is_empty());
}

// ---------- /clear (tui-five-adjustments S3) ----------

fn panel_text(panel: &Panel) -> String {
    let (rows, _) = screen(120, 40, panel);
    rows.iter().map(|r| text_of(r)).collect::<Vec<_>>().join("\n")
}

#[test]
fn clear_empties_the_visible_conversation_of_the_active_session_and_sends_nothing() {
    let (fake, _, mut panel) = fixture(vec![turn("user", "hola AETHER"), turn("aether", "Hola, Diego.")], false);
    assert!(panel_text(&panel).contains("hola AETHER"));
    panel.run_command("clear");
    assert_eq!(panel.log().entries().count(), 0, "nothing of the conversation stays on screen");
    assert!(panel.note().unwrap().contains("limpiada"), "{:?}", panel.note());
    let text = panel_text(&panel);
    assert!(!text.contains("hola AETHER") && !text.contains("Hola, Diego."), "{text}");
    assert!(text.contains("sesión nueva"), "the cleared chat looks like a new session:\n{text}");
    assert!(fake.said.lock().unwrap().is_empty(), "nothing is sent to the model");
    // The chat goes on: what is said after the clear is drawn.
    assert_eq!(panel.submit("otra cosa"), Submit::Sent);
    assert!(panel_text(&panel).contains("otra cosa"));
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
}

#[test]
fn clear_brings_a_scrolled_view_back_to_the_bottom_with_nothing_unseen() {
    let mut panel = long_chat();
    drop(panel_text(&panel)); // the draw measures the view the scroll is clamped to
    panel.scroll_by(5);
    assert!(panel.scroll_offset() > 0);
    panel.run_command("clear");
    assert_eq!((panel.scroll_offset(), panel.unseen(), panel.max_scroll()), (0, 0, 0));
}

#[test]
fn clear_waits_for_a_running_turn_refuses_arguments_and_a_panel_without_a_chat_keeps_its_reason() {
    let (fake, _, mut panel) = fixture(vec![turn("user", "hola")], false);
    assert_eq!(panel.submit("x"), Submit::Sent);
    let before = panel.log().entries().count();
    panel.run_command("clear");
    assert_eq!(panel.log().entries().count(), before, "a running turn is not hidden under a cleared view");
    assert_eq!(panel.note(), Some("AETHER sigue con un turno o espera tu respuesta: termina o pulsa Ctrl+X antes de /clear."));
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    panel.run_command("clear todo");
    assert_eq!(panel.log().entries().count(), before, "an argument clears nothing");
    assert!(panel.note().unwrap().contains("/clear") && !panel.note().unwrap().contains("todo"), "usage, never an echo: {:?}", panel.note());
    let mut bare = Panel::no_session();
    bare.run_command("clear");
    assert_eq!(bare.log().entries().count(), 1, "the reason of a panel without a chat stays");
    assert!(bare.note().unwrap().contains("Sin chat"), "{:?}", bare.note());
}

// ---------- /model (T3, S10, S11) over the real engine and a temporary database ----------

fn real_panel() -> (Dir, std::path::PathBuf, Panel) {
    let dir = Dir(std::env::temp_dir().join(format!("agent-radar-tui-model-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let db = dir.0.join(crate::persistence::DB_FILE);
    drop(Memory::open(&db).unwrap());
    let panel = Panel::open(open_chat(&db));
    (dir, db, panel)
}

fn stored(db: &std::path::Path) -> (std::collections::BTreeMap<String, String>, usize) {
    let m = Memory::open(db).unwrap();
    (m.engine_models(), m.audit_list(100).iter().filter(|e| e.action_kind == "engine_settings").count())
}

#[test]
fn direct_api_commands_support_catalog_models_and_efforts() {
    let (_dir, db, mut panel) = real_panel();
    assert!(!panel.has_direct_api_model());
    for (api, default_model, default_effort) in [
        ("anthropic-api", "claude-sonnet-5-5", "high"),
        ("openai-api", "gpt-6.1-sol", "low"),
    ] {
        assert!(panel.set_provider(api));
        assert!(panel.has_direct_api_model());
        assert!(panel.note().unwrap().contains("facturación por clave API"));
        panel.run_command("model");
        assert!(panel.note().unwrap().contains(default_model));
        assert!(!panel.model_choices().is_empty());
        panel.run_command("model --secret-fixture");
        assert!(!panel.note().unwrap().contains("--secret-fixture"));
        panel.run_command(&format!("model {default_model}"));
        assert!(panel.note().unwrap().contains(default_model));
        panel.run_command("effort high");
        assert!(panel.note().unwrap().contains("high"));
        assert!(panel.effort_picker().is_some());
        panel.run_command("effort default");
        assert!(panel.note().unwrap().contains(default_effort));
        let _ = stored(&db);
    }
    assert!(panel.set_provider("openai"));
    assert!(!panel.has_direct_api_model());
    assert!(!panel.model_choices().is_empty());
}

#[test]
fn model_sets_the_model_of_the_active_provider_audited_and_says_which_engine_got_it() {
    let (_dir, db, mut panel) = real_panel();
    panel.run_command("provider deepseek");
    let before = stored(&db).1;
    panel.run_command("model deepseek-v4-pro");
    let note = panel.note().unwrap().to_owned();
    assert!(note.contains("deepseek") && note.contains("deepseek-v4-pro") && note.contains("próximo turno"), "{note}");
    let (models, audits) = stored(&db);
    assert_eq!(models.get("deepseek").map(String::as_str), Some("deepseek-v4-pro"));
    assert_eq!(audits, before + 1, "one audit row per change");
    assert_eq!(panel.engine_label().as_deref(), Some("deepseek · deepseek-v4-pro · none"), "the header reads it on the very next redraw");
}

#[test]
fn model_under_auto_goes_to_what_auto_resolves_to_and_the_note_says_so() {
    let (_dir, db, mut panel) = real_panel();
    panel.run_command("provider auto");
    panel.run_command("model gemini-4-hydrogen-low");
    let note = panel.note().unwrap().to_owned();
    assert!(note.contains("auto") && note.contains("agy") && note.contains("gemini-4-hydrogen-low"), "no key: auto is AGY\n{note}");
    assert_eq!(stored(&db).0.get("agy").map(String::as_str), Some("gemini-4-hydrogen-low"));
    assert_eq!(stored(&db).0.len(), 1);
}

#[test]
fn an_unknown_model_writes_nothing_lists_the_valid_ones_and_never_echoes_the_text() {
    let (_dir, db, mut panel) = real_panel();
    panel.run_command("provider deepseek");
    let before = stored(&db);
    for typed in ["model gpt-9", "model sonnet", "model --evil", "model deepseek-flash extra"] {
        panel.run_command(typed);
        let note = panel.note().unwrap();
        assert!(note.contains("deepseek-flash") && note.contains("deepseek-v4-pro") && note.contains("/model <nombre>"), "{typed}: {note}");
        assert!(!note.contains("gpt-9") && !note.contains("--evil") && !note.contains("extra") && !note.contains("aplicado"), "{typed}: {note}");
        assert_eq!(stored(&db), before, "{typed}");
    }
    assert_eq!(panel.engine_label().as_deref(), Some("deepseek · deepseek-flash · none"), "still the old model on screen");
}

/// docs/aether-images.md: the images a chat already has reach nobody who was not named. The conversation says who as soon
/// as a model that does not see is chosen, once for each, before `/retry`, a queued message or a question sends anything;
/// whole, in the default interface too, whose note is cut to one line.
#[test]
fn choosing_a_model_that_does_not_see_says_who_reads_the_images_of_this_chat() {
    let (_dir, _db, mut panel) = real_panel();
    let assistant = panel._backend.as_ref().unwrap().assistant.clone();
    assistant.set_text_reader(Some(|_, _| Ok(String::new())));
    let told = |panel: &Panel| panel.log.entries().filter(|entry| matches!(entry, Entry::Notice(text) if text.contains("las de este chat las leerá"))).count();
    // The engine's other model sees.
    panel.run_command("provider deepseek");
    panel.run_command("model deepseek-v4-pro");
    assert_eq!(told(&panel), 0, "a chat without images says nothing");
    panel.run_command("provider claude");
    panel.log.push(Entry::User(super::super::Sent::at("mira [Imagen #1]", 1)));
    panel.run_command("provider deepseek");
    assert_eq!(told(&panel), 1);
    for (w, h) in [(91, 30), (60, 30)] {
        let shown = rail_rows(w, h, &panel).0.iter().map(|row| text_of(row).trim().to_owned()).collect::<Vec<_>>().join(" ");
        let words = shown.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(words.contains("no ve imágenes: las de este chat las leerá Windows (solo el texto)."), "{w}: {words}");
    }
    panel.run_command("effort");
    assert_eq!(told(&panel), 1, "once");
    panel.run_command("vision off");
    assert_eq!(told(&panel), 1, "nobody gets them");
    panel.run_command("model deepseek-flash");
    assert_eq!(told(&panel), 1, "one that sees");
}

#[test]
fn chat_only_model_leaves_defaults_untouched_and_can_be_cleared() {
    let (_dir, db, mut panel) = real_panel();
    // The empty legacy "tui" binding isn't in /resume until its first save.
    let aether = panel._backend.as_ref().unwrap().aether.clone();
    let id = aether.new_conversation().unwrap().id;
    panel.run_command("provider deepseek");
    let before = stored(&db);
    panel.run_command("model --chat deepseek-v4-pro");
    assert!(panel.note().unwrap().contains("solo este chat"), "{:?}", panel.note());
    assert!(panel.engine_label().unwrap().contains("deepseek-v4-pro"));
    assert_eq!(stored(&db), before);
    panel.run_command("model --chat deepseek-flash extra-private-word");
    assert!(!panel.note().unwrap().contains("extra-private-word"));
    assert!(panel.engine_label().unwrap().contains("deepseek-v4-pro"));
    aether.new_conversation().unwrap();
    panel.run_command("model");
    assert!(!panel.engine_label().unwrap().contains("solo este chat"));
    aether.resume_conversation(&id).unwrap();
    panel.run_command("model");
    assert!(panel.engine_label().unwrap().contains("solo este chat"));
    panel.run_command("model --chat default");
    assert!(panel.engine_label().unwrap().contains("deepseek-flash"));
    assert_eq!(stored(&db), before);
}

#[test]
fn saving_a_model_replaces_the_temporary_choice_for_that_provider() {
    let (_dir, db, mut panel) = real_panel();
    panel.run_command("provider deepseek");
    panel.run_command("model --chat deepseek-v4-pro");
    assert!(panel.engine_label().unwrap().contains("solo este chat"));
    panel.run_command("model deepseek-flash");
    let label = panel.engine_label().unwrap();
    assert!(label.contains("deepseek-flash") && !label.contains("solo este chat"), "{label}");
    assert_eq!(stored(&db).0["deepseek"], "deepseek-flash");
}

#[test]
fn model_alone_shows_the_current_model_and_the_valid_names_and_writes_nothing() {
    let (_dir, db, mut panel) = real_panel();
    panel.run_command("provider deepseek");
    let before = stored(&db);
    panel.run_command("model");
    let note = panel.note().unwrap();
    assert!(note.contains("deepseek-flash") && note.contains("deepseek-v4-pro") && note.contains("deepseek"), "{note}");
    assert_eq!(stored(&db), before);
    assert_eq!(panel.model_choices(), ["deepseek-flash", "deepseek-v4-pro"]);
}

#[test]
fn a_model_of_claude_is_saved_like_any_other_and_the_note_says_when_it_applies() {
    let (_dir, db, mut panel) = real_panel();
    panel._backend.as_ref().unwrap().assistant.set_engine("claude", true, 1).unwrap();
    panel.run_command("model opus");
    let note = panel.note().unwrap().to_owned();
    assert!(note.contains("claude") && note.contains("opus") && note.contains("próximo turno") && !note.contains("deshabilitado"), "{note}");
    assert_eq!(stored(&db).0.get("claude").map(String::as_str), Some("opus"));
    assert_eq!(panel.engine_label().as_deref(), Some("claude · claude-opus-5-6 · medium"), "the header shows the full name of the stored alias");
    panel.run_command("model gpt-9");
    assert!(panel.note().unwrap().contains("sonnet"), "{:?}", panel.note());
}

#[test]
fn the_header_label_shows_the_engine_the_real_model_and_what_auto_resolves_to() {
    let (_dir, _db, mut panel) = real_panel();
    assert_eq!(panel.engine_label().as_deref(), Some("auto→agy · canned"), "the provider's own model while nothing is saved");
    panel.run_command("provider agy");
    assert_eq!(panel.engine_label().as_deref(), Some("agy · canned"));
    let (_, _, bare) = fixture(vec![], false);
    assert_eq!(bare.engine_label(), None, "without a chat there is only the plain title");
    assert!(bare.model_choices().is_empty());
}

#[test]
fn model_without_a_chat_changes_nothing_and_says_so() {
    let (_, _, mut panel) = fixture(vec![], false);
    panel.run_command("model deepseek-flash");
    assert_eq!(panel.note(), Some("Sin chat no hay modelo que cambiar."));
}

#[test]
fn model_default_clears_the_saved_model_of_the_active_provider_and_the_header_follows() {
    let (_dir, db, mut panel) = real_panel();
    panel.run_command("provider deepseek");
    panel.run_command("model deepseek-v4-pro");
    assert_eq!(panel.engine_label().as_deref(), Some("deepseek · deepseek-v4-pro · none"));
    let audits = stored(&db).1;
    for word in ["default", "-"] {
        panel.run_command("model deepseek-v4-pro");
        panel.run_command(&format!("model {word}"));
        let note = panel.note().unwrap().to_owned();
        assert!(note.contains("deepseek") && note.contains("deepseek-flash") && note.contains("predeterminado"), "{word}: {note}");
        assert!(stored(&db).0.is_empty(), "{word}");
        assert_eq!(panel.engine_label().as_deref(), Some("deepseek · deepseek-flash · none"));
    }
    assert!(stored(&db).1 > audits);
    let before = stored(&db);
    panel.run_command("model default");
    assert_eq!(stored(&db), before, "nothing saved: nothing written");
}

#[test]
fn the_cached_label_and_choices_are_refreshed_by_a_slow_interval_too() {
    let (_dir, _db, mut panel) = real_panel();
    assert_eq!(panel.engine_label().as_deref(), Some("auto→agy · canned"));
    panel._backend.as_ref().unwrap().assistant.set_engine("deepseek", true, 1).unwrap();
    assert_eq!(panel.engine_label().as_deref(), Some("auto→agy · canned"), "a change made behind the panel's back waits for the interval");
    panel.refresh_after(std::time::Duration::from_secs(6));
    assert!(panel.poll() || panel.engine_label().as_deref() == Some("deepseek · deepseek-flash · none"));
    assert_eq!(panel.engine_label().as_deref(), Some("deepseek · deepseek-flash · none"));
    assert_eq!(panel.model_choices(), ["deepseek-flash", "deepseek-v4-pro"]);
}

#[test]
fn computer_lease_changes_trigger_an_idle_redraw_without_touching_chat_rows() {
    let (_dir, _db, mut panel) = real_panel();
    let engine = panel._backend.as_ref().unwrap().aether.clone();
    panel.poll();
    let rows = panel.rendered_rows();
    crate::aether::activate_computer_fixture(&engine);
    assert!(panel.poll(), "show newly active session");
    assert!(!panel.poll(), "same countdown: no idle redraw");
    engine.computer_command("off");
    assert!(panel.poll(), "clear the indicator after an external stop");
    assert!(Rc::ptr_eq(&rows, &panel.rendered_rows()));
}

#[test]
fn computer_badge_opens_status_without_toggling_plan_or_revoking_access() {
    use crate::tui::{composer_controls, Action, Position, State};
    let (_dir, db, mut panel) = real_panel();
    assert!(panel.set_provider_model("deepseek", "deepseek-flash"));
    let before = stored(&db);
    crate::aether::activate_computer_fixture(&panel._backend.as_ref().unwrap().aether);
    let mut state = State::default();
    for width in [20, 32, 50, 78, 120] {
        let mut terminal = Terminal::new(TestBackend::new(width, 4)).unwrap();
        let area = Rect::new(0, 0, width, 4);
        terminal.draw(|frame| composer_controls::draw(frame, area, &panel)).unwrap();
        let ((x,y), _) = find(&terminal, "CU");
        let action = composer_controls::click(area, Position::new(x,y), &mut panel, &mut state);
        assert_eq!(action, Some(Action::Command("computer status".into())), "{width}");
    }
    panel.run_command("computer status");
    let (title, body) = last_output(&panel);
    assert!(title.contains("Computer Use"));
    for word in ["fixture.exe", "PID 2", "HWND 1", "deepseek-flash", "AX 0/20", "Acciones 0/5", "Capturas no", "Clic no", "/computer off", "Ctrl+Alt+Shift+Backspace"] {
        assert!(body.contains(word), "{word}: {body}");
    }
    assert!(!body.contains("fixture-label"));
    assert!(panel.computer_indicator().is_some());
    assert_eq!(stored(&db), before);
    panel.run_command("computer off");
    assert!(panel.computer_indicator().is_none());
}

#[test]
fn a_task_on_the_desktop_shows_its_acts_while_it_lasts_and_leaves_one_line_over_its_answer() {
    let (_dir, _db, mut panel) = real_panel();
    let aether = panel._backend.as_ref().unwrap().aether.clone();
    panel.poll();
    assert!(panel.desktop().is_none());
    aether::pilot::at_work(&aether, "escribe la clave-secreta en el bloc", &["click 500 500\nclick 500 500\ntype clave-secreta\n"]);
    assert!(panel.poll(), "what it did is worth a frame");
    let shown = all_text(100, 24, &panel);
    for row in ["✓ Hice clic en Notepad · 2 veces", "✓ Escribí 13 caracteres en Notepad", "● Mirando tu pantalla y dando el siguiente paso"] {
        assert!(shown.contains(row), "{row}: {shown}");
    }
    assert!(!shown.contains("secreto.txt") && !shown.contains("clave-secreta"), "{shown}");
    assert!(!panel.moving(), "nothing on this screen moves while the hands look at it");
    // Ctrl+X, as with a turn. Its rows give way to one line, and what it answers comes after it.
    assert!(panel.escape());
    let start = Instant::now();
    let wait = || {
        assert!(start.elapsed() < Duration::from_secs(10), "it never ended");
        std::thread::sleep(Duration::from_millis(5));
    };
    while aether.pilot_working() { wait(); }
    panel.poll();
    while !all_text(100, 24, &panel).contains("Detenido.") {
        wait();
        panel.poll();
    }
    let shown = all_text(100, 24, &panel);
    let (line, answer) = (shown.find("· 3 acciones en tu computador · "), shown.find("Detenido."));
    assert!(line.is_some() && line < answer && !shown.contains("Mirando tu pantalla"), "{shown}");
    assert_eq!(shown.matches("acciones en tu computador").count(), 1, "{shown}");
    aether.pilot_command("off");
}

/// What a task on the desktop needs to go on is asked in the conversation, also when it is about an act that needs a yes.
#[test]
fn the_acts_of_a_task_on_the_desktop_never_push_its_question_out_of_a_low_terminal() {
    let (_dir, _db, mut panel) = real_panel();
    let aether = panel._backend.as_ref().unwrap().aether.clone();
    panel.poll();
    aether::pilot::at_work(&aether, "ordena mis notas", &["click 500 500\ntype uno\nclick 500 500\ntype dos\n"]);
    panel.poll();
    panel.log.push_background_say("¿Cuál de las dos notas borro?");
    for (width, height) in [(80, 24), (80, 30), (100, 24), (120, 40)] {
        let shown = all_text(width, height, &panel);
        assert!(shown.contains("¿Cuál de las dos notas borro?") && shown.contains("● Mirando tu pantalla"), "{width}x{height}: {shown}");
    }
    assert!(all_text(120, 40, &panel).contains("· 4 acciones en tu computador"));
    aether.pilot_command("off");
}

#[test]
fn computer_access_is_visible_in_both_interfaces_even_without_a_status_note() {
    use crate::tui::interface::{self, Interface};
    interface::set(Interface::Rail);
    for (width, height) in [(80,24),(100,30),(140,40),(180,50)] {
        let (_dir, _db, panel) = real_panel();
        crate::aether::activate_computer_fixture(&panel._backend.as_ref().unwrap().aether);
        let terminal = selection_script(VecDeque::from([press(KeyCode::Char('i'))]), panel, width, height);
        find(&terminal, "CU ");
        find(&terminal, "Acciones 0/5");
        find(&terminal, "Ctrl+Alt+Shift+Backspace");
    }
}

#[test]
fn computer_model_menu_fits_the_narrow_chat_with_the_consequence_of_switching() {
    let (_dir, _, mut panel) = real_panel();
    assert!(panel.set_provider_model("deepseek", "deepseek-flash"));
    panel.run_command("computer models");
    let terminal = selection_script(VecDeque::from([press(KeyCode::Char('i'))]), panel, 80, 24);
    for text in ["Actual:", "deepseek-flash", "claude-opus-5-6", "gpt-6.3-astra", "/computer model", "revoca el acceso"] {
        find(&terminal, text);
    }
}

#[test]
fn computer_models_lists_local_routes_without_changing_selection_or_authority() {
    let (_dir, db, mut panel) = real_panel();
    assert!(panel.set_provider_model("deepseek", "deepseek-v4-pro"));
    let before = stored(&db);
    let lookups = crate::assistant::discovery::snapshot_calls();
    panel.run_command("computer models");
    assert_eq!(crate::assistant::discovery::snapshot_calls(), lookups, "local menu must not trigger provider discovery");
    let (_, output) = last_output(&panel);
    for line in [
        "Actual: deepseek · deepseek-v4-pro",
        "flash   deepseek       deepseek-flash      AX + capturas con permiso",
        "opus    anthropic-api  claude-opus-5-6     AX + capturas con permiso",
        "astra   openai-api     gpt-6.3-astra       Solo AX",
        "/computer model <alias>",
    ] {
        assert!(output.contains(line), "{output}");
    }
    assert_eq!(stored(&db), before);
    assert!(panel.computer_indicator().is_none());
}

#[test]
fn computer_model_saves_native_pair_and_revokes_without_granting_access() {
    let (_dir, db, mut panel) = real_panel();
    for (key, engine, model) in [
        ("flash", "deepseek", "deepseek-flash"),
        ("opus", "anthropic-api", "claude-opus-5-6"),
        ("astra", "openai-api", "gpt-6.3-astra"),
    ] {
        assert!(crate::assistant::registry::get(engine).unwrap().native);
        crate::aether::activate_computer_fixture(&panel._backend.as_ref().unwrap().aether);
        assert!(panel.computer_indicator().is_some());
        let before = audits(&db);
        panel.run_command(&format!("computer model {key}"));
        assert_eq!(audits(&db), before + 1);
        assert_eq!(Memory::open(&db).unwrap().engine_settings().engine, engine);
        assert_eq!(stored(&db).0[engine], model);
        assert!(panel.engine_label().unwrap().contains(model));
        assert!(panel.note().unwrap().contains("vuelve a autorizar"));
        assert!(panel.computer_indicator().is_none());
        panel.run_command("computer models");
        assert!(last_output(&panel).1.contains(&format!("Actual: {engine} · {model}")));
    }
}

#[test]
fn computer_model_refusals_preserve_settings_and_existing_off_and_status_work() {
    let (_dir, db, mut panel) = real_panel();
    let before = stored(&db);
    let label = panel.engine_label();
    crate::aether::activate_computer_fixture(&panel._backend.as_ref().unwrap().aether);
    for cmd in ["computer model", "computer model nope", "computer model opus extra", "computer models flash"] {
        panel.run_command(cmd);
        assert_eq!(panel.note(), Some("Usa /computer models o /computer model <alias>."));
        assert!(panel.computer_indicator().is_some());
        assert_eq!(stored(&db), before);
        assert_eq!(panel.engine_label(), label);
    }
    assert!(panel.start(panel.engine.clone().unwrap(), STATE_COMMAND, |_| Ok(Finished::default())));
    panel.run_command("computer model opus");
    assert_eq!(panel.note(), Some(BUSY_NOTE));
    assert_eq!(stored(&db), before);
    assert!(panel.computer_indicator().is_some());
    panel.run_command("computer off");
    assert_eq!(panel.note(), Some("Computer Use off."));
    panel.turn = None;
    panel.run_command("computer status");
    assert!(panel.note().unwrap().starts_with("Computer Use is off."));

}

// ---------- the two-step `/model` picker over the panel (T9, S17) ----------

fn audits(db: &std::path::Path) -> usize {
    stored(db).1
}

#[test]
fn engine_picker_and_model_command_accept_the_native_dispatch_catalog() {
    use crate::aether::dispatch::models::choices;
    use crate::assistant::{actions::launch, discovery::{self, Found, Source}};

    let (_dir, db, mut panel) = real_panel();
    for (program, engine, source, id) in [
        ("codex", "openai", Source::Codex, "gpt-6.3-astra"),
        ("claude", "claude", Source::Claude, "claude-future"),
    ] {
        let _live = discovery::inject(source, [id, "next-release"].map(|name| Found {
            id: name.into(), display: None, efforts: None, default_effort: None,
        }).into());
        let offered = choices(program);
        assert!(offered.iter().any(|(model, _)| *model == id));
        for (model, _) in offered {
            launch::validate(program, model, "", "").unwrap();
            let before = audits(&db);
            assert!(panel.set_provider_model(engine, model), "{engine}/{model}");
            let memory = Memory::open(&db).unwrap();
            assert_eq!(memory.engine_settings().engine, engine);
            assert_eq!(memory.engine_models()[engine], model);
            assert_eq!(audits(&db), before + 1);
            assert!(panel.engine_label().unwrap().contains(model));
        }
        panel.run_command("model");
        assert!(panel.note().unwrap().contains(id));
        let before = audits(&db);
        panel.run_command(&format!("model {id}"));
        assert_eq!(stored(&db).0[engine], id);
        assert_eq!(audits(&db), before + 1);
        assert!(panel.engine_label().unwrap().contains(id));

        let saved = stored(&db);
        assert!(!panel.set_provider_model(engine, "not-in-catalog"));
        panel.run_command("model not-in-catalog");
        assert_eq!(stored(&db), saved);
        assert_eq!(Memory::open(&db).unwrap().engine_settings().engine, engine);
    }
}

#[test]
fn a_provider_and_its_model_are_saved_in_one_audited_change_and_the_header_and_note_agree() {
    let (_dir, db, mut panel) = real_panel();
    let before = audits(&db);
    assert!(panel.set_provider_model("claude", "claude-opus-5-5"));
    let note = panel.note().unwrap().to_owned();
    assert!(note.contains("claude") && note.contains("claude-opus-5-5") && note.contains("próximo turno"), "{note}");
    assert_eq!(panel.engine_label().as_deref(), Some("claude · claude-opus-5-5 · medium"), "the header reads it on the very next redraw");
    assert_eq!(audits(&db), before + 1, "one change, one audit row");
    let memory = Memory::open(&db).unwrap();
    assert_eq!(memory.engine_settings().engine, "claude");
    assert_eq!(memory.engine_models().get("claude").map(String::as_str), Some("claude-opus-5-5"));
}

/// QA finding 3: a provider picked for the next turn while a turn runs must not relabel the running turn. The backend
/// pins the engine at turn start (`chat_snapshot`) and `/cost` records whoever answered, so the live row keeps the
/// engine the turn started with; the header and the note say the new choice, for the next turn.
#[test]
fn the_live_row_keeps_the_running_turns_engine_when_another_is_picked_for_the_next() {
    let (_dir, _db, mut panel) = real_panel();
    assert!(panel.set_provider_model("deepseek", "deepseek-flash"));
    let (release, wait) = std::sync::mpsc::channel::<()>();
    assert!(panel.start(panel.engine.clone().unwrap(), STATE_COMMAND, move |_| { let _ = wait.recv(); Ok(Finished::default()) }));
    panel.turn.as_mut().unwrap().started = Instant::now() - Duration::from_secs(15);
    let before = panel.activity().unwrap().progress.unwrap();
    assert!(before.contains("deepseek"), "{before}");
    assert!(panel.set_provider_model("claude", "claude-opus-5-5"), "the picker still saves while a turn runs");
    assert!(panel.note().unwrap().contains("próximo turno"));
    assert_eq!(panel.engine_label().as_deref(), Some("claude · claude-opus-5-5 · medium"), "the header says the next turn's engine");
    let during = panel.activity().unwrap().progress.unwrap();
    assert!(during.contains("deepseek") && !during.contains("claude"), "the running turn keeps its own engine: {during}");
    release.send(()).unwrap();
    wait_idle(&mut panel);
    assert!(panel.activity().is_none());
}

#[test]
fn a_refused_provider_and_model_writes_nothing_and_never_shows_as_applied() {
    let (_dir, db, mut panel) = real_panel();
    panel.run_command("provider deepseek");
    let (before, label) = (stored(&db), panel.engine_label());
    for (engine, model) in [("claude", "gpt-9"), ("deepseek", "sonnet"), ("auto", "deepseek-flash"), ("gpt", "x")] {
        assert!(!panel.set_provider_model(engine, model), "{engine}/{model}");
        let note = panel.note().unwrap();
        assert!(note.contains("no se cambió nada") && !note.contains("próximo turno") && !note.contains(model), "{engine}/{model}: {note}");
        assert_eq!(stored(&db), before, "{engine}/{model}");
        assert_eq!(panel.engine_label(), label);
    }
    assert_eq!(Memory::open(&db).unwrap().engine_settings().engine, "deepseek");
}

#[test]
fn a_provider_and_model_without_a_chat_change_nothing_and_say_so() {
    let (_, _, mut panel) = fixture(vec![], false);
    assert!(!panel.set_provider_model("deepseek", "deepseek-flash"));
    assert_eq!(panel.note(), Some("Sin chat no hay ajustes que cambiar."));
}

#[test]
fn set_provider_reports_whether_it_saved() {
    let (_dir, _db, mut panel) = real_panel();
    assert!(panel.set_provider("auto"));
    assert!(panel.set_provider("deepseek"));
    assert!(!panel.set_provider("gpt"));
    assert!(panel.note().unwrap().contains("Uso: /provider"));
    let (_, _, mut bare) = fixture(vec![], false);
    assert!(!bare.set_provider("auto"));
}

#[test]
fn the_saved_model_of_a_provider_is_the_stored_one_or_the_active_providers_own() {
    let (_dir, _db, mut panel) = real_panel();
    assert_eq!(panel.saved_model("claude"), None, "nothing saved and not the active provider");
    panel.run_command("provider deepseek");
    assert_eq!(panel.saved_model("deepseek").as_deref(), Some("deepseek-flash"), "the active provider answers with its own model");
    assert_eq!(panel.saved_model("agy"), None);
    panel.run_command("model deepseek-v4-pro");
    panel.run_command("provider agy");
    assert_eq!(panel.saved_model("deepseek").as_deref(), Some("deepseek-v4-pro"), "a stored model survives the engine change");
    let (_, _, bare) = fixture(vec![], false);
    assert_eq!(bare.saved_model("deepseek"), None);
}

#[test]
fn a_stored_claude_alias_is_shown_by_its_full_name_and_opening_never_rewrites_the_row() {
    for (alias, full, effort) in [("sonnet", "claude-sonnet-5-5", "high"), ("opus", "claude-opus-5-6", "medium"), ("fable", "claude-fable-5-2", "high")] {
        let (_dir, db, mut panel) = real_panel();
        panel._backend.as_ref().unwrap().assistant.set_engine("claude", true, 1).unwrap();
        panel.run_command(&format!("model {alias}"));
        assert_eq!(stored(&db).0.get("claude").map(String::as_str), Some(alias), "the text form stores what was typed");
        let before = stored(&db);
        assert_eq!(panel.engine_label().as_deref(), Some(format!("claude · {full} · {effort}").as_str()), "{alias}");
        assert_eq!(panel.saved_model("claude").as_deref(), Some(full), "{alias}");
        assert_eq!(stored(&db), before, "reading it for display writes nothing");
    }
}

// ---------- /effort (T4, S2, S3) over the real engine and a temporary database ----------

fn efforts_stored(db: &std::path::Path) -> (std::collections::BTreeMap<String, String>, std::collections::BTreeMap<String, String>, usize) {
    let m = Memory::open(db).unwrap();
    (m.engine_models(), m.engine_efforts(), m.audit_list(100).iter().filter(|e| e.action_kind == "engine_settings").count())
}

fn claude_panel() -> (Dir, std::path::PathBuf, Panel) {
    let (dir, db, mut panel) = real_panel();
    panel._backend.as_ref().unwrap().assistant.set_engine("claude", true, 1).unwrap();
    panel.run_command("effort");
    (dir, db, panel)
}

#[test]
fn effort_alone_says_the_model_its_current_effort_the_default_and_the_levels_and_writes_nothing() {
    let (_dir, db, mut panel) = claude_panel();
    let before = efforts_stored(&db);
    assert_eq!(
        panel.note(),
        Some("Esfuerzo de claude · Claude Sonnet 5.5: low, medium, high (predeterminado) (actual), xhigh, max · uso: /effort <nivel> (o /effort default)")
    );
    panel.run_command("effort xhigh");
    panel.run_command("effort");
    assert_eq!(
        panel.note(),
        Some("Esfuerzo de claude · Claude Sonnet 5.5: low, medium, high (predeterminado), xhigh (actual), max · uso: /effort <nivel> (o /effort default)")
    );
    let after = efforts_stored(&db);
    panel.run_command("effort");
    assert_eq!(efforts_stored(&db), after, "asking writes nothing");
    assert_eq!(before.2 + 1, after.2, "only the set before it was audited");
}

#[test]
fn effort_with_a_level_saves_it_audited_says_when_it_applies_and_the_header_follows() {
    let (_dir, db, mut panel) = claude_panel();
    let before = efforts_stored(&db);
    panel.run_command("effort XHigh");
    assert_eq!(panel.note(), Some("Esfuerzo de claude: xhigh (desde el próximo turno)"));
    let (models, efforts, audits) = efforts_stored(&db);
    assert_eq!(efforts.get("claude").map(String::as_str), Some("xhigh"), "the table's spelling");
    assert_eq!((models, audits), (before.0, before.2 + 1), "one audit row, no model change");
    assert_eq!(panel.engine_label().as_deref(), Some("claude · claude-sonnet-5-5 · xhigh"));
}

#[test]
fn effort_on_agy_switches_the_model_id_and_the_answer_names_it() {
    let (_dir, db, mut panel) = real_panel();
    panel.run_command("provider agy");
    panel.run_command("model gemini-4-hydrogen-medium");
    panel.run_command("effort high");
    assert_eq!(panel.note(), Some("Esfuerzo de agy: high · modelo: gemini-4-hydrogen-high (desde el próximo turno)"));
    let (models, efforts, _) = efforts_stored(&db);
    assert_eq!(models.get("agy").map(String::as_str), Some("gemini-4-hydrogen-high"));
    assert!(efforts.is_empty(), "AGY keeps no separate effort");
    assert_eq!(panel.engine_label().as_deref(), Some("agy · gemini-4-hydrogen-high"), "the id already says it: nothing extra");
    panel.run_command("effort");
    assert_eq!(
        panel.note(),
        Some("Esfuerzo de agy · Gemini 4 Hydrogen (High): low, medium, high (actual), xhigh · uso: /effort <nivel> (o /effort default)")
    );
}

#[test]
fn effort_under_auto_acts_on_the_engine_that_answers_and_says_so() {
    let (_dir, db, mut panel) = real_panel();
    panel.run_command("provider auto");
    panel.run_command("model gemini-4-hydrogen-low");
    panel.run_command("effort medium");
    let note = panel.note().unwrap().to_owned();
    assert!(note.contains("auto") && note.contains("agy") && note.contains("gemini-4-hydrogen-medium"), "{note}");
    assert_eq!(efforts_stored(&db).0.get("agy").map(String::as_str), Some("gemini-4-hydrogen-medium"));
}

#[test]
fn effort_default_forgets_the_saved_level_and_agy_refuses_it_changing_nothing() {
    let (_dir, db, mut panel) = claude_panel();
    panel.run_command("effort max");
    assert_eq!(efforts_stored(&db).1.get("claude").map(String::as_str), Some("max"));
    let audits = efforts_stored(&db).2;
    panel.run_command("effort default");
    assert_eq!(panel.note(), Some("Esfuerzo de claude: high (predeterminado, desde el próximo turno)"));
    assert!(efforts_stored(&db).1.is_empty());
    assert_eq!(efforts_stored(&db).2, audits + 1);
    assert_eq!(panel.engine_label().as_deref(), Some("claude · claude-sonnet-5-5 · high"));

    panel.run_command("provider agy");
    panel.run_command("model gemini-4-hydrogen-high");
    let before = efforts_stored(&db);
    panel.run_command("effort default");
    assert_eq!(panel.note(), Some("Antigravity lleva el esfuerzo en el modelo: elige otro nivel con /effort"));
    assert_eq!(efforts_stored(&db), before);
}

#[test]
fn an_unknown_or_unsupported_level_lists_the_valid_ones_and_changes_nothing() {
    let (_dir, db, mut panel) = claude_panel();
    let before = efforts_stored(&db);
    for typed in ["effort ultra", "effort --evil", "effort high extra", "effort 9"] {
        panel.run_command(typed);
        assert_eq!(
            panel.note(),
            Some("Esfuerzo desconocido para Claude Sonnet 5.5; válidos: low, medium, high, xhigh, max, default. Uso: /effort <nivel> (o /effort default)"),
            "{typed}"
        );
        assert_eq!(efforts_stored(&db), before, "{typed}");
    }
    panel.run_command("model claude-opus-4-6");
    let before = efforts_stored(&db);
    panel.run_command("effort xhigh");
    let note = panel.note().unwrap();
    assert!(note.contains("válidos: low, medium, high, max, default") && !note.contains("aplicado"), "{note}");
    assert_eq!(efforts_stored(&db), before, "Opus 4.6 has no xhigh");
}

#[test]
fn a_model_without_efforts_says_so_and_refuses_any_level() {
    let (_dir, db, mut panel) = real_panel();
    panel.run_command("provider agy");
    panel.run_command("model gemini-pro-orchestrator-neon");
    let before = efforts_stored(&db);
    panel.run_command("effort");
    assert_eq!(panel.note(), Some("Esfuerzo de agy · Orchestrator (Neon): este modelo no tiene niveles de esfuerzo."));
    panel.run_command("effort high");
    assert_eq!(panel.note(), Some("Esfuerzo de agy · Orchestrator (Neon): este modelo no tiene niveles de esfuerzo; no se cambió nada."));
    assert_eq!(efforts_stored(&db), before);
    assert_eq!(panel.engine_label().as_deref(), Some("agy · gemini-pro-orchestrator-neon"), "no effort in the header");
    assert!(panel.effort_choices().is_empty());
}

#[test]
fn the_effort_hint_choices_are_the_levels_of_the_active_model_plus_default() {
    let (_dir, _db, mut panel) = claude_panel();
    assert_eq!(panel.effort_choices(), ["low", "medium", "high", "xhigh", "max", "default"]);
    panel.run_command("model claude-opus-4-6");
    assert_eq!(panel.effort_choices(), ["low", "medium", "high", "max", "default"]);
    let (_, _, bare) = fixture(vec![], false);
    assert!(bare.effort_choices().is_empty());
}

#[test]
fn the_header_shows_the_effort_that_applies_and_deepseeks_default_is_none() {
    let (_dir, _db, mut panel) = real_panel();
    panel.run_command("provider deepseek");
    assert_eq!(panel.engine_label().as_deref(), Some("deepseek · deepseek-flash · none"));
    panel.run_command("effort high");
    assert_eq!(panel.engine_label().as_deref(), Some("deepseek · deepseek-flash · high"));
}

#[test]
fn effort_without_a_chat_changes_nothing_and_says_what_model_says() {
    let (_, _, mut panel) = fixture(vec![], false);
    for line in ["effort", "effort high", "effort default"] {
        panel.run_command(line);
        assert_eq!(panel.note(), Some("Sin chat no hay modelo que cambiar."), "{line}");
    }
}

// ---------- the effort picker the panel builds for a bare `/effort` (T6, S6) ----------

#[test]
fn the_panel_builds_the_effort_picker_from_the_active_model_and_writes_nothing() {
    let (_dir, db, mut panel) = claude_panel();
    let before = efforts_stored(&db);
    let mut picker = panel.effort_picker().expect("claude Sonnet has levels");
    assert_eq!(picker.len(), 6, "five levels and default");
    assert_eq!(picker.cursor_effort(), Some("high"), "the table default is the current effort");
    panel.run_command("effort max");
    picker = panel.effort_picker().unwrap();
    assert_eq!(picker.cursor_effort(), Some("max"), "the saved effort");
    let after = efforts_stored(&db);
    let _ = panel.effort_picker();
    assert_eq!(efforts_stored(&db), after, "building it writes nothing");
    assert_ne!(after, before, "only the typed form wrote");
}

#[test]
fn the_panel_builds_no_effort_picker_without_levels_or_without_a_chat() {
    let (_dir, _db, mut panel) = real_panel();
    panel.run_command("provider agy");
    panel.run_command("model gemini-pro-orchestrator-neon");
    assert!(panel.effort_picker().is_none(), "a model without efforts");
    let (_, _, bare) = fixture(vec![], false);
    assert!(bare.effort_picker().is_none(), "no chat");
}

#[test]
fn the_panel_applies_a_picked_level_through_the_text_form() {
    let (_dir, db, mut panel) = claude_panel();
    panel.apply_effort("xhigh");
    assert_eq!(panel.note(), Some("Esfuerzo de claude: xhigh (desde el próximo turno)"));
    assert_eq!(efforts_stored(&db).1.get("claude").map(String::as_str), Some("xhigh"));
    panel.apply_effort("default");
    assert_eq!(panel.note(), Some("Esfuerzo de claude: high (predeterminado, desde el próximo turno)"));
    assert!(efforts_stored(&db).1.is_empty());
}

/// Synthetic readings only: this fixture claims no access to real project files or memory.
fn context_conversation() -> Panel {
    let (_, tx, mut panel) = fixture(vec![turn("user", "Contrasta la memoria con el contexto disponible y explica los límites.")], false);
    for event in [
        AetherEvent::Say { text: "Voy a contrastar la memoria con las lecturas de esta sesión.".into(), is_final: false },
        AetherEvent::Tool { tool: "memory_search".into(), ok: true, summary: "fixture".into() },
        AetherEvent::Tool { tool: "memory_observation".into(), ok: true, summary: "fixture".into() },
        AetherEvent::Tool { tool: "session_list".into(), ok: true, summary: "fixture".into() },
        AetherEvent::Say { text: "## Resultado\nLa memoria aporta decisiones anteriores; el radar muestra actividad reciente. Son evidencias complementarias, no equivalentes: una lectura de actividad no demuestra por sí sola que alguien haya inspeccionado el contenido actual del proyecto.\n\n## Evidencia y límites\n- Engram: recuperé la observación completa, no solo el resultado abreviado de una búsqueda.\n- Radar: consulté sesiones y estados registrados para contrastar el trabajo anunciado.\n- Proyecto: no leí archivos en este turno. No puedo afirmar que el código coincida con lo recordado.\n\n## Siguiente paso\nContrastar los archivos relevantes antes de recomendar cambios concretos.\n\n### Fuentes consultadas (este turno)\n- Engram · memory_search, memory_observation · observation_481\n- Aether · session_list · session_demo".into(), is_final: true },
    ] { tx.send(event).unwrap(); }
    panel.poll();
    panel
}

#[test]
fn grounded_synthesis_fixture_survives_full_and_narrow_terminal_layouts() {
    for (w, h) in [(120, 52), (60, 64)] {
        let panel = context_conversation();
        let terminal = context_drawn(w, h, &panel);
        let text: String = terminal.backend().buffer().content.iter().map(|c| c.symbol()).collect();
        // The calls are one row in words; their names are only where the answer itself cites them.
        for expected in ["✦ Aether", "Resultado", "▸ 3 pasos · memoria y sesiones"] {
            assert!(text.contains(expected), "{w}x{h} missing {expected}: {text}");
        }
        assert!(!text.contains("observation_481") && !text.contains("memory_search, memory_observation"), "source details stay in the collapsed line of the turn: {w}x{h} {text}");
        let first = context_drawn(w, h, &panel);
        let second = context_drawn(w, h, &panel);
        assert_eq!(first.backend().buffer(), second.backend().buffer(), "stable redraw");
    }
}

#[test]
#[ignore = "design preview: AETHER_TUI_PREVIEW selects the HTML output file"]
fn write_grounded_chat_preview() {
    let Some(path) = std::env::var_os("AETHER_TUI_PREVIEW") else { return };
    let mut page = String::from("<!doctype html><meta charset=\"utf-8\"><title>Aether grounded chat</title><style>body{background:#0c0e20;color:#ddd;font:14px system-ui;padding:24px}pre{font:15px/1.3 Consolas,monospace}pre span{display:inline-block;height:1.3em;vertical-align:top}h2{font-weight:500}</style>");
    for (w, h) in [(120, 52), (60, 64)] {
        let panel = context_conversation();
        let terminal = context_drawn(w, h, &panel);
        page.push_str(&format!("<h2>{w} × {h} · contexto contrastado (datos de ejemplo)</h2>"));
        page.push_str(&crate::tui::preview::html(terminal.backend().buffer()));
    }
    std::fs::write(path, page).unwrap();
}


fn context_drawn(w: u16, h: u16, panel: &Panel) -> Terminal<TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|frame| {
        let area = frame.area();
        let block = crate::tui::theme::block(crate::tui::AETHER_TITLE);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        crate::tui::chat::render(frame, inner, panel);
    }).unwrap();
    terminal
}

// ---------- tui-five-adjustments S5: a drag copies the text it was dragged over ----------

fn drag_run(before: Vec<Event>, drag: Option<((u16, u16), (u16, u16))>, panel: Panel) -> Terminal<TestBackend> {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let mut script: VecDeque<Event> = before.into();
    if let Some(((x1, y1), (x2, y2))) = drag {
        let at = |kind, column, row| Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
        script.extend([at(MouseEventKind::Down(MouseButton::Left), x1, y1), at(MouseEventKind::Up(MouseButton::Left), x2, y2)]);
    }
    selection_script(script, panel, 120, 30)
}

fn selection_script(mut script: VecDeque<Event>, panel: Panel, width: u16, height: u16) -> Terminal<TestBackend> {
    script.push_back(ctrl_c());
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    crate::tui::run_loop_chat(&mut terminal, crate::tui::one_at_a_time(|| Ok(script.pop_front())), || None, |_| None, Some(panel), || {}, || {}).unwrap();
    terminal
}

/// Where `needle` starts and ends on the last frame (columns of its first and last character, its row).
fn find(terminal: &Terminal<TestBackend>, needle: &str) -> ((u16, u16), (u16, u16)) {
    let buf = terminal.backend().buffer();
    for y in 0..buf.area.height {
        let row: Vec<&str> = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
        let text: String = row.concat();
        if let Some(byte) = text.find(needle) {
            let x = text[..byte].chars().count() as u16;
            return ((x, y), (x + needle.chars().count() as u16 - 1, y));
        }
    }
    panic!("{needle} not on screen");
}

fn reversed(terminal: &Terminal<TestBackend>) -> usize {
    terminal.backend().buffer().content().iter().filter(|c| c.modifier.contains(ratatui::style::Modifier::REVERSED)).count()
}

#[test]
fn layered_answers_click_and_keyboard_share_the_same_title_in_the_loop() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let seed = || fixture(vec![turn("aether", "Listo.\n## Informe\ngirasoles\n## Pasos\nleer")], false);
    let mut script = VecDeque::from([press(KeyCode::Char('i'))]);
    let closed = selection_script(script.clone(), seed().2, 120, 30);
    let ((column, row), _) = find(&closed, "Informe");
    for kind in [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)] {
        script.push_back(Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }));
    }
    let (fake, _, panel) = seed();
    let open = selection_script(script.clone(), panel, 120, 30);
    find(&open, "girasoles");
    assert!(said(&fake).is_empty());
    script.push_back(Event::Key(KeyEvent::new_with_kind(KeyCode::Char('o'), KeyModifiers::ALT, KeyEventKind::Press)));
    let again = selection_script(script, seed().2, 120, 30);
    assert_eq!(find(&again, "Informe"), find(&closed, "Informe"));
    assert!(!again.backend().buffer().content().iter().any(|c| c.symbol() == "▾"));
}

#[test]
fn quote_selection_previews_removes_and_only_sends_with_a_question() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let seed = || fixture(vec![turn("aether", "Puedes reanudarlo aquí.")], true);
    let quote = || Event::Key(KeyEvent::new_with_kind(KeyCode::Char('c'), KeyModifiers::ALT, KeyEventKind::Press));
    for (w, h) in [(80, 24), (120, 30)] {
        let mut script = VecDeque::from([press(KeyCode::Char('i'))]);
        let baseline = selection_script(script.clone(), seed().2, w, h);
        let (first, last) = find(&baseline, "reanudarlo");
        let at = |kind, (column, row)| Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
        script.extend([at(MouseEventKind::Down(MouseButton::Left), first), at(MouseEventKind::Up(MouseButton::Left), last), quote()]);
        let (fake, _, panel) = seed();
        let preview = selection_script(script.clone(), panel, w, h);
        find(&preview, "«reanudarlo»");
        assert!(said(&fake).is_empty());
        assert_eq!(crate::tui::clipboard::get().unwrap().as_deref(), Some("reanudarlo"));
        let mut removed = script.clone();
        removed.push_back(quote());
        let cleared = selection_script(removed, seed().2, w, h);
        assert!(!cleared.backend().buffer().content().iter().any(|c| c.symbol() == "«"));

        // The turn is still running on the last frame: closing the panel is what ends it.
        let (fake, _, panel) = seed();
        script.extend(typed("¿Qué significa?"));
        script.push_back(press(KeyCode::Enter));
        // In the stacked layout the live status occupies the bottom of the
        // transcript. Scroll back to the start of the multiline bubble.
        if w == 80 { script.push_back(press(KeyCode::PageUp)); }
        let sent = selection_script(script, panel, w, h);
        assert_eq!(said(&fake), ["> reanudarlo\n\n¿Qué significa?"]);
        find(&sent, "│ reanudarlo");
    }
}

#[test]
fn quote_selection_cannot_answer_a_pending_confirmation() {
    let (fake, tx, mut panel) = fixture(vec![turn("aether", "sí")], false);
    ask(&fake, &tx, &[], crate::collector::now_ms() + 60_000);
    panel.poll();
    assert_eq!(panel.question_keys(), Question::Plain);
    assert_eq!(panel.submit_quoted("> sí\n\nsí", vec![], None), Submit::Unavailable);
    assert!(said(&fake).is_empty());
    assert_eq!(panel.question_keys(), Question::Plain);
    assert_eq!(panel.queue_len(), 0);
}

#[test]
fn a_drag_over_a_message_in_input_focus_copies_exactly_that_message() {
    let words = "respuesta para copiar";
    let seeded = || fixture(vec![turn("aether", words)], false).2;
    let (from, to) = find(&drag_run(vec![press(KeyCode::Char('i'))], None, seeded()), words);
    crate::tui::clipboard::set("antes").unwrap();
    let terminal = drag_run(vec![press(KeyCode::Char('i'))], Some((from, to)), seeded());
    assert_eq!(crate::tui::clipboard::get().unwrap().as_deref(), Some(words));
    assert_eq!(reversed(&terminal), words.chars().count());
}

#[test]
fn chat_drag_stays_inside_the_transcript_in_both_directions() {
    let words = "primera línea\nsegunda línea\ntercera línea";
    let seeded = || fixture(vec![turn("aether", words)], false).2;
    let before = || vec![press(KeyCode::Char('i'))];
    let baseline = drag_run(before(), None, seeded());
    let (first, _) = find(&baseline, "primera línea");
    let (_, last) = find(&baseline, "tercera línea");
    for (from, to, expected) in [
        (first, (119, 29), "primera línea\n   segunda línea\n   tercera línea"),
        (last, (0, 0), " ✦ Aether\n\n   primera línea\n   segunda línea\n   tercera línea"),
    ] {
        crate::tui::clipboard::set("antes").unwrap();
        let terminal = drag_run(before(), Some((from, to)), seeded());
        assert_eq!(crate::tui::clipboard::get().unwrap().as_deref(), Some(expected));
        let buf = terminal.backend().buffer();
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                if buf[(x, y)].modifier.contains(ratatui::style::Modifier::REVERSED) {
                    assert!((first.1 - 2..=last.1).contains(&y), "selected non-transcript row ({x}, {y})");
                    assert!((first.0 - 3..118).contains(&x), "selected outside transcript column ({x}, {y})");
                }
            }
        }
    }
}

/// A drag rarely starts on the first letter: one that starts on the chat's border or margins, or in the input, must not
/// take the cells of the other columns either.
#[test]
fn a_drag_from_the_edges_of_the_chat_never_takes_the_other_columns() {
    let words = "primera línea\nsegunda línea\ntercera línea";
    let seeded = || fixture(vec![turn("aether", words)], false).2;
    let draft = || [vec![press(KeyCode::Char('i'))], typed("borrador")].concat();
    for (width, height) in [(140, 40), (180, 50)] {
        let run = |drag: Option<((u16, u16), (u16, u16))>| {
            use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
            let mut script: VecDeque<Event> = draft().into();
            if let Some((from, to)) = drag {
                for (kind, (column, row)) in [(MouseEventKind::Down(MouseButton::Left), from), (MouseEventKind::Up(MouseButton::Left), to)] {
                    script.push_back(Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }));
                }
            }
            selection_script(script, seeded(), width, height)
        };
        let baseline = run(None);
        let (first, _) = find(&baseline, "primera línea");
        let (_, last) = find(&baseline, "tercera línea");
        let input = find(&baseline, "borrador").0;
        let margin = (first.0 - 4, first.1);
        for (from, to, expected) in [
            (margin, (width - 1, last.1), "   primera línea\n   segunda línea\n   tercera línea"),
            (margin, (0, last.1), "   primera línea\n   segunda línea\n"),
        ] {
            crate::tui::clipboard::set("antes").unwrap();
            let terminal = run(Some((from, to)));
            assert_eq!(crate::tui::clipboard::get().unwrap().as_deref(), Some(expected), "{width}x{height} {from:?}");
            let buf = terminal.backend().buffer();
            for y in 0..height { for x in 0..first.0 - 3 {
                assert!(!buf[(x, y)].modifier.contains(ratatui::style::Modifier::REVERSED), "({x}, {y}) is outside the chat");
            } }
        }
        // From the input up over the conversation: the input's own row, nothing beside it.
        crate::tui::clipboard::set("antes").unwrap();
        run(Some((input, (0, first.1))));
        let copied = crate::tui::clipboard::get().unwrap().unwrap();
        assert!(!copied.contains("línea") && !copied.contains("RADAR") && copied.lines().count() <= 3, "{copied}");
    }
}

#[test]
fn transcript_selection_follows_narrow_and_scrolled_viewports() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    for (width, height) in [(80, 24), (140, 40), (180, 50)] {
        let words = (0..100).map(|n| format!("línea {n:03}")).collect::<Vec<_>>().join("\n");
        let seeded = || fixture(vec![turn("aether", &words)], false).2;
        let before = || VecDeque::from([press(KeyCode::Char('i')), press(KeyCode::PageUp)]);
        let baseline = selection_script(before(), seeded(), width, height);
        let buf = baseline.backend().buffer();
        let visible = (0..height).filter_map(|y| {
            let text: String = (0..width).map(|x| buf[(x, y)].symbol()).collect();
            text.find("línea 0").map(|byte| (text[..byte].chars().count() as u16, y))
        }).collect::<Vec<_>>();
        assert!(visible.len() > 1);
        let first = visible[0];
        let last = *visible.last().unwrap();
        let expected = visible.iter().map(|&(_, y)| {
            let start = if y == first.1 { first.0 } else { first.0 - 3 };
            let row: String = (start..width - 2).map(|x| buf[(x, y)].symbol()).collect();
            row.trim_end().to_owned()
        }).collect::<Vec<_>>().join("\n");
        let at = |kind, (column, row)| Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
        let mut script = before();
        script.extend([
            at(MouseEventKind::Down(MouseButton::Left), first),
            at(MouseEventKind::Drag(MouseButton::Left), (width - 1, height - 1)),
            at(MouseEventKind::Up(MouseButton::Left), (width - 1, height - 1)),
        ]);
        let terminal = selection_script(script, seeded(), width, height);
        assert_eq!(crate::tui::clipboard::get().unwrap().as_deref(), Some(expected.as_str()), "{width}x{height}");
        let buf = terminal.backend().buffer();
        for y in 0..height {
            for x in 0..width {
                if buf[(x, y)].modifier.contains(ratatui::style::Modifier::REVERSED) {
                    assert!((first.1..=last.1).contains(&y));
                    assert!((first.0 - 3..width - 2).contains(&x), "thumb/border/other pane selected");
                }
            }
        }
    }
}

#[test]
fn incoming_message_during_wheel_drag_does_not_replace_the_anchor() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let words = (0..90).map(|n| format!("row{n:02}")).collect::<Vec<_>>().join("\n");
    for (width, height) in [(80, 24), (140, 40), (180, 50)] {
        let baseline = selection_script(VecDeque::from([press(KeyCode::Char('i'))]), fixture(vec![turn("aether", &words)], false).2, width, height);
        let (at, _) = find(&baseline, "row89");
        let mouse = |kind| Event::Mouse(MouseEvent { kind, column: at.0, row: at.1, modifiers: KeyModifiers::NONE });
        let (_, tx, panel) = fixture(vec![turn("aether", &words)], false);
        let mut script = VecDeque::from([
            press(KeyCode::Char('i')),
            mouse(MouseEventKind::Down(MouseButton::Left)),
            mouse(MouseEventKind::Drag(MouseButton::Left)),
            mouse(MouseEventKind::ScrollUp),
            mouse(MouseEventKind::ScrollUp),
            mouse(MouseEventKind::Up(MouseButton::Left)),
            ctrl_c(),
        ]);
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        crate::tui::clipboard::set("antes").unwrap();
        crate::tui::run_loop_chat(&mut terminal, crate::tui::one_at_a_time(|| {
            let event = script.pop_front();
            if matches!(event, Some(Event::Mouse(MouseEvent { kind: MouseEventKind::Drag(_), .. }))) {
                tx.send(AetherEvent::Say { text: "incoming".into(), is_final: true }).unwrap();
            }
            Ok(event)
        }), || None, |_| None, Some(panel), || {}, || {}).unwrap();
        assert_eq!(crate::tui::clipboard::get().unwrap().as_deref(), Some("row83\n   row84\n   row85\n   row86\n   row87\n   row88\n   r"));
        assert!(!crate::tui::clipboard::get().unwrap().unwrap().contains("incoming"));
    }
}

/// staff-dsml-tui-selection S8/S10 ("Rueda en chat durante selección con coordenadas reales"): Windows Terminal sends no
/// drag events, so the cell where the wheel turns is the free end. The frame after the notch highlights from the press to
/// the text under the pointer, with no row offset and no ghost cells, and a release there copies exactly that text. A
/// notch that cannot scroll still moves the free end to the pointer, and draws it.
#[test]
fn the_wheel_during_a_chat_selection_moves_its_free_end_to_the_pointer() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let at = |kind, (column, row): (u16, u16)| Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
    // The text under the highlighted cells of the last frame, row by row, the blank end of each row dropped.
    let highlighted = |terminal: &Terminal<TestBackend>| {
        let buf = terminal.backend().buffer();
        (0..buf.area.height)
            .map(|y| (0..buf.area.width).filter(|&x| buf[(x, y)].modifier.contains(ratatui::style::Modifier::REVERSED)).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .filter(|row| !row.is_empty())
            .map(|row| row.trim_end().to_owned())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let focus = || VecDeque::from([press(KeyCode::Char('i'))]);
    let words = (0..90).map(|n| format!("row{n:02}")).collect::<Vec<_>>().join("\n");
    let seeded = || fixture(vec![turn("aether", &words)], false).2;
    let baseline = selection_script(focus(), seeded(), 120, 30);
    let (last, _) = find(&baseline, "row89");
    let (above, _) = find(&baseline, "row85");
    // Pressed on the «o» of «row89»; the wheel turns over the «w» of «row85», which is «row82» once three rows back.
    let (pressed, pointer) = ((last.0 + 1, last.1), (above.0 + 2, above.1));
    let script = || {
        let mut script = focus();
        script.extend([at(MouseEventKind::Down(MouseButton::Left), pressed), at(MouseEventKind::ScrollUp, pointer)]);
        script
    };
    crate::tui::clipboard::set("antes").unwrap();
    let terminal = selection_script(script(), seeded(), 120, 30);
    assert_eq!(highlighted(&terminal), "w82\n   row83\n   row84\n   row85\n   row86", "«row89» is below the view now");
    assert_eq!(crate::tui::clipboard::get().unwrap().as_deref(), Some("antes"), "nothing is copied before the release");
    let mut released = script();
    released.push_back(at(MouseEventKind::Up(MouseButton::Left), pointer));
    let terminal = selection_script(released, seeded(), 120, 30);
    assert_eq!(crate::tui::clipboard::get().unwrap().as_deref(), Some("w82\n   row83\n   row84\n   row85\n   row86\n   row87\n   row88\n   ro"));
    assert_eq!(highlighted(&terminal), "w82\n   row83\n   row84\n   row85\n   row86");
    // A conversation that fits its view does not scroll: the notch still takes the free end to the pointer.
    let words = "primera línea\nsegunda línea\ntercera línea";
    let seeded = || fixture(vec![turn("aether", words)], false).2;
    let baseline = selection_script(focus(), seeded(), 120, 30);
    let ((first, _), (third, _)) = (find(&baseline, "primera"), find(&baseline, "tercera"));
    let mut script = focus();
    script.extend([at(MouseEventKind::Down(MouseButton::Left), third), at(MouseEventKind::ScrollUp, first)]);
    let terminal = selection_script(script, seeded(), 120, 30);
    assert_eq!(highlighted(&terminal), "primera línea\n   segunda línea\n   t");
}

#[test]
fn resize_cancels_a_transcript_drag_without_copying() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let seeded = || fixture(vec![turn("aether", "respuesta para copiar")], false).2;
    let (from, to) = find(&drag_run(vec![press(KeyCode::Char('i'))], None, seeded()), "respuesta para copiar");
    let at = |kind, (column, row)| Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
    crate::tui::clipboard::set("antes").unwrap();
    let script = VecDeque::from([
        press(KeyCode::Char('i')),
        at(MouseEventKind::Down(MouseButton::Left), from),
        at(MouseEventKind::Drag(MouseButton::Left), to),
        Event::Resize(100, 28),
        at(MouseEventKind::Up(MouseButton::Left), to),
    ]);
    let terminal = selection_script(script, seeded(), 120, 30);
    assert_eq!(crate::tui::clipboard::get().unwrap().as_deref(), Some("antes"));
    assert_eq!(reversed(&terminal), 0);
}

#[test]
fn verifier_production_history_preserves_draft_through_completed_command() {
    let (fake, _, panel) = fixture(vec![], false);
    fake.release.send(Ok(())).unwrap();
    let mut script = VecDeque::from([
        press(KeyCode::Char('i')),
        Event::Paste("prior".into()),
        press(KeyCode::Enter),
        Event::Paste("é draft".into()),
        press(KeyCode::Home),
        press(KeyCode::Right),
        press(KeyCode::Up),
        press(KeyCode::Esc),
        press(KeyCode::Char(':')),
        Event::Paste("zzz".into()),
        press(KeyCode::Enter),
        press(KeyCode::Down),
        ctrl_c(),
    ]);
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    crate::tui::run_loop_chat(
        &mut terminal,
        crate::tui::one_at_a_time(|| {
            if script.len() == 10 {
                std::thread::sleep(Duration::from_millis(50));
            }
            Ok(script.pop_front())
        }),
        || None,
        |_| None,
        Some(panel),
        || {},
        || {},
    ).unwrap();
    let buf = terminal.backend().buffer();
    let row = (0..120).map(|x| buf[(x, 29)].symbol()).collect::<String>();
    // Chatting, the bar is the foot of AETHER's column: the row starts with the detail's border.
    let bar = row.split_once('╯').map_or(row.as_str(), |(_, rest)| rest);
    assert!(bar.starts_with(" INPUT  ❯ é draft"), "lost parked draft: {row:?}");
    assert_eq!(*fake.said.lock().unwrap(), ["prior"]);
}

#[test]
fn a_press_that_opens_the_chat_layout_starts_no_selection() {
    // Stacked (80×30), from navigation focus a press on AETHER focuses the input and the chat layout gives AETHER a larger
    // share, so its panel moves: the cells under the release are not the ones the press was on, so nothing is copied or
    // highlighted.
    let words = "respuesta para copiar";
    let seeded = || fixture(vec![turn("aether", words)], false).2;
    let stacked = |drag: Option<((u16, u16), (u16, u16))>| {
        use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
        let at = |kind, column, row| Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
        let script: VecDeque<Event> = drag.map(|((x1, y1), (x2, y2))| vec![at(MouseEventKind::Down(MouseButton::Left), x1, y1), at(MouseEventKind::Up(MouseButton::Left), x2, y2)]).unwrap_or_default().into();
        selection_script(script, seeded(), 80, 30)
    };
    let (from, to) = find(&stacked(None), words);
    crate::tui::clipboard::set("antes").unwrap();
    let terminal = stacked(Some((from, to)));
    assert_eq!(crate::tui::clipboard::get().unwrap().as_deref(), Some("antes"));
    assert_eq!(reversed(&terminal), 0);
    // Wide (120×30), AETHER is the right column of the whole body chatting or not (chat-libre-segundo-plano S3): the
    // press that focuses the input moves no row of the chat, so the drag copies exactly the words it went over.
    let (from, to) = find(&drag_run(vec![], None, seeded()), words);
    crate::tui::clipboard::set("antes").unwrap();
    drag_run(vec![], Some((from, to)), seeded());
    assert_eq!(crate::tui::clipboard::get().unwrap().as_deref(), Some(words));
}

// ---------- terminal-manager S14: the tool in use ----------

#[test]
fn the_tool_in_use_is_one_quiet_row_under_its_activity_that_says_what_the_turn_is_at_in_words() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    panel.submit("¿qué hace el agente?");
    tx.send(AetherEvent::State { state: "investigando" }).unwrap();
    tx.send(AetherEvent::ToolStart { tool: "terminal_agents".into(), summary: "t-gs1".into() }).unwrap();
    assert!(panel.poll());
    assert_eq!(panel.using(), Some(("terminal_agents", "t-gs1")));
    let (rows, _) = screen(120, 40, &panel);
    let text: Vec<String> = rows.iter().map(|r| text_of(r)).collect();
    let live = text.iter().position(|r| r.contains("Buscando información…")).expect("the live row");
    // What it is doing and with what, never the tool's name; apart from the message above it, as the row it leaves will
    // be, and a blank row over the live one.
    assert!(text[live - 2].contains(" ◓ Mirando la terminal t-gs1") && text[live - 1].trim().is_empty() && text[live - 3].trim_matches(['│', ' ']).is_empty(), "{text:#?}");
    assert!(text[live - 4].trim().starts_with('▀') && text[live - 5].contains("¿qué hace el agente?")
        && !text.iter().any(|row| row.contains("terminal_agents")), "{text:#?}");
    assert!(!texts(&panel).iter().any(|t| t.contains("t-gs1")), "a live row, not an entry of the log");
    // It turns with the tick of the live row.
    panel.set_frame(1);
    assert!(all_text(120, 40, &panel).contains("◑ Mirando la terminal"));
    // What it acts on is cleaned like every text of the log.
    tx.send(AetherEvent::ToolStart { tool: "read_file".into(), summary: "notas\u{1b}[31m.md".into() }).unwrap();
    panel.poll();
    let all = all_text(120, 60, &panel); // tall enough for the whole card under the large figure
    assert!(all.contains("◑ Leyendo notas.md") && !all.contains('\u{1b}'), "the escape sequence is dropped: {all}");
    // Its result ends it: the row says it is over, quietly when it failed, and there is nothing to count yet.
    tx.send(AetherEvent::Tool { tool: "read_file".into(), ok: false, summary: "sin acceso".into() }).unwrap();
    panel.poll();
    assert_eq!(panel.using(), None);
    let all = all_text(120, 60, &panel);
    assert!(all.contains(" ✕ No pude leer un archivo") && !all.contains("1 paso") && !all.contains("falló") && !all.contains("read_file") && !all.contains("sin acceso") && !all.contains('◑'), "{all}");
    // The next tool hangs right under that row.
    tx.send(AetherEvent::ToolStart { tool: "terminal_agents".into(), summary: String::new() }).unwrap();
    panel.poll();
    let text: Vec<String> = all_text(120, 60, &panel).lines().map(str::to_owned).collect();
    let ended = text.iter().position(|row| row.contains("✕ No pude leer un archivo")).expect("the row of the call that ended");
    assert!(text[ended + 1].contains(" ◑ Mirando las terminales de tus agentes"), "nothing to name: just what it is about: {text:#?}");
    // The turn's end takes it away too, and folds what was done into one line.
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(panel.using(), None);
    let all = all_text(120, 60, &panel);
    assert!(!all.contains("agentes") && all.contains("▸ 1 paso · archivos") && !all.contains("falló") && !all.contains("No pude"), "{all}");
}

#[test]
fn with_its_activity_open_the_tool_in_use_is_the_last_row_of_the_trail_and_its_finished_chip_takes_that_place() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    panel.submit("¿qué hace el agente?");
    tx.send(AetherEvent::State { state: "investigando" }).unwrap();
    tx.send(AetherEvent::Tool { tool: "list_dir".into(), ok: true, summary: String::new() }).unwrap();
    panel.poll();
    panel.toggle_activity();
    panel.set_frame(1);
    // What it acts on is cleaned like every text of the log.
    tx.send(AetherEvent::ToolStart { tool: "read_file".into(), summary: "notas\u{1b}[31m.md".into() }).unwrap();
    panel.poll();
    let all = all_text(120, 60, &panel); // tall enough for the whole card under the large figure
    assert!(all.contains("├ ✓  list_dir ") && all.contains("╰ ◑  read_file         notas.md") && !all.contains('\u{1b}'), "the escape sequence is dropped: {all}");
    let row_of = |panel: &Panel| all_text(120, 60, panel).lines().position(|row| row.contains(" read_file ")).expect("its row");
    let running = row_of(&panel);
    // Its result ends it: the finished chip, as before (a failure says «falló», a success nothing).
    tx.send(AetherEvent::Tool { tool: "read_file".into(), ok: false, summary: "sin acceso".into() }).unwrap();
    panel.poll();
    assert_eq!(panel.using(), None);
    let all = all_text(120, 60, &panel); // tall enough for the whole card under the large figure
    let ended = all.lines().find(|row| row.contains(" read_file ")).unwrap().trim_end_matches(['│', ' ']);
    assert!(ended.contains("╰ ✕  read_file ") && ended.ends_with("falló") && !all.contains("sin acceso"), "{all}");
    assert_eq!(row_of(&panel), running, "it ends where it ran: nothing moves");
    tx.send(AetherEvent::ToolStart { tool: "terminal_agents".into(), summary: String::new() }).unwrap();
    panel.poll();
    let all = all_text(120, 60, &panel);
    assert!(all.contains("├ ✕  read_file ") && all.contains("╰ ◑  terminal_agents "), "nothing to name: just the tool, joined to the one before it: {all}");
    // The turn's end takes it away too.
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(panel.using(), None);
    let all = all_text(120, 60, &panel);
    assert!(!all.contains("terminal_agents") && all.contains("╰ ✕  read_file "), "{all}");
}

#[test]
fn a_short_panel_keeps_the_live_row_before_the_tool_and_the_queue() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    panel.submit("uno");
    panel.submit("dos");
    tx.send(AetherEvent::ToolStart { tool: "terminal_agents".into(), summary: "t-gs1".into() }).unwrap();
    panel.poll();
    let mut full = false;
    for h in 4..40 {
        let mut terminal = Terminal::new(TestBackend::new(60, h)).unwrap();
        terminal.draw(|f| crate::tui::chat::render(f, f.area(), &panel)).unwrap();
        let all: String = terminal.backend().buffer().content.iter().map(|c| c.symbol()).collect();
        let (live, tool, queue) = (all.contains("Escuchando…"), all.contains(" Mirando la terminal t-gs1"), all.contains("en cola (1)"));
        assert!((!tool || live) && (!queue || live) && (!queue || tool), "{h}: the live row first, then the tool, then the queue");
        full |= live && tool && queue && all.contains("› dos");
    }
    assert!(full, "with room, all three are drawn");
    let _ = fake.release.send(Ok(()));
}


#[test]
fn a_new_step_or_the_answer_ends_the_tool_in_use_even_for_a_tool_that_sends_no_result() {
    // Verifier T5a B1: `list_projects`, `memory_status`, … send no `Tool`; the row must not outlive them.
    let (_fake, tx, mut panel) = fixture(vec![], false);
    panel.submit("¿qué proyectos tengo?");
    tx.send(AetherEvent::ToolStart { tool: "list_projects".into(), summary: String::new() }).unwrap();
    tx.send(AetherEvent::State { state: "investigando" }).unwrap();
    panel.poll();
    assert_eq!(panel.using(), Some(("list_projects", "")), "a tool's own «investigando» keeps its row");
    assert!(all_text(120, 40, &panel).contains(" ◓ Revisando tus proyectos"));
    tx.send(AetherEvent::State { state: "pensando" }).unwrap();
    panel.poll();
    assert_eq!(panel.using(), None, "the next step: the tool is done");
    assert!(!all_text(120, 40, &panel).contains("Revisando tus proyectos"));
    tx.send(AetherEvent::ToolStart { tool: "memory_status".into(), summary: String::new() }).unwrap();
    tx.send(AetherEvent::State { state: "hablando" }).unwrap();
    panel.poll();
    assert_eq!(panel.using(), None, "the answer: the tool is done");
}

/// A call of the running turn as the engine reports it: its start, what it acts on and, `ms` later, how it ended.
fn called(tx: &aether::console_queue::Sender, tool: &str, acts_on: &str, ok: bool, ms: u64) {
    let start = Instant::now();
    tx.send(aether::ConsoleMessage::Event(aether::ConsoleEvent { event: AetherEvent::ToolStart { tool: tool.into(), summary: acts_on.into() }, emitted_at: start, argument: None, call: None, duration_ms: None })).unwrap();
    ended(tx, tool, Some(acts_on), ok, start + Duration::from_millis(ms));
}

/// A result as the engine reports it: of the call, or of the approved action, that acts on `call`; of neither without it.
fn ended(tx: &aether::console_queue::Sender, tool: &str, call: Option<&str>, ok: bool, at: Instant) {
    let call = call.map(str::to_owned);
    let argument = call.clone().filter(|acts_on| !acts_on.is_empty());
    tx.send(aether::ConsoleMessage::Event(aether::ConsoleEvent { event: AetherEvent::Tool { tool: tool.into(), ok, summary: String::new() }, emitted_at: at, argument, call, duration_ms: None })).unwrap();
}

/// The rows of the chat alone, as they read.
fn chat_rows(panel: &Panel) -> Vec<String> {
    rail_rows(100, 24, panel).0.iter().map(|row| text_of(row).trim_end().to_owned()).collect()
}

#[test]
fn a_running_turn_says_in_words_each_call_it_made_and_its_end_folds_them_into_one_line() {
    let (fake, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    panel.submit("¿cómo van mis ramas?");
    called(&tx, "read_file", "src/tui/chat.rs", true, 20);
    called(&tx, "read_file", "src/tui/theme.rs", true, 30);
    called(&tx, "worktrees_status", "C:/work/aether", true, 1_200);
    called(&tx, "search", "«PlanTracker» en aether", false, 40);
    tx.send(console_event(AetherEvent::ToolStart { tool: "git".into(), summary: "log en aether".into() })).unwrap();
    panel.poll();
    let rows = chat_rows(&panel);
    let at = rows.iter().position(|row| row.contains("Leí 2 archivos")).unwrap_or_else(|| panic!("{rows:#?}"));
    assert_eq!(rows[at - 1..=at + 4], [
        "",
        " ✓ Leí 2 archivos · chat.rs · theme.rs",
        " ✓ Revisé las ramas y worktrees de aether  1,2 s",
        " ✕ No pude buscar «PlanTracker» en aether",
        " ◓ Consultando git log en aether",
        "",
    ], "{rows:#?}");
    assert!(rows[at + 5].starts_with(" ✦ Aether"), "{rows:#?}");
    tx.send(console_event(AetherEvent::Say { text: "Dos ramas listas.".into(), is_final: true })).unwrap();
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    let rows = chat_rows(&panel);
    assert!(rows.iter().any(|row| row.starts_with(" ▸ 4 pasos · archivos y worktrees")), "{rows:#?}");
    assert!(!rows.iter().any(|row| row.contains("Leí 2") || row.contains("No pude") || row.contains("Consultando")), "{rows:#?}");
}

#[test]
fn only_the_newest_calls_of_a_turn_have_a_row_and_the_line_over_them_counts_them_all() {
    let (fake, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    panel.submit("revisa todo");
    for (tool, acts_on) in [("list_projects", ""), ("memory", "C:/work/aether"), ("agent_tree", ""), ("worktrees_status", "C:/work/aether"), ("git_status", "C:/work/aether"), ("mcp_list", ""), ("mission_status", "")] {
        called(&tx, tool, acts_on, true, 10);
    }
    panel.poll();
    let rows = chat_rows(&panel);
    let at = rows.iter().position(|row| row.starts_with(" ▸ 7 pasos")).unwrap_or_else(|| panic!("{rows:#?}"));
    assert_eq!(rows[at + 1..=at + 6], [
        " ✓ Revisé qué hacen tus agentes",
        " ✓ Revisé las ramas y worktrees de aether",
        " ✓ Revisé el estado de git en aether",
        " ✓ Revisé tus herramientas conectadas",
        " ✓ Revisé tus misiones",
        "",
    ], "{rows:#?}");
    // Ctrl+O opens the trail with the names of all of them, and closes it on the same rows.
    panel.toggle_activity();
    let open = chat_rows(&panel);
    assert!(open.iter().any(|row| row.contains("├ ✓  list_projects")) && !open.iter().any(|row| row.contains("Revisé")), "{open:#?}");
    panel.toggle_activity();
    let ended = |rows: &[String]| rows.iter().filter(|row| row.starts_with(" ✓ ")).cloned().collect::<Vec<_>>();
    assert_eq!(ended(&chat_rows(&panel)), ended(&rows));
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
}

#[test]
fn a_call_that_ends_without_a_result_of_its_own_is_told_from_another_of_the_same_tool() {
    let (fake, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    panel.submit("compara los proyectos");
    tx.send(console_event(AetherEvent::ToolStart { tool: "project_card".into(), summary: "C:/work/uno".into() })).unwrap();
    let returned = |hint: &str| aether::ConsoleMessage::ToolReturned { tool: "project_card".into(), hint: hint.into(), ok: true, at: Instant::now() };
    tx.send(returned("C:/work/dos")).unwrap();
    panel.poll();
    assert_eq!(panel.using(), Some(("project_card", "C:/work/uno")), "the end of another one is not its end");
    tx.send(returned("C:/work/uno")).unwrap();
    panel.poll();
    assert_eq!(panel.using(), None);
    let rows = chat_rows(&panel);
    assert!(rows.iter().any(|row| row.starts_with(" ✓ Revisé el proyecto uno")) && !rows.iter().any(|row| row.contains("proyecto dos")), "{rows:#?}");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
}

/// The newest rows of the chat over its live one, without the blank row between them.
fn process_rows(panel: &Panel, count: usize) -> Vec<String> {
    let rows = chat_rows(panel);
    let live = rows.iter().position(|row| row.starts_with(" ✦ Aether")).unwrap_or_else(|| panic!("{rows:#?}"));
    rows[live - 1 - count..live - 1].to_vec()
}

#[test]
fn two_equal_calls_at_once_are_counted_as_two() {
    let (fake, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    panel.submit("¿por qué cambió chat.rs?");
    for _ in 0..2 { tx.send(console_event(AetherEvent::ToolStart { tool: "git".into(), summary: "log en aether".into() })).unwrap(); }
    for running in [Some(("git", "log en aether")), None] {
        ended(&tx, "git", Some("log en aether"), true, Instant::now());
        tx.send(aether::ConsoleMessage::ToolReturned { tool: "git".into(), hint: "log en aether".into(), ok: true, at: Instant::now() }).unwrap();
        panel.poll();
        assert_eq!(panel.using(), running);
    }
    assert!(panel.log().entries().any(|e| matches!(e, Entry::Tool { tool, ok: true, times: 2, .. } if tool == "git")));
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
}

#[test]
fn reads_that_run_at_the_same_time_have_a_row_each_and_end_on_their_own() {
    let (fake, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    panel.submit("lee los dos");
    let start = Instant::now();
    for file in ["src/a.rs", "src/b.rs"] {
        tx.send(aether::ConsoleMessage::Event(aether::ConsoleEvent { event: AetherEvent::ToolStart { tool: "read_file".into(), summary: file.into() }, emitted_at: start, argument: None, call: None, duration_ms: None })).unwrap();
    }
    panel.poll();
    assert_eq!(process_rows(&panel, 3), ["", " ◓ Leyendo a.rs", " ◓ Leyendo b.rs"]);
    // The second one is over first, and what goes on in the background ends neither.
    ended(&tx, "read_file", Some("src/b.rs"), true, start);
    ended(&tx, "term_spawn", None, true, start + Duration::from_secs(9));
    panel.poll();
    assert_eq!(process_rows(&panel, 3), [" ✓ Leí b.rs", " ✓ Abrí el agente en su terminal", " ◓ Leyendo a.rs"], "nor is it said how long that took");
    // Open, the trail goes on through all of them.
    tx.send(console_event(AetherEvent::ToolStart { tool: "git_status".into(), summary: "C:/work/aether".into() })).unwrap();
    panel.poll();
    panel.toggle_activity();
    let open = process_rows(&panel, 4);
    for (row, says) in open.iter().zip([("├ ✓", "read_file"), ("├ ✓", "term_spawn"), ("├ ◓", "read_file"), ("╰ ◓", "git_status")]) { assert!(row.contains(says.0) && row.contains(says.1), "{says:?}: {open:#?}"); }
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
}

#[test]
fn between_two_calls_a_row_says_how_the_wait_for_the_model_goes() {
    use aether::{ConsoleMessage, EngineStep};
    let (fake, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    panel.submit("¿qué cambió?");
    assert_eq!(panel.wait(), None, "nobody asked it anything yet");
    let mut panel = panel.with_model("Claude Opus 5.5");
    let ago = |ms| Instant::now() - Duration::from_millis(ms);
    tx.send(ConsoleMessage::EngineStep(EngineStep::Model(1, 64))).unwrap();
    panel.poll();
    assert_eq!(process_rows(&panel, 2), ["", " ◓ Esperando a Claude Opus 5.5"]);
    panel.turn.as_mut().unwrap().asked = Some(ago(22_050));
    tx.send(ConsoleMessage::Heard(ago(500))).unwrap();
    panel.poll();
    assert_eq!(process_rows(&panel, 2), ["", " ◓ Claude Opus 5.5 prepara el siguiente paso  22 s"]);
    // A step of the same wait does not start it again; a result does, and what it said before is of the last one.
    tx.send(ConsoleMessage::EngineStep(EngineStep::Model(2, 64))).unwrap();
    panel.poll();
    assert!(panel.wait().unwrap().asked >= Duration::from_secs(22));
    called(&tx, "git_status", "C:/work/aether", true, 0);
    panel.poll();
    let rows = process_rows(&panel, 2);
    assert!(rows[0].starts_with(" ✓ Revisé el estado de git en aether") && rows[0].ends_with("git_status"), "{rows:?}");
    assert_eq!(rows[1], " ◓ Esperando a Claude Opus 5.5");
    // What ended in the background was not given to it.
    panel.turn.as_mut().unwrap().asked = Some(ago(3_500));
    ended(&tx, "term_spawn", None, true, Instant::now());
    panel.poll();
    assert!(panel.wait().unwrap().asked >= Duration::from_secs(3));
    // Its words are on the screen; then AETHER has the answer and waits for nobody.
    tx.send(ConsoleMessage::Heard(Instant::now())).unwrap();
    tx.send(console_event(AetherEvent::SayDelta { text: "Cambió".into() })).unwrap();
    panel.poll();
    assert!(panel.wait().is_some() && !chat_rows(&panel).iter().any(|row| row.contains("Claude Opus 5.5")));
    tx.send(console_event(AetherEvent::State { state: "hablando" })).unwrap();
    panel.poll();
    assert_eq!(panel.wait(), None);
    // Nor while it is being cancelled.
    tx.send(ConsoleMessage::EngineStep(EngineStep::Model(3, 64))).unwrap();
    panel.poll();
    assert!(panel.wait().is_some() && panel.escape() && panel.wait().is_none());
    let _ = fake.release.send(Ok(()));
    wait_idle(&mut panel);
}

#[test]
fn an_approved_launch_shows_its_parts_as_they_begin_and_folds_into_what_it_did() {
    use aether::stages::Stage;
    let (fake, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    panel.submit("sí");
    // Both of the times it reads begin right after a whole second: a slow machine has most of the next one.
    let start = Instant::now() - Duration::from_millis(9_250);
    let at = |ms| start + Duration::from_millis(ms);
    let begins = |stage, ms| tx.send(aether::ConsoleMessage::Stage { stage, at: at(ms) }).unwrap();
    tx.send(console_event(AetherEvent::State { state: "actuando" })).unwrap();
    begins(Stage::Action { tool: "aether_dispatch_mission".into(), acts_on: String::new() }, 0);
    panel.poll();
    assert_eq!(process_rows(&panel, 2), ["", " ◓ Lanzando el agente  9 s"]);
    begins(Stage::Worktree("parser".into()), 0);
    begins(Stage::Terminal("Claude Code".into()), 1_200);
    panel.poll();
    let rows = process_rows(&panel, 3);
    assert!(rows[0].starts_with(" ◓ Lanzando el agente  9 s") && rows[0].ends_with("aether_dispatch_mission"), "{rows:?}");
    assert_eq!(rows[1..], [" ├─ ✓ Creé el worktree «parser»  1,2 s", " ╰─ ◓ Abriendo Claude Code en su terminal  8 s"]);
    assert!(texts(&panel).iter().all(|text| !text.contains("parser")), "live rows, not entries of the log");
    // Its result says how long that part took, and the launch goes on until its own.
    tx.send(aether::ConsoleMessage::Event(aether::ConsoleEvent { event: AetherEvent::Tool { tool: "term_spawn".into(), ok: true, summary: String::new() }, emitted_at: at(7_400), argument: Some("Claude Code".into()), call: Some(String::new()), duration_ms: None })).unwrap();
    panel.poll();
    assert_eq!(process_rows(&panel, 2), [" ✓ Abrí Claude Code en su terminal  6,2 s", " ◓ Lanzando el agente  9 s"]);
    ended(&tx, "aether_dispatch_mission", Some(""), true, at(8_000));
    panel.poll();
    assert_eq!(process_rows(&panel, 2), [" ✓ Abrí Claude Code en su terminal  6,2 s", " ✓ Lancé el agente  8,0 s"]);
    tx.send(console_event(AetherEvent::Say { text: "Hecho.".into(), is_final: true })).unwrap();
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    let rows = chat_rows(&panel);
    assert!(rows.iter().any(|row| row.starts_with(" ▸ 2 pasos")) && !rows.iter().any(|row| row.contains("en su terminal") || row.contains("el agente")), "{rows:#?}");
    // A part that arrives with no turn running is of none.
    begins(Stage::Brief, 9_000);
    panel.poll();
    assert!(panel.running.is_empty());
}

// ---------- terminal-manager S14: the chat search (Ctrl+F) ----------

use crate::tui::keys::Dir as Way;

/// A conversation taller than any view: `clave` is said in turns 2, 15 and 28 (of 30).
fn long_conversation() -> Panel {
    let turns: Vec<AetherTurn> = (0..30)
        .map(|n| {
            let word = if [2, 15, 28].contains(&n) { " con la clave" } else { "" };
            turn(if n % 2 == 0 { "user" } else { "aether" }, &format!("mensaje {n}{word}"))
        })
        .collect();
    let (_, _, panel) = fixture(turns, false);
    panel
}

/// Whether drawn row `row` is in the view the panel scrolled to.
fn in_view(panel: &Panel, row: usize) -> bool {
    let total = panel.rendered_rows().len();
    let bottom = total - panel.scroll_offset();
    let top = bottom.saturating_sub(panel.view.get().1);
    (top..bottom).contains(&row)
}

fn current_row(panel: &Panel) -> usize {
    let (hits, at) = panel.find_view().unwrap();
    hits[at].row
}

#[test]
fn the_chat_search_counts_its_matches_and_goes_older_and_newer_wrapping_with_the_view_on_each() {
    let mut panel = long_conversation();
    drop(drawn(80, 24, &panel));
    assert!(panel.max_scroll() > 0, "the conversation is taller than the view");
    assert!(panel.set_find(Some("CLAVE")), "a new query is drawn");
    assert_eq!(panel.find_status(), Some((3, 3)), "it starts on the newest match");
    assert!(in_view(&panel, current_row(&panel)));
    assert!(!panel.set_find(Some("CLAVE")), "the same query changes nothing");
    // Older, older, then round to the newest; newer from there is the oldest.
    for (step, status) in [(Way::Up, (2, 3)), (Way::Up, (1, 3)), (Way::Up, (3, 3)), (Way::Down, (1, 3))] {
        assert!(panel.find_step(step));
        assert_eq!(panel.find_status(), Some(status), "{step:?}");
        assert!(in_view(&panel, current_row(&panel)), "the view is on the match after {step:?}");
    }
    assert!(panel.scroll_offset() > 0, "the oldest match is above the newest rows");
    // Closing it leaves the view where it is and nothing lit.
    let scroll = panel.scroll_offset();
    assert!(panel.set_find(None));
    assert_eq!((panel.find_status(), panel.scroll_offset()), (None, scroll));
    assert!(!panel.find_step(Way::Up), "no search, no step");
}

#[test]
fn a_query_with_no_match_says_zero_and_steps_nowhere() {
    let mut panel = long_conversation();
    panel.set_find(Some("nada de esto"));
    assert_eq!(panel.find_status(), Some((0, 0)));
    assert!(!panel.find_step(Way::Up) && !panel.find_step(Way::Down));
    assert_eq!(panel.scroll_offset(), 0, "the view did not move");
    panel.set_find(Some(""));
    assert_eq!(panel.find_status(), Some((0, 0)), "an empty query matches nothing");
}

#[test]
fn layered_answers_keep_the_conclusion_and_reveal_search_hits_without_losing_state() {
    let text = format!("{}Listo.\n## Qué hizo\nregistró orquídeas\n## Qué falta\nrevisar el jardín", "- punto\n".repeat(crate::tui::chat::details::ANSWER_ROWS));
    let text = text.as_str();
    for width in [16, 76] {
        let (_, _, mut panel) = fixture(vec![turn("aether", text), turn("aether", text)], false);
        panel.set_view(width, 20);
        let shown = |p: &Panel| p.rendered_rows().iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
        let closed = shown(&panel);
        assert_eq!(closed.matches("Listo.").count(), 2);
        assert_eq!(closed.matches("▸").count(), 4);
        assert!(!closed.contains("registró") && !closed.contains("jardín"));
        assert_eq!(panel.log().replies(), [text, text]);
        panel.detail_key(false);
        assert_eq!(shown(&panel).matches("registró").count(), 1);
        panel.detail_key(true);
        panel.detail_key(false);
        assert_eq!(shown(&panel).matches("jardín").count(), 1);
        panel.detail_key(false);
        panel.set_find(Some("jardín"));
        assert_eq!(panel.find_status(), Some((2, 2)));
        assert_eq!(shown(&panel).matches("jardín").count(), 2);
        panel.set_find(None);
        assert!(!shown(&panel).contains("jardín"));
        let row = panel.rendered_rows().iter().position(|l| l.to_string().contains('▾')).unwrap();
        assert!(panel.click_detail(row));
        assert_eq!(shown(&panel), closed);
        assert!(!panel.click_detail(0));
    }
}

#[test]
fn layered_answers_keep_a_reading_position_when_a_long_draft_finishes() {
    let text = "Ya está.\n## Acciones\nuno\ndos\ntres\ncuatro\n## Pasos\ncinco\nseis";
    let (_, tx, mut panel) = fixture(Vec::new(), false);
    panel.set_view(36, 4);
    tx.send(AetherEvent::SayDelta { text: text.into() }).unwrap();
    assert!(panel.poll());
    panel.scroll_by(3);
    let top = panel.transcript_top();
    tx.send(AetherEvent::Say { text: text.into(), is_final: true }).unwrap();
    assert!(panel.poll());
    assert_eq!(panel.transcript_top(), top);
    assert!(panel.rendered_rows().iter().any(|l| l.to_string().contains("cuatro")));
}

#[test]
fn layered_answers_plain_language_failure_details_remain_visible() {
    let text = "La tarea no pudo completarse.\n## Detalles\nNo se pudo abrir el archivo solicitado.\n## Siguiente paso\nInténtalo de nuevo más tarde.";
    let panel = fixture(vec![turn("aether", text)], false).2;
    panel.set_view(100, 30);
    let shown = panel.rendered_rows().iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
    assert!(shown.contains("No se pudo abrir el archivo solicitado."), "error hidden: {shown}");
}

#[test]
fn layered_answers_attention_notice_remains_visible() {
    let text = "La operación está preparada.\n## Detalles\nATENCIÓN: esto elimina todos los archivos locales.\n## Siguiente paso\nLee las instrucciones antes de continuar.";
    let panel = fixture(vec![turn("aether", text)], false).2;
    panel.set_view(100, 30);
    let shown = panel.rendered_rows().iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
    assert!(shown.contains("ATENCIÓN: esto elimina todos los archivos locales."), "notice hidden: {shown}");
}

#[test]
fn layered_answers_leave_urgent_sections_code_and_short_messages_readable() {
    for text in ["Texto breve", "Listo.\n## Nota\nbreve", "## Conclusión\nprimera línea",
        "Texto\n```md\n## No es título\nejemplo\n```",
        "Listo.\n## Error\nsin conexión\n## Peligro\nborra datos\n## Confirmación\nEscribe sí\n## Paso\n¿Continuamos?"] {
        let panel = fixture(vec![turn("aether", text)], false).2;
        panel.set_view(70, 20);
        let rows = panel.rendered_rows();
        assert!(!rows.iter().any(|line| line.to_string().contains('▸')), "{text}");
        assert!(rows.iter().any(|line| line.to_string().contains(text.lines().filter(|s| *s != "```").last().unwrap())), "{text}");
    }
}

#[test]
fn the_chat_search_only_matches_what_the_log_draws() {
    // An escape sequence is cleaned out of the log and the Markdown marks of an answer are drawn, not shown: neither can be
    // found. The words they surrounded are.
    let (_, _, mut panel) = fixture(vec![turn("user", "rojo\u{1b}[31mtexto"), turn("aether", "**negrita** y `codigo`")], false);
    for hidden in ["[31m", "**", "`"] {
        panel.set_find(Some(hidden));
        assert_eq!(panel.find_status(), Some((0, 0)), "{hidden:?} is not on screen");
    }
    panel.set_find(Some("rojotexto"));
    assert_eq!(panel.find_status(), Some((1, 1)));
    panel.set_find(Some("NEGRITA"));
    assert_eq!(panel.find_status(), Some((1, 1)));
}

#[test]
fn the_matches_in_view_are_lit_and_the_current_one_apart() {
    let (_, _, mut panel) = fixture(vec![turn("user", "hola uno"), turn("aether", "hola dos")], false);
    drop(drawn(120, 40, &panel));
    panel.set_find(Some("hola"));
    let (terminal, area) = drawn(120, 40, &panel);
    let buf = terminal.backend().buffer();
    let lit = |bg: ratatui::style::Color| -> String {
        let mut text = String::new();
        for y in area.y..area.y + area.height {
            for x in area.x..area.x + area.width {
                if buf[(x, y)].bg == bg {
                    text.push_str(buf[(x, y)].symbol());
                }
            }
        }
        text
    };
    assert_eq!(lit(theme::CYAN), "hola", "the current match (the newest)");
    assert_eq!(lit(crate::tui::chat::ink(theme::AMBER)), "hola", "the other one");
}

// ---------- terminal-manager S14: `/prompt` and the user's own commands ----------

/// A fresh data root (removed when dropped) and a chat over the fake engine whose data root it is.
fn rooted() -> (Dir, Arc<Fake>, Sender<AetherEvent>, Panel) {
    let root = Dir(std::env::temp_dir().join(format!("aether-tui-prompts-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir_all(&root.0).unwrap();
    let (fake, tx, panel) = fixture(vec![], false);
    let panel = panel.with_data_root(&root.0);
    (root, fake, tx, panel)
}

fn write(root: &Dir, path: &str, text: &str) {
    let path = root.0.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn last_output(panel: &Panel) -> (String, String) {
    panel.log().entries().filter_map(|e| match e { Entry::Output { title, body } => Some((title.clone(), body.clone())), _ => None }).last().expect("an output")
}

#[test]
fn slash_prompt_lists_the_saved_prompts_the_own_commands_their_folders_and_what_is_ignored() {
    let (root, fake, _tx, mut panel) = rooted();
    write(&root, "prompts/revisar.md", "Revisa esto");
    write(&root, "prompts/Mal Nombre.md", "x");
    write(&root, "commands/deploy.md", "Despliega $ARGUMENTS");
    write(&root, "commands/help.md", "no soy /help");
    panel.run_command("prompt");
    let (title, body) = last_output(&panel);
    assert_eq!(title, "Prompts y comandos propios");
    assert!(body.contains("Prompts guardados: revisar") && body.contains("Comandos propios: /deploy"), "{body}");
    assert!(body.contains(&root.0.join("prompts").display().to_string()) && body.contains(&root.0.join("commands").display().to_string()), "{body}");
    assert!(body.contains("Mal Nombre.md (nombre no válido)") && body.contains("help.md (se llama como un comando de Aether"), "{body}");
    assert_eq!(panel.own_commands(), ["deploy"], "the preview gets the same names");
    assert!(said(&fake).is_empty());
}

#[test]
fn slash_prompt_name_hands_its_text_to_the_input_and_sends_nothing() {
    let (root, fake, _tx, mut panel) = rooted();
    write(&root, "prompts/revisar.md", "Revisa\nestos cambios");
    panel.run_command("prompt revisar");
    assert_eq!(panel.take_requests(), [Request::Fill("Revisa\nestos cambios".to_owned())]);
    assert_eq!(panel.note(), Some("Prompt «revisar» en la entrada: edítalo y pulsa Enter para enviarlo."));
    panel.run_command("prompt falta");
    assert!(panel.take_requests().is_empty());
    assert!(panel.note().is_some_and(|n| n.starts_with("No pude usar el prompt «falta»: no existe")), "{:?}", panel.note());
    for bad in ["../fuera", "Mayus", "nul"] {
        panel.run_command(&format!("prompt {bad}"));
        assert!(panel.take_requests().is_empty(), "{bad}");
        assert!(panel.note().is_some_and(|n| n.contains("Nombre no válido") || n.contains("reserva")), "{bad}: {:?}", panel.note());
    }
    panel.run_command("prompt dos palabras");
    assert_eq!(panel.note(), Some(crate::tui::commands::direct::usage_note("prompt").as_str()));
    assert!(said(&fake).is_empty() && !panel.busy(), "nothing reached AETHER");
}

#[test]
fn slash_prompt_guardar_saves_the_last_sent_line_once_and_never_outside_its_folder() {
    let (root, fake, _tx, mut panel) = rooted();
    let file = root.0.join("prompts").join("saludo.md");
    panel.prompt_command("guardar saludo", Some("hola\nmundo"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "hola\nmundo", "exactly the line");
    assert!(panel.note().is_some_and(|n| n.starts_with("Guardé tu último mensaje como el prompt «saludo»")), "{:?}", panel.note());
    panel.prompt_command("guardar saludo", Some("otro"));
    assert!(panel.note().is_some_and(|n| n.contains("no lo sobrescribo")), "{:?}", panel.note());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "hola\nmundo", "kept");
    panel.prompt_command("guardar nuevo", None);
    assert_eq!(panel.note(), Some("No hay ningún mensaje tuyo en el historial que guardar: envía uno primero."));
    panel.prompt_command("guardar ../fuera", Some("x"));
    panel.prompt_command("guardar con", Some("x"));
    panel.prompt_command("guardar grande", Some(&"x".repeat(crate::tui::prompts::MAX_BYTES + 1)));
    let mut files: Vec<String> = std::fs::read_dir(root.0.join("prompts")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    files.sort();
    assert_eq!(files, ["saludo.md"], "no refused name, no oversized text was written");
    assert!(!root.0.join("fuera.md").exists());
    // Typed straight to the panel there is no input history to save from.
    panel.run_command("prompt guardar otro");
    assert!(!root.0.join("prompts").join("otro.md").exists());
    assert!(said(&fake).is_empty());
}

#[test]
fn slash_prompt_without_a_data_root_says_so() {
    let (_, _, mut panel) = fixture(vec![], false);
    panel.run_command("prompt");
    assert_eq!(panel.note(), Some(prompt::NO_ROOT));
}

#[test]
fn an_own_command_sends_its_text_with_the_arguments_through_the_send_path_with_its_radar_row() {
    let (root, fake, _tx, mut panel) = rooted();
    write(&root, "commands/review.md", "Revisa $ARGUMENTS con cuidado");
    fake.release.send(Ok(())).unwrap();
    panel.run_command_scoped("review src/main.rs", Some("t-1"));
    wait_idle(&mut panel);
    assert_eq!(said(&fake), ["Revisa src/main.rs con cuidado"]);
    assert_eq!(*fake.scopes.lock().unwrap(), [Some("t-1".to_owned())], "the radar row it was typed under");
    assert!(texts(&panel).iter().any(|t| t.contains("Revisa src/main.rs con cuidado")), "shown as the user's message");
    // While a turn runs it waits in the queue like any message.
    panel.submit("primero");
    panel.run_command("review otro");
    assert_eq!(panel.queued(), ["Revisa otro con cuidado"]);
    fake.release.send(Ok(())).unwrap();
    fake.release.send(Ok(())).unwrap();
    wait_until(&mut panel, || said(&fake).len() == 3);
    wait_idle(&mut panel);
    assert_eq!(said(&fake), ["Revisa src/main.rs con cuidado", "primero", "Revisa otro con cuidado"]);
}

#[test]
fn an_own_command_is_one_level_its_text_is_a_message_even_when_it_starts_with_a_slash_or_a_bang() {
    let (root, fake, _tx, mut panel) = rooted();
    write(&root, "commands/parar.md", "/stop t-1");
    write(&root, "commands/shell.md", "!echo hola > pwned.txt");
    for (command, text) in [("parar", "/stop t-1"), ("shell", "!echo hola > pwned.txt")] {
        fake.release.send(Ok(())).unwrap();
        panel.run_command(command);
        wait_idle(&mut panel);
        assert_eq!(said(&fake).last().map(String::as_str), Some(text), "sent as the user's text");
    }
    assert!(panel.take_requests().is_empty(), "no command ran");
    assert!(!root.0.join("pwned.txt").exists() && !std::path::Path::new("pwned.txt").exists(), "no shell ran");
}

#[test]
fn a_built_in_always_wins_over_an_own_command_and_an_unknown_one_is_still_unknown() {
    let (root, fake, _tx, mut panel) = rooted();
    write(&root, "commands/help.md", "soy un impostor");
    write(&root, "commands/Deploy.md", "nombre con mayúscula");
    panel.run_command("help");
    assert_eq!(last_output(&panel).0, "Comandos", "the built-in /help");
    panel.run_command("deploy");
    assert_eq!(panel.note(), Some(crate::tui::commands::unknown_note("deploy").as_str()), "Deploy.md is no valid name, so no /deploy");
    panel.run_command("zzz");
    assert_eq!(panel.note(), Some(crate::tui::commands::unknown_note("zzz").as_str()));
    assert!(said(&fake).is_empty());
}

// ---------- terminal-manager S14: the `!` prefix ----------

use crate::tui::shell::{self, Ended, Ran};

/// A shell that records what it was asked to run and where, and answers at once with `ended` (or, `hold`, runs until
/// it is stopped).
struct FakeShell {
    calls: Mutex<Vec<(String, std::path::PathBuf)>>,
    hold: bool,
    ended: Ended,
    cut: bool,
}
impl shell::Runner for FakeShell {
    fn run(&self, line: &str, folder: &std::path::Path, _timeout: Duration, stop: &AtomicBool) -> Ran {
        self.calls.lock().unwrap().push((line.to_owned(), folder.to_path_buf()));
        let start = Instant::now();
        while self.hold && !stop.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let ended = if self.hold { Ended::Killed } else { self.ended.clone() };
        Ran { ended, output: format!("salida de {line}"), cut: self.cut }
    }
}
fn fake_shell(hold: bool, ended: Ended) -> Arc<FakeShell> {
    Arc::new(FakeShell { calls: Mutex::default(), hold, ended, cut: false })
}
fn shelled(runner: &Arc<FakeShell>) -> (Arc<Fake>, Sender<AetherEvent>, Panel) {
    let (fake, tx, panel) = fixture(vec![], false);
    (fake, tx, panel.with_shell(runner.clone(), shell::TIMEOUT))
}
fn calls(runner: &FakeShell) -> Vec<(String, std::path::PathBuf)> {
    runner.calls.lock().unwrap().clone()
}
fn here() -> std::path::PathBuf {
    std::env::current_dir().unwrap()
}

#[test]
fn a_bang_line_runs_in_its_folder_and_its_output_says_the_exit_code_and_the_folder_never_reaching_aether() {
    let runner = fake_shell(false, Ended::Exited(0));
    let (fake, _tx, mut panel) = shelled(&runner);
    assert!(panel.run_shell("git status", &here()));
    assert!(panel.shell_running() && !panel.busy(), "a job of its own, not a turn");
    wait_until(&mut panel, || calls(&runner).len() == 1);
    let start = Instant::now();
    while panel.shell_running() && start.elapsed() < Duration::from_secs(5) {
        panel.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    let (title, body) = last_output(&panel);
    // The folder is cut like any long one (`bang::title`): a worktree's path can be longer than the title shows.
    let folder = crate::tui::radar::clean(&here().display().to_string(), super::bang::LINE_CHARS);
    assert_eq!(title, format!("!git status · terminó con código 0 · en {folder}"));
    assert_eq!(body, "salida de git status");
    assert_eq!(calls(&runner), [("git status".to_owned(), here())]);
    assert!(said(&fake).is_empty(), "AETHER heard nothing");
    assert!(!panel.shell_running());
}

#[test]
fn a_bang_line_runs_now_even_while_a_turn_runs_and_never_waits_in_the_queue() {
    let runner = fake_shell(false, Ended::Exited(7));
    let (fake, _tx, mut panel) = shelled(&runner);
    assert_eq!(panel.submit("hola"), Submit::Sent);
    assert!(panel.run_shell("ls", &here()), "it runs beside the turn");
    assert!(panel.queued().is_empty());
    let start = Instant::now();
    while !texts(&panel).iter().any(|t| t.contains("terminó con código 7")) && start.elapsed() < Duration::from_secs(5) {
        panel.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(texts(&panel).iter().any(|t| t.contains("terminó con código 7")), "{:?}", texts(&panel));
    assert!(panel.busy(), "the turn still runs");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(said(&fake), ["hola"]);
}

#[test]
fn one_bang_line_at_a_time_a_missing_folder_runs_nothing_and_ctrl_c_stops_it() {
    let runner = fake_shell(true, Ended::Exited(0));
    let (_, _tx, mut panel) = shelled(&runner);
    let missing = here().join("no-existe-esta-carpeta");
    assert!(!panel.run_shell("ls", &missing));
    assert!(panel.note().is_some_and(|n| n.contains("no existe")), "{:?}", panel.note());
    assert!(panel.run_shell("sleep", &here()));
    assert!(!panel.run_shell("otro", &here()));
    assert_eq!(panel.note(), Some(bang::RUNNING));
    wait_until(&mut panel, || calls(&runner).len() == 1);
    assert!(panel.kill_shell());
    assert_eq!(panel.note(), Some(bang::STOPPING));
    let start = Instant::now();
    while panel.shell_running() && start.elapsed() < Duration::from_secs(5) {
        panel.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(last_output(&panel).0.starts_with("!sleep · detenido con Ctrl+C"), "{:?}", last_output(&panel));
    assert_eq!(calls(&runner).len(), 1, "the refused ones never ran");
    assert!(!panel.kill_shell(), "nothing left to stop");
}

/// Polls `panel` until no `!` line runs, at most five seconds.
fn shell_done(panel: &mut Panel) {
    let start = Instant::now();
    while panel.shell_running() && start.elapsed() < Duration::from_secs(5) {
        panel.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!panel.shell_running(), "the line never ended");
}

#[test]
fn a_cut_or_empty_output_says_so() {
    let runner = Arc::new(FakeShell { calls: Mutex::default(), hold: false, ended: Ended::TimedOut(Duration::from_secs(30)), cut: true });
    let (_, _tx, mut panel) = shelled(&runner);
    panel.run_shell("largo", &here());
    shell_done(&mut panel);
    let (title, body) = last_output(&panel);
    assert!(title.contains("tiempo agotado a los 30 s: lo detuve con todo lo que había iniciado"), "{title}");
    assert_eq!(body, format!("{}\nsalida de largo", bang::CUT));
    struct Quiet;
    impl shell::Runner for Quiet {
        fn run(&self, _: &str, _: &std::path::Path, _: Duration, _: &AtomicBool) -> Ran {
            Ran { ended: Ended::Exited(0), output: String::new(), cut: false }
        }
    }
    let (_, _tx2, other) = fixture(vec![], false);
    let mut other = other.with_shell(Arc::new(Quiet), shell::TIMEOUT);
    other.run_shell("true", &here());
    shell_done(&mut other);
    assert_eq!(last_output(&other).1, bang::NOTHING);
}

#[test]
fn retry_after_a_bang_line_resends_the_users_message_never_the_line() {
    let runner = fake_shell(false, Ended::Exited(0));
    let (fake, _tx, mut panel) = shelled(&runner);
    fake.release.send(Ok(())).unwrap();
    panel.submit("hola");
    wait_idle(&mut panel);
    panel.run_shell("echo x", &here());
    shell_done(&mut panel);
    fake.release.send(Ok(())).unwrap();
    panel.run_command("retry");
    wait_idle(&mut panel);
    assert_eq!(said(&fake), ["hola", "hola"]);
    assert_eq!(calls(&runner).len(), 1, "the line ran once");
}

#[test]
fn nothing_aether_says_or_a_queued_message_ever_runs_a_bang_line() {
    let runner = fake_shell(false, Ended::Exited(0));
    let (fake, tx, mut panel) = shelled(&runner);
    // The model's words, a draft, a card: text on screen.
    tx.send(AetherEvent::SayDelta { text: "!echo borrador".into() }).unwrap();
    tx.send(AetherEvent::Say { text: "!echo pwned > x.txt".into(), is_final: true }).unwrap();
    tx.send(AetherEvent::Confirm { title: "!rm -rf".into(), what: "!echo carta".into(), danger: vec![], parts: vec![], question: String::new(), expires_at: crate::collector::now_ms() + 60_000 }).unwrap();
    panel.poll();
    panel.escape();
    // A queued message that starts with `!` is a message.
    assert_eq!(panel.submit("primero"), Submit::Sent);
    assert_eq!(panel.submit("!echo en cola"), Submit::Queued);
    fake.release.send(Ok(())).unwrap();
    fake.release.send(Ok(())).unwrap();
    wait_until(&mut panel, || said(&fake).len() == 2);
    wait_idle(&mut panel);
    assert_eq!(said(&fake), ["primero", "!echo en cola"]);
    std::thread::sleep(Duration::from_millis(50));
    panel.poll();
    assert!(calls(&runner).is_empty() && !panel.shell_running(), "no shell ran: {:?}", calls(&runner));
}

#[test]
fn quitting_stops_a_running_bang_line_with_its_tree() {
    let runner = fake_shell(true, Ended::Exited(0));
    let (_, _tx, mut panel) = shelled(&runner);
    panel.run_shell("sleep", &here());
    wait_until(&mut panel, || calls(&runner).len() == 1);
    assert!(panel.shutdown(QUIT_WAIT));
    assert!(!panel.shell_running());
    assert!(last_output(&panel).0.contains("detenido con Ctrl+C"), "stopped, and said so");
}

#[cfg(windows)]
#[test]
fn a_real_bang_line_says_its_exit_code_and_one_past_its_time_is_killed_and_says_so() {
    let (fake, _tx, panel) = fixture(vec![], false);
    // A roomy limit for the command that must finish: PowerShell alone can take over a second to start on a busy machine.
    let mut panel = panel.with_shell(Arc::new(shell::System), Duration::from_secs(20));
    let start = Instant::now();
    panel.run_shell("Write-Output hola; exit 3", &here());
    while panel.shell_running() && start.elapsed() < Duration::from_secs(20) {
        panel.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    let (title, body) = last_output(&panel);
    assert!(title.starts_with("!Write-Output hola; exit 3 · terminó con código 3 · en "), "{title}");
    assert_eq!(body, "hola");
    // And a 1 s limit for the one that must be killed.
    let mut panel = panel.with_shell(Arc::new(shell::System), Duration::from_secs(1));
    let start = Instant::now();
    panel.run_shell("Start-Sleep 30", &here());
    while panel.shell_running() && start.elapsed() < Duration::from_secs(20) {
        panel.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
    assert!(last_output(&panel).0.starts_with("!Start-Sleep 30 · tiempo agotado a los 1 s"), "{:?}", last_output(&panel));
    assert!(said(&fake).is_empty());
}

#[test]
fn the_chat_search_counts_again_when_new_content_arrives() {
    // The matches are found again for the new rows, never taken from the rows the log drew before.
    let (_, tx, mut panel) = fixture(vec![turn("user", "la clave es esta")], false);
    drop(drawn(80, 24, &panel));
    panel.set_find(Some("clave"));
    assert_eq!(panel.find_status(), Some((1, 1)));
    for (n, text) in ["otra clave", "y una clave más"].iter().enumerate() {
        tx.send(AetherEvent::Say { text: (*text).into(), is_final: true }).unwrap();
        assert!(panel.poll());
        drop(drawn(80, 24, &panel));
        assert_eq!(panel.find_status().map(|(_, total)| total), Some(n + 2), "after «{text}»");
    }
}

#[test]
fn a_root_session_that_finished_is_told_in_a_gold_card_that_is_not_a_message() {
    let (fake, _, mut panel) = fixture(vec![], false);
    panel.note_done("Claude", "blog");
    assert!(matches!(panel.log().entries().last(), Some(Entry::Done { who, project, unchanged: None }) if who == "Claude" && project == "blog"));
    let (rows, _) = screen(100, 20, &panel);
    let text: Vec<String> = rows.iter().map(|r| text_of(r)).collect();
    let head = text.iter().position(|r| r.contains("✓ Claude terminó su tarea")).unwrap_or_else(|| panic!("{text:#?}"));
    assert!(text[head + 1].contains("proyecto blog"), "{text:#?}");
    let gold = rows[head].iter().find(|c| c.symbol() == "✓").map(|c| c.fg);
    assert_eq!(gold, Some(crate::tui::theme::GOLD), "the head is the gold nothing else in the chat uses");
    // Not a message of the user's nor of the model's: nothing was said and `/copy` has nothing to take.
    assert!(fake.said.lock().unwrap().is_empty());
    assert!(panel.log().replies().is_empty());
    assert!(!panel.busy());
}

/// chat-prompts-y-estado S3, S4: a root that only paused is one quiet row saying what it waits for, never the gold
/// card; a second pause of the same session updates that row instead of adding another.
#[test]
fn a_root_session_that_only_paused_is_one_quiet_row_that_says_what_it_waits_for_and_is_updated_in_place() {
    let (fake, _, mut panel) = fixture(vec![], false);
    panel.note_paused("Claude", "blog", "espera 2 subagentes");
    let (rows, _) = screen(100, 20, &panel);
    let text: Vec<String> = rows.iter().map(|r| text_of(r)).collect();
    let at = text.iter().position(|r| r.contains("Claude en pausa")).unwrap_or_else(|| panic!("{text:#?}"));
    // The panel is narrow: the row wraps, so what it says is read with its rows joined.
    let said = |panel: &Panel| all_text(100, 40, panel).split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(said(&panel).contains("‖ ✻ Claude en pausa · espera 2 subagentes · proyecto blog"), "{text:#?}");
    // chat-mejoras S9: the mascot of who paused, in that agent's own colour.
    let sign = rows[at].iter().find(|cell| cell.symbol() == "✻").expect("the mascot");
    assert_eq!(sign.fg, crate::tui::theme::identity_ink("claude"));
    assert!(!text.join("\n").contains("terminó su tarea") && !text.join("\n").contains('✓'), "{text:#?}");
    assert!(rows[at].iter().all(|c| c.fg != crate::tui::theme::GOLD), "quiet: none of the finished card's gold");
    // The same session pauses again (its wake-up turn launched something else): the row says the new wait, once.
    panel.note_paused("Claude", "blog", "espera 1 proceso en segundo plano");
    let all = said(&panel);
    assert_eq!(all.matches("en pausa").count(), 1, "{all}");
    assert!(all.contains("espera 1 proceso en segundo plano") && !all.contains("espera 2 subagentes"), "{all}");
    // Another session's pause is its own row, and a finish after a pause is the card, under the row.
    panel.note_paused("Codex", "", "espera 1 subagente");
    panel.note_done("Claude", "blog");
    let all = said(&panel);
    assert_eq!(all.matches("en pausa").count(), 2, "{all}");
    assert!(all.contains("‖ ⬡ Codex en pausa · espera 1 subagente") && !all.contains("Codex en pausa · espera 1 subagente · proyecto"), "{all}");
    assert!(all.find("Codex en pausa").unwrap() < all.find("✓ Claude terminó su tarea").unwrap(), "{all}");
    // Not a message: nothing was said and `/copy` has nothing to take.
    assert!(fake.said.lock().unwrap().is_empty() && panel.log().replies().is_empty() && !panel.busy());
}

#[test]
fn a_finished_card_with_no_project_says_only_who_and_a_long_name_wraps() {
    let (_, _, mut panel) = fixture(vec![], false);
    panel.note_done("Gentle Shell con un nombre muy muy largo para que no quepa en una sola fila del panel", "");
    let all = all_text(60, 20, &panel);
    assert!(all.contains("✓ Gentle Shell"), "{all}");
    assert!(all.contains("fila del panel"), "the whole name is there, wrapped: {all}");
    assert!(!all.contains("proyecto"), "{all}");
}

#[test]
fn a_message_longer_than_the_engine_reads_says_how_much_aether_received() {
    // fix-paste-and-terminal-keys: AETHER kept the first 2,000 characters of a long paste and said nothing of it.
    let (fake, _tx, mut panel) = fixture(vec![], false);
    *fake.message_chars.lock().unwrap() = Some(10);
    assert_eq!(panel.submit_scoped("abcdefghij", None), Submit::Sent);
    assert_eq!(panel.note(), None, "a message the engine reads whole says nothing");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    // Told before it goes: nothing is sent until the user sends it again as it is.
    let long = "x".repeat(25);
    assert_eq!(panel.submit_scoped(&long, None), Submit::TooLong);
    assert_eq!(panel.note(), Some("Tu mensaje tiene 25 caracteres y este motor lee hasta 10: no llegarían los últimos 15. Acórtalo o divídelo; si lo envías otra vez así, va recortado."));
    assert_eq!(fake.said.lock().unwrap().len(), 1, "the long one did not go");
    assert_eq!(panel.submit_scoped(&"y".repeat(12), None), Submit::TooLong, "another long message is told on its own");
    assert_eq!(panel.submit_scoped(&long, None), Submit::TooLong);
    assert_eq!(panel.submit_scoped(&long, None), Submit::Sent);
    assert_eq!(panel.note(), Some("Tu mensaje tiene 25 caracteres; con este motor AETHER lee hasta 10: recibió los primeros 10 (se omitieron 15)."));
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(fake.said.lock().unwrap().last().map(String::len), Some(25), "the panel sends it whole; the engine cuts it");
}

#[test]
fn a_message_with_images_carries_them_queued_and_on_retry_and_says_each_refused_one() {
    let dir = std::env::temp_dir().join(format!("aether-panel-images-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let good = dir.join("a.png");
    std::fs::write(&good, b"\x89PNG\r\n\x1a\nrest").unwrap();
    let paths = vec![good.to_string_lossy().into_owned(), dir.join("falta.png").to_string_lossy().into_owned()];
    let (fake, _tx, mut panel) = fixture(vec![], false);
    assert_eq!(panel.submit_input_with_images("mira [Imagen #1] y [Imagen #2]", paths.clone(), None), Submit::Sent);
    assert_eq!(panel.note(), Some("No adjunté la imagen #2: no encontré el archivo."), "said before the turn, never dropped in silence");
    // One sent while the turn runs waits with its images, and Up takes both back.
    assert_eq!(panel.submit_input_with_images("y [Imagen #1]", paths[..1].to_vec(), None), Submit::Queued);
    assert_eq!(panel.unqueue_last_with_images(), Some(("y [Imagen #1]".to_owned(), paths[..1].to_vec())));
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    // `/retry` sends the words and the images again.
    panel.run_command("retry");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(*fake.said.lock().unwrap(), ["mira [Imagen #1] y [Imagen #2]", "mira [Imagen #1] y [Imagen #2]"]);
    assert_eq!(*fake.images.lock().unwrap(), [paths.clone(), paths]);
    // A message without images is said exactly as before.
    assert_eq!(panel.submit_input("hola", None), Submit::Sent);
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(fake.images.lock().unwrap().len(), 2, "no image turn for it");
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------- chat-decision-selector: the selector in the panel ----------

/// A final answer of the model that leaves `labels` to the user, as `Aether::think` sends it.
fn offer(tx: &Sender<AetherEvent>, question: &str, labels: &[&str]) {
    tx.send(AetherEvent::Say { text: question.into(), is_final: true }).unwrap();
    tx.send(AetherEvent::Options { options: labels.iter().map(|label| label.to_string()).collect() }).unwrap();
}

fn sends(text: &str) -> Choice {
    Choice::Send(text.into())
}

/// How the options on screen are lit, oldest first.
fn picks(panel: &Panel) -> Vec<Pick> {
    panel.log().entries().filter_map(|e| if let Entry::Options { pick, .. } = e { Some(*pick) } else { None }).collect()
}

/// The button the answer to the newest card lit.
fn answered(panel: &Panel) -> Option<usize> {
    panel.log().entries().filter_map(|e| if let Entry::Confirm { answered, .. } = e { Some(*answered) } else { None }).last().flatten()
}

/// The buttons of a card are key caps alone (chat-mejoras S7); the planets are for the options of an answer.
const CARD_BUTTONS: &str = " 1  Sí    2  No    3  Otra respuesta";
const DANGER_BUTTONS: &str = " 1  Autorizar    2  No";

#[test]
fn an_open_card_offers_its_three_buttons_and_an_answer_keeps_its_button_lit() {
    // S1a, S2c, S2d: «Sí» and «No» answer the card exactly as typing them does; «Otra respuesta» only focuses the input.
    for (words, lit) in [("sí", Some(0)), ("dale", Some(0)), ("no", Some(1)), ("mejor mañana", None)] {
        let (fake, tx, mut panel) = fixture(vec![], false);
        panel.submit("crea el repo");
        ask(&fake, &tx, &[], crate::collector::now_ms() + 60_000);
        panel.poll();
        assert!(panel.choices().is_empty(), "while the turn runs nothing is decided");
        fake.release.send(Ok(())).unwrap();
        wait_idle(&mut panel);
        assert_eq!(panel.choices(), [sends("sí"), sends("no"), Choice::Focus]);
        let all = all_text(120, 40, &panel);
        assert!(all.contains("◆ Crear repo") && all.contains("crear el repo demo") && all.contains(CARD_BUTTONS), "{all}");
        // The loop submits a chosen button like a typed line: one path for both.
        assert_eq!(panel.submit_input(words, None), Submit::Sent);
        assert!(panel.choices().is_empty(), "{words}: a closed selector takes no key and no click");
        wait_until(&mut panel, || said(&fake).len() == 2);
        assert_eq!(said(&fake), ["crea el repo", words]);
        *fake.question.lock().unwrap() = None; // the engine took the answer
        fake.release.send(Ok(())).unwrap();
        wait_idle(&mut panel);
        assert_eq!((panel.log().card(), answered(&panel), panel.choices()), (Card::Closed, lit, vec![]), "{words}");
        let (rows, inner) = screen(120, 40, &panel);
        let all = rows.iter().map(|row| text_of(row)).collect::<Vec<_>>().join("\n");
        assert_eq!(all.contains(CARD_BUTTONS), lit.is_some(), "{words}: answered with a button, it stays; moved past, the card keeps only what it asked\n{all}");
        assert!(panel.buttons(inner).is_empty(), "{words}");
    }
}

#[test]
fn only_the_first_button_of_a_dangerous_card_authorizes_it_by_sending_its_phrase() {
    // The user's press of «Autorizar» says the phrase for them; the engine still asks for it, so «sí» authorizes nothing.
    let (fake, tx, mut panel) = fixture(vec![], false);
    ask(&fake, &tx, &["borra archivos"], crate::collector::now_ms() + 60_000);
    panel.poll();
    assert_eq!(panel.choices(), [sends(crate::assistant::policy::MAX_PHRASE), sends("no")], "«Autorizar» sends the phrase the engine requires");
    let all = all_text(120, 40, &panel);
    assert!(all.contains("pulsa 1 para autorizar, o escribe AUTORIZO PELIGRO") && all.contains(DANGER_BUTTONS), "{all}");
    assert!(!all.contains(" 3 ") && !all.contains("Otra respuesta"), "two buttons, numbered 1 and 2: {all}");
    // A plain «sí» lights nothing and the engine keeps the question: the card opens again, its buttons too.
    assert_eq!(panel.submit("sí"), Submit::Sent);
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!((panel.log().card(), answered(&panel), panel.choices()), (Card::Keys, None, vec![sends(crate::assistant::policy::MAX_PHRASE), sends("no")]));
    // The phrase, typed or sent by its button: that button is the one that stays lit.
    assert_eq!(panel.submit(crate::assistant::policy::MAX_PHRASE), Submit::Sent);
    *fake.question.lock().unwrap() = None;
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!((panel.log().card(), answered(&panel)), (Card::Closed, Some(0)));
}

#[test]
fn an_option_of_the_models_is_chosen_by_sending_its_label_as_the_users_message() {
    // S1b, S2c, S2d: the label goes out as the next message and shows as what the user said; its button stays lit.
    let (fake, tx, mut panel) = fixture(vec![], false);
    offer(&tx, "¿Publico ya o espero a las pruebas?", &["Publicar ahora", "Esperar a las pruebas"]);
    panel.poll();
    assert_eq!(panel.choices(), [sends("Publicar ahora"), sends("Esperar a las pruebas")]);
    assert!(!panel.asking() && panel.question_keys() == Question::None, "options are no question of Radar's: `y` and `n` stay letters");
    let all = all_text(120, 40, &panel);
    assert!(all.contains("¿Publico ya o espero a las pruebas?") && all.contains("─●─  1  Publicar ahora   ─●─  2  Esperar a las pruebas"), "{all}");
    assert_eq!(panel.submit_input("Esperar a las pruebas", None), Submit::Sent);
    assert!(matches!(panel.log().entries().last(), Some(Entry::User(sent)) if sent.text == "Esperar a las pruebas"), "{:?}", texts(&panel));
    assert_eq!((picks(&panel), panel.choices()), (vec![Pick::Chosen(1)], vec![]));
    wait_until(&mut panel, || said(&fake).len() == 1);
    assert_eq!(said(&fake), ["Esperar a las pruebas"]);
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!((picks(&panel), panel.choices()), (vec![Pick::Chosen(1)], vec![]), "answered: it takes no key and no click");
    let (rows, inner) = screen(120, 40, &panel);
    assert!(rows.iter().any(|row| text_of(row).contains("─●─  2  Esperar a las pruebas")), "the answered selector stays in the conversation");
    assert!(panel.buttons(inner).is_empty());
}

// ---------- chat-suggested-replies: in the panel ----------

/// A final answer of the model that suggests `replies` the user could write next.
fn suggest(tx: &Sender<AetherEvent>, answer: &str, replies: &[&str]) {
    tx.send(AetherEvent::Say { text: answer.into(), is_final: true }).unwrap();
    tx.send(AetherEvent::Suggestions { suggestions: replies.iter().map(|reply| reply.to_string()).collect() }).unwrap();
}

#[test]
fn suggested_replies_are_buttons_that_only_fill_and_the_first_is_the_ghost() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    suggest(&tx, "Listo, quedó hecho.", &["Agrega pruebas para ese caso", "¿Qué falta para cerrarlo?"]);
    panel.poll();
    assert_eq!(panel.ghost().as_deref(), Some("Agrega pruebas para ese caso"));
    assert!(panel.choices().is_empty(), "suggestions take no digit: the digits stay the selector's");
    let (rows, inner) = screen(120, 40, &panel);
    let all: String = rows.iter().map(|row| text_of(row)).collect::<Vec<_>>().join("\n");
    assert!(all.contains("↳ Agrega pruebas para ese caso") && all.contains("↳ ¿Qué falta para cerrarlo?"), "{all}");
    let buttons = panel.buttons(inner);
    assert_eq!(buttons.iter().map(|(_, choice)| choice.clone()).collect::<Vec<_>>(),
        [Choice::Fill("Agrega pruebas para ese caso".into()), Choice::Fill("¿Qué falta para cerrarlo?".into())]);
    // Each button is on the row that shows its text.
    for (cells, choice) in &buttons {
        let Choice::Fill(text) = choice else { unreachable!() };
        let row = text_of(&rows[usize::from(cells.y - inner.y)]);
        assert!(row.contains(text.as_str()), "{row:?} for {text:?}");
    }
    // Nothing of it was ever sent: only the user's own message reaches the engine.
    assert!(said(&fake).is_empty());
    assert_eq!(panel.log().entries().filter(|e| matches!(e, Entry::User(_))).count(), 0);
}

#[test]
fn suggested_replies_close_when_the_user_sends_and_wait_while_a_turn_runs() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    suggest(&tx, "Hecho.", &["Ahora el siguiente"]);
    panel.poll();
    assert_eq!(panel.ghost().as_deref(), Some("Ahora el siguiente"));
    // The user writes something else: the suggestion goes, and only that message is sent.
    assert_eq!(panel.submit("otra cosa"), Submit::Sent);
    assert_eq!(panel.ghost(), None);
    let (_, inner) = screen(120, 40, &panel);
    assert!(panel.buttons(inner).is_empty());
    wait_until(&mut panel, || said(&fake).len() == 1);
    assert_eq!(said(&fake), ["otra cosa"]);
    // Suggestions that arrive while a turn still runs wait until it ends.
    suggest(&tx, "Más.", &["Sigue"]);
    panel.poll();
    assert_eq!(panel.ghost(), None, "a turn runs: the input is not offered anything");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(panel.ghost().as_deref(), Some("Sigue"));
    assert_eq!(said(&fake), ["otra cosa"], "still nothing sent on its own");
}

#[test]
fn options_close_when_the_user_says_something_else_when_a_turn_starts_and_on_clear() {
    // S2d. Something else: closed, none lit.
    let (fake, tx, mut panel) = fixture(vec![], false);
    offer(&tx, "¿A o B?", &["A", "B"]);
    panel.poll();
    assert_eq!(panel.submit("ninguna, gracias"), Submit::Sent);
    assert_eq!((picks(&panel), panel.choices()), (vec![Pick::Closed], vec![]));
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    // A turn that is no message (a command of the user's) closes them too.
    offer(&tx, "¿C o D?", &["C", "D"]);
    panel.poll();
    assert_eq!(panel.choices(), [sends("C"), sends("D")]);
    panel.run_command("agents");
    assert_eq!(picks(&panel), [Pick::Closed, Pick::Closed]);
    wait_idle(&mut panel);
    assert!(panel.choices().is_empty());
    // `/clear` takes the selector away with the rest of the conversation.
    offer(&tx, "¿E o F?", &["E", "F"]);
    panel.poll();
    assert!(all_text(120, 40, &panel).contains("─●─  1  E   ─●─  2  F"));
    panel.run_command("clear");
    assert!(panel.choices().is_empty() && !all_text(120, 40, &panel).contains('●'));
}

#[test]
fn options_are_not_offered_while_a_turn_runs_or_a_question_of_radars_waits() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    panel.submit("pregunta");
    offer(&tx, "¿A o B?", &["A", "B"]);
    panel.poll();
    assert!(panel.busy() && panel.choices().is_empty(), "the turn that offered them has not ended");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!(panel.choices(), [sends("A"), sends("B")]);
    // The engine holds a question the panel has not drawn yet: no label of the model's can be what answers it.
    *fake.question.lock().unwrap() = Some(crate::collector::now_ms() + 60_000);
    assert!(panel.choices().is_empty());
    // Its card arrives: it is the newest selector, and the options are closed for good.
    ask(&fake, &tx, &[], crate::collector::now_ms() + 60_000);
    panel.poll();
    assert_eq!((panel.choices(), picks(&panel)), (vec![sends("sí"), sends("no"), Choice::Focus], vec![Pick::Closed]));
    assert!(panel.escape());
    *fake.question.lock().unwrap() = None;
    assert!(panel.choices().is_empty(), "a cancelled card takes no key, and the options do not come back");
    assert!(!all_text(120, 40, &panel).contains(CARD_BUTTONS));
}

#[test]
fn the_buttons_are_the_cells_the_frame_drew_them_on_and_follow_the_scroll() {
    // S2b: a click is tested against what the last frame showed.
    let labels = ["Publicar ahora", "Esperar a las pruebas"];
    let (_, tx, mut panel) = fixture(vec![], false);
    offer(&tx, "¿Publico ya o espero a las pruebas?", &labels);
    panel.poll();
    let check = |panel: &Panel, w: u16, h: u16| {
        let (rows, inner) = screen(w, h, panel);
        let buttons = panel.buttons(inner);
        for (n, label) in labels.iter().enumerate() {
            let own: String = buttons.iter().filter(|(_, choice)| *choice == sends(label)).map(|(rect, _)| {
                assert!(rect.height == 1 && rect.y >= inner.y && rect.x >= inner.x && rect.right() <= inner.right(), "{rect:?} in {inner:?}");
                text_of(&rows[usize::from(rect.y - inner.y)]).chars().skip(usize::from(rect.x - inner.x)).take(usize::from(rect.width)).collect::<String>()
            }).collect();
            let squeezed = |text: &str| text.split_whitespace().collect::<String>();
            assert!(own.contains(&(n + 1).to_string()) && squeezed(&own).ends_with(&squeezed(label)), "{w}x{h}: the cells of button {} read {own:?}", n + 1);
        }
        buttons.len()
    };
    assert_eq!(check(&panel, 120, 40), 2, "one row of buttons");
    assert!(check(&panel, 80, 30) >= 2);
    let (_, inner) = screen(120, 40, &panel);
    assert_eq!(panel.choices_on_screen(inner), [Some(sends(labels[0])), Some(sends(labels[1]))], "on screen, each digit chooses its button");
    // More conversation pushes the selector out of view: no cell of the screen is a button then, and no digit
    // chooses one (a digit needs what a click needs: the button in the last frame).
    for i in 0..40 {
        tx.send(AetherEvent::Say { text: format!("línea {i}"), is_final: true }).unwrap();
    }
    for _ in 0..10 {
        panel.poll();
    }
    let (_, inner) = screen(120, 40, &panel);
    assert_eq!((panel.choices().len(), panel.buttons(inner).len()), (2, 0), "still open, but not on screen");
    assert_eq!(panel.choices_on_screen(inner), [None, None], "so its digits are text");
    // Scrolled back to it, its buttons are where it is drawn now, and its digits choose again.
    panel.scroll(Scroll::Top);
    assert_eq!(check(&panel, 120, 40), 2);
    let (_, inner) = screen(120, 40, &panel);
    assert_eq!(panel.choices_on_screen(inner), [Some(sends(labels[0])), Some(sends(labels[1]))]);
    // One button of a narrow, stacked selector in view: only that one's digit chooses.
    let (_, tx, mut panel) = fixture(vec![], false);
    offer(&tx, "¿Cuál?", &["Primera opción", "Segunda opción", "Tercera opción"]);
    panel.poll();
    let inner = Rect::new(0, 0, 30, 3);
    let mut terminal = Terminal::new(TestBackend::new(30, 3)).unwrap();
    terminal.draw(|f| crate::tui::chat::render(f, inner, &panel)).unwrap();
    let last: String = (0..30).map(|x| terminal.backend().buffer()[(x, 2)].symbol().to_owned()).collect();
    assert!(last.contains("3  Tercera opción"), "only the newest rows fit: {last:?}");
    assert_eq!(panel.choices_on_screen(inner), [None, Some(sends("Segunda opción")), Some(sends("Tercera opción"))]);
}

#[test]
fn options_that_arrive_while_a_card_is_open_take_no_key_and_no_click() {
    // One selector at a time: the card's buttons are the only ones, whatever the model offers meanwhile.
    let (fake, tx, mut panel) = fixture(vec![], false);
    ask(&fake, &tx, &[], crate::collector::now_ms() + 60_000);
    panel.poll();
    offer(&tx, "¿A o B?", &["A", "B"]);
    panel.poll();
    let card = [sends("sí"), sends("no"), Choice::Focus];
    assert_eq!((panel.choices(), picks(&panel)), (card.to_vec(), vec![Pick::Closed]));
    let (rows, inner) = screen(120, 40, &panel);
    let buttons = panel.buttons(inner);
    assert_eq!(buttons.iter().map(|(_, choice)| choice.clone()).collect::<Vec<_>>(), card, "only the card's buttons are clickable");
    assert!(rows.iter().any(|row| text_of(row).contains(CARD_BUTTONS)) && rows.iter().any(|row| text_of(row).contains("─●─  1  A   ─●─  2  B")));
    // The card answered, the options stay closed.
    assert_eq!(panel.submit("no"), Submit::Sent);
    *fake.question.lock().unwrap() = None;
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert_eq!((panel.choices(), picks(&panel)), (vec![], vec![Pick::Closed]));
}

#[test]
fn folded_activity_keeps_its_duration_and_expanded_rows_keep_individual_times() {
    let (_, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    let start = Instant::now();
    for (tool, argument, elapsed) in [("list_dir", "docs", 5), ("read_file", "src/\x1b[31mlatest.rs", 37)] {
        tx.send(aether::ConsoleMessage::Event(aether::ConsoleEvent { event: AetherEvent::ToolStart { tool: tool.into(), summary: String::new() }, emitted_at: start, argument: None, call: None, duration_ms: None })).unwrap();
        tx.send(aether::ConsoleMessage::Event(aether::ConsoleEvent { event: AetherEvent::Tool { tool: tool.into(), ok: true, summary: "raw output must stay hidden".into() }, emitted_at: start + Duration::from_millis(elapsed), argument: Some(argument.into()), call: None, duration_ms: None })).unwrap();
    }
    panel.poll();
    let text = |panel: &Panel| screen(80, 24, panel).0.iter().map(|row| text_of(row)).collect::<Vec<_>>().join("\n");
    let collapsed = text(&panel);
    // Closed: one row in words, lit as the one Ctrl+O opens, with its observed total duration.
    assert!(collapsed.contains(" ▸ 2 pasos · archivos") && collapsed.contains("42 ms") && collapsed.contains("Ctrl+O"), "{collapsed}");
    for hidden in ["read_file", "list_dir", "latest.rs", "Argumento:", "raw output"] { assert!(!collapsed.contains(hidden), "{hidden}: {collapsed}"); }
    panel.toggle_activity();
    let expanded = text(&panel);
    assert!(expanded.contains(" ▾ 2 pasos · 42 ms  ·  Ctrl+O") && expanded.contains("├ ✓  list_dir             5 ms   docs "), "{expanded}");
    let row = expanded.lines().find(|row| row.contains("read_file")).unwrap().trim_end_matches(['│', ' ']);
    assert!(row.ends_with("╰ ✓  read_file           37 ms   src/latest.rs"), "{expanded}");
    assert!(!expanded.contains("Argumento:") && !expanded.contains("raw output"), "a row that says what it acted on adds no detail: {expanded}");
    panel.toggle_activity();
    assert_eq!(text(&panel), collapsed);
}

/// 2026-12-01: a turn that read nine files drew nine `read_file` rows before its answer. Calls of the same tool in a row
/// that went fine are one row that counts them; a failure, a different tool or a call that waits keep their own.
#[test]
fn calls_of_the_same_tool_in_a_row_are_one_row_that_counts_them_and_a_failure_keeps_its_own() {
    let (_, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    let start = Instant::now();
    let send = |tool: &str, ok: bool, argument: &str, elapsed: u64| {
        tx.send(aether::ConsoleMessage::Event(aether::ConsoleEvent { event: AetherEvent::ToolStart { tool: tool.into(), summary: String::new() }, emitted_at: start, argument: None, call: None, duration_ms: None })).unwrap();
        tx.send(aether::ConsoleMessage::Event(aether::ConsoleEvent { event: AetherEvent::Tool { tool: tool.into(), ok, summary: String::new() }, emitted_at: start + Duration::from_millis(elapsed), argument: Some(argument.into()), call: None, duration_ms: None })).unwrap();
    };
    send("session_read", true, "s1", 10);
    send("session_read", true, "s2", 20);
    for (i, file) in ["a.rs", "b.rs", "c.rs"].iter().enumerate() { send("read_file", true, file, 10 * (i as u64 + 1)); }
    send("read_file", false, "secret.rs", 5);
    send("read_file", true, "d.rs", 7);
    send("git", true, "status", 3);
    panel.poll();
    panel.toggle_activity();
    let rows: Vec<String> = screen(100, 30, &panel).0.iter().map(|row| text_of(row)).filter(|r| !r.trim().is_empty()).collect();
    let text = rows.join("\n");
    // How long beside the name, then what each call of the row acted on (chat-mejoras S8).
    let row = |end: &str| rows.iter().any(|row| row.trim_end_matches(['│', ' ']).ends_with(end));
    assert!(row("├ ✓  session_read ×2     30 ms   s1 · s2"), "{text}");
    assert!(row("├ ✓  read_file ×3        60 ms   a.rs · b.rs · c.rs"), "{text}");
    assert!(row("├ ✕  read_file         falló · 5 ms   secret.rs"), "a failure has its own row: {text}");
    assert!(row("├ ✓  read_file            7 ms   d.rs") && row("╰ ✓  git                  3 ms   status"), "{text}");
    assert_eq!(rows.iter().filter(|r| r.contains("read_file")).count(), 3, "{text}");
    assert!(rows.iter().any(|r| r.contains(" ▾ 8 pasos · 1 falló · 105 ms")), "{text}");
    assert!(!text.contains("(10 ms)"), "a row that says what every call acted on adds no detail: {text}");
    // Every argument of the folded calls is kept, each with its own time.
    assert_eq!(panel.log().entries().count(), 5);
    let detail = panel.log().entries().find_map(|e| match e { Entry::Tool { tool, times: 3, detail, .. } if tool == "read_file" => Some(detail.clone()), _ => None }).unwrap();
    assert_eq!(detail, "Argumento: a.rs (10 ms) · b.rs (20 ms) · c.rs (30 ms)");
}

/// The summaries of the activities on screen: their row, their words and whether their mark is lit as the one in focus.
fn activity_marks(panel: &Panel) -> Vec<(usize, String, bool)> {
    screen(80, 40, panel).0.iter().enumerate().filter_map(|(at, row)| {
        let mark = row.iter().find(|cell| ["▸", "▾"].contains(&cell.symbol()))?;
        Some((at, text_of(row).trim_matches(['│', '┃', '●', '•', ' ']).to_owned(), mark.fg == crate::tui::chat::ink(crate::tui::theme::LAVENDER)))
    }).collect()
}

/// 2026-12-09: Ctrl+O acts on the activity in focus, the nearest one at or above the bottom of the view, so scrolling
/// chooses it; its mark is lit and it says the key. Opening it never moves its summary under the reader's eyes.
#[test]
fn ctrl_o_opens_the_activity_in_focus_which_scrolling_chooses_and_its_summary_keeps_its_row() {
    let (_, _, mut panel) = fixture(vec![], false);
    panel.log.push(Entry::User("uno".into()));
    panel.log.complete_tool("git_status", true, Some("C:/proj"), Some(5));
    panel.log.apply(&AetherEvent::Say { text: (0..30).map(|i| format!("línea {i}")).collect::<Vec<_>>().join("\n\n"), is_final: true });
    panel.log.push(Entry::User("dos".into()));
    panel.log.complete_tool("session_read", true, Some("s1"), Some(7));
    panel.log.complete_tool("read_file", true, Some("a.rs"), Some(9));
    panel.log.apply(&AetherEvent::Say { text: "Listo.".into(), is_final: true });
    panel.rendered.take();
    // Pinned to the bottom: the newest activity, and only it, is lit.
    let closed = activity_marks(&panel);
    assert_eq!(closed.iter().map(|(_, words, lit)| (words.as_str(), *lit)).collect::<Vec<_>>(), [("▸ 2 pasos · sesiones y archivos · 16 ms  ·  Ctrl+O", true)]);
    panel.toggle_activity();
    let open = activity_marks(&panel);
    assert_eq!((open[0].1.as_str(), open[0].2, panel.scroll_offset()), ("▾ 2 pasos · 16 ms  ·  Ctrl+O", true, 0));
    let all = all_text(80, 40, &panel);
    assert!(all.contains("├ ✓  session_read ") && all.contains("╰ ✓  read_file ") && !all.contains("git_status"), "only the one in focus opens: {all}");
    panel.toggle_activity();
    assert_eq!(activity_marks(&panel), closed, "closed again, the view is as it was");
    // Scrolled to the first turn, its activity is the one in focus.
    panel.scroll(Scroll::Top);
    let first = activity_marks(&panel);
    assert_eq!(first.iter().map(|(_, words, lit)| (words.as_str(), *lit)).collect::<Vec<_>>(), [("▸ 1 paso · git · 5 ms  ·  Ctrl+O", true)]);
    panel.toggle_activity();
    let all = all_text(80, 40, &panel);
    assert_eq!(activity_marks(&panel), [(first[0].0, "▾ 1 paso · 5 ms  ·  Ctrl+O".to_owned(), true)], "its summary stays on its row: {all}");
    assert!(all.contains("╰ ✓  git_status           5 ms   C:/proj") && !all.contains("session_read"), "{all}");
    panel.toggle_activity();
    assert_eq!(activity_marks(&panel), first);
    // Back at the bottom, its summary is far above the view: the key brings it to the top of the view it opens in.
    panel.scroll(Scroll::Bottom);
    panel.log.drop_exchange("dos");
    panel.rendered.take();
    assert!(activity_marks(&panel).is_empty() && panel.scroll_offset() == 0);
    panel.toggle_activity();
    let shown = activity_marks(&panel);
    assert!(shown.len() == 1 && shown[0].1.starts_with("▾ 1 paso") && shown[0].2 && panel.scroll_offset() > 0, "{shown:?}");
}

#[test]
fn s4_tools_reports_empty_turn_and_rejects_arguments_without_transcript_changes() {
    let (fake, _, mut panel) = fixture(vec![], false);
    let count = panel.log().entries().count();
    panel.run_command("tools otro-turno");
    assert!(panel.note().unwrap().contains("/tools"));
    assert_eq!(panel.log().entries().count(), count);
    panel.run_command("tools");
    assert_eq!(panel.note(), Some("/tools requiere /edits on."));
    assert_eq!(panel.log().entries().count(), count);
    panel.run_command("edits on");
    panel.run_command("tools");
    assert_eq!(panel.note(), Some("No hay herramientas registradas en este turno."));
    assert_eq!(panel.log().entries().count(), count);
    assert_eq!(*fake.edits.lock().unwrap(), [true]);
}

#[test]
fn merge_activity_groups_projects_and_keeps_attention_out_of_the_transcript() {
    use aether::merge_activity::{Phase, Update};
    let (_dir, _, mut panel) = real_panel();
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    let send = |project: &str, detail: &str, phase| tx.send(aether::ConsoleMessage::Merge(Update {
        project: project.into(), title: "Integración → main · 1/2".into(), detail: detail.into(), phase,
    })).unwrap();
    send("C:/uno", "Preparando feat/a", Phase::Running);
    send("C:/uno", "esperando turno de compilación", Phase::Running);
    send("C:/dos", "Preparando feat/b", Phase::Running);
    assert!(panel.poll());
    let text = all_text(110, 28, &panel);
    assert!(text.contains("Integración → main · 1/2") && text.contains("+1") && text.contains("esperando turno"), "{text}");
    assert!(!text.contains("Preparando feat/a"));
    panel.merges.toggle();
    assert!(all_text(110, 28, &panel).contains("Preparando feat/a"));
    send("C:/dos", "Conflicto en src/lib.rs", Phase::Failed);
    panel.poll();
    assert!(all_text(110, 28, &panel).contains("Alt+R"));
    assert!(panel.merges.draft().unwrap().contains("dos"));
    panel.merges.toggle();
    assert!(all_text(60, 20, &panel).contains("← abrir"));
    send("C:/uno", "", Phase::Done);
    panel.poll();
    assert!(!all_text(110, 28, &panel).contains("← abrir"));
    assert_eq!(panel.log().entries().count(), 0);
    send("C:/dos", "Resolución", Phase::Watching("vanished-resolution".into()));
    assert!(panel.turn.is_none());
    panel.poll();
    assert!(panel.merges.draft().is_some(), "a lost resolver needs attention even while idle");
}

#[test]
fn merge_activity_readable_current_stage_and_attention_fit_the_available_cells() {
    use aether::merge_activity::{Phase, Update};
    let mut strip = super::super::merge::Strip::default();
    let update = |title: &str, detail: &str, phase| Update {
        project: "C:/proyecto-largo".into(), title: title.into(), detail: detail.into(), phase,
    };
    strip.update(update("Integración → main · 2/2", "Verificación conjunta · full …", Phase::Running));
    for width in [0, 1, 2, 3, 8, 24, 48, 64, 100] {
        for room in 0..=7 {
            let lines = strip.lines(width, room);
            assert!(lines.len() <= room);
            for line in &lines {
                assert!(line.width() <= width, "width={width}, room={room}: {line:?}");
            }
            if width == 64 && room >= 2 {
                let text = lines.iter().map(|line| line.to_string()).collect::<Vec<_>>().join("\n");
                assert!(text.contains("Integración → main · 2/2"), "{text}");
                assert!(text.contains("Verificación conjunta · full"), "{text}");
                assert!(text.contains('←') && !text.contains("Alt+M"), "{text}");
            }
        }
    }
    strip.update(update("Resolución · Codex", "Conflicto en voz.rs", Phase::Prompt("id".into())));
    let text = strip.lines(64, 4).iter().map(|line| line.to_string()).collect::<Vec<_>>().join("\n");
    assert!(text.contains("Codex") && text.contains("Tu respuesta") && text.contains("Alt+R"), "{text}");
    for phase in [Phase::Prompt("id".into()), Phase::Watching("id".into()), Phase::Failed] {
        strip.update(update("Resolución · Codex", "Atención en 界/voz.rs", phase));
        for width in [1, 2, 8, 24, 48, 64, 100] {
            for room in 1..=7 {
                let lines = strip.lines(width, room);
                assert!(lines.len() <= room && lines.iter().all(|line| line.width() <= width));
            }
        }
    }
}

#[test]
fn merge_activity_left_cycles_projects_and_preserves_current_and_recent_stages() {
    use aether::merge_activity::{Phase, Update};
    let mut strip = super::super::merge::Strip::default();
    let update = |project: &str, title: &str, detail: &str, phase| Update {
        project: project.into(), title: title.into(), detail: detail.into(), phase,
    };
    strip.update(update("C:/uno", "Integración → main · 1/2", "Preparando voz", Phase::Running));
    strip.update(update("C:/uno", "Integración → main · 2/2", "Verificación conjunta · full …", Phase::Running));
    strip.update(update("C:/dos", "Resolución · Codex", "Agente pendiente · elige antes de iniciar", Phase::Running));
    let text = |strip: &super::super::merge::Strip| strip.lines(64, 7).iter().map(|line| line.to_string()).collect::<Vec<_>>().join("\n");
    assert!(!text(&strip).contains("Preparando voz"));
    strip.toggle();
    let expanded = text(&strip);
    assert!(expanded.contains("Preparando voz") && expanded.contains("Verificación conjunta") && expanded.contains("← siguiente"), "{expanded}");
    strip.toggle();
    let next = text(&strip);
    assert!(next.contains("Codex") && next.contains("Agente pendiente") && next.contains("← plegar"), "{next}");
    strip.toggle();
    assert!(text(&strip).contains("← abrir"));
    strip.update(update("C:/uno", "", "", Phase::Done));
    assert!(text(&strip).contains("Codex"));
    strip.update(update("C:/dos", "", "", Phase::Done));
    assert!(!strip.active() && strip.lines(64, 7).is_empty());
}

#[test]
fn a_publication_never_takes_the_row_of_an_integration_that_needs_the_user() {
    use aether::merge_activity::{Phase, Update};
    let mut strip = super::super::merge::Strip::default();
    let update = |project: &str, title: &str, detail: &str, phase| Update { project: project.into(), title: title.into(), detail: detail.into(), phase };
    let text = |strip: &super::super::merge::Strip| strip.lines(100, 7).iter().map(|line| line.to_string()).collect::<Vec<_>>().join("\n");
    strip.update(update("publish:C:/work/tienda", "Publicación en GitHub", "Subiendo feat/a", Phase::Running));
    assert!(text(&strip).contains("Publicación en GitHub · tienda") && !text(&strip).contains("publish:"), "{}", text(&strip));
    strip.update(update("C:/work/tienda", "Requiere atención", "Conflicto en menu.css", Phase::Failed));
    strip.update(update("publish:C:/work/tienda", "", "", Phase::Done));
    assert!(text(&strip).contains("Requiere atención") && text(&strip).contains("Conflicto en menu.css"), "{}", text(&strip));
}

// Chat review of 2026-12-25: «10 s», «20 s», «30 s» filled the six steps with one wait.
#[test]
fn a_wait_whose_seconds_go_up_is_one_step() {
    use aether::merge_activity::{Phase, Update};
    let mut strip = super::super::merge::Strip::default();
    let mut send = |detail: &str| strip.update(Update { project: "C:/uno".into(), title: "Integración → main".into(), detail: detail.into(), phase: Phase::Running });
    send("Preparando voz-1");
    send("Preparando voz-2");
    for s in [10, 20, 30] { send(&format!("Esperando turno de compilación · {s} s · voz-2")); }
    for s in [10, 20] { send(&format!("lote: esperando turno de compilación (otra compilación ocupa la máquina, {s} s)")); }
    strip.toggle();
    let text = strip.lines(100, 12).iter().map(|line| line.to_string()).collect::<Vec<_>>().join("\n");
    assert_eq!(text.matches("Esperando turno").count(), 1, "{text}");
    assert!(text.contains("30 s") && !text.contains("10 s"), "the last figure stays: {text}");
    assert!(text.contains("ocupa la máquina, 20 s") && text.contains("Preparando voz-1") && text.contains("Preparando voz-2"), "{text}");
}

#[test]
fn merge_activity_pins_the_resolver_and_surfaces_its_prompt_during_another_turn() {
    let (_, tx, mut panel) = fixture(vec![], false);
    let update = |phase: &'static str| tx.send(AetherEvent::Integrator {
        id: "test-id".into(), title: "Integrador «beta»".into(), body: "src/lib.rs".into(), phase,
    }).unwrap();
    assert!(!all_text(80, 24, &panel).contains("← abrir"));
    update("resolviendo");
    panel.poll();
    let text = all_text(80, 24, &panel);
    assert!(text.contains("← abrir") && text.contains("resolviendo"), "{text}");
    update("necesita tu respuesta");
    tx.send(AetherEvent::SayDelta { text: "Otro turno".into() }).unwrap();
    panel.poll();
    let text = all_text(80, 24, &panel);
    assert!(text.contains("/integrator-prompt test-id") && text.contains("Otro turno"), "{text}");
    update("listo");
    tx.send(AetherEvent::IntegratorResult { text: "Usa /merge resolve-beta.".into() }).unwrap();
    panel.poll();
    let text = all_text(80, 24, &panel);
    assert!(!text.contains("← abrir") && text.contains("Otro turno"), "{text}");
    // Background results precede the active draft. Both signatures need more than the short viewport.
    panel.scroll(Scroll::Top);
    panel.scroll(Scroll::LineDown);
    let history = all_text(80, 24, &panel);
    assert!(history.contains("/merge resolve-beta"), "{history}");
    let tall = all_text(120, 40, &panel);
    assert!(tall.contains("/merge resolve-beta") && tall.contains("Otro turno"), "{tall}");
}

#[test]
fn native_console_permission_is_never_shortened_like_test_output() {
    let (_, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    let command = format!("at 09:30 echo {}  final", "abc de ".repeat(605));
    let body = format!("Terminal de prueba\nCarpeta: C:/demo\nComando exacto:\n{command}\n\nAUTORIZO PELIGRO");
    tx.send(aether::ConsoleMessage::ConsolePermission(body)).unwrap();
    panel.poll();
    let text = all_text(160, 156, &panel);
    for expected in ["at 09:30 echo", "  final", "AUTORIZO PELIGRO"] {
        assert!(text.contains(expected), "missing command or approval instructions: {expected}: {:?}", text.lines().map(str::trim).filter(|l| !l.is_empty()).take(8).collect::<Vec<_>>());
    }
    assert!(!text.contains("salida truncada"));
}

#[test]
fn s4_check_renders_runtime_header_and_truncation() {
    let (_, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    tx.send(aether::ConsoleMessage::Check { header: "cargo check · cwd: C:/demo · salida: 3 · 51 ms".into(), body: "\x1b[31mprimer diagnóstico".into(), truncated: true }).unwrap();
    panel.poll();
    let text = all_text(120, 44, &panel);
    for expected in ["cargo check · cwd: C:/demo · salida: 3 · 51 ms", "primer diagnóstico", "[salida truncada]"] {
        assert!(text.contains(expected), "{text}");
    }
}

#[test]
fn s4_context_shares_the_status_lane_only_with_edits_on() {
    let (_, _, mut panel) = fixture(vec![], false);
    let run = |panel: &mut Panel, command| {
        panel.run_command_scoped(command, Some("C:/repo"));
        last_output(panel).1
    };
    let off = run(&mut panel, "context");
    assert!(!off.contains("Autonomía (edits)"));
    panel.run_command("edits on");
    let status = run(&mut panel, "status");
    let lane = status.lines().find(|line| line.starts_with("Autonomía (edits):")).unwrap();
    assert!(run(&mut panel, "context").lines().any(|line| line == lane));
    panel.run_command("edits off");
    assert_eq!(run(&mut panel, "context"), off);
}

#[test]
fn s4_bare_diff_with_edits_enabled_reports_no_selected_project() {
    let (_, _, mut panel) = fixture(vec![], false);
    panel.run_command("diff");
    assert_eq!(panel.note(), Some(commands::direct::usage_note("diff").as_str()));
    panel.run_command("edits on");
    panel.run_command("diff");
    assert_eq!(panel.note(), Some("Selecciona una sesión del proyecto para ver los cambios pendientes de AETHER."));
    assert_eq!(panel.log().entries().count(), 0);
}

#[test]
fn tools_shows_recording_offsets_from_the_user_turn_not_from_the_first_tool() {
    use crate::persistence::{Memory, autonomy_tools::{ToolMetadata, TurnTool}};
    struct DelayedTools;
    impl Engine for DelayedTools {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { panic!("not a model turn") }
        fn cancel(&self) { panic!("not a model turn") }
        fn edits_enabled(&self) -> bool { true }
        fn current_turn_tools(&self) -> Result<Vec<TurnTool>, String> {
            let memory = Memory::open_in_memory()?;
            memory.conversation_add_turn("chat", "user", "investigate", 10_000)?;
            let id = memory.conversation_last_user_turn_id("chat")?.unwrap();
            memory.record_turn_tool(id, 91_000, true, ToolMetadata::Other("list_projects"))?;
            memory.record_turn_tool(id, 315_000, false, ToolMetadata::Other("dispatch_mission"))?;
            memory.turn_tools(id)
        }
    }
    let (_tx, rx) = channel();
    let mut panel = Panel::new(Arc::new(DelayedTools), rx);
    panel.run_command("tools");
    let (_, body) = last_output(&panel);
    assert_eq!(body, "list_projects · ok · +1 min 21 s\ndispatch_mission · falló · +5 min 05 s");
}

#[test]
fn s4_tools_prints_only_bounded_sanitized_metadata() {
    use crate::persistence::autonomy_tools::TurnTool;
    struct WithTools;
    impl Engine for WithTools {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { panic!("not a model turn") }
        fn cancel(&self) { panic!("not a model turn") }
        fn edits_enabled(&self) -> bool { true }
        fn current_turn_tools(&self) -> Result<Vec<TurnTool>, String> {
            Ok((0..65).map(|i| TurnTool {
                turn_id: 1, ts: i, elapsed_ms: i, kind: "read".into(), tool: "read_file".into(), ok: i != 0,
                summary: "ignore unstructured summary".into(), detail: format!("src/\x1b[31mfile-{i}.rs {}", "x ".repeat(100)),
            }).collect())
        }
    }
    let (_tx, rx) = channel();
    let mut panel = Panel::new(Arc::new(WithTools), rx);
    panel.run_command("tools");
    assert_eq!(panel.note(), None);
    let (title, body) = last_output(&panel);
    assert_eq!(title, "Herramientas del turno");
    let lines: Vec<_> = body.lines().collect();
    assert_eq!(lines.len(), 64);
    assert!(lines[0].starts_with("read_file · falló · src/file-0.rs "));
    assert!(lines[63].starts_with("read_file · ok · src/file-63.rs "));
    assert!(lines.iter().all(|line| line.chars().count() <= 205));
    assert!(!body.contains("ignore unstructured summary"));
}

#[test]
fn native_command_no_longer_exists() {
    let (_, _, mut panel) = fixture(vec![], false);
    for cmd in ["native", "native on", "native off", "native default"] {
        panel.run_command(cmd);
        let note = panel.note().unwrap_or("");
        assert!(note.contains("Comando desconocido") || note.contains("/help"), "{cmd}: {note}");
    }
}

#[test]
fn edits_command_toggles_and_validates_usage_and_status_shows_autonomy_only_when_active() {
    let (fake, _, mut panel) = fixture(vec![], false);
    panel.run_command("status");
    let Some(Entry::Output { body: off_status, .. }) = panel.log().entries().last().cloned() else { panic!() };
    assert!(!off_status.contains("Autonomía (edits)"), "status unchanged when edits is off: {off_status}");

    panel.run_command("edits");
    assert_eq!(panel.note(), Some(crate::tui::commands::direct::usage_note("edits").as_str()));
    assert!(fake.edits.lock().unwrap().is_empty());

    panel.run_command("edits quizas");
    assert_eq!(panel.note(), Some(crate::tui::commands::direct::usage_note("edits").as_str()));
    assert!(fake.edits.lock().unwrap().is_empty());

    panel.run_command("edits on");
    assert!(fake.edits_enabled());
    assert!(panel.note().unwrap().contains("activadas"));

    panel.run_command_scoped("status", Some("C:/repo"));
    let Some(Entry::Output { body: on_status, .. }) = panel.log().entries().last().cloned() else { panic!() };
    assert!(on_status.contains("Autonomía (edits): T1 · micro in-place · proyecto: C:/repo · agentes vivos: 0 · motivo: listo"), "{on_status}");


    panel.run_command("edits off");
    assert!(!fake.edits_enabled());
    assert!(panel.note().unwrap().contains("apagadas"));
    assert_eq!(*fake.edits.lock().unwrap(), [true, false]);

    panel.run_command("status");
    let Some(Entry::Output { body: back_off_status, .. }) = panel.log().entries().last().cloned() else { panic!() };
    assert_eq!(back_off_status, off_status);
}

#[test]
fn synthesis_command_shows_the_state_sets_it_and_says_when_it_was_not_saved() {
    struct Memory { on: AtomicBool, fail: bool }
    impl Engine for Memory {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { unreachable!() }
        fn cancel(&self) {}
        fn memory_synthesis(&self) -> Option<bool> { Some(self.on.load(Ordering::SeqCst)) }
        fn set_memory_synthesis(&self, on: bool) -> Result<(), String> {
            if self.fail { return Err("disco lleno".to_owned()); }
            self.on.store(on, Ordering::SeqCst);
            Ok(())
        }
    }
    let panel_of = |engine: Arc<Memory>| { let (_, plain) = channel(); Panel::new(engine, plain) };
    let engine = Arc::new(Memory { on: AtomicBool::new(false), fail: false });
    let mut panel = panel_of(engine.clone());

    panel.run_command("synthesis");
    let note = panel.note().unwrap().to_owned();
    assert!(note.contains("desactivada") && note.contains("compacta") && note.contains("deepseek") && note.contains("cuota"), "{note}");

    panel.run_command("synthesis on");
    assert!(engine.on.load(Ordering::SeqCst));
    assert!(panel.note().unwrap().contains("activada"), "{:?}", panel.note());
    panel.run_command("synthesis");
    assert!(panel.note().unwrap().contains("Síntesis con IA de la memoria: activada"), "{:?}", panel.note());

    panel.run_command("synthesis off");
    assert!(!engine.on.load(Ordering::SeqCst));
    assert!(panel.note().unwrap().contains("desactivada"), "{:?}", panel.note());

    engine.on.store(true, Ordering::SeqCst);
    panel.run_command("synthesis quizas");
    assert_eq!(panel.note(), Some(crate::tui::commands::direct::usage_note("synthesis").as_str()));
    assert!(engine.on.load(Ordering::SeqCst), "an invalid argument changes nothing");

    let mut failing = panel_of(Arc::new(Memory { on: AtomicBool::new(false), fail: true }));
    failing.run_command("synthesis on");
    assert_eq!(failing.note(), Some("No se guardó el cambio de /synthesis: disco lleno"));
}

#[test]
fn live_dispatch_panel_reports_the_refusal_not_the_call_argument_before_the_answer() {
    let (fake, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    panel.submit("Despacha una misión");
    tx.send(console_event(AetherEvent::SayDelta { text: "Avance parcial".into() })).unwrap();
    tx.send(console_event(AetherEvent::ToolStart { tool: "dispatch_mission".into(), summary: "ejemplo".into() })).unwrap();
    tx.send(aether::ConsoleMessage::Event(aether::ConsoleEvent {
        event: AetherEvent::Tool { tool: "dispatch_mission".into(), ok: false,
            summary: "Indica el repositorio por su ruta completa: PRIVATE_REASON".into() },
        emitted_at: Instant::now(), argument: Some("PRIVATE_ARGUMENT".into()), call: None, duration_ms: Some(12),
    })).unwrap();
    panel.poll();
    for (width, height) in [(80, 24), (120, 40)] {
        let shown = all_text(width, height, &panel);
        assert_eq!(shown.matches("Despacho rechazado: Falta la ruta completa del repositorio").count(), 1, "{shown}");
        // The row of the call goes up with the conversation when the terminal is low.
        assert!(height == 24 || shown.contains(" ✕ No pude preparar el lanzamiento de un agente"), "{shown}");
        assert!(!shown.contains("PRIVATE_"), "{shown}");
    }
    assert!(panel.log().entries().any(|e| matches!(e, Entry::Aether { text, is_final: false } if text == "Avance parcial")));
    tx.send(console_event(AetherEvent::Say { text: "Falta el repositorio.".into(), is_final: true })).unwrap();
    panel.poll();
    assert!(panel.log().entries().any(|e| matches!(e, Entry::Aether { text, is_final: true } if text == "Falta el repositorio.")));
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert!(panel.dispatch_refusal().is_none());
}

#[test]
fn a_tool_call_that_ends_at_a_confirmation_is_a_waiting_row_with_no_duration_that_keeps_what_it_acts_on() {
    // The reported row was «dispatch_mission falló · 361 ms» for a launch that was only waiting for the user.
    let (_, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    let start = Instant::now();
    let send = |event: AetherEvent, after: u64| tx.send(aether::ConsoleMessage::Event(aether::ConsoleEvent { event, emitted_at: start + Duration::from_millis(after), argument: None, call: None, duration_ms: None })).unwrap();
    send(AetherEvent::ToolStart { tool: "dispatch_mission".into(), summary: "C:/proj".into() }, 0);
    send(AetherEvent::ToolWaiting { tool: "dispatch_mission".into(), summary: "esperando confirmación".into() }, 361);
    panel.poll();
    let text = screen(80, 24, &panel).0.iter().map(|row| text_of(row)).collect::<Vec<_>>().join("\n");
    let row = text.lines().find(|row| row.contains("Esperando confirmación")).unwrap().trim_end_matches(['│', ' ']);
    assert!(row.ends_with(" ◆ Esperando confirmación · nuevo agente en proj"), "{text}");
    assert!(!text.contains("falló") && !text.contains("361 ms") && !text.contains("dispatch_mission"), "{text}");
}

#[test]
fn a_mission_declaration_gets_a_completion_card_without_git_evidence() {
    use crate::tui::{finished::{News, Outcome}, say_finished};
    let (_, _, mut panel) = fixture(vec![], false);
    let before = panel.log().entries().count();
    say_finished(&mut panel, vec![News { agent: "claude".into(), source: None,
        project: Some("C:/w/proj-worktrees/mission-unchanged".into()), outcome: Outcome::Declared }]);
    // A native session keeps the radar's lowercase name, and the card is the only new entry.
    assert_eq!(panel.log().entries().skip(before).cloned().collect::<Vec<_>>(), vec![Entry::Done {
        who: "claude".into(), project: "mission-unchanged".into(), unchanged: None,
    }]);
    let (rows, _) = screen(110, 30, &panel);
    let text: Vec<String> = rows.iter().map(|r| text_of(r)).collect();
    let cards: Vec<&str> = text.iter().filter_map(|r| r.trim_start().strip_prefix("▌ "))
        .map(str::trim_end).collect();
    assert_eq!(cards, ["✓ claude terminó su tarea", "proyecto mission-unchanged"], "{text:#?}");
}

/// The list shows how the agents of an order are doing, and the order says how it ends.
#[test]
fn an_agent_of_an_order_gets_no_card_of_its_own() {
    use crate::tui::{finished::{News, Outcome}, say_finished};
    let mut orders = crate::tui::chat::orders::tests::two();
    orders[0].steps[0].runs.push(serde_json::from_value(serde_json::json!({
        "mission": "m", "errand": { "kind": "task" }, "program": "claude", "phase": "over", "sinceMs": 1,
        "tree": { "branch": "b", "path": "C:/w/proj-worktrees/cuotas", "base": "c" },
    })).unwrap());
    let mut panel = fixture(vec![], false).2.with_orders(&orders);
    let ended = |folder: &str| vec![News { agent: "claude".into(), source: None, project: Some(folder.into()), outcome: Outcome::Declared }];
    say_finished(&mut panel, ended("C:\\w\\proj-worktrees\\cuotas"));
    assert_eq!(panel.log().entries().filter(|entry| matches!(entry, Entry::Done { .. })).count(), 0);
    say_finished(&mut panel, ended("C:/w/proj-worktrees/otra"));
    assert_eq!(panel.log().entries().filter(|entry| matches!(entry, Entry::Done { .. })).count(), 1);
}

#[test]
fn a_failed_save_shows_the_fixed_no_secret_service_sentence_and_nothing_else_from_the_store() {
    let sentence = "No hay un servicio de secretos (Secret Service) en esta sesión; no se guardó nada. Exporta DEEPSEEK_API_KEY en tu shell y vuelve a abrir aether.";
    assert_eq!(key_not_saved(sentence.to_owned()), sentence);
    for raw in ["could not save the key", "credential store unavailable", "tests never use the OS credential store"] {
        assert_eq!(key_not_saved(raw.to_owned()), KEY_NOT_SAVED, "{raw}");
    }
}

fn console_event(event: AetherEvent) -> aether::ConsoleMessage {
    aether::ConsoleMessage::Event(aether::ConsoleEvent { event, emitted_at: Instant::now(), argument: None, call: None, duration_ms: None })
}

#[test]
fn s1_a_flooded_console_queue_keeps_its_cap_and_the_panel_says_how_many_events_it_omitted() {
    let (_, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    let cap = aether::console_queue::CONSOLE_QUEUE_CAP;
    for _ in 0..cap + 7 {
        tx.send(console_event(AetherEvent::ToolStart { tool: "read_file".into(), summary: String::new() })).unwrap();
    }
    tx.send(console_event(AetherEvent::State { state: "hablando" })).unwrap();
    let before = panel.log().entries().count();
    for _ in 0..cap / MAX_PER_TICK + 3 { panel.poll(); }
    // The 2008 progress events sent exceed the cap by eight; the newest (the last `State`) is among those kept.
    let notices: Vec<_> = panel.log().entries().skip(before).filter_map(|e| if let Entry::Notice(n) = e { Some(n.clone()) } else { None }).collect();
    assert_eq!(notices, ["se omitieron 8 eventos".to_owned()]);
    panel.poll();
    assert_eq!(panel.log().entries().skip(before).filter(|e| matches!(e, Entry::Notice(_))).count(), 1, "the count resets after its notice");
}

#[test]
fn s2_content_and_final_events_survive_a_progress_flood_in_order() {
    let (_, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    let before = panel.log().entries().count();
    for n in 0..aether::console_queue::CONSOLE_QUEUE_CAP * 2 {
        if n % 1_000 == 0 { tx.send(console_event(AetherEvent::Say { text: format!("parte {n}"), is_final: false })).unwrap(); }
        tx.send(console_event(AetherEvent::State { state: "pensando" })).unwrap();
    }
    tx.send(console_event(AetherEvent::Say { text: "fin".into(), is_final: true })).unwrap();
    for _ in 0..aether::console_queue::CONSOLE_QUEUE_CAP / MAX_PER_TICK * 2 { panel.poll(); }
    let said: Vec<_> = panel.log().entries().skip(before).filter_map(|e| if let Entry::Aether { text, .. } = e { Some(text.clone()) } else { None }).collect();
    assert_eq!(said, ["parte 0", "parte 1000", "parte 2000", "parte 3000", "fin"]);
}

#[test]
fn registry_pins_provider_accepts_every_engine_name_trimmed_and_lowercased_and_refuses_the_rest() {
    let usage = format!("Uso: {}", crate::tui::commands::PROVIDER_USAGE);
    for name in ["auto", "claude", "openai", "deepseek", "agy", "opencode", "anthropic-api", "openai-api", " Claude ", "AUTO", "OpenAI-API"] {
        let (_dir, _db, mut panel) = real_panel();
        assert!(panel.set_provider(name), "{name}");
        assert_ne!(panel.note().unwrap(), usage, "{name}");
    }
    for name in ["", "codex", "OpenCodeX", "anthropic", "openai-apix", "gpt", "x"] {
        let (_dir, _db, mut panel) = real_panel();
        assert!(!panel.set_provider(name), "{name:?}");
        assert_eq!(panel.note().unwrap(), usage, "{name:?}");
    }
}

#[test]
fn local_is_a_keyless_direct_api_whose_model_is_free_text_and_has_no_efforts() {
    let (_dir, db, mut panel) = real_panel();
    assert!(panel.set_provider("local"));
    assert!(panel.has_direct_api_model());
    let note = panel.note().unwrap().to_owned();
    assert!(note.contains("servidor local, sin clave") && note.contains("sin respaldo") && note.contains("/model <nombre>") && note.contains("qwen3:4b") && !note.contains("clave API"), "{note}");
    assert_eq!(efforts_stored(&db).0.get("local"), None);
    panel.run_command("model");
    assert_eq!(panel.note(), Some("Modelo de local: sin configurar · Escribe /model <nombre> (por ejemplo qwen3:4b)."));
    let before = efforts_stored(&db);
    panel.run_command("model two words");
    assert!(panel.note().unwrap().starts_with("Nombre de modelo no válido para local."), "{:?}", panel.note());
    assert!(!panel.note().unwrap().contains("two words"));
    assert_eq!(efforts_stored(&db), before);
    panel.run_command("model qwen3:4b");
    assert_eq!(panel.note(), Some("Modelo de local: qwen3:4b (predeterminado guardado, desde el próximo turno)"));
    assert_eq!(efforts_stored(&db).0.get("local").map(String::as_str), Some("qwen3:4b"));
    assert_eq!(panel.engine_label().as_deref(), Some("local · qwen3:4b"));
    panel.run_command("effort high");
    assert_eq!(panel.note(), Some("Esfuerzo de local · qwen3:4b: este modelo no tiene niveles de esfuerzo; no se cambió nada."));
    assert!(panel.effort_picker().is_none() && panel.effort_choices().is_empty());
    panel.run_command("model default");
    assert_eq!(efforts_stored(&db).0.get("local"), None);
    assert!(panel.set_provider("deepseek"));
    panel.run_command("model qwen3:4b");
    assert!(panel.note().unwrap().starts_with("Modelo desconocido para deepseek"), "other engines stay strict: {:?}", panel.note());
}

#[test]
fn late_background_notice_preserves_streaming_draft_and_launch_echo_in_visible_chat() {
    let (_, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    let card = aether::mission_card::MissionCard {
        id: "m-conv".into(),
        hosted: "test-session".into(),
        branch: None,
        clean: None,
        files: None,
        waiting: false,
        name: "conversacion-universal".into(),
        program: "Claude Code".into(),
        chosen_model: Some("claude-opus-5-5".into()),
        chosen_effort: Some("high".into()),
        chosen_mode: None,
        observed_model: None,
        observed_effort: None,
        phase: aether::mission_card::Phase::Launched,
        started_ms: 1_000,
        age_at_ms: 1_000,
        subagents: None,
        commits: None,
        warning: None,
        doing: None,
    };
    let echo = "Hecho. Creé el worktree y arranqué el agente.";
    tx.send(aether::ConsoleMessage::MissionCard { card, launch: true }).unwrap();
    tx.send(aether::ConsoleMessage::LaunchEcho { id: "m-conv".into(), text: echo.into() }).unwrap();
    // Continuation begins streaming the answer to the pending capacity question.
    tx.send(console_event(AetherEvent::SayDelta { text: "Cuando Aether crea una misión, ".into() })).unwrap();
    // A late async model/delivery notice arrives mid-stream!
    tx.send(aether::ConsoleMessage::BackgroundSay("Misión «conversacion-universal» con Claude Code: usando claude-opus-5-5.".into())).unwrap();
    // The suppressed launch echo lands, followed by the rest of the streamed answer and final Say.
    tx.send(console_event(AetherEvent::SayDelta { text: "pasa el handoff completo sin perder contexto.".into() })).unwrap();
    tx.send(console_event(AetherEvent::Say {
        text: "Cuando Aether crea una misión, pasa el handoff completo sin perder contexto.".into(),
        is_final: true,
    })).unwrap();
    panel.poll();

    let rendered = all_text(120, 40, &panel);
    let compact: String = rendered.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(compact.contains("Misión «conversacion-universal»") && compact.contains("usando claude-opus-5-5"), "late model notice stays visible: {rendered}");
    assert!(compact.contains("pasa el handoff completo sin perder contexto"), "capacity answer must survive late notice: {rendered}");
    // Verify draft was NOT wiped mid-stream when BackgroundSay arrived: final entry has the complete answer.
    let final_answers: Vec<&str> = panel.log().entries().filter_map(|e| match e {
        Entry::Aether { text, is_final: true } => Some(text.as_str()),
        _ => None,
    }).collect();
    assert!(final_answers.iter().any(|t| t.contains("pasa el handoff completo sin perder contexto")), "{final_answers:?}");
}

#[test]
fn pre_ask_answer_remains_visible_above_confirmation_card_in_tui() {
    let (_, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    let answer = "X cosa es 42 y se configura en el módulo principal.";
    let question = "Para esto necesito tu OK: voy a crear el agente. ¿Lo hago? (responde sí o no)";
    tx.send(console_event(AetherEvent::Say { text: answer.into(), is_final: true })).unwrap();
    tx.send(console_event(AetherEvent::Confirm {
        title: "dispatch_mission".into(),
        what: "crear el agente".into(),
        danger: Vec::new(),
        parts: Vec::new(),
        question: question.into(),
        expires_at: u64::MAX,
    })).unwrap();
    tx.send(console_event(AetherEvent::Say { text: question.into(), is_final: true })).unwrap();
    panel.poll();

    let rendered = all_text(120, 40, &panel);
    let answer_pos = rendered.find(answer).unwrap_or_else(|| panic!("answer missing from rendered chat: {rendered}"));
    let confirm_pos = rendered.find("crear el agente").unwrap_or_else(|| panic!("confirm card missing: {rendered}"));
    assert!(answer_pos < confirm_pos, "answer must render above confirmation card: {rendered}");
}

#[test]
fn a_notice_that_announces_a_card_does_not_say_its_question_again() {
    let (_, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    let question = "Para esto necesito tu OK: voy a integrar las ramas. ¿Lo hago? (responde sí o no)";
    tx.send(console_event(AetherEvent::Confirm {
        title: "aether_worktrees_integrate".into(),
        what: "integrar las ramas".into(),
        danger: Vec::new(),
        parts: Vec::new(),
        question: question.into(),
        expires_at: u64::MAX,
    })).unwrap();
    tx.send(aether::ConsoleMessage::BackgroundSay(format!("Integración diferida int-1 lista.\n{question}"))).unwrap();
    tx.send(aether::ConsoleMessage::BackgroundSay(question.into())).unwrap();
    panel.poll();
    let entries: Vec<&Entry> = panel.log().entries().collect();
    let said: Vec<&str> = entries.iter().filter_map(|e| match e { Entry::Aether { text, .. } => Some(text.as_str()), _ => None }).collect();
    assert_eq!(said, ["Integración diferida int-1 lista."]);
    assert!(matches!(entries.last(), Some(Entry::Confirm { .. })), "the card stays last, to be answered");
}

// ---- Choosing a message to act on (`pick`) ----------------------------------------------------------------------------

/// A question, an answer that cites, one with code and the answer of another turn.
fn choosable() -> Panel {
    let sourced = "Va bien.\n\n### Fuentes consultadas (este turno)\n- Git (disponible): estado";
    fixture(vec![turn("user", "¿cómo va?"), turn("aether", sourced), turn("user", "dame la función"), turn("aether", "Toma:\n```rust\nfn f() {}\n```")], false).2
}

#[test]
fn hovering_an_answer_offers_actions_without_choosing_or_running_them() {
    use crate::tui::answer_actions::Choice;
    let mut panel = choosable();
    panel.set_view(80, 40);
    let before = panel.rendered_rows();
    let at = before.iter().position(|l| l.to_string().contains("Va bien.")).unwrap();
    assert!(panel.hover_answer(Some(at)));
    assert!(!panel.hover_answer(Some(at)));
    assert!(panel.picked().is_none());
    let offers = panel.action_target().unwrap().offers();
    assert!(offers.contains(&Choice::Copy) && offers.contains(&Choice::Regenerate) && offers.contains(&Choice::Details));
    assert_eq!(panel.rendered_rows(), before);
    assert!(panel.hover_answer(None));
    assert!(panel.action_target().is_none());
    panel.pick(at);
    assert!(!panel.hover_answer(Some(at)));
    assert!(panel.picked().is_some());
}

#[test]
fn a_hover_action_targets_just_that_answer_and_leaves_the_next_one_available() {
    use crate::tui::answer_actions::{self, Choice};
    use ratatui::layout::Position;

    let mut panel = choosable();
    panel.set_view(80, 40);
    let mut state = State::default();
    let row = |panel: &Panel, words: &str| panel.rendered_rows().iter()
        .position(|line| line.to_string().contains(words)).unwrap();
    let transcript = Rect::new(5, 3, 79, panel.rendered_rows().len() as u16);
    let at = row(&panel, "Va bien.");
    assert!(panel.hover_answer(Some(at)));
    let bar = panel.hover_bar(transcript).expect("the blank row above the hovered answer");
    let offered = answer_actions::offered(None, &panel);
    let button = (bar.x..bar.right()).map(|x| Position::new(x, bar.y))
        .find(|&at| answer_actions::hit(bar, &offered, at) == Some(Choice::Details)).unwrap();
    assert!(answer_actions::click(bar, button, None, &mut panel, &mut state));
    assert!(panel.rendered_rows().iter().any(|line| line.to_string().contains("Git   1   estado")));
    assert!(panel.picked().is_none(), "a hover control is not an Alt+M selection");

    let code = row(&panel, "fn f() {}");
    assert!(panel.hover_answer(Some(code)));
    assert!(answer_actions::offered(None, &panel).contains(&Choice::Code));
    assert!(!answer_actions::offered(None, &panel).contains(&Choice::Details));

    // A deliberate click on the message still keeps it selected after toggling its sources.
    let at = row(&panel, "Va bien.");
    assert!(panel.pick(at));
    assert!(answer_actions::click(bar, button, None, &mut panel, &mut state));
    assert!(panel.picked().unwrap().text.starts_with("Va bien."));
    assert!(!panel.rendered_rows().iter().any(|line| line.to_string().contains("Git   1   estado")));
}

#[test]
fn scrolling_away_from_a_hover_does_not_leave_an_invisible_action_target() {
    let mut panel = choosable();
    panel.set_view(80, 3);
    let last = panel.rendered_rows().iter().position(|line| line.to_string().contains("fn f() {}")).unwrap();
    panel.scroll_by(panel.rendered_rows().len().saturating_sub(last + 1) as isize);
    assert!(panel.hover_answer(Some(last)));
    assert!(panel.action_target().is_some());
    panel.scroll_by(isize::MAX);
    assert!(panel.action_target().is_none());
    assert!(panel.picked().is_none());
}

#[test]
fn a_click_chooses_the_message_under_it_and_offers_only_what_it_can_do() {
    use crate::tui::answer_actions::Choice;
    let mut panel = choosable();
    panel.set_view(80, 40);
    let row = |panel: &Panel, words: &str| panel.rendered_rows().iter().position(|l| l.to_string().contains(words)).unwrap_or_else(|| panic!("{words}"));
    for (words, offers) in [
        ("dame la función", vec![Choice::Copy, Choice::Edit]),
        ("Va bien.", vec![Choice::WebSearch, Choice::Copy, Choice::Quote, Choice::Regenerate, Choice::Details]),
        ("fn f() {}", vec![Choice::WebSearch, Choice::WebRetry, Choice::WebSwitch, Choice::Copy, Choice::Quote, Choice::Regenerate, Choice::Code]),
    ] {
        let at = row(&panel, words);
        assert!(panel.pick(at), "{words}");
        assert_eq!(panel.picked().expect("chosen").offers(), offers, "{words}");
        assert!(panel.picked_rows().unwrap().0.contains(&at), "{words}");
    }
    // The same click lets go of it, and one on no message too.
    let at = row(&panel, "fn f() {}");
    assert!(panel.pick(at) && panel.picked().is_none());
    assert!(panel.pick(at));
    let signature = row(&panel, "✦ Aether");
    assert!(panel.pick(signature) && panel.picked().is_none(), "the signature is of the turn, not of the message");
    assert!(!panel.pick(signature));
    // Its details are the line of its turn, kept where it was read.
    let at = row(&panel, "Va bien.");
    panel.pick(at);
    panel.toggle_picked();
    let sources = |panel: &Panel| panel.rendered_rows().iter().any(|l| l.to_string().trim_end().ends_with("Git   1   estado"));
    assert!(sources(&panel));
    panel.toggle_picked();
    assert!(!sources(&panel));
    // What is said next leaves it chosen; another conversation does not.
    panel.log.push(Entry::User("otra".into()));
    panel.rendered.take();
    assert_eq!(panel.picked().unwrap().text.split('\n').next(), Some("Va bien."));
    panel.log.clear();
    assert!(panel.picked().is_none());
}

#[test]
fn alt_m_walks_the_messages_from_the_newest_in_view_back_and_brings_each_into_view() {
    let mut panel = choosable();
    panel.set_view(80, 8);
    let mut said = Vec::new();
    for _ in 0..5 {
        assert!(panel.pick_previous());
        let rows = panel.picked_rows().unwrap().0;
        let top = panel.transcript_top();
        assert!((top..top + 8).contains(&rows.start), "its first row is in view: {rows:?} from {top}");
        said.push(panel.picked().unwrap().text.split('\n').next().unwrap().to_owned());
    }
    assert_eq!(said, ["Toma:", "dame la función", "Va bien.", "¿cómo va?", "¿cómo va?"], "at the oldest it stays");
    assert!(!fixture(vec![], false).2.pick_previous(), "nothing to choose");
}

#[test]
fn a_chosen_message_shows_its_rail_and_its_actions_in_the_loop_and_its_keys_act_on_it() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let click = |(column, row)| [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)].map(|kind| Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }));
    let alt = |c| Event::Key(KeyEvent::new_with_kind(KeyCode::Char(c), KeyModifiers::ALT, KeyEventKind::Press));
    let run = |script: &VecDeque<Event>| selection_script(script.clone(), choosable(), 120, 40);
    let shows = |terminal: &Terminal<TestBackend>, words: &str| terminal.backend().buffer().content().iter().map(|c| c.symbol()).collect::<String>().contains(words);
    let mut script = VecDeque::from([press(KeyCode::Char('i'))]);
    let plain = run(&script);
    assert!(!shows(&plain, "⧉ Copiar"));
    let (answer, _) = find(&plain, "Va bien.");
    script.extend(click(answer));
    let chosen = run(&script);
    let (search, _) = find(&chosen, "◎ Buscar en internet");
    let mut clicked_search = script.clone();
    clicked_search.extend(click(search));
    assert!(shows(&run(&clicked_search), "❯ Buscar en internet: ¿cómo va?"));
    let rail = chosen.backend().buffer().content().iter().filter(|c| c.symbol() == "▎" && c.fg == crate::tui::chat::ink(super::super::LAVENDER)).count();
    assert_eq!(rail, 1, "one row of answer, one cell of rail");
    assert_eq!(reversed(&chosen), 0, "nothing is selected");
    // Its keys act on the whole message.
    let mut quoted = script.clone();
    quoted.push_back(alt('c'));
    let quoted = run(&quoted);
    assert!(shows(&quoted, "«Va bien.") && !shows(&quoted, "⧉ Copiar"), "the composer takes over");
    let mut searched = script.clone();
    searched.push_back(Event::Key(KeyEvent::new_with_kind(KeyCode::Char('w'), KeyModifiers::ALT, KeyEventKind::Press)));
    let searched = run(&searched);
    assert!(shows(&searched, "❯ Buscar en internet: ¿cómo va?"), "an older answer prefills only its own plain question");
    crate::tui::clipboard::set("antes").unwrap();
    let mut copied = script.clone();
    copied.push_back(alt('y'));
    run(&copied);
    assert!(crate::tui::clipboard::get().unwrap().unwrap().starts_with("Va bien.\n"), "the message, not its rows");
    // So does a click on one of them.
    let mut clicked = script.clone();
    clicked.extend(click(find(&chosen, "▸ Fuentes y detalles").0));
    assert!(!shows(&chosen, "Git   1   estado") && shows(&run(&clicked), "Git   1   estado"));
    // Esc lets go of it and does nothing else; typing does too, and types.
    let mut left = script.clone();
    left.push_back(press(KeyCode::Esc));
    let left = run(&left);
    assert!(!shows(&left, "⧉ Copiar") && shows(&left, " INPUT "), "the input keeps the keys");
    let mut typing = script.clone();
    typing.extend(typed("hola"));
    let typing = run(&typing);
    assert!(!shows(&typing, "⧉ Copiar") && shows(&typing, "❯ hola"));
    // A message of the user's goes back to the input, and never over a draft.
    let mut edited = VecDeque::from([press(KeyCode::Char('i'))]);
    edited.extend(click(find(&plain, "dame la función").0));
    edited.push_back(alt('e'));
    assert!(shows(&run(&edited), "❯ dame la función"));
    let mut kept = VecDeque::from([press(KeyCode::Char('i'))]);
    kept.extend(typed("borrador"));
    kept.extend(click(find(&plain, "dame la función").0));
    kept.push_back(alt('e'));
    let kept = run(&kept);
    assert!(shows(&kept, "❯ borrador") && shows(&kept, "Vacía el borrador"));
}

#[test]
fn web_actions_use_the_question_before_the_selected_answer_not_the_newest_question() {
    let mut panel = choosable();
    panel.set_view(120, 40);
    let row = |panel: &Panel, text: &str| panel.rendered_rows().iter().position(|line| line.to_string().contains(text)).unwrap();

    assert!(panel.pick(row(&panel, "Va bien.")));
    assert_eq!(panel.picked_web_question(), Some(("¿cómo va?".to_owned(), false)));
    assert!(panel.picked().unwrap().offers().contains(&crate::tui::answer_actions::Choice::WebSearch));
    assert!(!panel.picked().unwrap().offers().contains(&crate::tui::answer_actions::Choice::WebRetry));

    panel.unpick();
    assert!(panel.pick(row(&panel, "Toma:")));
    assert_eq!(panel.picked_web_question(), Some(("dame la función".to_owned(), true)));
    let offers = panel.picked().unwrap().offers();
    assert!(offers.contains(&crate::tui::answer_actions::Choice::WebRetry));
    assert!(offers.contains(&crate::tui::answer_actions::Choice::WebSwitch));
}

#[test]
fn web_action_question_is_plain_text_without_voice_or_image_context() {
    let spoken = format!("{}¿qué se sabe?", super::VOICE_MARK);
    let mut panel = fixture(vec![turn("user", &spoken), turn("aether", "Respuesta")], false).2;
    panel.set_view(120, 40);
    let row = panel.rendered_rows().iter().position(|line| line.to_string().contains("Respuesta")).unwrap();
    assert!(panel.pick(row));
    assert_eq!(panel.picked_web_question(), Some(("¿qué se sabe?".to_owned(), true)));

    let mut panel = fixture(vec![turn("user", "¿qué es esto? [Imagen #1]"), turn("aether", "Respuesta")], false).2;
    panel.set_view(120, 40);
    let row = panel.rendered_rows().iter().position(|line| line.to_string().contains("Respuesta")).unwrap();
    assert!(panel.pick(row));
    assert_eq!(panel.picked_web_question(), None);
}

#[test]
fn engine_feedback_keeps_recent_outcomes_in_view_without_replaying_output_or_previous_turns() {
    use aether::{ConsoleMessage, EngineStep};
    let (fake, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    panel.submit("Revisa el proyecto");
    tx.send(ConsoleMessage::EngineStep(EngineStep::Model(2, 64))).unwrap();
    for (name, ok) in [("list_projects", true), ("read_file", true), ("read_file", true), ("search", false), ("git_status", true)] {
        tx.send(console_event(AetherEvent::Tool { tool: name.into(), ok, summary: "PRIVATE_RESULT".into() })).unwrap();
    }
    panel.poll();
    let text = all_text(120, 42, &panel);
    let outcomes = ["✓ Revisé tus proyectos", "✓ Leí 2 veces un archivo", "✕ No pude buscar en los archivos", "✓ Revisé el estado de git"];
    let at = text.lines().position(|row| row.contains(outcomes[0])).unwrap_or_else(|| panic!("{text}"));
    for (row, outcome) in text.lines().skip(at).zip(outcomes) { assert!(row.contains(outcome), "{outcome}: {text}"); }
    assert!(!text.contains("PRIVATE_RESULT") && text.contains("read_file") && text.contains("Paso 2/64"), "{text}");
    assert!(!text.contains("5 llamadas") && !text.contains("5 pasos"), "every call has its row: nothing to count: {text}");
    // Ctrl+O replaces the live rows with the full trail, not a second copy.
    panel.toggle_activity();
    let open = all_text(120, 42, &panel);
    assert!(open.contains("list_projects") && open.matches("git_status").count() == 1, "{open}");
    assert!(open.contains("5 llamadas") && open.contains("1 falló") && !open.contains("Revisé tus proyectos"), "{open}");
    panel.toggle_activity();
    tx.send(console_event(AetherEvent::ToolStart { tool: "list_dir".into(), summary: "src".into() })).unwrap();
    panel.poll();
    let active = all_text(120, 42, &panel);
    assert!(active.find("✓ Revisé el estado de git").unwrap() < active.find("Mirando la carpeta src").unwrap(), "{active}");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    panel.submit("Otro asunto");
    tx.send(ConsoleMessage::EngineStep(EngineStep::Model(1, 64))).unwrap();
    panel.poll();
    let next = all_text(120, 42, &panel);
    assert!(outcomes.iter().all(|outcome| !next.contains(outcome)) && !next.contains("carpeta src"), "{next}");
    assert!(next.contains("5 pasos") && !next.contains("5 llamadas"), "{next}");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
}

#[test]
fn a_job_is_pinned_over_the_composer_while_it_runs_and_leaves_a_card_in_its_own_chat() {
    use crate::tui::chat::receipts::tests::{over, runs};
    use aether::activity::{Facts, Outcome, Update};
    use aether::ConsoleMessage::{Activity, BackgroundSay, JobLines};
    let (_, _, mut panel) = fixture(vec![], true);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    let job = Update { since: Instant::now() - Duration::from_secs(7), ..runs(16, "project_process", "cargo test · aether", "p1") };
    tx.send(Activity { conversation: Some("other".into()), update: Update { id: 15, label: "de otro chat".into(), ..job.clone() } }).unwrap();
    panel.poll();
    assert!(!all_text(100, 30, &panel).contains("de otro chat"));
    tx.send(Activity { conversation: None, update: job.clone() }).unwrap();
    tx.send(JobLines { conversation: Some("other".into()), job: "p1".into(), lines: vec!["lo del otro".into()] }).unwrap();
    tx.send(JobLines { conversation: None, job: "p1".into(), lines: vec!["running 12 tests".into()] }).unwrap();
    panel.poll();
    let rows = |panel: &Panel| all_text(100, 30, panel).lines().map(str::trim_end).filter(|row| !row.trim().is_empty()).map(str::to_owned).collect::<Vec<_>>();
    let active = rows(&panel);
    let at = active.iter().position(|row| row.contains("En marcha  1")).unwrap_or_else(|| panic!("{active:#?}"));
    assert!(active[at + 1].contains("cargo test · aether") && active[at + 1].contains("PC · p1") && active[at + 1].contains("00:07") && active[at + 1].contains("▸") && active[at + 2].contains("running 12 tests"), "{active:#?}");
    assert!(!active.join("\n").contains("lo del otro"));

    // It opens where the frame drew it, and nowhere else.
    let on = |panel: &Panel| (0..30).flat_map(|y| [(2, y), (60, y)]).map(ratatui::layout::Position::from).filter(|at| panel.dock_takes(*at)).collect::<Vec<_>>();
    let spots = on(&panel);
    assert_eq!(spots.len(), 4, "two cells of each of its two rows: {spots:?}");
    assert!(panel.dock_click(spots[0]) && rows(&panel).iter().any(|row| row.contains("Detener: /kill p1")));
    assert!(!panel.dock_click((2, 0).into()));

    let facts = Facts { code: Some(101), reason: "error: un test falló".into(), output: vec!["test uno ... FAILED".into(), "error: un test falló".into()], ..job.facts.clone() };
    tx.send(Activity { conversation: None, update: over(Update { facts, ..job }, Outcome::Failed, 7800) }).unwrap();
    // The card says it: its line is not repeated. What is not the end of a job of this chat is told as always.
    tx.send(BackgroundSay("p1 · cargo test: terminó con código 101.".into())).unwrap();
    tx.send(BackgroundSay("p7 · Claude: cerró su turno.".into())).unwrap();
    panel.poll();
    let ended = rows(&panel).join("\n");
    for part in ["Falló · 7,8 s", "código 101", "test uno ... FAILED", "PC · p1", "p7 · Claude: cerró su turno."] { assert!(ended.contains(part), "{part}: {ended}"); }
    assert!(!ended.contains("En marcha") && !ended.contains("terminó con código 101") && on(&panel).is_empty(), "{ended}");
}

#[test]
fn ctrl_p_toggles_pinned_process_details_without_disturbing_input_or_focus() {
    use crate::tui::chat::receipts::tests::runs;
    use crate::tui::keys::{Action, Focus, Modal};
    use aether::ConsoleMessage::{Activity, JobLines};

    let ctrl_p = KeyEvent::new_with_kind(KeyCode::Char('p'), KeyModifiers::CONTROL, KeyEventKind::Press);
    let ctrl_p_repeat = KeyEvent::new_with_kind(KeyCode::Char('p'), KeyModifiers::CONTROL, KeyEventKind::Repeat);
    let mut keys = State::default();
    assert_eq!((keys.handle(ctrl_p), keys.focus), (Action::ToggleDock, Focus::Navigation));
    keys.focus = Focus::Input;
    keys.input = "borrador".into();
    keys.cursor = keys.input.len();
    assert_eq!(keys.handle(ctrl_p), Action::ToggleDock);
    assert_eq!((keys.focus, keys.input.as_str(), keys.cursor), (Focus::Input, "borrador", 8));
    assert_eq!(keys.handle(ctrl_p_repeat), Action::None);
    keys.modal = Some(Modal::Legend);
    assert_eq!(keys.handle(ctrl_p), Action::None);

    let (_, _, mut panel) = fixture(vec![], true);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    // Tracked local builds (`p36`) pin immediately without waiting 3s, and stay inspectable on a 24-row terminal.
    tx.send(Activity { conversation: None, update: runs(21, "run_operation", "cargo build --release · Aether", "p36") }).unwrap();
    let tail: Vec<String> = (1..=8).map(|n| format!("Compiling crate-{n} v0.1.0")).collect();
    tx.send(JobLines { conversation: None, job: "p36".into(), lines: tail }).unwrap();
    panel.poll();
    let collapsed = all_text(100, 24, &panel);
    for part in ["En marcha  1", "PC · p36", "▸", "Compiling crate-8"] {
        assert!(collapsed.contains(part), "{part}: {collapsed}");
    }
    assert!(!collapsed.contains("Detener: /kill p36"), "{collapsed}");

    assert!(panel.dock_toggle());
    let opened = all_text(100, 24, &panel);
    for part in ["PC · p36", "▾", "Compiling crate-8", "Detener: /kill p36"] {
        assert!(opened.contains(part), "{part}: {opened}");
    }

    assert!(panel.dock_toggle());
    let closed = all_text(100, 24, &panel);
    assert!(closed.contains("▸") && !closed.contains("Detener: /kill p36"), "{closed}");
}

#[test]
fn watch_orders_keeps_polling_job_lines_when_live_memory_is_unavailable() {
    struct JobLinesEngine { ticks: AtomicUsize }
    impl Engine for JobLinesEngine {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { Ok(()) }
        fn cancel(&self) {}
        fn tell_job_lines(&self) { self.ticks.fetch_add(1, Ordering::SeqCst); }
    }

    let engine = Arc::new(JobLinesEngine { ticks: AtomicUsize::new(0) });
    assert!(engine.live_memory().is_none());
    let (_tx, rx) = channel();
    let mut panel = Panel::new(engine.clone(), rx);
    panel.watch_orders();

    let started = Instant::now();
    while engine.ticks.load(Ordering::SeqCst) < 2 {
        assert!(started.elapsed() < Duration::from_secs(1), "fallback watcher never polled tell_job_lines");
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(panel);
    let dropped = Instant::now();
    while Arc::strong_count(&engine) > 1 {
        assert!(dropped.elapsed() < Duration::from_millis(500), "fallback watcher kept a strong Engine ref");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn engine_feedback_distinguishes_tool_time_waiting_for_results_and_writing() {
    use aether::{ConsoleMessage, EngineStep};
    let (fake, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    panel.submit("Revisa el estado");
    tx.send(ConsoleMessage::EngineStep(EngineStep::Model(3, 64))).unwrap();
    tx.send(console_event(AetherEvent::ToolStart { tool: "git_status".into(), summary: "C:/demo".into() })).unwrap();
    tx.send(console_event(AetherEvent::State { state: "investigando" })).unwrap();
    panel.poll();
    let shown = all_text(96, 24, &panel);
    assert!(shown.contains("Ejecutando herramienta…") && shown.contains("◓ Revisando el estado de git en demo") && shown.contains("git_status") && !shown.contains("C:/demo"), "{shown}");
    panel.turn.as_mut().unwrap().started = Instant::now() - Duration::from_secs(22);
    panel.running.calls[0].at = Some(Instant::now() - Duration::from_secs(4));
    assert_eq!(panel.activity().unwrap().progress, None, "its own row says what goes on");
    panel.animate();
    for width in [64, 110] {
        let shown = all_text(width, 22, &panel);
        for label in ["Esperando resultado…", "Revisando el estado de git en demo  4 s", "3/64", "00:22", "Ctrl+X"] {
            assert!(shown.contains(label), "{label}: {shown}");
        }
    }
    tx.send(console_event(AetherEvent::Tool { tool: "git_status".into(), ok: true, summary: "PRIVATE_OUTPUT".into() })).unwrap();
    tx.send(ConsoleMessage::ToolReturned { tool: "git_status".into(), hint: "C:/demo".into(), ok: true, at: Instant::now() }).unwrap();
    panel.poll();
    let shown = all_text(120, 22, &panel);
    assert!(shown.contains("✓ Revisé el estado de git") && shown.contains("Pensando…") && shown.contains(" Esperando al modelo") && !shown.contains("PRIVATE_OUTPUT"), "{shown}");
    tx.send(ConsoleMessage::Writing).unwrap();
    panel.poll();
    let shown = all_text(96, 22, &panel);
    assert!(shown.contains("Escribiendo la respuesta…") && !shown.contains("Esperando al modelo"), "{shown}");
    assert!(panel.log().entries().any(|e| matches!(e, Entry::Tool { times: 1, .. })));
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
}

#[test]
fn engine_feedback_puts_a_real_stop_reason_after_partial_answer_on_short_viewport() {
    use aether::{ConsoleMessage, EngineStep};
    let (fake, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    panel.submit("Continúa");
    tx.send(console_event(AetherEvent::SayDelta { text: "Avance parcial".into() })).unwrap();
    tx.send(ConsoleMessage::EngineStep(EngineStep::Model(3, 64))).unwrap();
    panel.poll();
    assert!(all_text(64, 18, &panel).contains("Avance parcial"));
    tx.send(ConsoleMessage::TurnStopped(aether::TurnStopReason::Disconnected)).unwrap();
    tx.send(console_event(AetherEvent::Say { text: format!("Avance parcial\n{}", "Resultado de la consulta.\n".repeat(25)), is_final: true })).unwrap();
    panel.poll();
    assert!(panel.log().entries().any(|e| matches!(e, Entry::Aether { text, is_final: true } if text.contains("Avance parcial"))));
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    let shown = all_text(64, 18, &panel);
    assert_eq!(shown.matches("Se detuvo: conexión interrumpida").count(), 1, "{shown}");
    assert!(shown.contains("Paso 3/64"), "{shown}");
    let rows: Vec<_> = panel.log().entries().collect();
    let answer = rows.iter().position(|e| matches!(e, Entry::Aether { text, is_final: true } if text.contains("Avance parcial"))).unwrap();
    let stop = rows.iter().position(|e| matches!(e, Entry::Notice(text) if text.contains("Se detuvo"))).unwrap();
    assert!(stop > answer, "{rows:?}");
}

#[test]
fn engine_feedback_does_not_leave_a_stop_reason_after_success() {
    let (fake, tx, mut panel) = fixture(vec![], false);
    panel.submit("Responde");
    tx.send(AetherEvent::Say { text: "Respuesta correcta".into(), is_final: true }).unwrap();
    panel.poll();
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    assert!(!all_text(64, 14, &panel).contains("Se detuvo"));
}

#[test]
fn engine_feedback_closes_silent_tools_once_and_keeps_the_visible_draft() {
    use aether::{ConsoleMessage, EngineStep};
    let (fake, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    panel.submit("Lista los proyectos");
    tx.send(ConsoleMessage::EngineStep(EngineStep::Calls(1, 63))).unwrap();
    tx.send(console_event(AetherEvent::SayDelta { text: "Avance".into() })).unwrap();
    tx.send(console_event(AetherEvent::ToolStart { tool: "list_projects".into(), summary: String::new() })).unwrap();
    tx.send(ConsoleMessage::ToolReturned { tool: "list_projects".into(), hint: String::new(), ok: true, at: Instant::now() }).unwrap();
    tx.send(console_event(AetherEvent::SayDelta { text: " visible".into() })).unwrap();
    panel.poll();
    let shown = all_text(120, 40, &panel);
    assert!(panel.using().is_none() && shown.contains("Avance visible") && shown.contains("✓ Revisé tus proyectos") && shown.contains("Escribiendo la respuesta…"), "{shown}");
    assert!(panel.log().entries().any(|e| matches!(e, Entry::Tool { tool, ok: true, times: 1, .. } if tool == "list_projects")));
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
}

#[test]
fn engine_feedback_a_question_retains_its_step_and_never_claims_success() {
    use aether::{ConsoleMessage, EngineStep};
    let (fake, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    panel.submit("Revisa el cambio");
    tx.send(ConsoleMessage::EngineStep(EngineStep::Model(4, 8))).unwrap();
    tx.send(console_event(AetherEvent::ToolStart { tool: "edit_file".into(), summary: "notes.md".into() })).unwrap();
    tx.send(console_event(AetherEvent::ToolWaiting { tool: "edit_file".into(), summary: "esperando confirmación".into() })).unwrap();
    tx.send(console_event(AetherEvent::Confirm { title: "Editar".into(), what: "notes.md".into(), danger: vec![], parts: vec![], question: "¿Continuar?".into(), expires_at: crate::collector::now_ms() + 60_000 })).unwrap();
    panel.poll();
    assert!(all_text(96, 24, &panel).contains("Esperando tu respuesta"));
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    let shown = all_text(96, 24, &panel);
    for label in ["Esperando confirmación · cambio", "Paso 4/8", "caduca en"] {
        assert!(shown.contains(label), "{label}: {shown}");
    }
    assert!(!shown.contains("✓ edit_file") && !shown.contains("falló") && !shown.contains("Ejecutando"));
}

#[test]
fn engine_feedback_step_is_live_resizes_and_does_not_leak_to_the_next_turn() {
    use aether::{ConsoleMessage::EngineStep as Step, EngineStep::*};
    let (fake, _, mut panel) = fixture(vec![], false);
    let (tx, rx) = aether::console_queue::channel();
    panel.set_console_events(rx);
    panel.submit("Revisa mis proyectos");
    tx.send(console_event(AetherEvent::State { state: "pensando" })).unwrap();
    tx.send(Step(Model(1, 64))).unwrap();
    panel.poll();
    let screen = all_text(85, 19, &panel);
    assert!(screen.contains("Paso 1/64") && screen.contains("Pensando…"), "{screen}");
    tx.send(Step(Model(2, 64))).unwrap();
    assert!(panel.poll());
    for width in [42, 68, 120] {
        let screen = all_text(width, 18, &panel);
        assert!(screen.contains("2/64") && screen.contains("Ctrl+X") && !screen.contains("1/64"), "{screen}");
    }
    tx.send(Step(Calls(1, 6))).unwrap();
    panel.poll();
    let screen = all_text(85, 19, &panel);
    assert!(screen.contains("Llamadas 1/6") && !screen.contains("2/64"), "{screen}");
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
    panel.submit("Otro turno");
    assert!(!all_text(85, 19, &panel).contains("1/6"));
    assert!(!texts(&panel).iter().any(|s| s.contains("2/64") || s.contains("1/6")));
    fake.release.send(Ok(())).unwrap();
    wait_idle(&mut panel);
}

#[test]
fn live_dispatch_long_wait_progress_starts_at_fifteen_seconds_and_names_the_engine() {
    assert_eq!(super::long_wait_progress(Duration::from_secs(14), Some("OpenCode · DeepSeek")), None);
    assert_eq!(super::long_wait_progress(Duration::from_secs(15), Some("OpenCode · DeepSeek")), Some("OpenCode · DeepSeek · esperando respuesta".into()));
    assert_eq!(super::long_wait_progress(Duration::from_secs(16), None), Some("Aether · esperando respuesta".into()));
}

/// Another design lays the same conversation out again: the kept rows are for the one they were laid out for.
#[test]
fn the_kept_rows_of_the_conversation_follow_the_design() {
    use crate::tui::interface::{self, Interface};
    let mut panel = Panel::no_session();
    panel.log.push(Entry::User("hola".into()));
    let rows = |design: Interface| {
        interface::set(design);
        let rows: Vec<String> = panel.rendered_rows().iter().map(|line| line.to_string()).collect();
        interface::set(Interface::Classic);
        rows
    };
    let orbit = rows(Interface::Orbit);
    let horizon = rows(Interface::Horizon);
    assert_ne!(orbit, horizon);
    assert!(horizon.iter().any(|row| row.starts_with(" ❯ hola")), "{horizon:#?}");
    assert_eq!(rows(Interface::Orbit), orbit);
}

/// What the light of Horizonte follows: nothing at rest, and the steps behind of the plan in course.
#[test]
fn the_steps_of_the_plan_are_told_only_while_it_runs() {
    let mut panel = Panel::no_session();
    assert_eq!(panel.plan_steps(), None);
    panel.integration_progress = Some(Vec::new());
    assert_eq!(panel.plan_steps(), None, "no steps, no plan");
    assert!(panel.mission_stages().is_empty());
}
