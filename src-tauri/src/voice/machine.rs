//! The voice state machine: what each key, host event and reply does, with no process, thread or device. `runtime`
//! executes the effects it returns; the tests drive it directly (cancellation, silence, permission, missing device or
//! engine, echo, wake word, barge-in, conversation).

use super::{text, Indicator, Mode, Status, Update};

/// What the Windows host (`host.ps1`) is told to do. One JSON line each (`host::encode`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HostCmd {
    /// Open the microphone for one phrase; it ends at the user's silence or at `StopListen`. `capture`: hand back the
    /// phrase's audio (for Whisper or Gemini) instead of Windows' own words.
    Listen { capture: bool },
    /// Listen only for these phrases, locally, until `CancelListen`.
    Keywords { phrases: Vec<String>, purpose: Purpose },
    /// End the phrase now and deliver what was heard.
    StopListen,
    /// Close the microphone and drop what was heard.
    CancelListen,
    /// Read `text` aloud with a Windows voice (`None`: the first Spanish one).
    Speak { text: String, voice: Option<String> },
    /// Play a WAV (the natural voice), queued after the one playing.
    Play { wav: Vec<u8> },
    /// Stop speaking and drop what is queued.
    StopSpeaking,
    /// The short sound that says the wake word was heard.
    Beep,
}

/// Why keywords are listened for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// «Hola, Aether» while idle.
    Wake,
    /// «Aether, para» while a reply is read aloud.
    Barge,
}

/// What the host reports. Parsed from its JSON lines (`host::decode`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HostEvent {
    /// The host started and looked at the machine.
    Ready(Probe),
    Listening,
    /// Windows' own words for the phrase (economic mode).
    Heard { text: String, confidence: f32 },
    /// Speech was heard but Windows made no words of it.
    Unclear,
    /// The phrase's audio as a WAV, in memory only (`Listen { capture: true }`).
    Audio(Vec<u8>),
    /// Nobody spoke before the timeout.
    Silence,
    Keyword { phrase: String, purpose: Purpose },
    /// Listening ended with nothing to deliver (cancelled).
    Stopped,
    Speaking,
    /// Everything queued was spoken, or it was stopped.
    Spoke { cancelled: bool },
    Error { kind: HostError, message: String },
}

/// What the host found on the machine.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Probe {
    /// The cultures of the installed recognizers (`es-ES`, `en-US`).
    pub(crate) recognizers: Vec<String>,
    /// The installed voices: name and culture.
    pub(crate) voices: Vec<(String, String)>,
    /// Active capture devices (microphones).
    pub(crate) microphones: u32,
    /// Windows' microphone privacy setting for desktop apps: `Allow`, `Deny` or empty (unknown).
    pub(crate) consent: String,
}

/// Why the host could not do something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HostError {
    /// No microphone (or no speakers for `Speak`/`Play`).
    NoDevice,
    /// Windows' privacy settings deny the microphone.
    Permission,
    /// No speech recognizer installed for the language.
    NoRecognizer,
    Recognizer,
    Synthesizer,
    /// The host itself failed or is not available (not Windows, PowerShell missing, it died).
    Host,
}

/// Which engine turns speech into text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stt {
    /// Windows' own dictation.
    Sapi,
    /// Whisper on this PC.
    Whisper,
    /// Gemini.
    Cloud,
}

/// Which engine reads replies aloud.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tts {
    /// A Windows voice.
    Sapi,
    /// Piper on this PC.
    Piper,
    /// Gemini.
    Cloud,
}

/// What the machine is told.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Input {
    /// F2: start listening, end the phrase early, or interrupt the reply being read and listen.
    Talk,
    /// Esc, `/voz detener` or «deja de escuchar»: close the microphone, stop speaking, end the conversation and the
    /// wake word.
    Stop,
    /// The final reply of a voice turn, to read aloud.
    Speak(String),
    /// The voice turn ended (after its `Speak`, if any): a conversation may listen again.
    TurnEnded,
    Mute(bool),
    /// `/voz activacion si|no`: listen for «Hola, Aether» while idle (advanced modes only).
    Wake(bool),
    /// `/voz conversar si|no`.
    Conversation(bool),
    Host(HostEvent),
    /// The engines are ready (the runtime started Whisper), or what it fell back to; `None` keeps the current one.
    Engines { stt: Option<Stt>, tts: Option<Tts>, notice: Option<String> },
    /// What the speech-to-text engine made of `Effect::Transcribe`.
    Transcribed(Result<String, String>),
    /// The WAV of one piece of `Effect::Synthesize`, of the reply generation `gen` that asked for it.
    Synthesized { gen: u64, result: Result<Vec<u8>, String> },
}

/// What the runtime does for the machine.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Effect {
    Host(HostCmd),
    /// Turn this phrase's WAV into text (`Input::Transcribed` comes back).
    Transcribe(Vec<u8>),
    /// Make the WAV of this piece of the reply of generation `gen` (`Input::Synthesized` comes back with the same `gen`).
    Synthesize { gen: u64, text: String },
    Out(Update),
}

/// Where the machine is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Phase {
    #[default]
    Idle,
    Waking,
    Listening,
    Transcribing,
    Speaking,
}

/// The voice of one mode. Built per mode: changing the mode builds a new one.
#[derive(Debug)]
pub(crate) struct Machine {
    pub(crate) mode: Mode,
    pub(crate) stt: Stt,
    pub(crate) tts: Tts,
    /// Whether `stt` can be used yet (Whisper loads for a few seconds).
    pub(crate) stt_ready: bool,
    pub(crate) probe: Option<Probe>,
    pub(crate) phase: Phase,
    pub(crate) muted: bool,
    pub(crate) wake: bool,
    pub(crate) conversation: bool,
    /// A running voice conversation: listen again after each reply.
    pub(crate) conversing: bool,
    /// A voice turn was sent and its reply has not ended.
    pub(crate) awaiting: bool,
    /// The reply being read aloud (barge-in keywords it contains are its own).
    pub(crate) speaking: String,
    /// The last reply read aloud (what the microphone hears of it is echo).
    pub(crate) last_spoken: String,
    /// Pieces of the reply still to synthesize (natural voices).
    pub(crate) pending: std::collections::VecDeque<String>,
    pub(crate) synthesizing: bool,
    /// Which reply is the current one: bumped whenever a reply starts or is abandoned, so a piece of an older one that
    /// arrives late is dropped.
    pub(crate) generation: u64,
    /// Unclear phrases in a row during a conversation.
    pub(crate) misses: u8,
    /// The Windows voice for `Tts::Sapi`.
    pub(crate) sapi_voice: Option<String>,
    /// The machine broke down (no microphone, permission): F2 says why again instead of listening.
    pub(crate) unavailable: Option<String>,
}

impl Machine {
    /// The machine of `mode`: the economic one is ready at once (Windows' engines); the advanced and cloud ones wait for
    /// `Input::Engines`.
    pub(crate) fn new(mode: Mode, settings: &super::Settings) -> Self {
        let (stt, tts) = match mode {
            Mode::Avanzado => (Stt::Whisper, Tts::Piper),
            Mode::Nube => (Stt::Cloud, Tts::Cloud),
            Mode::Off | Mode::Economico => (Stt::Sapi, Tts::Sapi),
        };
        Self {
            mode, stt, tts, stt_ready: stt == Stt::Sapi, probe: None, phase: Phase::Idle,
            muted: settings.muted, wake: false, conversation: settings.conversation, conversing: false, awaiting: false,
            speaking: String::new(), last_spoken: String::new(), pending: Default::default(), synthesizing: false, generation: 0, misses: 0,
            sapi_voice: settings.sapi_voice.clone(), unavailable: None,
        }
    }

    /// What the chat shows.
    pub(crate) fn indicator(&self) -> Indicator {
        let status = match self.phase {
            _ if self.unavailable.is_some() && self.phase == Phase::Idle => Status::Unavailable,
            Phase::Idle if self.probe.is_none() || !self.stt_ready => Status::Starting,
            Phase::Idle => Status::Ready,
            Phase::Waking => Status::Waking,
            Phase::Listening => Status::Listening,
            Phase::Transcribing => Status::Transcribing,
            Phase::Speaking => Status::Speaking,
        };
        Indicator { mode: self.mode, status, muted: self.muted, conversing: self.conversing, wake: self.wake }
    }

    /// One input, and what to do for it, in order.
    pub(crate) fn step(&mut self, input: Input) -> Vec<Effect> {
        let mut out = Vec::new();
        match input {
            Input::Talk => self.talk(&mut out),
            Input::Stop => self.stop(&mut out),
            Input::Speak(reply) => self.speak(&mut out, &reply),
            Input::TurnEnded => {
                self.awaiting = false;
                if self.phase == Phase::Idle { self.after_reply(&mut out); }
            }
            Input::Mute(on) => self.mute(&mut out, on),
            Input::Wake(on) => self.set_wake(&mut out, on),
            Input::Conversation(on) => {
                self.conversation = on;
                if !on { self.conversing = false; }
                notice(&mut out, match (on, self.mode.advanced()) {
                    (false, _) => "Conversación continua desactivada.",
                    (true, true) => "Conversación continua activada: seguiré escuchando después de cada respuesta.",
                    (true, false) => "La conversación continua es del modo avanzado: /voz avanzado.",
                });
            }
            Input::Host(event) => self.host(&mut out, event),
            Input::Engines { stt, tts, notice: text } => {
                if let Some(stt) = stt { self.stt = stt; self.stt_ready = true; }
                if let Some(tts) = tts { self.tts = tts; }
                if let Some(text) = text { notice(&mut out, text); }
            }
            Input::Transcribed(result) => {
                // Cancelled while transcribing: what comes back is no longer wanted.
                if self.phase != Phase::Transcribing { return out; }
                self.phase = Phase::Idle;
                match result {
                    Ok(text) if text::is_hallucination(&text) => self.silence(&mut out),
                    Ok(text) => self.deliver(&mut out, &text),
                    Err(e) => {
                        self.conversing = false;
                        notice(&mut out, format!("No pude transcribir ({e}). Escribe tu mensaje o pulsa F2 para intentarlo otra vez."));
                        self.resume_wake(&mut out);
                    }
                }
            }
            Input::Synthesized { gen, result } => self.synthesized(&mut out, gen, result),
        }
        out
    }

    fn host(&mut self, out: &mut Vec<Effect>, event: HostEvent) {
        match event {
            HostEvent::Ready(probe) => {
                self.probe = Some(probe);
                self.unavailable = None;
                self.resume_wake(out);
            }
            HostEvent::Heard { text, .. } => {
                self.phase = Phase::Idle;
                self.deliver(out, &text);
            }
            HostEvent::Audio(wav) => {
                self.phase = Phase::Transcribing;
                out.push(Effect::Transcribe(wav));
            }
            HostEvent::Silence => self.silence(out),
            HostEvent::Unclear => self.unclear(out),
            HostEvent::Keyword { purpose: Purpose::Wake, .. } => {
                if self.phase != Phase::Waking { return; }
                out.push(Effect::Host(HostCmd::Beep));
                self.conversing = self.conversation && self.mode.advanced();
                self.misses = 0;
                self.listen(out);
            }
            HostEvent::Keyword { purpose: Purpose::Barge, phrase } => {
                if self.phase != Phase::Speaking || text::contains_phrase(&self.speaking, &phrase) { return; }
                self.interrupt(out);
                self.listen(out);
            }
            HostEvent::Spoke { .. } => {
                if self.phase != Phase::Speaking || !self.pending.is_empty() || self.synthesizing { return; }
                self.finish_speaking(out);
            }
            HostEvent::Stopped => {
                if self.phase == Phase::Listening { self.phase = Phase::Idle; }
            }
            HostEvent::Listening | HostEvent::Speaking => {}
            HostEvent::Error { kind, message } => self.host_error(out, kind, &message),
        }
    }

    /// The microphone opens for one phrase.
    fn listen(&mut self, out: &mut Vec<Effect>) {
        out.push(Effect::Host(HostCmd::Listen { capture: self.stt != Stt::Sapi }));
        self.phase = Phase::Listening;
    }

    /// Back to listening only for «Hola, Aether», when the user turned it on and nothing else is going on.
    fn resume_wake(&mut self, out: &mut Vec<Effect>) {
        let usable = self.unavailable.is_none() && self.probe.as_ref().is_some_and(|p| p.consent != "Deny" && p.microphones > 0);
        if self.wake && self.mode.advanced() && usable && self.phase == Phase::Idle && !self.awaiting {
            let phrases = text::WAKE_PHRASES.iter().map(|p| (*p).to_owned()).collect();
            out.push(Effect::Host(HostCmd::Keywords { phrases, purpose: Purpose::Wake }));
            self.phase = Phase::Waking;
        }
    }

    /// What follows a finished reply: the conversation listens again, otherwise the wake word resumes.
    fn after_reply(&mut self, out: &mut Vec<Effect>) {
        if self.conversing { self.listen(out); } else { self.resume_wake(out); }
    }

    /// What the user said, as text: dropped when it is the voice's own echo, run when it is a voice command, otherwise
    /// sent as the user's message. The phase is already `Idle`.
    fn deliver(&mut self, out: &mut Vec<Effect>, heard: &str) {
        let heard = heard.trim();
        if heard.is_empty() { return self.unclear(out); }
        if !self.last_spoken.is_empty() && text::is_echo(heard, &self.last_spoken) {
            self.conversing = false;
            notice(out, "Ignoré lo que parecía mi propia voz.");
            return self.resume_wake(out);
        }
        match text::command(heard) {
            Some(text::Command::StopListening) => {
                self.stop(out);
                notice(out, "Dejo de escuchar.");
            }
            Some(text::Command::Cancel) => {
                out.push(Effect::Out(Update::Cancel));
                self.conversing = false;
                notice(out, "Detenido.");
                self.resume_wake(out);
            }
            None => {
                out.push(Effect::Out(Update::Heard(heard.to_owned())));
                self.awaiting = true;
                self.misses = 0;
                self.last_spoken.clear();
                self.phase = Phase::Idle;
            }
        }
    }

    /// Nobody spoke, or only noise: a conversation ends, anything else just says so.
    fn silence(&mut self, out: &mut Vec<Effect>) {
        self.phase = Phase::Idle;
        if self.conversing {
            self.conversing = false;
            notice(out, "No te oí, así que dejo de escuchar. Pulsa F2 o di «Hola, Aether» para seguir.");
        } else {
            notice(out, "No oí nada. Pulsa F2 e inténtalo otra vez, o escribe tu mensaje.");
        }
        self.resume_wake(out);
    }

    /// Speech Windows made no words of: a conversation asks again twice, then gives up.
    fn unclear(&mut self, out: &mut Vec<Effect>) {
        self.phase = Phase::Idle;
        if self.conversing && self.misses < 2 {
            self.misses += 1;
            notice(out, "No te entendí; repítelo.");
            self.listen(out);
        } else {
            self.conversing = false;
            notice(out, "No te entendí. Pulsa F2 y repítelo, o escribe tu mensaje.");
            self.resume_wake(out);
        }
    }

    /// Why F2 cannot listen now, if it cannot. A machine that cannot hear remembers why (`unavailable`).
    fn refusal(&mut self) -> Option<String> {
        if self.mode == Mode::Off { return Some("La voz está apagada. Actívala con /voz economico o /voz avanzado.".into()); }
        if let Some(why) = &self.unavailable { return Some(why.clone()); }
        let Some(probe) = &self.probe else { return Some("La voz se está preparando; prueba en un momento.".into()) };
        if probe.consent == "Deny" {
            let why = "Windows no deja que Aether use el micrófono. Actívalo en Configuración > Privacidad y seguridad > Micrófono > permitir que las aplicaciones de escritorio accedan. Mientras tanto, escribe tu mensaje.".to_owned();
            self.unavailable = Some(why.clone());
            return Some(why);
        }
        if probe.microphones == 0 {
            let why = "No encuentro ningún micrófono activo. Conéctalo o actívalo en Configuración > Sistema > Sonido. Mientras tanto, escribe tu mensaje.".to_owned();
            self.unavailable = Some(why.clone());
            return Some(why);
        }
        if self.stt == Stt::Sapi && !probe.recognizers.iter().any(|r| r.to_lowercase().starts_with("es")) {
            return Some("Windows no tiene el reconocimiento de voz en español. Instala el paquete de voz en español en Configuración > Hora e idioma > Voz. Mientras tanto, escribe tu mensaje.".into());
        }
        if !self.stt_ready { return Some("Cargando el reconocimiento avanzado… Mientras tanto, escribe tu mensaje.".into()); }
        None
    }

    fn talk(&mut self, out: &mut Vec<Effect>) {
        match self.phase {
            Phase::Listening => out.push(Effect::Host(HostCmd::StopListen)),
            Phase::Transcribing => {}
            Phase::Speaking => {
                self.interrupt(out);
                self.listen(out);
            }
            Phase::Idle | Phase::Waking => {
                if let Some(why) = self.refusal() { return notice(out, why); }
                if self.phase == Phase::Waking { out.push(Effect::Host(HostCmd::CancelListen)); }
                self.conversing = self.conversation && self.mode.advanced();
                self.misses = 0;
                self.listen(out);
            }
        }
    }

    /// Reading stops at once: the speakers go quiet, the barge-in keywords are dropped, and what was being said becomes
    /// the echo to ignore. The phase is `Idle`.
    fn interrupt(&mut self, out: &mut Vec<Effect>) {
        out.push(Effect::Host(HostCmd::StopSpeaking));
        if self.mode.advanced() { out.push(Effect::Host(HostCmd::CancelListen)); }
        self.abandon_reply();
        self.last_spoken = std::mem::take(&mut self.speaking);
        self.phase = Phase::Idle;
    }

    /// What was being made of the reply is no longer wanted: a new generation, so its late pieces are dropped.
    fn abandon_reply(&mut self) {
        self.generation += 1;
        self.pending.clear();
        self.synthesizing = false;
    }

    fn stop(&mut self, out: &mut Vec<Effect>) {
        let barge = self.phase == Phase::Speaking && self.mode.advanced();
        if matches!(self.phase, Phase::Listening | Phase::Waking | Phase::Transcribing) || barge {
            out.push(Effect::Host(HostCmd::CancelListen));
        }
        if self.phase == Phase::Speaking {
            out.push(Effect::Host(HostCmd::StopSpeaking));
            self.last_spoken = std::mem::take(&mut self.speaking);
        }
        self.abandon_reply();
        self.conversing = false;
        self.wake = false;
        self.awaiting = false;
        self.phase = Phase::Idle;
    }

    fn speak(&mut self, out: &mut Vec<Effect>, reply: &str) {
        if self.mode == Mode::Off || self.muted { return; }
        let spoken = text::speakable(reply);
        if spoken.is_empty() { return; }
        match self.phase {
            Phase::Waking | Phase::Listening => out.push(Effect::Host(HostCmd::CancelListen)),
            Phase::Speaking => {
                out.push(Effect::Host(HostCmd::StopSpeaking));
            }
            Phase::Idle | Phase::Transcribing => {}
        }
        self.abandon_reply();
        self.phase = Phase::Speaking;
        self.speaking = spoken.clone();
        match self.tts {
            Tts::Sapi => out.push(Effect::Host(HostCmd::Speak { text: spoken, voice: self.sapi_voice.clone() })),
            Tts::Piper | Tts::Cloud => {
                self.pending = text::pieces(&spoken).into();
                if let Some(first) = self.pending.pop_front() {
                    out.push(Effect::Synthesize { gen: self.generation, text: first });
                    self.synthesizing = true;
                }
            }
        }
        if self.mode.advanced() {
            let phrases = text::STOP_PHRASES.iter().map(|p| (*p).to_owned()).collect();
            out.push(Effect::Host(HostCmd::Keywords { phrases, purpose: Purpose::Barge }));
        }
    }

    fn synthesized(&mut self, out: &mut Vec<Effect>, gen: u64, result: Result<Vec<u8>, String>) {
        // A piece of a reply that was replaced or stopped: it neither plays nor ends the current one.
        if gen != self.generation { return; }
        self.synthesizing = false;
        if self.phase != Phase::Speaking { return; }
        match result {
            Ok(wav) => {
                out.push(Effect::Host(HostCmd::Play { wav }));
                if let Some(next) = self.pending.pop_front() {
                    out.push(Effect::Synthesize { gen: self.generation, text: next });
                    self.synthesizing = true;
                }
            }
            Err(e) => {
                self.tts = Tts::Sapi;
                notice(out, format!("La voz natural falló ({e}); sigo con la voz de Windows."));
                let rest = self.pending.drain(..).collect::<Vec<_>>().join(" ");
                if rest.is_empty() {
                    // Nothing left to say, so no `Spoke` is due for it: the reply ends here.
                    self.finish_speaking(out);
                } else {
                    out.push(Effect::Host(HostCmd::Speak { text: rest, voice: self.sapi_voice.clone() }));
                }
            }
        }
    }

    /// The whole reply was read: the barge-in keywords are dropped and the next listening, if any, begins.
    fn finish_speaking(&mut self, out: &mut Vec<Effect>) {
        self.phase = Phase::Idle;
        self.last_spoken = std::mem::take(&mut self.speaking);
        if self.mode.advanced() { out.push(Effect::Host(HostCmd::CancelListen)); }
        if !self.awaiting { self.after_reply(out); }
    }

    fn mute(&mut self, out: &mut Vec<Effect>, on: bool) {
        self.muted = on;
        if on && self.phase == Phase::Speaking {
            self.interrupt(out);
            if !self.awaiting { self.after_reply(out); }
        }
        notice(out, if on { "Voz silenciada: las respuestas solo se escriben." } else { "Voz activada: leeré las respuestas." });
    }

    fn set_wake(&mut self, out: &mut Vec<Effect>, on: bool) {
        if on && !self.mode.advanced() {
            return notice(out, "La activación por «Hola, Aether» es del modo avanzado: /voz avanzado.");
        }
        self.wake = on;
        if on {
            self.resume_wake(out);
            notice(out, "Escucho solo «Hola, Aether», en este PC, hasta que digas o escribas que pare (Esc).");
        } else if self.phase == Phase::Waking {
            out.push(Effect::Host(HostCmd::CancelListen));
            self.phase = Phase::Idle;
        }
    }

    fn host_error(&mut self, out: &mut Vec<Effect>, kind: HostError, message: &str) {
        self.phase = Phase::Idle;
        self.conversing = false;
        self.abandon_reply();
        self.speaking.clear();
        let text = match kind {
            HostError::NoDevice => "No encuentro un micrófono o una salida de audio disponibles. Puedes seguir escribiendo.".to_owned(),
            HostError::Permission => "Windows no deja que Aether use el micrófono: revisa Configuración > Privacidad y seguridad > Micrófono. Puedes seguir escribiendo.".to_owned(),
            HostError::NoRecognizer => "Falta el reconocimiento de voz en español de Windows (Configuración > Hora e idioma > Voz). Puedes seguir escribiendo.".to_owned(),
            HostError::Recognizer => format!("El reconocimiento de voz falló ({message}). Puedes seguir escribiendo."),
            HostError::Synthesizer => format!("La voz de Windows falló ({message}). Puedes seguir escribiendo."),
            HostError::Host => format!("El servicio de voz de Windows no responde ({message}). Puedes seguir escribiendo."),
        };
        if matches!(kind, HostError::NoDevice | HostError::Permission) {
            self.unavailable = Some(text.clone());
            self.wake = false;
        }
        notice(out, text);
    }
}

fn notice(out: &mut Vec<Effect>, text: impl Into<String>) {
    out.push(Effect::Out(Update::Notice(text.into())));
}
