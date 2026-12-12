//! The voice at work: a thread runs `Machine` with the Windows host, Whisper, Piper or Gemini, and the chat talks to it
//! through `VoiceHandle`, never blocking. Dropping the handle ends the thread, the host and the Whisper server.

use super::machine::Input;
use super::{Indicator, Mode, Settings, Update};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;

/// What the chat holds of the voice.
pub(crate) struct VoiceHandle {
    inputs: Sender<Input>,
    updates: Receiver<Update>,
    indicator: Indicator,
    /// Set on drop: the thread ends at its next input (the drop sends one). The thread holds a sender of its own (the
    /// results of its workers come back as inputs), so the channel alone would never close.
    shutdown: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl VoiceHandle {
    /// The voice of `settings.mode`, its engines under `dir`. `None` for `Mode::Off`: nothing runs and nothing listens.
    pub(crate) fn start(settings: &Settings, dir: PathBuf) -> Option<Self> {
        if settings.mode == Mode::Off { return None; }
        let (inputs, input_rx) = channel();
        let (update_tx, updates) = channel();
        let indicator = Indicator { mode: settings.mode, ..Indicator::default() };
        let shutdown = Arc::new(AtomicBool::new(false));
        let (settings, feedback, stop) = (settings.clone(), inputs.clone(), shutdown.clone());
        let thread = std::thread::Builder::new()
            .name("aether-voice".into())
            .spawn(move || run(settings, dir, input_rx, feedback, update_tx, stop))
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
    /// The voice turn ended.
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
        // The stop closes the microphone and silences the voice; the thread then sees `shutdown` and ends, which drops
        // the host and the Whisper server.
        let _ = self.inputs.send(Input::Stop);
        if let Some(thread) = self.thread.take() { let _ = thread.join(); }
    }
}

/// The voice thread. Filled by T3 of odd/tasks/voz-windows.md (runtime part).
fn run(settings: Settings, dir: PathBuf, inputs: Receiver<Input>, feedback: Sender<Input>, updates: Sender<Update>, shutdown: Arc<AtomicBool>) {
    let _ = (settings, dir, feedback);
    let _ = updates.send(Update::Notice("La voz aún no está conectada en esta versión.".into()));
    while inputs.recv().is_ok() {
        if shutdown.load(Ordering::SeqCst) { break; }
    }
}
