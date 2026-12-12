//! The voice at work: a thread runs `Machine` with the Windows host, Whisper, Piper or Gemini, and the chat talks to it
//! through `VoiceHandle`, never blocking. Dropping the handle ends the thread, the host and the Whisper server.

use super::gemini::Gemini;
use super::host::Host;
use super::machine::{Effect, HostCmd, HostError, HostEvent, Input, Machine, Stt, Tts};
use super::whisper::WhisperServer;
use super::{piper, Indicator, Mode, Settings, Tools, Update};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};

/// What only the tests add to a run: a WAV the host listens to instead of the microphone. Nothing in production.
#[cfg(test)]
type Seam = Option<PathBuf>;
#[cfg(not(test))]
type Seam = ();

/// What the chat holds of the voice.
pub(crate) struct VoiceHandle {
    inputs: Sender<Input>,
    updates: Receiver<Update>,
    indicator: Indicator,
    /// Set on drop: the thread ends at its next input (the drop sends one). The thread holds a sender of its own (the
    /// results of its workers come back as inputs), so the channel alone would never close.
    shutdown: Arc<AtomicBool>,
    /// The voice thread; `None` when detached or after drop.
    thread: Option<std::thread::JoinHandle<()>>,
}

impl VoiceHandle {
    /// The voice of `settings.mode`, its engines under `dir`. `None` for `Mode::Off`: nothing runs and nothing listens.
    pub(crate) fn start(settings: &Settings, dir: PathBuf) -> Option<Self> { Self::spawn(settings, dir, Seam::default()) }

    /// Like `start`, but the host listens to `input_wav` instead of the microphone (and never opens it for keywords).
    #[cfg(test)]
    pub(crate) fn start_with_input(settings: &Settings, dir: PathBuf, input_wav: PathBuf) -> Option<Self> {
        Self::spawn(settings, dir, Some(input_wav))
    }

    fn spawn(settings: &Settings, dir: PathBuf, seam: Seam) -> Option<Self> {
        if settings.mode == Mode::Off { return None; }
        let (inputs, input_rx) = channel();
        let (update_tx, updates) = channel();
        let indicator = Indicator { mode: settings.mode, ..Indicator::default() };
        let shutdown = Arc::new(AtomicBool::new(false));
        let (settings, feedback, stop) = (settings.clone(), inputs.clone(), shutdown.clone());
        let thread = std::thread::Builder::new()
            .name("aether-voice".into())
            .spawn(move || run(settings, dir, input_rx, feedback, update_tx, stop, seam))
            .ok()?;
        Some(Self { inputs, updates, indicator, shutdown, thread: Some(thread) })
    }

    /// A handle with no thread behind it: the test sends the updates the voice would send and reads what the chat told
    /// it.
    #[cfg(test)]
    pub(crate) fn detached(mode: Mode) -> (Self, Sender<Update>, Receiver<Input>) {
        let (inputs, input_rx) = channel();
        let (update_tx, updates) = channel();
        let indicator = Indicator { mode, ..Indicator::default() };
        (Self { inputs, updates, indicator, shutdown: Arc::new(AtomicBool::new(false)), thread: None }, update_tx, input_rx)
    }

    /// F2.
    pub(crate) fn talk(&self) { self.send(Input::Talk); }
    /// Esc, `/voz detener`.
    pub(crate) fn stop(&self) { self.send(Input::Stop); }
    /// The final reply of a voice turn.
    pub(crate) fn speak(&self, text: &str) { self.send(Input::Speak(text.to_owned())); }
    /// The voice turn ended (after its `Speak`, if any): a conversation may listen again.
    pub(crate) fn turn_ended(&self) { self.send(Input::TurnEnded); }
    pub(crate) fn mute(&self, on: bool) { self.send(Input::Mute(on)); }
    pub(crate) fn wake(&self, on: bool) { self.send(Input::Wake(on)); }
    pub(crate) fn conversation(&self, on: bool) { self.send(Input::Conversation(on)); }

    /// What the voice said since the last call; the last indicator is also kept for `indicator`.
    pub(crate) fn poll(&mut self) -> Vec<Update> {
        let mut out = Vec::new();
        loop {
            match self.updates.try_recv() {
                Ok(update) => {
                    if let Update::Indicator(indicator) = &update { self.indicator = *indicator; }
                    out.push(update);
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        out
    }

    /// What the chat shows of the voice now.
    pub(crate) fn indicator(&self) -> Indicator { self.indicator }

    /// Whether the microphone is open or the voice is speaking: Esc then belongs to the voice.
    pub(crate) fn busy(&self) -> bool {
        use super::Status::{Listening, Speaking, Transcribing, Waking};
        matches!(self.indicator.status, Listening | Speaking | Transcribing | Waking)
    }

    fn send(&self, input: Input) { let _ = self.inputs.send(input); }
}

impl Drop for VoiceHandle {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        // Never joined: this runs on the UI thread, and the voice thread may be starting Whisper (up to 60 s) or
        // waiting for the host to quit (up to 1.5 s). The Stop wakes it; it sees `shutdown`, ends, and drops the host
        // and the Whisper server by itself.
        let _ = self.inputs.send(Input::Stop);
        drop(self.thread.take());
    }
}

/// What to do about the engines of a mode.
#[derive(Debug, PartialEq)]
pub(crate) enum Plan {
    /// Tell the machine now (`None`: Windows' own engines, which need nothing).
    Ready(Option<Input>),
    /// Start Whisper in the background; `whisper_loaded` says what the machine is told after.
    LoadWhisper,
}

/// Windows' own voice in place of an engine that is not available, with the reason.
fn fallback(notice: String) -> Input { Input::Engines { stt: Some(Stt::Sapi), tts: Some(Tts::Sapi), notice: Some(notice) } }

/// The engines `mode` needs given what is installed under `dir` and whether the cloud may be used (`Err`: why not).
pub(crate) fn engines_for(mode: Mode, tools: &Tools, dir: &Path, cloud: &Result<(), String>) -> Plan {
    match mode {
        Mode::Off | Mode::Economico => Plan::Ready(None),
        Mode::Avanzado => {
            let missing = tools.missing();
            if missing.is_empty() { return Plan::LoadWhisper; }
            Plan::Ready(Some(fallback(format!("Falta {} en {}; uso la voz de Windows mientras tanto.", missing.join(", "), dir.display()))))
        }
        Mode::Nube => Plan::Ready(Some(match cloud {
            Ok(()) => Input::Engines { stt: Some(Stt::Cloud), tts: Some(Tts::Cloud), notice: None },
            Err(why) => fallback(why.clone()),
        })),
    }
}

/// What the machine is told once the Whisper server started (or not).
pub(crate) fn whisper_loaded(tools: &Tools, started: Result<(), String>) -> Input {
    match started {
        Ok(()) => {
            let piper = tools.piper.is_some() && tools.piper_voice.is_some();
            Input::Engines { stt: Some(Stt::Whisper), tts: Some(if piper { Tts::Piper } else { Tts::Sapi }), notice: Some("Reconocimiento avanzado listo.".into()) }
        }
        Err(why) => fallback(format!("No pude iniciar el reconocimiento avanzado ({why}); uso la voz de Windows mientras tanto.")),
    }
}

/// The indicator update when it differs from the last one sent.
fn indicator_change(last: &mut Indicator, now: Indicator) -> Option<Update> {
    if *last == now { return None; }
    *last = now;
    Some(Update::Indicator(now))
}

/// Everything the voice thread owns.
struct Runtime {
    machine: Machine,
    host: Option<Host>,
    last: Indicator,
    updates: Sender<Update>,
    feedback: Sender<Input>,
    tools: Tools,
    whisper: Arc<Mutex<Option<Arc<WhisperServer>>>>,
    gemini: Option<Arc<Gemini>>,
    seam: Seam,
}

impl Runtime {
    /// One input and everything it sets off, in order; a failed host command is one more input.
    fn handle(&mut self, input: Input) {
        let mut queue = VecDeque::from([input]);
        while let Some(input) = queue.pop_front() {
            for effect in self.machine.step(input) {
                match effect {
                    Effect::Host(cmd) => {
                        if let Err(message) = self.send(&cmd) {
                            queue.push_back(Input::Host(HostEvent::Error { kind: HostError::Host, message }));
                        }
                    }
                    Effect::Transcribe(wav) => self.transcribe(wav),
                    Effect::Synthesize { gen, text } => self.synthesize(gen, text),
                    Effect::Out(update) => { let _ = self.updates.send(update); }
                }
            }
            if let Some(update) = indicator_change(&mut self.last, self.machine.indicator()) { let _ = self.updates.send(update); }
        }
    }

    fn send(&mut self, cmd: &HostCmd) -> Result<(), String> {
        // Without a host the start already told the user; nothing is left to say.
        let Some(host) = self.host.as_mut() else { return Ok(()) };
        #[cfg(test)]
        if let Some(wav) = &self.seam {
            return match cmd {
                // The microphone stays closed in tests: no keyword listening.
                HostCmd::Keywords { .. } => Ok(()),
                HostCmd::Listen { .. } => host.send_raw(&with_input_wav(&super::host::encode(cmd), wav)),
                _ => host.send(cmd),
            };
        }
        #[cfg(not(test))]
        let _ = &self.seam;
        host.send(cmd)
    }

    fn transcribe(&self, wav: Vec<u8>) {
        let feedback = self.feedback.clone();
        let (stt, whisper, gemini) = (self.machine.stt, self.whisper.lock().ok().and_then(|g| g.clone()), self.gemini.clone());
        std::thread::spawn(move || {
            let result = match (stt, whisper, gemini) {
                (Stt::Whisper, Some(server), _) => server.transcribe(&wav),
                (Stt::Cloud, _, Some(gemini)) => gemini.transcribe(&wav),
                _ => Err("no hay un motor de reconocimiento disponible".to_owned()),
            };
            let _ = feedback.send(Input::Transcribed(result));
        });
    }

    fn synthesize(&self, gen: u64, text: String) {
        let feedback = self.feedback.clone();
        let (tts, tools, gemini) = (self.machine.tts, self.tools.clone(), self.gemini.clone());
        std::thread::spawn(move || {
            let result = match (tts, tools.piper, tools.piper_voice, gemini) {
                (Tts::Piper, Some(exe), Some(voice), _) => piper::synthesize(&exe, &voice, &text),
                (Tts::Cloud, _, _, Some(gemini)) => gemini.synthesize(&text),
                _ => Err("no hay una voz natural disponible".to_owned()),
            };
            let _ = feedback.send(Input::Synthesized { gen, result });
        });
    }
}

/// `line` (a `listen` command) with the WAV the host should hear.
#[cfg(test)]
fn with_input_wav(line: &str, wav: &Path) -> String {
    let mut value: serde_json::Value = serde_json::from_str(line).unwrap_or_default();
    value["input_wav"] = serde_json::json!(wav);
    value.to_string()
}

/// The voice thread: the machine, the host and the engines, until `shutdown` or the end of the channel.
fn run(settings: Settings, dir: PathBuf, inputs: Receiver<Input>, feedback: Sender<Input>, updates: Sender<Update>, shutdown: Arc<AtomicBool>, seam: Seam) {
    let machine = Machine::new(settings.mode, &settings);
    let last = machine.indicator();
    let _ = updates.send(Update::Indicator(last));

    // The host's events join the machine's own inputs.
    let (host_tx, host_rx) = channel();
    let forward = feedback.clone();
    std::thread::spawn(move || {
        for event in host_rx { if forward.send(Input::Host(event)).is_err() { break; } }
    });
    let host = match Host::start(host_tx) {
        Ok(host) => Some(host),
        Err(message) => {
            let _ = feedback.send(Input::Host(HostEvent::Error { kind: HostError::Host, message }));
            None
        }
    };

    let tools = if settings.mode == Mode::Avanzado { Tools::find(&dir) } else { Tools::default() };
    let gemini = if settings.mode == Mode::Nube { Some(Gemini::from_env(settings.cloud_consent)) } else { None };
    let cloud = match &gemini { Some(Err(why)) => Err(why.clone()), _ => Ok(()) };
    let whisper = Arc::new(Mutex::new(None));
    match engines_for(settings.mode, &tools, &dir, &cloud) {
        Plan::Ready(Some(input)) => { let _ = feedback.send(input); }
        Plan::Ready(None) => {}
        Plan::LoadWhisper => {
            if let (Some(exe), Some(model)) = (tools.whisper_server.clone(), tools.whisper_model.clone()) {
                let (slot, feedback, tools) = (Arc::clone(&whisper), feedback.clone(), tools.clone());
                // Seconds to load the model onto the GPU: not on the voice thread, which keeps serving F2 and Esc.
                std::thread::spawn(move || {
                    let started = WhisperServer::start(&exe, &model).map(|server| {
                        if let Ok(mut slot) = slot.lock() { *slot = Some(Arc::new(server)); }
                    });
                    let _ = feedback.send(whisper_loaded(&tools, started));
                });
            }
        }
    }

    let gemini = gemini.and_then(Result::ok).map(Arc::new);
    let mut runtime = Runtime { machine, host, last, updates, feedback, tools, whisper, gemini, seam };
    while let Ok(input) = inputs.recv() {
        if shutdown.load(Ordering::SeqCst) { break; }
        runtime.handle(input);
    }
    // Dropping the runtime drops the host (it quits PowerShell) and the Whisper server (it kills the process).
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
