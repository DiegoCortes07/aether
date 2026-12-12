//! The voice in the chat (voz-windows T4, D4): F2, Esc, the spoken message as a voice turn, the reply read aloud and `/voz`.
//! The voice itself is a detached handle: the test sends the updates the voice would send and reads what the chat told it.
use super::*;
use crate::voice::machine::Input;
use crate::voice::runtime::VoiceHandle;
use crate::voice::{Indicator, Mode, Settings, Status, Update};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A chat with a detached voice, its settings folder of its own (removed when the test ends) and the channels of the voice.
struct Rig {
    fake: Arc<Fake>,
    events: Sender<AetherEvent>,
    panel: Panel,
    updates: Sender<Update>,
    inputs: Receiver<Input>,
    dir: PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn folder() -> PathBuf {
    std::env::temp_dir().join(format!("aether-voz-panel-{}-{}", std::process::id(), FOLDERS.fetch_add(1, Ordering::SeqCst)))
}

fn rig(mode: Mode) -> Rig {
    let (fake, events, panel) = fixture(vec![], false);
    let (handle, updates, inputs) = VoiceHandle::detached(mode);
    let dir = folder();
    Rig { fake, events, panel: panel.with_voice(handle).with_voice_dir(dir.clone()), updates, inputs, dir }
}

/// A chat whose voice is off, its settings folder of its own.
fn silent() -> Rig {
    let (fake, events, panel) = fixture(vec![], false);
    let (updates, _) = channel::<Update>();
    let (_, inputs) = channel::<Input>();
    let dir = folder();
    Rig { fake, events, panel: panel.with_voice_dir(dir.clone()), updates, inputs, dir }
}

fn sent(rig: &Rig) -> Vec<Input> {
    rig.inputs.try_iter().collect()
}

fn indicator(mode: Mode, status: Status) -> Update {
    Update::Indicator(Indicator { mode, status, ..Indicator::default() })
}

fn said_voice(fake: &Fake) -> Vec<String> {
    fake.voiced.lock().unwrap().clone()
}

/// Hears `text` and waits until the engine has it.
fn hear(rig: &mut Rig, text: &str) {
    let before = said(&rig.fake).len();
    rig.updates.send(Update::Heard(text.into())).unwrap();
    wait_until(&mut rig.panel, || said(&rig.fake).len() > before);
}

#[test]
fn f2_without_the_voice_says_how_to_turn_it_on_and_sends_nothing() {
    let mut rig = silent();
    rig.panel.voice_talk(None);
    assert!(texts(&rig.panel).iter().any(|t| t.contains("La voz está apagada. Actívala con /voz avanzado o /voz economico.")), "{:?}", texts(&rig.panel));
    assert!(!rig.panel.voice_escape(), "no voice: Esc keeps its other meanings");
}

#[test]
fn f2_with_the_voice_tells_it_to_talk() {
    let mut rig = rig(Mode::Economico);
    rig.panel.voice_talk(None);
    assert_eq!(sent(&rig), [Input::Talk]);
    assert_eq!(texts(&rig.panel).len(), 0, "no notice: the voice speaks for itself");
}

#[test]
fn esc_while_the_voice_is_busy_stops_the_voice_and_does_not_cancel_the_turn() {
    let mut rig = rig(Mode::Economico);
    rig.panel.submit("uno");
    rig.updates.send(indicator(Mode::Economico, Status::Speaking)).unwrap();
    assert!(rig.panel.poll(), "the indicator redraws the header");
    assert!(rig.panel.voice_escape(), "Esc is consumed by the voice");
    assert_eq!(sent(&rig), [Input::Stop]);
    assert_eq!(rig.fake.cancels.load(Ordering::SeqCst), 0, "the turn goes on");
    assert!(rig.panel.uncancelled());
    rig.fake.release.send(Ok(())).unwrap();
    wait_idle(&mut rig.panel);
}

#[test]
fn esc_with_a_quiet_voice_is_left_to_its_other_meanings() {
    let mut rig = rig(Mode::Economico);
    rig.updates.send(indicator(Mode::Economico, Status::Ready)).unwrap();
    rig.panel.poll();
    assert!(!rig.panel.voice_escape());
    assert!(sent(&rig).is_empty());
}

#[test]
fn what_is_heard_reaches_the_engine_as_a_voice_turn_and_the_log_shows_the_transcription() {
    let mut rig = rig(Mode::Economico);
    hear(&mut rig, "  ¿cómo van mis agentes?  ");
    assert_eq!(said_voice(&rig.fake), ["¿cómo van mis agentes?"], "voice=true reached the engine");
    assert!(texts(&rig.panel).iter().any(|t| t.contains("🎙 ¿cómo van mis agentes?")), "{:?}", texts(&rig.panel));
    rig.fake.release.send(Ok(())).unwrap();
    wait_idle(&mut rig.panel);
}

#[test]
fn a_voice_message_waits_in_the_queue_behind_a_running_turn_and_then_goes_as_voice() {
    let mut rig = rig(Mode::Economico);
    rig.panel.submit("escrito");
    rig.updates.send(Update::Heard("hablado".into())).unwrap();
    rig.panel.poll();
    assert_eq!(rig.panel.queued(), ["hablado"]);
    assert!(said_voice(&rig.fake).is_empty());
    rig.fake.release.send(Ok(())).unwrap();
    wait_until(&mut rig.panel, || said(&rig.fake).len() == 2);
    assert_eq!(said_voice(&rig.fake), ["hablado"], "only the spoken one is a voice turn");
    assert!(texts(&rig.panel).iter().any(|t| t.contains("🎙 hablado")));
    rig.fake.release.send(Ok(())).unwrap();
    wait_idle(&mut rig.panel);
}

#[test]
fn a_typed_message_never_speaks_nor_tells_the_voice_the_turn_ended() {
    let mut rig = rig(Mode::Economico);
    rig.panel.submit("hola");
    rig.events.send(AetherEvent::Say { text: "Hola, Diego.".into(), is_final: true }).unwrap();
    rig.fake.release.send(Ok(())).unwrap();
    wait_idle(&mut rig.panel);
    assert_eq!(said(&rig.fake), ["hola"]);
    assert!(said_voice(&rig.fake).is_empty(), "a typed turn is not a voice turn");
    assert!(sent(&rig).is_empty(), "nothing is spoken and no turn end is told");
    assert!(texts(&rig.panel).iter().any(|t| t.contains("Hola, Diego.")), "the written answer is unchanged");
}

#[test]
fn the_final_answer_of_a_voice_turn_is_spoken_and_then_the_turn_end_is_told() {
    let mut rig = rig(Mode::Economico);
    hear(&mut rig, "hola");
    rig.events.send(AetherEvent::Say { text: "Parcial.".into(), is_final: false }).unwrap();
    rig.events.send(AetherEvent::Say { text: "Todo va bien.".into(), is_final: true }).unwrap();
    rig.fake.release.send(Ok(())).unwrap();
    wait_idle(&mut rig.panel);
    assert_eq!(sent(&rig), [Input::Speak("Todo va bien.".into()), Input::TurnEnded], "only the final answer, then the end");
}

#[test]
fn a_voice_turn_that_fails_still_tells_the_voice_it_ended() {
    let mut rig = rig(Mode::Economico);
    hear(&mut rig, "hola");
    rig.fake.release.send(Err("sin red".into())).unwrap();
    wait_idle(&mut rig.panel);
    assert_eq!(sent(&rig), [Input::TurnEnded]);
    assert!(texts(&rig.panel).iter().any(|t| t.contains("sin red")));
}

#[test]
fn a_notice_of_the_voice_lands_in_the_log() {
    let mut rig = rig(Mode::Economico);
    rig.updates.send(Update::Notice("No oí nada. Pulsa F2 e inténtalo otra vez, o escribe tu mensaje.".into())).unwrap();
    assert!(rig.panel.poll());
    assert!(matches!(rig.panel.log().entries().last(), Some(Entry::Notice(text)) if text.starts_with("No oí nada")), "{:?}", texts(&rig.panel));
}

#[test]
fn cancel_from_the_voice_cancels_the_running_turn_like_esc_does() {
    let mut rig = rig(Mode::Economico);
    rig.panel.submit("largo");
    rig.updates.send(Update::Cancel).unwrap();
    rig.panel.poll();
    assert_eq!(rig.fake.cancels.load(Ordering::SeqCst), 1);
    assert!(!rig.panel.uncancelled(), "the turn is cancelling");
    rig.fake.release.send(Ok(())).unwrap();
    wait_idle(&mut rig.panel);
}

#[test]
fn the_indicator_is_drawn_in_the_chat_and_redraws_when_it_changes() {
    let mut rig = rig(Mode::Economico);
    assert_eq!(rig.panel.voice_label(), Some("🎙 preparando la voz…".to_owned()));
    rig.updates.send(indicator(Mode::Economico, Status::Listening)).unwrap();
    assert!(rig.panel.poll(), "a new indicator is a change");
    assert!(all_text(120, 40, &rig.panel).contains("ESCUCHANDO"), "{}", all_text(120, 40, &rig.panel));
    assert!(!rig.panel.poll(), "nothing new: nothing to redraw");
    assert_eq!(silent().panel.voice_label(), None, "off: no line");
}

#[test]
fn a_spoken_line_never_answers_an_autonomy_confirmation() {
    let mut rig = rig(Mode::Economico);
    rig.panel.autonomy_pending = Some(autonomy::Pending::for_test());
    rig.updates.send(Update::Heard("sí".into())).unwrap();
    rig.panel.poll();
    assert!(rig.panel.autonomy_pending.is_some(), "still waiting for the keyboard");
    assert!(said(&rig.fake).is_empty());
    assert!(rig.panel.note().is_some_and(|n| n.contains("teclado")), "{:?}", rig.panel.note());
}

#[test]
fn voz_nube_without_consent_is_refused_and_changes_nothing() {
    let mut rig = rig(Mode::Economico);
    rig.panel.run_command("voz nube");
    let note = rig.panel.note().unwrap().to_owned();
    assert!(note.contains("/voz nube acepto") && note.contains("GEMINI_API_KEY") && note.contains("Google"), "{note}");
    assert_eq!(Settings::load(&rig.dir), Settings::default(), "nothing was saved");
    assert_eq!(rig.panel.voice_label(), Some("🎙 preparando la voz…".to_owned()), "the voice in use stays");
}

#[test]
fn the_cloud_consent_is_typed_saved_and_withdrawn() {
    let mut rig = rig(Mode::Economico);
    rig.panel.run_command("voz nube acepto");
    assert!(Settings::load(&rig.dir).cloud_consent);
    rig.panel.run_command("voz nube");
    assert_eq!(Settings::load(&rig.dir).mode, Mode::Nube);
    assert!(rig.panel.voice_label().is_some());
    rig.panel.run_command("voz nube retirar");
    let saved = Settings::load(&rig.dir);
    assert!(!saved.cloud_consent && saved.mode == Mode::Off, "withdrawing also ends the cloud voice: {saved:?}");
    assert_eq!(rig.panel.voice_label(), None);
}

#[test]
fn voz_silencio_toggles_tells_the_voice_and_persists() {
    let mut rig = rig(Mode::Economico);
    rig.panel.run_command("voz silencio");
    assert_eq!(sent(&rig), [Input::Mute(true)]);
    assert!(Settings::load(&rig.dir).muted);
    rig.panel.run_command("voz silencio");
    assert_eq!(sent(&rig), [Input::Mute(false)]);
    assert!(!Settings::load(&rig.dir).muted);
}

#[test]
fn voz_mode_words_save_the_mode_and_swap_the_voice() {
    let mut rig = silent();
    rig.panel.run_command("voz económico");
    assert_eq!(Settings::load(&rig.dir).mode, Mode::Economico);
    assert!(rig.panel.voice_label().unwrap().contains("preparando"), "started");
    rig.panel.run_command("voz avanzado");
    assert_eq!(Settings::load(&rig.dir).mode, Mode::Avanzado);
    assert!(rig.panel.voice_label().is_some());
    rig.panel.run_command("voz off");
    assert_eq!(Settings::load(&rig.dir).mode, Mode::Off);
    assert_eq!(rig.panel.voice_label(), None, "off drops the voice");
    let _ = &rig.inputs;
}

#[test]
fn voz_detener_probar_conversar_and_activacion_reach_the_voice() {
    let mut rig = rig(Mode::Avanzado);
    rig.panel.run_command("voz detener");
    rig.panel.run_command("voz probar");
    rig.panel.run_command("voz conversar si");
    rig.panel.run_command("voz activacion sí");
    rig.panel.run_command("voz conversar no");
    let heard = sent(&rig);
    assert_eq!(heard.len(), 5, "{heard:?}");
    assert_eq!(heard[0], Input::Stop);
    assert!(matches!(&heard[1], Input::Speak(text) if !text.is_empty()), "{heard:?}");
    assert_eq!(heard[2..], [Input::Conversation(true), Input::Wake(true), Input::Conversation(false)]);
    assert!(!Settings::load(&rig.dir).conversation, "the choice persists");
}

#[test]
fn voz_commands_with_the_voice_off_say_it_is_off() {
    let mut rig = silent();
    rig.panel.run_command("voz probar");
    assert_eq!(rig.panel.note(), Some("La voz está apagada. Actívala con /voz avanzado o /voz economico."));
    rig.panel.run_command("voz detener");
    assert!(rig.panel.note().unwrap().contains("apagada"));
}

#[test]
fn voz_alone_reports_the_state_the_privacy_and_the_folder_and_an_unknown_word_gives_the_usage() {
    let mut rig = rig(Mode::Economico);
    rig.panel.run_command("voz");
    let Some(Entry::Output { title, body }) = rig.panel.log().entries().last() else { panic!("{:?}", texts(&rig.panel)) };
    assert_eq!(title, "Voz");
    assert!(body.contains("Modo: apagada"), "the saved settings say so: {body}");
    assert!(body.contains("El audio no se guarda; por voz puedes preguntar y responder «no» a una confirmación, pero aprobar cualquiera exige el teclado."), "{body}");
    assert!(body.contains(&rig.dir.display().to_string()), "{body}");
    rig.panel.run_command("voz bailar");
    assert!(rig.panel.note().unwrap().starts_with("Uso: /voz"), "{:?}", rig.panel.note());
    assert!(sent(&rig).is_empty());
}

#[test]
fn voz_is_a_command_of_the_table() {
    let command = crate::tui::commands::find("voz").expect("the table has /voz");
    assert!(command.takes_args && command.usage.starts_with("/voz"));
}
/// Asks the question and waits until the panel shows it.
fn ask_and_wait(rig: &mut Rig) {
    ask(&rig.fake, &rig.events, &[], crate::collector::now_ms() + 60_000);
    let start = Instant::now();
    while !texts(&rig.panel).iter().any(|t| t.contains("Crear repo")) {
        rig.panel.poll();
        assert!(start.elapsed() < Duration::from_secs(5), "the question never arrived");
        std::thread::sleep(Duration::from_millis(5));
    }
}

const CALL: &str = "Necesito tu confirmación con el teclado: Crear repo.";

#[test]
fn a_question_in_a_voice_turn_is_spoken_as_a_call_to_the_keyboard_when_the_turn_ends() {
    let mut rig = rig(Mode::Economico);
    hear(&mut rig, "crea el repo");
    ask_and_wait(&mut rig);
    assert!(sent(&rig).is_empty(), "nothing is spoken yet: a final answer may follow and would cut it");
    rig.fake.release.send(Ok(())).unwrap();
    wait_idle(&mut rig.panel);
    assert_eq!(sent(&rig), [Input::Speak(CALL.into()), Input::TurnEnded], "alone, when no answer came");
}

#[test]
fn the_keyboard_call_opens_the_final_answer_of_its_turn_in_one_speech() {
    let mut rig = rig(Mode::Economico);
    hear(&mut rig, "crea el repo");
    ask_and_wait(&mut rig);
    rig.events.send(AetherEvent::Say { text: "Cuando confirmes lo creo.".into(), is_final: true }).unwrap();
    rig.fake.release.send(Ok(())).unwrap();
    wait_idle(&mut rig.panel);
    let heard = sent(&rig);
    assert_eq!(heard.len(), 2, "one speech and the end: {heard:?}");
    assert!(matches!(&heard[0], Input::Speak(text) if text.starts_with(CALL) && text.contains("Cuando confirmes lo creo.")), "{heard:?}");
    assert_eq!(heard[1], Input::TurnEnded);
}

const NOTE: &str = "Las confirmaciones se aprueban con el teclado: escribe «sí». Por voz solo puedes decir «no».";

/// A question waits for its answer and no turn runs.
fn waiting_question(rig: &Rig) {
    *rig.fake.question.lock().unwrap() = Some(crate::collector::now_ms() + 60_000);
}

#[test]
fn a_spoken_yes_never_reaches_the_engine_while_a_question_waits() {
    let mut rig = rig(Mode::Economico);
    waiting_question(&rig);
    rig.updates.send(Update::Heard("sí".into())).unwrap();
    rig.panel.poll();
    assert!(said(&rig.fake).is_empty() && said_voice(&rig.fake).is_empty(), "the engine heard nothing");
    assert!(matches!(rig.panel.log().entries().last(), Some(Entry::Notice(text)) if text == NOTE), "{:?}", texts(&rig.panel));
    assert_eq!(sent(&rig), [Input::Speak(NOTE.into()), Input::TurnEnded]);
    assert!(!rig.panel.busy(), "no turn started");
}

/// Every way the engine's own `parse_answer` reads as a yes is refused by voice, not only a plain «sí».
#[test]
fn no_spoken_form_of_yes_reaches_the_engine_while_a_question_waits() {
    for word in ["vale", "ok", "hazlo", "adelante", "claro", "confirmo", "Sí, hazlo."] {
        let mut rig = rig(Mode::Economico);
        waiting_question(&rig);
        rig.updates.send(Update::Heard(word.into())).unwrap();
        rig.panel.poll();
        assert!(said(&rig.fake).is_empty() && said_voice(&rig.fake).is_empty(), "{word}");
        assert_eq!(sent(&rig), [Input::Speak(NOTE.into()), Input::TurnEnded], "{word}");
    }
}

#[test]
fn a_spoken_dangerous_phrase_never_reaches_the_engine_while_a_question_waits() {
    let mut rig = rig(Mode::Economico);
    waiting_question(&rig);
    rig.updates.send(Update::Heard(crate::assistant::policy::MAX_PHRASE.into())).unwrap();
    rig.panel.poll();
    assert!(said(&rig.fake).is_empty());
    assert_eq!(sent(&rig), [Input::Speak(NOTE.into()), Input::TurnEnded]);
}

#[test]
fn a_spoken_no_still_reaches_the_engine_as_voice_while_a_question_waits() {
    let mut rig = rig(Mode::Economico);
    waiting_question(&rig);
    hear(&mut rig, "no");
    assert_eq!(said_voice(&rig.fake), ["no"]);
    assert!(!texts(&rig.panel).iter().any(|t| t.contains("teclado")), "no note for a «no»");
    rig.fake.release.send(Ok(())).unwrap();
    wait_idle(&mut rig.panel);
}

#[test]
fn a_spoken_yes_without_a_question_is_a_plain_voice_message() {
    let mut rig = rig(Mode::Economico);
    hear(&mut rig, "sí");
    assert_eq!(said_voice(&rig.fake), ["sí"]);
    rig.fake.release.send(Ok(())).unwrap();
    wait_idle(&mut rig.panel);
}

#[test]
fn a_typed_yes_still_answers_the_question() {
    let mut rig = rig(Mode::Economico);
    waiting_question(&rig);
    rig.panel.submit("sí");
    wait_until(&mut rig.panel, || said(&rig.fake).len() == 1);
    assert_eq!(said(&rig.fake), ["sí"]);
    assert!(said_voice(&rig.fake).is_empty());
    rig.fake.release.send(Ok(())).unwrap();
    wait_idle(&mut rig.panel);
}

#[test]
fn a_heard_line_the_chat_cannot_send_tells_the_voice_the_turn_ended_and_says_what_to_do() {
    let mut rig = rig(Mode::Economico);
    rig.panel.engine = None;
    rig.updates.send(Update::Heard("abre el proyecto".into())).unwrap();
    rig.panel.poll();
    assert_eq!(sent(&rig), [Input::TurnEnded]);
    assert!(matches!(rig.panel.log().entries().last(), Some(Entry::Notice(text)) if text == "No pude enviar lo que dijiste: «abre el proyecto». Escríbelo, por favor."), "{:?}", texts(&rig.panel));
}

#[test]
fn an_empty_heard_line_tells_the_voice_the_turn_ended_without_a_notice() {
    let mut rig = rig(Mode::Economico);
    rig.updates.send(Update::Heard("   ".into())).unwrap();
    rig.panel.poll();
    assert_eq!(sent(&rig), [Input::TurnEnded]);
    assert!(texts(&rig.panel).is_empty(), "{:?}", texts(&rig.panel));
}
