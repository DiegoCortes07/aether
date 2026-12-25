use super::*;
use serde_json::{json, Value};

fn enc(cmd: HostCmd) -> Value { serde_json::from_str(&encode(&cmd)).unwrap() }

#[test]
fn encodes_every_command_as_one_json_line() {
    let line = encode(&HostCmd::StopListen);
    assert!(!line.contains('\n'));
    assert_eq!(enc(HostCmd::Listen { capture: true }), json!({"cmd":"listen","capture":true,"initial_ms":8000,"end_ms":900}));
    assert_eq!(enc(HostCmd::Listen { capture: false })["capture"], json!(false));
    assert_eq!(
        enc(HostCmd::Keywords { phrases: vec!["hola éter".into()], purpose: Purpose::Wake }),
        json!({"cmd":"keywords","phrases":["hola éter"],"purpose":"wake","min_confidence":0.6,"end_ms":200,"ambiguous_ms":500})
    );
    assert_eq!(enc(HostCmd::Keywords { phrases: vec![], purpose: Purpose::Barge })["purpose"], json!("barge"));
    assert_eq!(enc(HostCmd::StopListen), json!({"cmd":"stop_listen"}));
    assert_eq!(enc(HostCmd::CancelListen), json!({"cmd":"cancel_listen"}));
    assert_eq!(enc(HostCmd::Speak { text: "Hola\nmundo «ñ»".into(), voice: None }), json!({"cmd":"speak","text":"Hola\nmundo «ñ»","voice":null}));
    assert_eq!(enc(HostCmd::Speak { text: "x".into(), voice: Some("Helena".into()) })["voice"], json!("Helena"));
    assert_eq!(enc(HostCmd::Play { wav: vec![1, 2, 3, 4] }), json!({"cmd":"play","wav":"AQIDBA=="}));
    assert_eq!(enc(HostCmd::StopSpeaking), json!({"cmd":"stop_speaking"}));
    assert_eq!(enc(HostCmd::Beep), json!({"cmd":"beep"}));
    assert!(!encode(&HostCmd::Speak { text: "a\nb".into(), voice: None }).contains('\n'));
}

#[test]
fn a_control_session_listens_for_phrases_and_urgent_words_with_a_shorter_silence() {
    let line = enc(HostCmd::Attend { capture: true });
    assert_eq!((&line["cmd"], &line["capture"], &line["purpose"], &line["end_ms"]), (&json!("attend"), &json!(true), &json!("control"), &json!(600)));
    assert_eq!(line["phrases"], json!(text::URGENT_PHRASES));
    assert_eq!(line["initial_ms"], Value::Null, "nobody has to speak for it to stay open");
    assert_eq!(decode(r#"{"ev":"keyword","phrase":"para","purpose":"control"}"#), Some(HostEvent::Keyword { phrase: "para".into(), purpose: Purpose::Control }));
}

#[test]
fn the_script_is_ascii_and_fits_in_an_environment_variable() {
    assert!(SCRIPT.is_ascii());
    assert!(SCRIPT.len() < 32_000, "{}", SCRIPT.len());
}

#[test]
fn decodes_every_event() {
    let ready = decode(r#"{"ev":"ready","recognizers":["es-ES"],"voices":[["Helena","es-ES"],["Zira","en-US"]],"microphones":2,"consent":"Deny"}"#);
    assert_eq!(
        ready,
        Some(HostEvent::Ready(Probe {
            recognizers: vec!["es-ES".into()],
            voices: vec![("Helena".into(), "es-ES".into()), ("Zira".into(), "en-US".into())],
            microphones: 2,
            consent: "Deny".into(),
        }))
    );
    assert_eq!(decode(r#"{"ev":"ready","recognizers":[],"voices":[],"microphones":0,"consent":""}"#), Some(HostEvent::Ready(Probe::default())));
    assert_eq!(decode(r#"{"ev":"listening"}"#), Some(HostEvent::Listening));
    assert_eq!(decode(r#"{"ev":"heard","text":"hola éter","confidence":0.75}"#), Some(HostEvent::Heard { text: "hola éter".into(), confidence: 0.75 }));
    assert_eq!(decode(r#"{"ev":"unclear"}"#), Some(HostEvent::Unclear));
    assert_eq!(decode(r#"{"ev":"audio","wav":"AQIDBA=="}"#), Some(HostEvent::Audio(vec![1, 2, 3, 4])));
    assert_eq!(decode(r#"{"ev":"silence"}"#), Some(HostEvent::Silence));
    assert_eq!(
        decode(r#"{"ev":"keyword","phrase":"hola éter","purpose":"wake"}"#),
        Some(HostEvent::Keyword { phrase: "hola éter".into(), purpose: Purpose::Wake })
    );
    assert_eq!(decode(r#"{"ev":"keyword","phrase":"para","purpose":"barge"}"#), Some(HostEvent::Keyword { phrase: "para".into(), purpose: Purpose::Barge }));
    assert_eq!(decode(r#"{"ev":"stopped"}"#), Some(HostEvent::Stopped));
    assert_eq!(decode(r#"{"ev":"speaking"}"#), Some(HostEvent::Speaking));
    assert_eq!(decode(r#"{"ev":"spoke","cancelled":true}"#), Some(HostEvent::Spoke { cancelled: true }));
    assert_eq!(decode(r#"{"ev":"spoke","cancelled":false}"#), Some(HostEvent::Spoke { cancelled: false }));
}

#[test]
fn decodes_every_error_kind() {
    for (kind, expected) in [
        ("no_device", HostError::NoDevice),
        ("permission", HostError::Permission),
        ("no_recognizer", HostError::NoRecognizer),
        ("recognizer", HostError::Recognizer),
        ("synthesizer", HostError::Synthesizer),
        ("host", HostError::Host),
    ] {
        let line = format!(r#"{{"ev":"error","kind":"{kind}","message":"falló"}}"#);
        assert_eq!(decode(&line), Some(HostEvent::Error { kind: expected, message: "falló".into() }));
    }
}

#[test]
fn ignores_unknown_or_malformed_lines() {
    for line in [
        "",
        "   ",
        "not json",
        "[1,2]",
        r#"{"ev":"mystery"}"#,
        r#"{"no":"ev"}"#,
        r#"{"ev":"heard"}"#,
        r#"{"ev":"audio","wav":"@@@"}"#,
        r#"{"ev":"keyword","phrase":"x","purpose":"other"}"#,
        r#"{"ev":"error","kind":"weird","message":"x"}"#,
    ] {
        assert_eq!(decode(line), None, "{line:?}");
    }
}

#[test]
fn decodes_a_line_with_a_trailing_carriage_return() {
    assert_eq!(decode("{\"ev\":\"listening\"}\r"), Some(HostEvent::Listening));
}

#[cfg(not(windows))]
#[test]
fn the_host_needs_windows_elsewhere() {
    let (tx, _rx) = std::sync::mpsc::channel();
    assert_eq!(Host::start(tx).err().as_deref(), Some("La voz necesita Windows"));
}

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::voice::text::normalize;
    use crate::voice::wav;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::mpsc::{channel, Receiver};
    use std::time::{Duration, Instant};

    /// Waits for the first event `pick` accepts; fails the test after `secs`.
    fn wait<T>(rx: &Receiver<HostEvent>, secs: u64, mut pick: impl FnMut(&HostEvent) -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(secs);
        let mut seen = Vec::new();
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            match rx.recv_timeout(left) {
                Ok(ev) => match pick(&ev) {
                    Some(v) => return v,
                    None => seen.push(ev),
                },
                Err(_) => break,
            }
        }
        panic!("no expected event within {secs}s; saw {seen:?}");
    }

    fn start() -> (Host, Receiver<HostEvent>, Probe) {
        let (tx, rx) = channel();
        let host = Host::start(tx).expect("host starts");
        let probe = wait(&rx, 60, |e| if let HostEvent::Ready(p) = e { Some(p.clone()) } else { None });
        (host, rx, probe)
    }

    /// Synthesizes `text` with the first Spanish voice into a 16 kHz mono 16-bit WAV in a fresh temp folder.
    fn speech_wav(name: &str, text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("aether-host-test-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("phrase.wav");
        let quote = |s: &str| s.replace('\'', "''");
        let script = format!(
            "Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
             $v = $s.GetInstalledVoices() | Where-Object {{ $_.VoiceInfo.Culture.Name -like 'es-*' }} | Select-Object -First 1; \
             $s.SelectVoice($v.VoiceInfo.Name); \
             $f = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono); \
             $s.SetOutputToWaveFile('{}', $f); $s.Speak('{}'); $s.Dispose()",
            quote(&wav.to_string_lossy()),
            quote(text)
        );
        let out = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encoded(&script)])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        wav
    }

    /// `-EncodedCommand` takes base64 of UTF-16LE, which keeps the accents of the phrase intact.
    fn encoded(script: &str) -> String {
        let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
        wav::base64(&bytes)
    }

    fn listen_line(capture: bool, wav: &Path) -> String {
        json!({"cmd":"listen","capture":capture,"initial_ms":8000,"end_ms":900,"input_wav":wav}).to_string()
    }

    fn cleanup(wav: &Path) { let _ = std::fs::remove_dir_all(wav.parent().unwrap()); }

    const PHRASE: &str = "Buenos días, quiero abrir el proyecto de música";

    fn shared_words(heard: &str) -> usize {
        let heard = normalize(heard);
        normalize(PHRASE).split_whitespace().filter(|w| heard.split_whitespace().any(|h| h == *w)).count()
    }

    #[test]
    #[ignore = "needs Windows speech; run: cargo test --lib voice::host -- --ignored"]
    fn reports_a_spanish_recognizer_and_voice_first() {
        let (_host, _rx, probe) = start();
        eprintln!("probe: {probe:?}");
        assert!(probe.recognizers.iter().any(|r| r.starts_with("es")), "{probe:?}");
        assert!(probe.voices.iter().any(|(_, c)| c.starts_with("es")), "{probe:?}");
        assert!(["Allow", "Deny", ""].contains(&probe.consent.as_str()), "{probe:?}");
    }

    #[test]
    #[ignore = "needs Windows speech; run: cargo test --lib voice::host -- --ignored"]
    fn listen_to_a_wav_returns_the_words() {
        let wav = speech_wav("heard", PHRASE);
        let (mut host, rx, _) = start();
        host.send_raw(&listen_line(false, &wav)).unwrap();
        let (text, confidence) = wait(&rx, 60, |e| match e {
            HostEvent::Heard { text, confidence } => Some((text.clone(), *confidence)),
            HostEvent::Error { .. } | HostEvent::Unclear | HostEvent::Silence => panic!("unexpected {e:?}"),
            _ => None,
        });
        eprintln!("heard: {text:?} ({confidence})");
        assert!(shared_words(&text) * 2 >= normalize(PHRASE).split_whitespace().count(), "heard {text:?}");
        cleanup(&wav);
    }

    #[test]
    #[ignore = "needs Windows speech; run: cargo test --lib voice::host -- --ignored"]
    fn listen_with_capture_returns_a_16khz_wav() {
        let wav = speech_wav("audio", PHRASE);
        let (mut host, rx, _) = start();
        host.send_raw(&listen_line(true, &wav)).unwrap();
        let bytes = wait(&rx, 60, |e| match e {
            HostEvent::Audio(b) => Some(b.clone()),
            HostEvent::Error { .. } | HostEvent::Heard { .. } | HostEvent::Silence => panic!("unexpected {e:?}"),
            _ => None,
        });
        let pcm = wav::decode(&bytes).expect("a WAV");
        eprintln!("audio: {} ms at {} Hz, {} channel(s)", pcm.duration_ms(), pcm.rate, pcm.channels);
        assert_eq!(pcm.rate, 16_000);
        assert!(pcm.duration_ms() > 500);
        cleanup(&wav);
    }

    #[test]
    #[ignore = "needs Windows speech; run: cargo test --lib voice::host -- --ignored"]
    fn keywords_hear_the_wake_phrase_in_a_wav() {
        let wav = speech_wav("wake", "hola éter");
        let (mut host, rx, _) = start();
        let line = json!({"cmd":"keywords","phrases":["hola éter","hola aether"],"purpose":"wake","min_confidence":0.5,"input_wav":wav}).to_string();
        host.send_raw(&line).unwrap();
        let (phrase, purpose) = wait(&rx, 60, |e| match e {
            HostEvent::Keyword { phrase, purpose } => Some((phrase.clone(), *purpose)),
            HostEvent::Error { .. } => panic!("unexpected {e:?}"),
            _ => None,
        });
        eprintln!("keyword: {phrase:?}");
        assert_eq!(purpose, Purpose::Wake);
        assert!(normalize(&phrase).contains("hola"), "{phrase:?}");
        cleanup(&wav);
    }

    /// Sends `text`, spoken into a WAV, to a control session's listening; returns what the first event about it is and how
    /// long it took.
    fn attended(name: &str, text: &str) -> (HostEvent, Duration) {
        let wav = speech_wav(name, text);
        let (mut host, rx, _) = start();
        let mut line = enc(HostCmd::Attend { capture: false });
        line["input_wav"] = json!(wav);
        host.send_raw(&line.to_string()).unwrap();
        let sent = Instant::now();
        let event = wait(&rx, 60, |e| match e {
            HostEvent::Error { .. } | HostEvent::Stopped => panic!("unexpected {e:?}"),
            HostEvent::Listening => None,
            _ => Some(e.clone()),
        });
        let took = sent.elapsed();
        wait(&rx, 60, |e| (*e == HostEvent::Stopped).then_some(()));
        eprintln!("{text:?}: {event:?} after {took:?}");
        cleanup(&wav);
        (event, took)
    }

    #[test]
    #[ignore = "needs Windows speech; run: cargo test --lib voice::host -- --ignored --nocapture"]
    fn a_control_session_tells_a_stop_word_from_a_phrase_in_a_wav() {
        let (event, _) = attended("stop-word", "detente");
        assert!(matches!(&event, HostEvent::Keyword { phrase, purpose: Purpose::Control } if normalize(phrase) == "detente"), "{event:?}");
        let (event, _) = attended("phrase", PHRASE);
        assert!(matches!(&event, HostEvent::Heard { text, .. } if shared_words(text) * 2 >= normalize(PHRASE).split_whitespace().count()), "{event:?}");
    }

    #[test]
    #[ignore = "needs Windows speech; run: cargo test --lib voice::host -- --ignored"]
    fn stop_speaking_cancels_the_synthesis() {
        let (mut host, rx, _) = start();
        host.send(&HostCmd::Speak { text: "Esta es una respuesta larga que se leerá en voz alta durante varios segundos para poder detenerla.".into(), voice: None }).unwrap();
        let first = wait(&rx, 30, |e| match e {
            HostEvent::Speaking => Some(true),
            HostEvent::Error { kind: HostError::NoDevice, .. } => Some(false),
            HostEvent::Error { .. } => panic!("unexpected {e:?}"),
            _ => None,
        });
        if !first {
            eprintln!("no audio output device: error no_device accepted");
            return;
        }
        host.send(&HostCmd::StopSpeaking).unwrap();
        let cancelled = wait(&rx, 30, |e| if let HostEvent::Spoke { cancelled } = e { Some(*cancelled) } else { None });
        assert!(cancelled);
    }
}
