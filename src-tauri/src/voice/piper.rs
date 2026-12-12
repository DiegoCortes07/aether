//! Piper: the natural local Spanish voice. One process per phrase (about 1 s including the model load); the raw samples
//! come back over the pipe and are wrapped as a WAV in memory.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use super::wav::{self, Pcm};

/// Windows process flag: no console window for the child.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The WAV of `text` spoken with `voice` (an `.onnx` with its `.onnx.json` beside it).
pub(crate) fn synthesize(piper: &Path, voice: &Path, text: &str) -> Result<Vec<u8>, String> {
    if !piper.is_file() { return Err(format!("no encontré Piper en {}.", piper.display())); }
    let mut config = voice.as_os_str().to_owned();
    config.push(".json");
    let json = std::fs::read_to_string(&config).map_err(|e| format!("no pude leer la configuración de la voz ({}): {e}", Path::new(&config).display()))?;
    let rate = sample_rate(&json)?;
    let mut command = Command::new(piper);
    command.arg("--model").arg(voice).arg("--output_raw").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    // espeak-ng-data is looked up next to the executable.
    if let Some(dir) = piper.parent().filter(|d| !d.as_os_str().is_empty()) { command.current_dir(dir); }
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    let mut child = command.spawn().map_err(|e| format!("no pude iniciar Piper ({}): {e}", piper.display()))?;
    let mut stdin = child.stdin.take().ok_or("Piper no abrió su entrada.")?;
    let mut stdout = child.stdout.take().ok_or("Piper no abrió su salida.")?;
    // Written from a thread so a long text cannot deadlock against the output pipe.
    let line = format!("{}\n", text.replace(['\r', '\n'], " "));
    let writer = std::thread::spawn(move || stdin.write_all(line.as_bytes()));
    let mut raw = Vec::new();
    let read = stdout.read_to_end(&mut raw);
    let status = child.wait().map_err(|e| format!("Piper no terminó: {e}"))?;
    let _ = writer.join();
    read.map_err(|e| format!("no pude leer el audio de Piper: {e}"))?;
    if !status.success() || raw.len() < 2 {
        return Err(format!("Piper no produjo audio ({status})."));
    }
    let samples = raw.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    Ok(wav::encode(&Pcm { rate, channels: 1, samples }))
}

/// `audio.sample_rate` of a Piper voice's JSON.
pub(crate) fn sample_rate(json: &str) -> Result<u32, String> {
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("configuración de voz no válida: {e}"))?;
    value["audio"]["sample_rate"].as_u64().filter(|r| *r > 0).and_then(|r| u32::try_from(r).ok())
        .ok_or_else(|| "la configuración de la voz no trae audio.sample_rate.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_rate_reads_the_audio_section() {
        assert_eq!(sample_rate(r#"{"audio":{"sample_rate":22050,"quality":"medium"},"num_speakers":1}"#), Ok(22050));
    }

    #[test]
    fn sample_rate_errors_when_absent_or_invalid() {
        assert!(sample_rate(r#"{"audio":{}}"#).unwrap_err().contains("sample_rate"));
        assert!(sample_rate(r#"{"audio":{"sample_rate":0}}"#).is_err());
        assert!(sample_rate("nope").is_err());
    }

    #[test]
    fn missing_piper_is_a_clear_error() {
        let err = synthesize(Path::new("no/such/piper.exe"), Path::new("no/voice.onnx"), "hola").unwrap_err();
        assert!(err.contains("Piper"), "{err}");
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "runs the real Piper installed under the voice folder"]
    fn real_piper_speaks_spanish_at_the_voice_rate() {
        let tools = crate::voice::Tools::find(&crate::voice::dir().unwrap());
        let (piper, voice) = (tools.piper.expect("piper"), tools.piper_voice.expect("voice"));
        let started = std::time::Instant::now();
        let bytes = synthesize(&piper, &voice, "Hola Diego, esto es una prueba.").unwrap();
        eprintln!("piper synthesis: {:?}", started.elapsed());
        let pcm = wav::decode(&bytes).unwrap();
        assert_eq!((pcm.rate, pcm.channels), (22050, 1));
        assert!(pcm.duration_ms() > 1000, "{} ms", pcm.duration_ms());
    }
}
