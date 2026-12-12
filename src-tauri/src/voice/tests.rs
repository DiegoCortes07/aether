use super::machine::{Effect, HostCmd, HostError, HostEvent, Input, Machine, Phase, Probe, Purpose, Stt, Tts};
use super::*;
use std::path::PathBuf;

// ---- fixtures ----

/// A folder under the temp directory, removed when it goes out of scope.
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("aether-voice-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn touch(&self, rel: &str) {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"x").unwrap();
    }
}

impl Drop for Tmp {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn exe(name: &str) -> String { if cfg!(windows) { format!("{name}.exe") } else { name.to_owned() } }

fn probe(consent: &str, microphones: u32, recognizers: &[&str]) -> Probe {
    Probe {
        recognizers: recognizers.iter().map(|r| (*r).to_owned()).collect(),
        voices: vec![("Microsoft Helena Desktop".into(), "es-ES".into())],
        microphones,
        consent: consent.into(),
    }
}

/// The piece of the current reply the voice made.
fn synth(m: &Machine, result: Result<Vec<u8>, String>) -> Input {
    Input::Synthesized { gen: m.generation, result }
}

/// The request for `text` of the current reply.
fn synth_fx(m: &Machine, text: &str) -> Effect {
    Effect::Synthesize { gen: m.generation, text: text.to_owned() }
}

fn good_probe() -> Probe { probe("Allow", 1, &["es-ES"]) }

fn with(mode: Mode, conversation: bool) -> Machine {
    Machine::new(mode, &Settings { mode, conversation, ..Settings::default() })
}

fn host(m: &mut Machine, event: HostEvent) -> Vec<Effect> { m.step(Input::Host(event)) }

/// The economic machine, with the host ready.
fn econ() -> Machine {
    let mut m = with(Mode::Economico, false);
    assert!(host(&mut m, HostEvent::Ready(good_probe())).is_empty());
    m
}

/// The advanced machine, with the host and Whisper ready.
fn adv(conversation: bool) -> Machine {
    let mut m = with(Mode::Avanzado, conversation);
    assert!(host(&mut m, HostEvent::Ready(good_probe())).is_empty());
    let fx = m.step(Input::Engines { stt: Some(Stt::Whisper), tts: Some(Tts::Piper), notice: None });
    assert!(fx.is_empty());
    m
}

fn note(text: &str) -> Effect { Effect::Out(Update::Notice(text.into())) }
fn cmd(c: HostCmd) -> Effect { Effect::Host(c) }
fn listen(capture: bool) -> Effect { cmd(HostCmd::Listen { capture }) }
fn heard(text: &str) -> HostEvent { HostEvent::Heard { text: text.into(), confidence: 0.9 } }
fn spoke() -> HostEvent { HostEvent::Spoke { cancelled: false } }
fn keyword(phrase: &str, purpose: Purpose) -> HostEvent { HostEvent::Keyword { phrase: phrase.into(), purpose } }
fn wake_keywords() -> Effect {
    cmd(HostCmd::Keywords { phrases: text::WAKE_PHRASES.iter().map(|p| (*p).to_owned()).collect(), purpose: Purpose::Wake })
}
fn barge_keywords() -> Effect {
    cmd(HostCmd::Keywords { phrases: text::STOP_PHRASES.iter().map(|p| (*p).to_owned()).collect(), purpose: Purpose::Barge })
}

fn notice_text(fx: &[Effect]) -> String {
    let notices: Vec<&str> = fx.iter().filter_map(|e| match e { Effect::Out(Update::Notice(t)) => Some(t.as_str()), _ => None }).collect();
    assert_eq!(notices.len(), 1, "exactly one notice in {fx:?}");
    notices[0].to_owned()
}

const A: &str = "Esta es la primera frase de la respuesta larga.";
const B: &str = "Esta es la segunda frase de la respuesta larga.";
const C: &str = "Esta es la tercera frase de la respuesta larga.";

// ---- text ----

#[test]
fn normalize_drops_accents_case_and_punctuation() {
    assert_eq!(text::normalize("¡Hola, Éter! ¿Qué tal?"), "hola eter que tal");
    assert_eq!(text::normalize("  Canción -- ñandú "), "cancion ñandu");
    assert_eq!(text::normalize("...!"), "");
}

#[test]
fn command_recognizes_whole_utterances_only() {
    use text::Command::{Cancel, StopListening};
    assert_eq!(text::command("Aether, deja de escuchar"), Some(StopListening));
    assert_eq!(text::command("Éter, deja de escuchar."), Some(StopListening));
    assert_eq!(text::command("para."), Some(Cancel));
    assert_eq!(text::command("Aether, para"), Some(Cancel));
    assert_eq!(text::command("¡Cancela!"), Some(Cancel));
    assert_eq!(text::command("no"), None);
    assert_eq!(text::command("para el servidor"), None);
    assert_eq!(text::command(""), None);
}

#[test]
fn contains_phrase_matches_whole_words() {
    assert!(text::contains_phrase("Aether para el proceso", "aether para"));
    assert!(text::contains_phrase("Éter, espera un momento", "eter espera"));
    assert!(!text::contains_phrase("separa el texto en partes", "para"));
    assert!(!text::contains_phrase("cualquier cosa", ""));
}

#[test]
fn echo_of_the_own_reply_is_detected() {
    let spoken = "Claro, voy a abrir el archivo de configuración ahora mismo.";
    assert!(text::is_echo("voy a abrir el archivo de configuración", spoken));
    assert!(text::is_echo("Claro voy a abrir el archivo", spoken));
    assert!(!text::is_echo("abrir el", spoken), "two words are never echo");
    assert!(!text::is_echo("sí gracias", spoken));
    assert!(!text::is_echo("quiero que me cuentes un chiste sobre gatos", spoken));
}

#[test]
fn hallucinations_are_stock_phrases_brackets_and_nothing() {
    assert!(text::is_hallucination("Subtítulos realizados por la comunidad de Amara.org"));
    assert!(text::is_hallucination("[Música]"));
    assert!(text::is_hallucination("(música de fondo)"));
    assert!(text::is_hallucination(""));
    assert!(text::is_hallucination("   "));
    assert!(!text::is_hallucination("Quiero que abras el archivo de notas"));
    assert!(!text::is_hallucination("gracias"));
}

#[test]
fn speakable_names_code_and_tables_instead_of_reading_them() {
    let spoken = text::speakable("Mira esto:\n```rust\nfn main() { secreto(); }\n```\nListo.");
    assert!(spoken.contains("Te dejo un bloque de código en pantalla."), "{spoken}");
    assert!(!spoken.contains("secreto"), "{spoken}");
    assert!(spoken.contains("Listo."));
    let spoken = text::speakable("| a | b |\n|---|---|\n| 1 | 2 |");
    assert_eq!(spoken, "Te dejo una tabla en pantalla.");
}

#[test]
fn speakable_keeps_link_words_and_names_bare_addresses() {
    assert_eq!(text::speakable("Lee [la guía](https://example.com/a) hoy"), "Lee la guía hoy.");
    assert_eq!(text::speakable("Ve a https://example.com/x ahora"), "Ve a un enlace ahora.");
}

#[test]
fn speakable_ends_list_items_with_periods_and_drops_emphasis() {
    assert_eq!(text::speakable("- uno\n- dos\n1. tres"), "uno. dos. tres.");
    assert_eq!(text::speakable("Esto es **muy** _importante_ y `código`"), "Esto es muy importante y código.");
    assert_eq!(text::speakable("Usa mi_variable_larga y _énfasis_"), "Usa mi_variable_larga y énfasis.");
}

#[test]
fn speakable_cuts_long_text_and_says_the_rest_is_on_screen() {
    let long = "Esta es una frase de relleno para alargar la respuesta. ".repeat(30);
    let spoken = text::speakable(&long);
    assert!(spoken.ends_with(text::REST_ON_SCREEN), "{spoken}");
    assert!(spoken.chars().count() <= text::MAX_SPOKEN + text::REST_ON_SCREEN.chars().count() + 1);
    assert!(spoken.contains("relleno para alargar la respuesta. El resto"), "cut after a whole sentence: {spoken}");
    assert_eq!(text::speakable("Corto."), "Corto.");
}

#[test]
fn pieces_join_short_sentences_and_never_return_empty_ones() {
    assert_eq!(text::pieces("Hola. Sí. Vale."), vec!["Hola. Sí. Vale.".to_owned()]);
    assert_eq!(text::pieces(&format!("{A} {B} {C}")), vec![A.to_owned(), B.to_owned(), C.to_owned()]);
    assert!(text::pieces("").is_empty());
    assert!(text::pieces("  ").is_empty());
    let long = "Una frase corta pero no tanto como para unirse. ".repeat(12);
    let pieces = text::pieces(&long);
    assert!(pieces.len() > 1);
    assert!(pieces.iter().all(|p| !p.is_empty() && p.len() <= 480));
}

// ---- wav ----

#[test]
fn wav_round_trips() {
    let pcm = wav::Pcm { rate: 16_000, channels: 1, samples: vec![0, 1, -1, 32767, -32768] };
    let bytes = wav::encode(&pcm);
    assert_eq!(&bytes[..4], b"RIFF");
    assert_eq!(wav::decode(&bytes).unwrap(), pcm);
    let stereo = wav::Pcm { rate: 44_100, channels: 2, samples: vec![5, -5, 6, -6] };
    assert_eq!(wav::decode(&wav::encode(&stereo)).unwrap(), stereo);
    assert_eq!(wav::Pcm { rate: 16_000, channels: 1, samples: vec![0; 8000] }.duration_ms(), 500);
}

#[test]
fn wav_decode_rejects_what_is_not_a_wav() {
    assert_eq!(wav::decode(b"hello, this is no wav").unwrap_err(), "no es un WAV");
    assert!(wav::decode(&[]).is_err());
    assert!(wav::decode(b"RIFF\0\0\0\0WAVE").is_err(), "no format and no data");
}

#[test]
fn for_whisper_downmixes_stereo_and_resamples_to_16k() {
    let stereo = wav::Pcm { rate: 48_000, channels: 2, samples: [1000i16, 3000].repeat(4800) };
    let out = wav::for_whisper(&stereo);
    assert_eq!((out.rate, out.channels, out.samples.len()), (16_000, 1, 1600));
    assert!(out.samples.iter().all(|&s| s == 2000));
    let mono = wav::Pcm { rate: 48_000, channels: 1, samples: vec![7; 48_000] };
    assert_eq!(wav::for_whisper(&mono).samples.len(), 16_000);
    let same = wav::Pcm { rate: 16_000, channels: 1, samples: vec![1, 2, 3] };
    assert_eq!(wav::for_whisper(&same), same);
}

#[test]
fn base64_round_trips_with_every_padding() {
    assert_eq!(wav::base64(b"hola"), "aG9sYQ==");
    assert_eq!(wav::base64(b""), "");
    assert_eq!(wav::base64(b"a"), "YQ==");
    assert_eq!(wav::base64(b"ab"), "YWI=");
    assert_eq!(wav::base64(b"abc"), "YWJj");
    assert_eq!(wav::unbase64("aG9sYQ==").unwrap(), b"hola");
    assert_eq!(wav::unbase64("aG9s\nYQ==").unwrap(), b"hola");
    assert!(wav::unbase64("@@@@").is_err());
    let all: Vec<u8> = (0..=255).collect();
    for len in 0..all.len().min(40) {
        assert_eq!(wav::unbase64(&wav::base64(&all[..len])).unwrap(), &all[..len]);
    }
    assert_eq!(wav::unbase64(&wav::base64(&all)).unwrap(), all);
}

// ---- settings, modes, indicator, tools ----

#[test]
fn settings_round_trip_and_default_when_missing() {
    let tmp = Tmp::new("settings");
    assert_eq!(Settings::load(&tmp.0), Settings::default());
    assert_eq!(Settings::default().mode, Mode::Off);
    let saved = Settings { mode: Mode::Avanzado, conversation: true, muted: true, sapi_voice: Some("Helena".into()), cloud_consent: false };
    saved.save(&tmp.0.join("nested")).unwrap();
    assert_eq!(Settings::load(&tmp.0.join("nested")), saved);
    std::fs::write(tmp.0.join("settings.json"), b"{ not json").unwrap();
    assert_eq!(Settings::load(&tmp.0), Settings::default());
}

#[test]
fn mode_parse_accepts_accents_and_synonyms() {
    assert_eq!(Mode::parse("Económico"), Some(Mode::Economico));
    assert_eq!(Mode::parse("economica"), Some(Mode::Economico));
    assert_eq!(Mode::parse("AVANZADO"), Some(Mode::Avanzado));
    assert_eq!(Mode::parse("alta calidad"), Some(Mode::Avanzado));
    assert_eq!(Mode::parse("nube"), Some(Mode::Nube));
    assert_eq!(Mode::parse("Gemini"), Some(Mode::Nube));
    assert_eq!(Mode::parse("apagar"), Some(Mode::Off));
    assert_eq!(Mode::parse("off"), Some(Mode::Off));
    assert_eq!(Mode::parse("xyz"), None);
}

#[test]
fn indicator_label_is_hidden_when_off_and_shows_listening() {
    let off = Indicator { mode: Mode::Off, status: Status::Listening, ..Indicator::default() };
    assert_eq!(off.label(), None);
    let on = Indicator { mode: Mode::Economico, status: Status::Listening, ..Indicator::default() };
    assert!(on.label().unwrap().contains("ESCUCHANDO"));
    let muted = Indicator { mode: Mode::Avanzado, status: Status::Ready, muted: true, conversing: true, wake: false };
    let label = muted.label().unwrap();
    assert!(label.contains("silenciada") && label.contains("conversación"), "{label}");
}

#[test]
fn tools_find_prefers_turbo_and_a_spanish_voice_with_its_json() {
    let tmp = Tmp::new("tools");
    tmp.touch(&format!("whisper/bin/{}", exe("whisper-server")));
    tmp.touch(&format!("piper/piper/{}", exe("piper")));
    for model in ["ggml-base.bin", "ggml-large-v3-turbo.bin", "ggml-small.bin"] { tmp.touch(&format!("models/{model}")); }
    for voice in ["en_US-lessac.onnx", "es_ES-davefx-medium.onnx"] {
        tmp.touch(&format!("models/{voice}"));
        tmp.touch(&format!("models/{voice}.json"));
    }
    tmp.touch("models/es_MX-sin-json.onnx");
    let tools = Tools::find(&tmp.0);
    assert_eq!(tools.whisper_server, Some(tmp.0.join("whisper/bin").join(exe("whisper-server"))));
    assert_eq!(tools.piper, Some(tmp.0.join("piper/piper").join(exe("piper"))));
    assert_eq!(tools.whisper_model, Some(tmp.0.join("models/ggml-large-v3-turbo.bin")));
    assert_eq!(tools.piper_voice, Some(tmp.0.join("models/es_ES-davefx-medium.onnx")));
    assert!(tools.missing().is_empty());
}

#[test]
fn tools_find_reports_what_is_missing() {
    let tmp = Tmp::new("tools-empty");
    let tools = Tools::find(&tmp.0);
    assert_eq!(tools, Tools::default());
    assert_eq!(tools.missing().len(), 4);
}

// ---- machine: push to talk (economic) ----

#[test]
fn economic_talk_opens_the_microphone_for_windows_words() {
    let mut m = econ();
    assert_eq!(m.indicator().status, Status::Ready);
    assert_eq!(m.step(Input::Talk), vec![listen(false)]);
    assert_eq!(m.phase, Phase::Listening);
    let label = m.indicator().label().unwrap();
    assert!(label.contains("ESCUCHANDO"), "{label}");
}

#[test]
fn talk_while_listening_ends_the_phrase() {
    let mut m = econ();
    m.step(Input::Talk);
    assert_eq!(m.step(Input::Talk), vec![cmd(HostCmd::StopListen)]);
    assert_eq!(m.phase, Phase::Listening);
}

#[test]
fn heard_is_sent_as_the_message_and_awaits_the_reply() {
    let mut m = econ();
    m.step(Input::Talk);
    assert_eq!(host(&mut m, heard("  abre el archivo ")), vec![Effect::Out(Update::Heard("abre el archivo".into()))]);
    assert!(m.awaiting);
    assert_eq!(m.phase, Phase::Idle);
    assert_eq!(m.indicator().status, Status::Ready);
}

#[test]
fn talk_while_transcribing_does_nothing() {
    let mut m = adv(false);
    m.step(Input::Talk);
    assert_eq!(host(&mut m, HostEvent::Audio(vec![1, 2, 3])), vec![Effect::Transcribe(vec![1, 2, 3])]);
    assert_eq!(m.indicator().status, Status::Transcribing);
    assert!(m.step(Input::Talk).is_empty());
    assert_eq!(m.phase, Phase::Transcribing);
}

#[test]
fn economic_speak_reads_the_speakable_text_with_the_windows_voice() {
    let mut m = Machine::new(Mode::Economico, &Settings { mode: Mode::Economico, sapi_voice: Some("Helena".into()), ..Settings::default() });
    host(&mut m, HostEvent::Ready(good_probe()));
    let fx = m.step(Input::Speak("Hola **mundo**".into()));
    assert_eq!(fx, vec![cmd(HostCmd::Speak { text: "Hola mundo.".into(), voice: Some("Helena".into()) })]);
    assert_eq!(m.indicator().status, Status::Speaking);
    assert!(m.step(Input::Speak("```\ncodigo\n```".into())).iter().all(|e| !matches!(e, Effect::Synthesize { .. })));
}

#[test]
fn speak_of_nothing_speakable_is_ignored() {
    let mut m = econ();
    assert!(m.step(Input::Speak("   \n ".into())).is_empty());
    assert_eq!(m.phase, Phase::Idle);
}

#[test]
fn spoke_and_turn_end_leave_the_economic_voice_idle_without_listening() {
    let mut m = econ();
    m.step(Input::Talk);
    host(&mut m, heard("hola qué tal"));
    m.step(Input::Speak("Muy bien.".into()));
    assert!(host(&mut m, spoke()).is_empty(), "the turn has not ended");
    assert_eq!(m.phase, Phase::Idle);
    assert!(m.step(Input::TurnEnded).is_empty());
    assert_eq!((m.phase, m.awaiting), (Phase::Idle, false));
    assert_eq!(m.indicator().status, Status::Ready);
}

#[test]
fn economic_never_converses_even_if_the_setting_is_on() {
    let mut m = with(Mode::Economico, true);
    host(&mut m, HostEvent::Ready(good_probe()));
    assert_eq!(m.step(Input::Talk), vec![listen(false)]);
    assert!(!m.conversing);
    host(&mut m, heard("hola qué tal"));
    m.step(Input::Speak("Bien.".into()));
    host(&mut m, spoke());
    assert!(m.step(Input::TurnEnded).is_empty());
}

#[test]
fn talk_while_speaking_interrupts_and_listens() {
    let mut m = econ();
    m.step(Input::Speak("Una respuesta.".into()));
    assert_eq!(m.step(Input::Talk), vec![cmd(HostCmd::StopSpeaking), listen(false)]);
    assert_eq!(m.phase, Phase::Listening);
    assert_eq!(m.last_spoken, "Una respuesta.");
    assert!(m.speaking.is_empty());
    let mut m = adv(false);
    m.step(Input::Speak(A.into()));
    assert_eq!(m.step(Input::Talk), vec![cmd(HostCmd::StopSpeaking), cmd(HostCmd::CancelListen), listen(true)]);
    assert!(m.pending.is_empty() && !m.synthesizing);
}

#[test]
fn empty_heard_text_is_unclear() {
    let mut m = econ();
    m.step(Input::Talk);
    assert_eq!(host(&mut m, heard("   ")), vec![note("No te entendí. Pulsa F2 y repítelo, o escribe tu mensaje.")]);
    assert_eq!(m.phase, Phase::Idle);
}

// ---- machine: advanced conversation ----

#[test]
fn advanced_conversation_synthesizes_by_pieces_and_listens_again_after_the_last() {
    let mut m = adv(true);
    assert_eq!(m.step(Input::Talk), vec![listen(true)]);
    assert!(m.conversing);
    assert_eq!(host(&mut m, HostEvent::Audio(vec![9])), vec![Effect::Transcribe(vec![9])]);
    assert_eq!(m.step(Input::Transcribed(Ok("cuéntame algo".into()))), vec![Effect::Out(Update::Heard("cuéntame algo".into()))]);
    let fx = m.step(Input::Speak(format!("{A} {B}")));
    assert_eq!(fx, vec![synth_fx(&m, A), barge_keywords()]);
    assert!(m.synthesizing);
    assert_eq!(m.step(synth(&m, Ok(vec![1]))), vec![cmd(HostCmd::Play { wav: vec![1] }), synth_fx(&m, B)]);
    assert!(host(&mut m, spoke()).is_empty(), "a piece is still being made");
    assert_eq!(m.phase, Phase::Speaking);
    assert_eq!(m.step(synth(&m, Ok(vec![2]))), vec![cmd(HostCmd::Play { wav: vec![2] })]);
    assert_eq!(host(&mut m, spoke()), vec![cmd(HostCmd::CancelListen)], "only after the last piece, and the turn goes on");
    assert_eq!(m.phase, Phase::Idle);
    assert_eq!(m.step(Input::TurnEnded), vec![listen(true)]);
    assert_eq!(m.phase, Phase::Listening);
    assert!(m.indicator().conversing);
}

#[test]
fn advanced_conversation_listens_when_the_turn_ended_before_the_voice_did() {
    let mut m = adv(true);
    m.step(Input::Talk);
    host(&mut m, HostEvent::Audio(vec![9]));
    m.step(Input::Transcribed(Ok("hola qué tal".into())));
    m.step(Input::Speak(A.into()));
    m.step(synth(&m, Ok(vec![1])));
    assert!(m.step(Input::TurnEnded).is_empty(), "still speaking");
    assert_eq!(host(&mut m, spoke()), vec![cmd(HostCmd::CancelListen), listen(true)]);
}

#[test]
fn advanced_without_conversation_does_not_listen_again() {
    let mut m = adv(false);
    m.step(Input::Talk);
    assert!(!m.conversing);
    host(&mut m, HostEvent::Audio(vec![9]));
    m.step(Input::Transcribed(Ok("hola qué tal".into())));
    m.step(Input::Speak(A.into()));
    m.step(synth(&m, Ok(vec![1])));
    host(&mut m, spoke());
    assert!(m.step(Input::TurnEnded).is_empty());
    assert_eq!(m.phase, Phase::Idle);
}

#[test]
fn transcribed_hallucination_is_a_silence() {
    let mut m = adv(false);
    m.step(Input::Talk);
    host(&mut m, HostEvent::Audio(vec![9]));
    let fx = m.step(Input::Transcribed(Ok("Subtítulos realizados por la comunidad de Amara.org".into())));
    assert_eq!(fx, vec![note("No oí nada. Pulsa F2 e inténtalo otra vez, o escribe tu mensaje.")]);
    assert_eq!(m.phase, Phase::Idle);
    assert!(!m.awaiting);
}

#[test]
fn silence_ends_a_conversation() {
    let mut m = adv(true);
    m.step(Input::Talk);
    let fx = host(&mut m, HostEvent::Silence);
    assert_eq!(fx, vec![note("No te oí, así que dejo de escuchar. Pulsa F2 o di «Hola, Aether» para seguir.")]);
    assert!(!m.conversing);
    assert_eq!(m.phase, Phase::Idle);
}

#[test]
fn silence_outside_a_conversation_only_says_so() {
    let mut m = econ();
    m.step(Input::Talk);
    let fx = host(&mut m, HostEvent::Silence);
    assert_eq!(fx, vec![note("No oí nada. Pulsa F2 e inténtalo otra vez, o escribe tu mensaje.")]);
    assert_eq!(m.phase, Phase::Idle);
}

#[test]
fn unclear_retries_twice_in_a_conversation_then_ends_it() {
    let mut m = adv(true);
    m.step(Input::Talk);
    for _ in 0..2 {
        assert_eq!(host(&mut m, HostEvent::Unclear), vec![note("No te entendí; repítelo."), listen(true)]);
        assert_eq!(m.phase, Phase::Listening);
    }
    assert_eq!(host(&mut m, HostEvent::Unclear), vec![note("No te entendí. Pulsa F2 y repítelo, o escribe tu mensaje.")]);
    assert!(!m.conversing);
    assert_eq!(m.phase, Phase::Idle);
}

#[test]
fn unclear_outside_a_conversation_does_not_retry() {
    let mut m = econ();
    m.step(Input::Talk);
    assert_eq!(host(&mut m, HostEvent::Unclear), vec![note("No te entendí. Pulsa F2 y repítelo, o escribe tu mensaje.")]);
    assert_eq!(m.phase, Phase::Idle);
}

#[test]
fn transcription_failure_falls_back_to_text() {
    let mut m = adv(true);
    m.step(Input::Talk);
    host(&mut m, HostEvent::Audio(vec![9]));
    let fx = m.step(Input::Transcribed(Err("sin servidor".into())));
    assert_eq!(fx, vec![note("No pude transcribir (sin servidor). Escribe tu mensaje o pulsa F2 para intentarlo otra vez.")]);
    assert_eq!(m.phase, Phase::Idle);
    assert!(!m.conversing);
}

// ---- machine: cancellation ----

#[test]
fn stop_closes_the_microphone_and_ends_conversation_and_wake() {
    let mut m = adv(true);
    m.step(Input::Wake(true));
    assert_eq!(m.phase, Phase::Waking);
    assert_eq!(m.step(Input::Stop), vec![cmd(HostCmd::CancelListen)]);
    assert_eq!((m.phase, m.wake, m.conversing), (Phase::Idle, false, false));
    let mut m = adv(true);
    m.step(Input::Talk);
    assert_eq!(m.step(Input::Stop), vec![cmd(HostCmd::CancelListen)]);
    assert!(!m.conversing);
    assert_eq!(m.indicator().status, Status::Ready);
}

#[test]
fn stop_while_transcribing_drops_the_late_result() {
    let mut m = adv(false);
    m.step(Input::Talk);
    host(&mut m, HostEvent::Audio(vec![9]));
    assert_eq!(m.step(Input::Stop), vec![cmd(HostCmd::CancelListen)]);
    assert!(m.step(Input::Transcribed(Ok("abre todo".into()))).is_empty());
    assert!(!m.awaiting);
}

#[test]
fn stop_when_idle_does_nothing() {
    let mut m = econ();
    assert!(m.step(Input::Stop).is_empty());
    assert_eq!(m.phase, Phase::Idle);
}

#[test]
fn stop_while_speaking_silences_the_voice() {
    let mut m = econ();
    m.step(Input::Talk);
    host(&mut m, heard("hola qué tal"));
    m.step(Input::Speak("Una respuesta.".into()));
    assert_eq!(m.step(Input::Stop), vec![cmd(HostCmd::StopSpeaking)]);
    assert_eq!((m.phase, m.awaiting), (Phase::Idle, false));
    assert!(host(&mut m, HostEvent::Spoke { cancelled: true }).is_empty());
    assert!(m.step(Input::TurnEnded).is_empty());
    let mut m = adv(true);
    m.step(Input::Speak(format!("{A} {B}")));
    assert_eq!(m.step(Input::Stop), vec![cmd(HostCmd::CancelListen), cmd(HostCmd::StopSpeaking)]);
    assert!(m.pending.is_empty() && !m.synthesizing);
    assert!(m.step(synth(&m, Ok(vec![1]))).is_empty(), "a late piece is dropped");
}

#[test]
fn spoken_cancel_command_is_not_a_message() {
    let mut m = econ();
    m.step(Input::Talk);
    assert_eq!(host(&mut m, heard("para")), vec![Effect::Out(Update::Cancel), note("Detenido.")]);
    assert!(!m.awaiting);
    assert_eq!(m.phase, Phase::Idle);
}

#[test]
fn spoken_stop_listening_acts_like_stop() {
    let mut m = adv(true);
    m.step(Input::Wake(true));
    host(&mut m, keyword("hola aether", Purpose::Wake));
    host(&mut m, HostEvent::Audio(vec![9]));
    let fx = m.step(Input::Transcribed(Ok("Aether, deja de escuchar".into())));
    assert_eq!(fx, vec![note("Dejo de escuchar.")]);
    assert_eq!((m.phase, m.wake, m.conversing, m.awaiting), (Phase::Idle, false, false, false));
}

#[test]
fn a_short_no_is_a_message_not_a_command() {
    let mut m = econ();
    m.step(Input::Talk);
    assert_eq!(host(&mut m, heard("no")), vec![Effect::Out(Update::Heard("no".into()))]);
}

// ---- machine: barge-in and echo ----

#[test]
fn barge_keyword_not_in_the_reply_interrupts_and_listens() {
    let mut m = adv(false);
    m.step(Input::Speak(A.into()));
    let fx = host(&mut m, keyword("aether para", Purpose::Barge));
    assert_eq!(fx, vec![cmd(HostCmd::StopSpeaking), cmd(HostCmd::CancelListen), listen(true)]);
    assert_eq!(m.phase, Phase::Listening);
    assert_eq!(m.last_spoken, A);
    assert!(m.step(synth(&m, Ok(vec![1]))).is_empty(), "a late piece is dropped");
}

#[test]
fn barge_keyword_the_reply_itself_contains_is_ignored() {
    let mut m = adv(false);
    m.step(Input::Speak("Hay silencio en toda la sala de máquinas ahora.".into()));
    assert!(host(&mut m, keyword("silencio", Purpose::Barge)).is_empty());
    assert_eq!(m.phase, Phase::Speaking);
    assert!(!m.speaking.is_empty());
}

#[test]
fn barge_keyword_while_not_speaking_is_ignored() {
    let mut m = adv(false);
    assert!(host(&mut m, keyword("aether para", Purpose::Barge)).is_empty());
    assert_eq!(m.phase, Phase::Idle);
}

#[test]
fn heard_text_echoing_the_last_reply_is_dropped_with_a_notice() {
    let mut m = econ();
    m.step(Input::Speak("Claro, voy a abrir el archivo de configuración ahora mismo.".into()));
    assert!(host(&mut m, spoke()).is_empty());
    m.step(Input::Talk);
    let fx = host(&mut m, heard("voy a abrir el archivo de configuración"));
    assert_eq!(fx, vec![note("Ignoré lo que parecía mi propia voz.")]);
    assert!(!m.awaiting);
    assert_eq!(m.phase, Phase::Idle);
}

#[test]
fn echo_ends_a_conversation_and_a_real_answer_clears_the_echo_memory() {
    let mut m = adv(true);
    m.step(Input::Speak("Claro, voy a abrir el archivo de configuración ahora mismo.".into()));
    m.step(synth(&m, Ok(vec![1])));
    host(&mut m, spoke());
    m.step(Input::Talk);
    assert!(m.conversing);
    host(&mut m, HostEvent::Audio(vec![1]));
    let fx = m.step(Input::Transcribed(Ok("voy a abrir el archivo de configuración".into())));
    assert_eq!(fx, vec![note("Ignoré lo que parecía mi propia voz.")]);
    assert!(!m.conversing);
    m.step(Input::Talk);
    host(&mut m, HostEvent::Audio(vec![1]));
    let fx = m.step(Input::Transcribed(Ok("sí, gracias".into())));
    assert_eq!(fx, vec![Effect::Out(Update::Heard("sí, gracias".into()))]);
    assert!(m.last_spoken.is_empty());
}

// ---- machine: wake word ----

#[test]
fn wake_is_refused_in_the_economic_mode() {
    let mut m = econ();
    let fx = m.step(Input::Wake(true));
    assert_eq!(fx, vec![note("La activación por «Hola, Aether» es del modo avanzado: /voz avanzado.")]);
    assert!(!m.wake);
    assert_eq!(m.phase, Phase::Idle);
}

#[test]
fn wake_listens_for_keywords_only_and_a_keyword_starts_listening() {
    let mut m = adv(false);
    let fx = m.step(Input::Wake(true));
    assert_eq!(fx, vec![wake_keywords(), note("Escucho solo «Hola, Aether», en este PC, hasta que digas o escribas que pare (Esc).")]);
    assert_eq!(m.phase, Phase::Waking);
    assert_eq!(m.indicator().status, Status::Waking);
    assert_eq!(host(&mut m, keyword("hola aether", Purpose::Wake)), vec![cmd(HostCmd::Beep), listen(true)]);
    assert_eq!(m.phase, Phase::Listening);
}

#[test]
fn wake_keyword_outside_waking_is_ignored() {
    let mut m = adv(false);
    assert!(host(&mut m, keyword("hola aether", Purpose::Wake)).is_empty());
    assert_eq!(m.phase, Phase::Idle);
}

#[test]
fn talk_while_waking_swaps_the_keywords_for_a_phrase() {
    let mut m = adv(false);
    m.step(Input::Wake(true));
    assert_eq!(m.step(Input::Talk), vec![cmd(HostCmd::CancelListen), listen(true)]);
}

#[test]
fn wake_off_stops_the_keywords() {
    let mut m = adv(false);
    m.step(Input::Wake(true));
    assert_eq!(m.step(Input::Wake(false)), vec![cmd(HostCmd::CancelListen)]);
    assert_eq!((m.phase, m.wake), (Phase::Idle, false));
}

#[test]
fn wake_resumes_after_the_reply_and_not_while_a_turn_is_pending() {
    let mut m = adv(false);
    m.step(Input::Wake(true));
    host(&mut m, keyword("hola aether", Purpose::Wake));
    host(&mut m, HostEvent::Audio(vec![1]));
    m.step(Input::Transcribed(Ok("hola qué tal".into())));
    assert_eq!(m.phase, Phase::Idle);
    assert!(m.step(Input::Speak(A.into())).contains(&synth_fx(&m, A)));
    m.step(synth(&m, Ok(vec![1])));
    assert_eq!(host(&mut m, spoke()), vec![cmd(HostCmd::CancelListen)]);
    assert_eq!(m.step(Input::TurnEnded), vec![wake_keywords()]);
    assert_eq!(m.phase, Phase::Waking);
}

#[test]
fn wake_resumes_after_a_silence() {
    let mut m = adv(false);
    m.step(Input::Wake(true));
    host(&mut m, keyword("hola aether", Purpose::Wake));
    let fx = host(&mut m, HostEvent::Silence);
    assert_eq!(fx, vec![note("No oí nada. Pulsa F2 e inténtalo otra vez, o escribe tu mensaje."), wake_keywords()]);
}

// ---- machine: mute ----

#[test]
fn speak_is_ignored_while_muted() {
    let mut m = econ();
    assert_eq!(m.step(Input::Mute(true)), vec![note("Voz silenciada: las respuestas solo se escriben.")]);
    assert!(m.step(Input::Speak("Hola.".into())).is_empty());
    assert_eq!(m.phase, Phase::Idle);
    assert!(m.indicator().muted);
    assert_eq!(m.step(Input::Mute(false)), vec![note("Voz activada: leeré las respuestas.")]);
    assert_eq!(m.step(Input::Speak("Hola.".into())), vec![cmd(HostCmd::Speak { text: "Hola.".into(), voice: None })]);
}

#[test]
fn settings_muted_starts_muted() {
    let mut m = Machine::new(Mode::Economico, &Settings { mode: Mode::Economico, muted: true, ..Settings::default() });
    host(&mut m, HostEvent::Ready(good_probe()));
    assert!(m.step(Input::Speak("Hola.".into())).is_empty());
}

#[test]
fn mute_while_speaking_stops_the_voice() {
    let mut m = econ();
    m.step(Input::Speak("Hola.".into()));
    assert_eq!(m.step(Input::Mute(true)), vec![cmd(HostCmd::StopSpeaking), note("Voz silenciada: las respuestas solo se escriben.")]);
    assert_eq!(m.phase, Phase::Idle);
    let mut m = adv(false);
    m.step(Input::Speak(A.into()));
    let fx = m.step(Input::Mute(true));
    assert_eq!(fx, vec![cmd(HostCmd::StopSpeaking), cmd(HostCmd::CancelListen), note("Voz silenciada: las respuestas solo se escriben.")]);
    assert_eq!(m.phase, Phase::Idle);
}

#[test]
fn mute_off_while_conversation_is_not_touched_when_not_speaking() {
    let mut m = adv(true);
    assert_eq!(m.step(Input::Mute(true)), vec![note("Voz silenciada: las respuestas solo se escriben.")]);
    assert_eq!(m.phase, Phase::Idle);
}

// ---- machine: readiness and failures ----

#[test]
fn off_mode_refuses_to_listen_and_to_speak() {
    let mut m = with(Mode::Off, false);
    assert_eq!(m.step(Input::Talk), vec![note("La voz está apagada. Actívala con /voz economico o /voz avanzado.")]);
    assert!(m.step(Input::Speak("Hola.".into())).is_empty());
    assert_eq!(m.indicator().label(), None);
}

#[test]
fn talk_before_the_host_is_ready_says_it_is_preparing() {
    let mut m = with(Mode::Economico, false);
    assert_eq!(m.indicator().status, Status::Starting);
    assert_eq!(m.step(Input::Talk), vec![note("La voz se está preparando; prueba en un momento.")]);
    assert_eq!(m.phase, Phase::Idle);
}

#[test]
fn permission_denied_explains_privacy_and_text_fallback_without_listening() {
    let mut m = with(Mode::Economico, false);
    host(&mut m, HostEvent::Ready(probe("Deny", 1, &["es-ES"])));
    let fx = m.step(Input::Talk);
    let text = notice_text(&fx);
    assert!(text.contains("Privacidad") && text.contains("Micrófono"), "{text}");
    assert!(text.ends_with("Mientras tanto, escribe tu mensaje."), "{text}");
    assert!(!fx.iter().any(|e| matches!(e, Effect::Host(_))));
    assert_eq!(m.phase, Phase::Idle);
    assert_eq!(m.indicator().status, Status::Unavailable);
    assert_eq!(m.step(Input::Talk), fx, "F2 says why again");
}

#[test]
fn no_microphone_says_so_and_does_not_listen() {
    let mut m = with(Mode::Economico, false);
    host(&mut m, HostEvent::Ready(probe("Allow", 0, &["es-ES"])));
    let fx = m.step(Input::Talk);
    let text = notice_text(&fx);
    assert!(text.contains("micrófono") && text.contains("escribe tu mensaje"), "{text}");
    assert!(!fx.iter().any(|e| matches!(e, Effect::Host(_))));
    assert_eq!(m.indicator().status, Status::Unavailable);
}

#[test]
fn economic_without_a_spanish_recognizer_points_to_the_speech_pack() {
    let mut m = with(Mode::Economico, false);
    host(&mut m, HostEvent::Ready(probe("Allow", 1, &["en-US"])));
    let fx = m.step(Input::Talk);
    let text = notice_text(&fx);
    assert!(text.contains("español") && text.contains("Hora e idioma") && text.contains("Voz"), "{text}");
    assert!(text.ends_with("escribe tu mensaje."), "{text}");
    assert!(!fx.iter().any(|e| matches!(e, Effect::Host(_))));
    assert_eq!(m.phase, Phase::Idle);
}

#[test]
fn advanced_with_whisper_does_not_need_the_windows_spanish_recognizer() {
    let mut m = with(Mode::Avanzado, false);
    host(&mut m, HostEvent::Ready(probe("Allow", 1, &["en-US"])));
    m.step(Input::Engines { stt: Some(Stt::Whisper), tts: None, notice: None });
    assert_eq!(m.step(Input::Talk), vec![listen(true)]);
}

#[test]
fn advanced_before_the_engines_say_it_is_loading() {
    let mut m = with(Mode::Avanzado, false);
    host(&mut m, HostEvent::Ready(good_probe()));
    assert_eq!(m.indicator().status, Status::Starting);
    let fx = m.step(Input::Talk);
    assert!(notice_text(&fx).starts_with("Cargando el reconocimiento avanzado…"));
    assert_eq!(m.phase, Phase::Idle);
    let fx = m.step(Input::Engines { stt: Some(Stt::Whisper), tts: Some(Tts::Piper), notice: Some("Whisper listo.".into()) });
    assert_eq!(fx, vec![note("Whisper listo.")]);
    assert_eq!(m.step(Input::Talk), vec![listen(true)]);
}

#[test]
fn engines_fallback_to_windows_speech() {
    let mut m = with(Mode::Avanzado, false);
    host(&mut m, HostEvent::Ready(good_probe()));
    let fx = m.step(Input::Engines { stt: Some(Stt::Sapi), tts: Some(Tts::Sapi), notice: Some("Falta Piper.".into()) });
    assert_eq!(fx, vec![note("Falta Piper.")]);
    assert_eq!(m.step(Input::Talk), vec![listen(false)]);
    m.step(Input::Stop);
    assert_eq!(m.step(Input::Speak("Hola.".into())), vec![cmd(HostCmd::Speak { text: "Hola.".into(), voice: None }), barge_keywords()]);
}

#[test]
fn host_no_device_error_marks_the_voice_unavailable() {
    let mut m = adv(true);
    m.step(Input::Wake(true));
    m.step(Input::Talk);
    let fx = host(&mut m, HostEvent::Error { kind: HostError::NoDevice, message: "sin dispositivo".into() });
    let text = notice_text(&fx);
    assert!(text.ends_with("Puedes seguir escribiendo."), "{text}");
    assert_eq!(m.indicator().status, Status::Unavailable);
    assert_eq!((m.phase, m.conversing, m.wake), (Phase::Idle, false, false));
    assert_eq!(m.step(Input::Talk), vec![note(&text)]);
    host(&mut m, HostEvent::Ready(good_probe()));
    assert_eq!(m.indicator().status, Status::Ready);
}

#[test]
fn other_host_errors_end_the_listening_and_keep_the_text_fallback() {
    for (kind, word) in [(HostError::Recognizer, "reconocimiento"), (HostError::Synthesizer, "voz"), (HostError::Host, "servicio")] {
        let mut m = adv(true);
        m.step(Input::Speak(format!("{A} {B}")));
        let fx = host(&mut m, HostEvent::Error { kind, message: "detalle".into() });
        let text = notice_text(&fx);
        assert!(text.contains(word) && text.contains("detalle") && text.ends_with("Puedes seguir escribiendo."), "{text}");
        assert_eq!(m.phase, Phase::Idle);
        assert!(m.pending.is_empty() && !m.synthesizing);
        assert_ne!(m.indicator().status, Status::Unavailable);
    }
    let mut m = econ();
    let text = notice_text(&host(&mut m, HostEvent::Error { kind: HostError::Permission, message: String::new() }));
    assert!(text.contains("Privacidad") && text.ends_with("Puedes seguir escribiendo."), "{text}");
    assert_eq!(m.indicator().status, Status::Unavailable);
    let text = notice_text(&host(&mut m, HostEvent::Error { kind: HostError::NoRecognizer, message: String::new() }));
    assert!(text.contains("español") && text.ends_with("Puedes seguir escribiendo."), "{text}");
}

#[test]
fn natural_voice_failure_falls_back_to_the_windows_voice_for_the_rest() {
    let mut m = adv(false);
    assert_eq!(m.step(Input::Speak(format!("{A} {B} {C}"))), vec![synth_fx(&m, A), barge_keywords()]);
    assert_eq!(m.step(synth(&m, Ok(vec![1]))), vec![cmd(HostCmd::Play { wav: vec![1] }), synth_fx(&m, B)]);
    let fx = m.step(synth(&m, Err("boom".into())));
    assert_eq!(fx, vec![note("La voz natural falló (boom); sigo con la voz de Windows."), cmd(HostCmd::Speak { text: C.into(), voice: None })]);
    assert_eq!(m.tts, Tts::Sapi);
    assert_eq!(m.phase, Phase::Speaking);
    assert_eq!(host(&mut m, spoke()), vec![cmd(HostCmd::CancelListen)]);
    assert_eq!(m.phase, Phase::Idle);
    assert_eq!(m.step(Input::Speak(A.into())), vec![cmd(HostCmd::Speak { text: A.into(), voice: None }), barge_keywords()]);
}

#[test]
fn natural_voice_failure_with_nothing_left_ends_the_reply() {
    let mut m = adv(false);
    m.step(Input::Speak(A.into()));
    let fx = m.step(synth(&m, Err("boom".into())));
    assert_eq!(fx, vec![note("La voz natural falló (boom); sigo con la voz de Windows."), cmd(HostCmd::CancelListen)]);
    assert_eq!(m.phase, Phase::Idle);
}

#[test]
fn conversation_toggle_and_engines_notice() {
    let mut m = adv(false);
    assert_eq!(m.step(Input::Conversation(true)), vec![note("Conversación continua activada: seguiré escuchando después de cada respuesta.")]);
    assert_eq!(m.step(Input::Talk), vec![listen(true)]);
    assert!(m.conversing);
    assert_eq!(m.step(Input::Conversation(false)), vec![note("Conversación continua desactivada.")]);
    assert!(!m.conversing);
    let mut e = econ();
    assert_eq!(e.step(Input::Conversation(true)), vec![note("La conversación continua es del modo avanzado: /voz avanzado.")]);
}

// ---- machine: generations of a reply ----

#[test]
fn a_late_piece_of_a_replaced_reply_is_never_played() {
    let mut m = adv(false);
    m.step(Input::Speak(format!("{A} {B}")));
    let old = m.generation;
    m.step(Input::Speak(C.into()));
    assert_ne!(m.generation, old, "the new reply is a new generation");
    assert!(m.step(Input::Synthesized { gen: old, result: Ok(vec![1]) }).is_empty(), "the old reply's piece is dropped");
    assert!(m.synthesizing, "the current piece is still being made");
    assert_eq!(m.step(synth(&m, Ok(vec![2]))), vec![cmd(HostCmd::Play { wav: vec![2] })]);
}

#[test]
fn spoke_does_not_finish_a_reply_while_its_current_piece_is_still_being_made() {
    let mut m = adv(false);
    m.step(Input::Speak(format!("{A} {B}")));
    let old = m.generation;
    let fx = m.step(Input::Speak(C.into()));
    assert!(fx.contains(&synth_fx(&m, C)), "{fx:?}");
    m.step(Input::Synthesized { gen: old, result: Ok(vec![1]) });
    assert!(host(&mut m, HostEvent::Spoke { cancelled: true }).is_empty(), "the replaced reply's end is not this reply's end");
    assert_eq!(m.phase, Phase::Speaking);
    assert!(m.synthesizing);
}

#[test]
fn a_failed_piece_of_an_abandoned_reply_changes_nothing() {
    let mut m = adv(false);
    m.step(Input::Speak(A.into()));
    let old = m.generation;
    m.step(Input::Stop);
    m.step(Input::Speak(B.into()));
    assert!(m.step(Input::Synthesized { gen: old, result: Err("boom".into()) }).is_empty());
    assert_eq!(m.tts, Tts::Piper, "an old failure does not switch the voice");
    assert!(m.synthesizing);
}

#[test]
fn at_most_one_piece_of_a_reply_is_made_at_a_time() {
    let mut m = adv(false);
    let fx = m.step(Input::Speak(format!("{A} {B} {C}")));
    assert_eq!(fx.iter().filter(|e| matches!(e, Effect::Synthesize { .. })).count(), 1);
    let fx = m.step(synth(&m, Ok(vec![1])));
    assert_eq!(fx.iter().filter(|e| matches!(e, Effect::Synthesize { .. })).count(), 1, "one more, only after the last came back");
}
