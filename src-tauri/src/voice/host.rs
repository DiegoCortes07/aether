//! The Windows speech host: `host.ps1` (Windows PowerShell with System.Speech) run as a child process that speaks
//! JSON lines over its pipes. `encode`/`decode` are the wire format, `Host` is the process. Audio crosses the pipe as
//! base64 and never touches a file (S7).

use super::machine::{HostCmd, HostError, HostEvent, Probe, Purpose};
use super::{text, wav};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The host script. Windows PowerShell 5.1 only: `pwsh` does not ship System.Speech.
const SCRIPT: &str = include_str!("host.ps1");

/// How long the user may stay silent before a phrase, and how long a silence ends it (milliseconds).
const INITIAL_SILENCE_MS: u32 = 8000;
const END_SILENCE_MS: u32 = 900;
/// The silence that ends a phrase in a control session: shorter, because the screen is waiting for it. The urgent words
/// heard among the phrases wait as long: Microsoft does not say whether the engine takes dictation for complete input, and
/// a shorter limit for that could cut a phrase at every breath.
const CONTROL_END_SILENCE_MS: u32 = 600;
/// The silence that ends a keyword, and one that could still grow into a longer phrase («Aether…, para»).
const KEYWORD_END_SILENCE_MS: u32 = 200;
const KEYWORD_HALF_SAID_MS: u32 = 500;
/// Keywords below this recognizer confidence are ignored, so a «hola» in a conversation does not wake the voice.
const KEYWORD_CONFIDENCE: f64 = 0.6;

/// One JSON line (without the newline) for a command.
pub(crate) fn encode(cmd: &HostCmd) -> String {
    let value = match cmd {
        HostCmd::Listen { capture } => json!({"cmd": "listen", "capture": capture, "initial_ms": INITIAL_SILENCE_MS, "end_ms": END_SILENCE_MS}),
        HostCmd::Keywords { phrases, purpose } => {
            let purpose = match purpose { Purpose::Wake => "wake", Purpose::Barge => "barge", Purpose::Control => "control" };
            json!({"cmd": "keywords", "phrases": phrases, "purpose": purpose, "min_confidence": KEYWORD_CONFIDENCE,
                "end_ms": KEYWORD_END_SILENCE_MS, "ambiguous_ms": KEYWORD_HALF_SAID_MS})
        }
        HostCmd::Attend { capture } => json!({"cmd": "attend", "capture": capture, "phrases": text::URGENT_PHRASES, "purpose": "control",
            "min_confidence": KEYWORD_CONFIDENCE, "end_ms": CONTROL_END_SILENCE_MS}),
        HostCmd::StopListen => json!({"cmd": "stop_listen"}),
        HostCmd::CancelListen => json!({"cmd": "cancel_listen"}),
        HostCmd::Speak { text, voice } => json!({"cmd": "speak", "text": text, "voice": voice}),
        HostCmd::Play { wav } => json!({"cmd": "play", "wav": wav::base64(wav)}),
        HostCmd::StopSpeaking => json!({"cmd": "stop_speaking"}),
        HostCmd::Beep => json!({"cmd": "beep"}),
    };
    value.to_string()
}

/// The event of one line the host wrote; `None` for anything unknown or malformed.
pub(crate) fn decode(line: &str) -> Option<HostEvent> {
    let value: Value = serde_json::from_str(line.trim()).ok()?;
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_string);
    let purpose = || match value.get("purpose").and_then(Value::as_str)? {
        "wake" => Some(Purpose::Wake),
        "barge" => Some(Purpose::Barge),
        "control" => Some(Purpose::Control),
        _ => None,
    };
    Some(match value.get("ev")?.as_str()? {
        "ready" => {
            let strings = |key: &str| -> Vec<String> {
                value.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect()
            };
            let voices = value.get("voices").and_then(Value::as_array).into_iter().flatten()
                .filter_map(|v| {
                    let pair = v.as_array()?;
                    Some((pair.first()?.as_str()?.to_string(), pair.get(1)?.as_str()?.to_string()))
                })
                .collect();
            HostEvent::Ready(Probe {
                recognizers: strings("recognizers"),
                voices,
                microphones: value.get("microphones").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0),
                consent: text("consent").unwrap_or_default(),
            })
        }
        "listening" => HostEvent::Listening,
        "heard" => HostEvent::Heard { text: text("text")?, confidence: value.get("confidence").and_then(Value::as_f64).unwrap_or(0.0) as f32 },
        "unclear" => HostEvent::Unclear,
        "audio" => HostEvent::Audio(wav::unbase64(&text("wav")?).ok()?),
        "silence" => HostEvent::Silence,
        "keyword" => HostEvent::Keyword { phrase: text("phrase")?, purpose: purpose()? },
        "stopped" => HostEvent::Stopped,
        "speaking" => HostEvent::Speaking,
        "spoke" => HostEvent::Spoke { cancelled: value.get("cancelled").and_then(Value::as_bool).unwrap_or(false) },
        "error" => HostEvent::Error { kind: error_kind(&text("kind")?)?, message: text("message").unwrap_or_default() },
        _ => return None,
    })
}

fn error_kind(kind: &str) -> Option<HostError> {
    Some(match kind {
        "no_device" => HostError::NoDevice,
        "permission" => HostError::Permission,
        "no_recognizer" => HostError::NoRecognizer,
        "recognizer" => HostError::Recognizer,
        "synthesizer" => HostError::Synthesizer,
        "host" => HostError::Host,
        _ => return None,
    })
}

/// The running host process. Dropping it asks the script to quit and kills it if it does not, so no PowerShell outlives
/// the voice.
pub(crate) struct Host {
    child: Child,
    stdin: Option<ChildStdin>,
    /// Set before an intentional shutdown so the reader does not report the host's death as a failure.
    closing: Arc<AtomicBool>,
}

impl Host {
    /// Starts the host; its events arrive on `events`, and a single `Error{Host}` ends them if the process dies.
    pub(crate) fn start(events: Sender<HostEvent>) -> Result<Host, String> {
        #[cfg(not(windows))]
        {
            let _ = events;
            Err("La voz necesita Windows".to_string())
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            /// No console window flashes over the TUI.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            // The script travels in an environment variable, not on stdin (which carries the commands) nor in
            // `-EncodedCommand` (its UTF-16 base64 would near the 32 K command-line limit).
            let mut child = Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", "& ([scriptblock]::Create($env:AETHER_VOICE_HOST_SCRIPT))"])
                .env("AETHER_VOICE_HOST_SCRIPT", SCRIPT)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| format!("No pude iniciar PowerShell: {e}"))?;
            let stdin = child.stdin.take();
            let stdout = child.stdout.take().ok_or("PowerShell no abrió su salida")?;
            let closing = Arc::new(AtomicBool::new(false));
            let flag = Arc::clone(&closing);
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut buf = Vec::new();
                loop {
                    buf.clear();
                    match reader.read_until(b'\n', &mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            if let Some(event) = decode(&String::from_utf8_lossy(&buf)) {
                                if events.send(event).is_err() { return; }
                            }
                        }
                    }
                }
                if !flag.load(Ordering::SeqCst) {
                    let _ = events.send(HostEvent::Error { kind: HostError::Host, message: "El servicio de voz de Windows se cerró.".into() });
                }
            });
            Ok(Host { child, stdin, closing })
        }
    }

    pub(crate) fn send(&mut self, cmd: &HostCmd) -> Result<(), String> { self.send_raw(&encode(cmd)) }

    /// One line as it is; the tests use it for the `input_wav` of `listen`, which no `HostCmd` carries.
    pub(crate) fn send_raw(&mut self, line: &str) -> Result<(), String> {
        let stdin = self.stdin.as_mut().ok_or("El servicio de voz está cerrado")?;
        writeln!(stdin, "{line}").and_then(|()| stdin.flush()).map_err(|e| format!("No pude hablar con el servicio de voz: {e}"))
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::SeqCst);
        let _ = self.send_raw(r#"{"cmd":"quit"}"#);
        // Closing stdin is the host's other way to know it should exit.
        self.stdin = None;
        let deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < deadline {
            if matches!(self.child.try_wait(), Ok(Some(_))) { return; }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
