//! The voice in the chat (voz-windows D4): F2 and Esc, the spoken message as a voice turn, the reply read aloud, and `/voz`.
//! Voice is an adapter of the same text thread: a spoken message reaches the engine as voice (`Engine::say_voice`), so the
//! engine itself lets it answer only «no» to a question, and the chat stops a spoken yes before it gets there: a
//! confirmation is always approved with the keyboard.
use super::*;
use crate::voice::runtime::VoiceHandle;
use crate::voice::{self, text::normalize, Mode, Settings, Update};
use std::path::{Path, PathBuf};

const OFF_NOTICE: &str = "La voz está apagada. Actívala con /voz avanzado o /voz economico.";
const PRIVACY: &str = "El audio no se guarda; por voz puedes preguntar y responder «no» a una confirmación, pero aprobar cualquiera exige el teclado.";
const USAGE: &str = "Uso: /voz [economico|avanzado|nube|off] · /voz conversar si|no · /voz activacion si|no · /voz silencio · /voz detener · /voz probar · /voz nube acepto|retirar";
const CLOUD_REFUSAL: &str = "La voz en la nube envía tu audio a Google (Gemini) y necesita tu clave en GEMINI_API_KEY. No la activé: si aceptas que tu audio salga de este PC, escribe /voz nube acepto y luego /voz nube.";
const CLOUD_ACCEPTED: &str = "Anotado: con /voz nube tu audio y las respuestas irán a Google (Gemini) con tu GEMINI_API_KEY. Actívala con /voz nube; /voz nube retirar quita el permiso.";
const TEST_PHRASE: &str = "Hola, soy Aether. Si me oyes, la voz funciona.";
const CONFIRM_SPOKEN: &str = "Necesito tu confirmación con el teclado: ";
const KEYBOARD_ONLY: &str = "Las confirmaciones se aprueban con el teclado: escribe «sí». Por voz solo puedes decir «no».";
const NO_FOLDER: &str = "No encuentro dónde guardar la configuración de la voz en este equipo.";

/// The voice of `settings` with its engines under `dir`. A test never starts the real one: it gets a handle with no thread.
fn start_handle(settings: &Settings, dir: PathBuf) -> Option<VoiceHandle> {
    #[cfg(test)]
    {
        let _ = dir;
        (settings.mode != Mode::Off).then(|| VoiceHandle::detached(settings.mode).0)
    }
    #[cfg(not(test))]
    { VoiceHandle::start(settings, dir) }
}

fn yes_no(word: &str) -> Option<bool> {
    match word {
        "si" | "s" | "on" | "activar" | "activada" => Some(true),
        "no" | "off" | "apagar" | "desactivar" => Some(false),
        _ => None,
    }
}

impl Panel {
    /// The chat as `open` builds it: the voice of the saved settings, started only when they say it is on (never in tests).
    #[cfg_attr(test, allow(unused_mut))]
    pub(super) fn with_saved_voice(mut self) -> Self {
        #[cfg(not(test))]
        if let Some(dir) = voice::dir() {
            self.voice = VoiceHandle::start(&Settings::load(&dir), dir);
        }
        self
    }

    /// A test's voice: a handle with no thread behind it.
    #[cfg(test)]
    pub(in crate::tui) fn with_voice(mut self, handle: VoiceHandle) -> Self {
        self.voice = Some(handle);
        self
    }

    /// A test's folder for the voice settings, so no test touches the real one nor the process's environment.
    #[cfg(test)]
    pub(in crate::tui) fn with_voice_dir(mut self, dir: PathBuf) -> Self {
        self.voice_dir = Some(dir);
        self
    }

    pub(super) fn voice_folder(&self) -> Option<PathBuf> {
        self.voice_dir.clone().or_else(voice::dir)
    }

    /// What the chat shows of the voice: its line, with the keys that act on it; `None` while it is off.
    pub(in crate::tui) fn voice_label(&self) -> Option<String> {
        self.voice.as_ref()?.indicator().label()
    }

    /// F2: the voice listens (or ends the phrase, or interrupts the reply). `session` is the radar row selected now: the
    /// context of the message that follows. With the voice off it says how to turn it on.
    pub(in crate::tui) fn voice_talk(&mut self, session: Option<&str>) {
        match &self.voice {
            Some(voice) => {
                self.voice_session = session.map(str::to_owned);
                voice.talk();
            }
            None => {
                self.log.push(Entry::Notice(OFF_NOTICE.to_owned()));
                self.rendered.take();
            }
        }
    }

    /// Esc while the microphone is open or the voice speaks: it stops the voice and nothing else (the turn goes on).
    /// False when the voice is quiet and Esc keeps its other meanings.
    pub(in crate::tui) fn voice_escape(&mut self) -> bool {
        match self.voice.as_ref().filter(|voice| voice.busy()) {
            Some(voice) => {
                voice.stop();
                true
            }
            None => false,
        }
    }

    /// What was heard, sent as a voice message: with a turn running it waits in the queue like a typed one.
    fn submit_voice(&mut self, text: &str, session: Option<&str>) -> Submit {
        self.submit_as(text, Vec::new(), session, None, true)
    }

    /// Keeps the voice in step with the desktop: while the user talks to it the microphone stays open, an urgent word stops the
    /// hands without waiting for this loop, and what a task asked aloud answers is read aloud.
    fn follow_desktop(&mut self) {
        let Some(aether) = self._backend.as_ref().map(|b| b.aether.clone()) else { return };
        let live = aether.pilot_listens_aloud();
        if aether.pilot_take_talk() { self.voice_talk(None); }
        let Some(voice) = &self.voice else { return };
        if self.voice_on_desktop != live {
            let hands = std::sync::Arc::downgrade(&aether);
            voice.on_urgent(live.then(|| std::sync::Arc::new(move |urgent| {
                if let Some(aether) = hands.upgrade() { aether.pilot_urgent(urgent); }
            }) as crate::voice::runtime::OnUrgent));
            voice.control(live);
            self.voice_on_desktop = live;
        }
        for text in aether.pilot_take_speech() { voice.speak(&text); }
    }

    /// Drains what the voice says: (the log changed, only the header changed).
    pub(super) fn poll_voice(&mut self) -> (bool, bool) {
        self.follow_desktop();
        let Some(voice) = self.voice.as_mut() else { return (false, false) };
        let (mut log, mut header) = (false, false);
        for update in voice.poll() {
            match update {
                Update::Indicator(_) => header = true,
                Update::Heard(text) => {
                    let session = self.voice_session.clone();
                    match self.submit_voice(&text, session.as_deref()) {
                        Submit::Sent | Submit::Queued => {}
                        outcome => {
                            // Nothing will answer it: the voice must not wait for a reply.
                            if let Some(voice) = &self.voice { voice.turn_ended(); }
                            if outcome == Submit::Unavailable {
                                self.log.push(Entry::Notice(format!("No pude enviar lo que dijiste: «{}». Escríbelo, por favor.", text.trim())));
                                self.rendered.take();
                            }
                        }
                    }
                    log = true;
                }
                Update::Notice(text) => {
                    self.log.push(Entry::Notice(text));
                    self.rendered.take();
                    log = true;
                }
                Update::Cancel => {
                    self.escape();
                    log = true;
                }
            }
        }
        (log, header)
    }

    /// What a voice turn says is read aloud: its final answer, and the question that waits for the keyboard.
    pub(super) fn speak_event(&self, event: &AetherEvent) {
        let (Some(voice), Some(turn)) = (&self.voice, self.turn.as_ref().filter(|t| t.voice)) else { return };
        match event {
            AetherEvent::Say { text, is_final: true } => match turn.call.take() {
                Some(call) => voice.speak(&format!("{call} {text}")),
                None => voice.speak(text),
            },
            // Held: a speech that starts while another is read cuts it, so the call opens the final answer.
            AetherEvent::Confirm { title, .. } => *turn.call.borrow_mut() = Some(format!("{CONFIRM_SPOKEN}{title}.")),
            _ => {}
        }
    }

    /// A voice turn ended, whatever its result: a call to the keyboard no answer carried is spoken alone, and a
    /// conversation may listen again.
    pub(super) fn voice_turn_ended(&self, call: Option<String>) {
        let Some(voice) = &self.voice else { return };
        if let Some(call) = call { voice.speak(&call); }
        voice.turn_ended();
    }

    /// A spoken yes, the dangerous-action phrase or the choice of an option, while a question waits: the voice can only
    /// say «no» there, so the words go no further than a note. True when they were stopped; the voice is told the turn
    /// ended, so it does not wait for an answer that will not come.
    pub(super) fn refuse_spoken_approval(&mut self, text: &str, answer: crate::aether::protocol::Answer) -> bool {
        use crate::aether::protocol::Answer;
        let approves = matches!(answer, Answer::Yes | Answer::Phrase) || (answer != Answer::No && self.chosen_button(text, answer).is_some());
        if !approves || !self.question_waits() {
            return false;
        }
        self.log.push(Entry::Notice(KEYBOARD_ONLY.to_owned()));
        self.rendered.take();
        if let Some(voice) = &self.voice {
            voice.speak(KEYBOARD_ONLY);
            voice.turn_ended();
        }
        true
    }

    /// `/voz`: status, mode, conversation, wake word, mute, stop, test and the cloud consent.
    pub(super) fn voice_command(&mut self, arg: &str) {
        let Some(dir) = self.voice_folder() else {
            self.note = Some(NO_FOLDER.to_owned());
            return;
        };
        let mut settings = Settings::load(&dir);
        let normalized = normalize(arg);
        let words: Vec<&str> = normalized.split_whitespace().collect();
        match words.as_slice() {
            [] => self.voice_status(&settings, &dir),
            ["nube", "acepto"] => {
                settings.cloud_consent = true;
                self.note = Some(self.saved(&settings, &dir).map_or_else(|e| e, |()| CLOUD_ACCEPTED.to_owned()));
            }
            ["nube", "retirar"] => {
                settings.cloud_consent = false;
                if settings.mode == Mode::Nube { settings.mode = Mode::Off; }
                self.note = Some(match self.saved(&settings, &dir) {
                    Ok(()) => {
                        if self.voice.as_ref().is_some_and(|v| v.indicator().mode == Mode::Nube) { self.voice = None; }
                        "Retiré el permiso de la nube: tu audio no sale de este PC.".to_owned()
                    }
                    Err(e) => e,
                });
            }
            ["conversar", value] if yes_no(value).is_some() => {
                let on = yes_no(value) == Some(true);
                settings.conversation = on;
                self.note = Some(match self.saved(&settings, &dir) {
                    Ok(()) => {
                        if let Some(voice) = &self.voice { voice.conversation(on); }
                        format!("Conversación continua {}.", if on { "activada: tras cada respuesta vuelvo a escucharte hasta que haya un silencio" } else { "apagada" })
                    }
                    Err(e) => e,
                });
            }
            ["activacion", value] if yes_no(value).is_some() => match &self.voice {
                Some(voice) => voice.wake(yes_no(value) == Some(true)),
                None => self.note = Some(OFF_NOTICE.to_owned()),
            },
            ["silencio"] => {
                settings.muted = !settings.muted;
                self.note = match self.saved(&settings, &dir) {
                    Ok(()) => match &self.voice {
                        Some(voice) => {
                            voice.mute(settings.muted);
                            None
                        }
                        None => Some(format!("Voz {}; se aplicará cuando la actives.", if settings.muted { "silenciada" } else { "con sonido" })),
                    },
                    Err(e) => Some(e),
                };
            }
            ["detener"] => match &self.voice {
                Some(voice) => voice.stop(),
                None => self.note = Some(OFF_NOTICE.to_owned()),
            },
            ["probar"] => match &self.voice {
                Some(voice) => voice.speak(TEST_PHRASE),
                None => self.note = Some(OFF_NOTICE.to_owned()),
            },
            [word] if Mode::parse(word).is_some() => self.set_voice_mode(Mode::parse(word).unwrap_or_default(), settings, &dir),
            _ => self.note = Some(USAGE.to_owned()),
        }
    }

    fn saved(&self, settings: &Settings, dir: &Path) -> Result<(), String> {
        settings.save(dir).map_err(|e| format!("No pude guardar la configuración de la voz: {e}"))
    }

    /// Changes the mode: saved, the old voice ended and the new one started. The cloud needs the typed consent first.
    fn set_voice_mode(&mut self, mode: Mode, mut settings: Settings, dir: &Path) {
        if mode == Mode::Nube && !settings.cloud_consent {
            self.note = Some(CLOUD_REFUSAL.to_owned());
            return;
        }
        settings.mode = mode;
        if let Err(e) = self.saved(&settings, dir) {
            self.note = Some(e);
            return;
        }
        // The old voice ends (host and engines with it) before the new one starts.
        self.voice = None;
        self.voice_on_desktop = false;
        self.voice = start_handle(&settings, dir.to_path_buf());
        self.note = Some(match mode {
            Mode::Off => "Voz apagada: el micrófono no se usa.".to_owned(),
            Mode::Economico => "Voz económica (Windows): pulsa F2 para hablar. Funciona sin conexión y sin coste.".to_owned(),
            Mode::Avanzado => "Voz avanzada (Whisper + Piper, en este PC): pulsa F2 para hablar. Si falta algún motor, /voz dice cuál.".to_owned(),
            Mode::Nube => "Voz en la nube (Gemini): tu audio sale de este PC hacia Google. /voz off la apaga.".to_owned(),
        });
    }

    fn voice_status(&mut self, settings: &Settings, dir: &Path) {
        let yes = |on: bool| if on { "sí" } else { "no" };
        let state = self.voice_label().unwrap_or_else(|| "apagada".to_owned());
        let mut body = format!("Modo: {}\nEstado: {state}\n", settings.mode.label());
        body.push_str(&format!("Conversación continua: {} · Silenciada: {} · Permiso de la nube: {}\n", yes(settings.conversation), yes(settings.muted), yes(settings.cloud_consent)));
        if let Some(voice) = &settings.sapi_voice { body.push_str(&format!("Voz de Windows: {voice}\n")); }
        if settings.mode.advanced() {
            let missing = voice::Tools::find(dir).missing();
            if !missing.is_empty() { body.push_str(&format!("Faltan para la voz avanzada: {}\n", missing.join(", "))); }
        }
        body.push_str(&format!("Carpeta: {}\n{PRIVACY}\n{USAGE}", dir.display()));
        self.print(("Voz".to_owned(), body));
    }
}
