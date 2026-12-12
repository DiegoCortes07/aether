//! Spanish voice for the AETHER chat (docs/aether-voz.md): the user speaks, sees the transcription as the message and
//! hears the written reply. Voice is an adapter of the same text thread: the conversation engine never changes, and
//! recognition (speech to text) and synthesis (text to speech) are separate, swappable engines.
//!
//! - `Mode::Economico`: Windows' own offline speech (System.Speech): free, no download, push-to-talk.
//! - `Mode::Avanzado`: Whisper (whisper.cpp on the GPU) and a natural Piper voice, both local, with an optional
//!   continuous conversation, an optional «Hola, Aether» wake word and barge-in.
//! - `Mode::Nube`: Gemini, only with a typed consent and the user's own key; off by default.
//!
//! `machine` decides what every key, event and reply does, with no process or device; `runtime` runs it with the
//! Windows host (`host`), Whisper (`whisper`), Piper (`piper`) and Gemini (`gemini`). The microphone opens only on an
//! explicit act of the user (F2, or the wake word the user turned on this session), audio lives in memory only, and a
//! voice turn reaches the engine as voice, so it can never approve a protected action (`Aether::say_with`).

// Nothing outside this module uses the voice until the TUI wires it in (T4); remove this allow then.
#![allow(dead_code)]

pub(crate) mod gemini;
pub(crate) mod host;
pub(crate) mod machine;
pub(crate) mod piper;
pub(crate) mod runtime;
pub(crate) mod text;
pub(crate) mod wav;
pub(crate) mod whisper;

#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Where the voice keeps its settings and the local engines: `%LOCALAPPDATA%\agent-radar\voice` on Windows.
/// `AETHER_VOICE_DIR` replaces it (tests, a portable install).
pub(crate) fn dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("AETHER_VOICE_DIR").filter(|v| !v.is_empty()) { return Some(PathBuf::from(dir)); }
    #[cfg(windows)]
    { crate::platform_paths::windows_state_dir(std::env::var_os("LOCALAPPDATA")).map(|d| d.join("voice")) }
    #[cfg(not(windows))]
    { crate::platform_paths::unix_state_dir(&|name| std::env::var_os(name)).map(|d| d.join("voice")) }
}

/// Which engines the voice uses. `Off` is the default: no host runs and nothing listens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mode {
    #[default]
    Off,
    Economico,
    Avanzado,
    Nube,
}

impl Mode {
    /// The mode a word of `/voz` names, accents and synonyms included.
    pub(crate) fn parse(word: &str) -> Option<Self> {
        match text::normalize(word).as_str() {
            "off" | "apagar" | "apagada" | "apaga" | "desactivar" | "no" => Some(Self::Off),
            "economico" | "economica" | "basico" | "barato" | "casero" | "windows" => Some(Self::Economico),
            "avanzado" | "avanzada" | "calidad" | "alta calidad" | "local" | "whisper" => Some(Self::Avanzado),
            "nube" | "gemini" | "google" => Some(Self::Nube),
            _ => None,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Off => "apagada",
            Self::Economico => "económica (Windows)",
            Self::Avanzado => "avanzada (Whisper + Piper, local)",
            Self::Nube => "nube (Gemini)",
        }
    }

    /// Whether the mode has the conversation, wake word and barge-in of the high-quality voice.
    pub(crate) fn advanced(self) -> bool { matches!(self, Self::Avanzado | Self::Nube) }
}

/// What persists between runs. Never whether the microphone listens: each run starts with it closed (S6).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    pub(crate) mode: Mode,
    /// Advanced: after a spoken reply, listen again until a silence ends the conversation.
    pub(crate) conversation: bool,
    /// Replies are only written.
    pub(crate) muted: bool,
    /// The Windows voice of the economic mode (`Microsoft Helena Desktop`); `None`: the first Spanish one.
    pub(crate) sapi_voice: Option<String>,
    /// The user typed `/voz nube acepto`: audio and text may go to Google's Gemini API (S8).
    pub(crate) cloud_consent: bool,
}

const SETTINGS_FILE: &str = "settings.json";

impl Settings {
    /// The saved settings; the defaults when there are none or they cannot be read.
    pub(crate) fn load(dir: &Path) -> Self {
        std::fs::read(dir.join(SETTINGS_FILE)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    pub(crate) fn save(&self, dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(SETTINGS_FILE), json).map_err(|e| e.to_string())
    }
}

/// The local engines of the advanced mode found under the voice folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tools {
    pub(crate) whisper_server: Option<PathBuf>,
    pub(crate) whisper_model: Option<PathBuf>,
    pub(crate) piper: Option<PathBuf>,
    pub(crate) piper_voice: Option<PathBuf>,
}

impl Tools {
    /// What is under `dir`: `whisper/**/whisper-server`, `models/ggml-*.bin` (large-v3-turbo first),
    /// `piper/**/piper` and `models/*.onnx` with its `.onnx.json` (a Spanish one first).
    pub(crate) fn find(dir: &Path) -> Self {
        let exe = |name: &str| if cfg!(windows) { format!("{name}.exe") } else { name.to_owned() };
        let models: Vec<PathBuf> = std::fs::read_dir(dir.join("models")).into_iter().flatten().flatten().map(|e| e.path()).collect();
        let name_of = |p: &PathBuf| p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
        let mut ggml: Vec<&PathBuf> = models.iter().filter(|p| { let n = name_of(p); n.starts_with("ggml-") && n.ends_with(".bin") }).collect();
        ggml.sort_by_key(|p| (!name_of(p).contains("large-v3-turbo"), name_of(p)));
        let mut voices: Vec<&PathBuf> = models.iter().filter(|p| name_of(p).ends_with(".onnx") && p.with_extension("onnx.json").is_file()).collect();
        voices.sort_by_key(|p| (!name_of(p).starts_with("es_"), name_of(p)));
        Self {
            whisper_server: find_file(&dir.join("whisper"), &exe("whisper-server"), 3),
            whisper_model: ggml.first().map(|p| (*p).clone()),
            piper: find_file(&dir.join("piper"), &exe("piper"), 3),
            piper_voice: voices.first().map(|p| (*p).clone()),
        }
    }

    /// What the advanced mode lacks, in the user's words; empty when it has everything.
    pub(crate) fn missing(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.whisper_server.is_none() { out.push("whisper-server (whisper.cpp)"); }
        if self.whisper_model.is_none() { out.push("un modelo de Whisper (models/ggml-*.bin)"); }
        if self.piper.is_none() { out.push("Piper (piper/piper.exe)"); }
        if self.piper_voice.is_none() { out.push("una voz de Piper (models/*.onnx con su .onnx.json)"); }
        out
    }
}

/// The first file called `name` under `dir`, at most `depth` folders down.
fn find_file(dir: &Path, name: &str, depth: usize) -> Option<PathBuf> {
    let here = dir.join(name);
    if here.is_file() { return Some(here); }
    if depth == 0 { return None; }
    let mut subdirs: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    subdirs.sort();
    subdirs.iter().find_map(|sub| find_file(sub, name, depth - 1))
}

/// What the voice is doing, as the chat shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Status {
    /// The host and the engines are starting.
    #[default]
    Starting,
    /// Ready; the microphone is closed.
    Ready,
    /// Listening only for «Hola, Aether», locally.
    Waking,
    /// The microphone is open for the user's message.
    Listening,
    Transcribing,
    Speaking,
    /// It cannot listen (no microphone, permission, engine); the notice said why.
    Unavailable,
}

/// The voice line of the chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Indicator {
    pub(crate) mode: Mode,
    pub(crate) status: Status,
    pub(crate) muted: bool,
    pub(crate) conversing: bool,
    pub(crate) wake: bool,
}

impl Indicator {
    /// What the chat shows of the voice, with the keys that act on it; `None` when the voice is off.
    pub(crate) fn label(&self) -> Option<String> {
        if self.mode == Mode::Off { return None; }
        let state = match self.status {
            Status::Starting => "preparando la voz…".to_owned(),
            Status::Ready => "voz lista · F2 para hablar".to_owned(),
            Status::Waking => "atenta a «Hola, Aether» · F2 para hablar · Esc apaga".to_owned(),
            Status::Listening => "● ESCUCHANDO · F2 envía · Esc cancela".to_owned(),
            Status::Transcribing => "transcribiendo…".to_owned(),
            Status::Speaking => "hablando · F2 o «Aether, para» interrumpe · Esc calla".to_owned(),
            Status::Unavailable => "voz no disponible · /voz para ver por qué".to_owned(),
        };
        let mut extras = Vec::new();
        if self.muted { extras.push("silenciada"); }
        if self.conversing { extras.push("conversación"); }
        let extras = if extras.is_empty() { String::new() } else { format!(" · {}", extras.join(" · ")) };
        Some(format!("🎙 {state}{extras}"))
    }
}

/// What the voice tells the chat.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Update {
    Indicator(Indicator),
    /// What the user said: sent as a voice message.
    Heard(String),
    /// A line for the conversation (an error, the reason it stopped).
    Notice(String),
    /// «para» was said: stop the turn in course.
    Cancel,
}
