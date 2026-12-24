use super::*;
use crate::voice::machine::Probe;
use crate::voice::Status;

fn full_tools() -> Tools {
    Tools {
        whisper_server: Some("w/whisper-server.exe".into()),
        whisper_model: Some("m/ggml-large-v3-turbo-q5_0.bin".into()),
        piper: Some("p/piper.exe".into()),
        piper_voice: Some("m/es_ES-davefx-medium.onnx".into()),
    }
}

fn engines(stt: Stt, tts: Tts, notice: Option<&str>) -> Input {
    Input::Engines { stt: Some(stt), tts: Some(tts), notice: notice.map(str::to_owned) }
}

#[test]
fn economic_and_off_need_no_engines() {
    for mode in [Mode::Off, Mode::Economico] {
        assert_eq!(engines_for(mode, &Tools::default(), Path::new("d"), &Err("x".into())), Plan::Ready(None));
    }
}

#[test]
fn missing_tools_fall_back_to_windows_naming_what_is_missing() {
    let tools = Tools { piper: None, ..full_tools() };
    let Plan::Ready(Some(Input::Engines { stt, tts, notice })) = engines_for(Mode::Avanzado, &tools, Path::new("C:/voz"), &Ok(())) else {
        panic!("expected a fallback");
    };
    assert_eq!((stt, tts), (Some(Stt::Sapi), Some(Tts::Sapi)));
    let notice = notice.unwrap();
    assert!(notice.starts_with("Falta Piper (piper/piper.exe) en "), "{notice}");
    assert!(notice.contains("voz") && notice.ends_with("; uso la voz de Windows mientras tanto."), "{notice}");

    let Plan::Ready(Some(Input::Engines { notice, .. })) = engines_for(Mode::Avanzado, &Tools::default(), Path::new("d"), &Ok(())) else { panic!() };
    let notice = notice.unwrap();
    for part in Tools::default().missing() { assert!(notice.contains(part), "{part} not in {notice}"); }
}

#[test]
fn complete_tools_load_whisper_and_then_use_whisper_and_piper() {
    assert_eq!(engines_for(Mode::Avanzado, &full_tools(), Path::new("d"), &Ok(())), Plan::LoadWhisper);
    assert_eq!(whisper_loaded(&full_tools(), Ok(())), engines(Stt::Whisper, Tts::Piper, Some("Reconocimiento avanzado listo.")));
}

#[test]
fn a_whisper_that_fails_to_start_falls_back_with_the_error() {
    let Input::Engines { stt, tts, notice } = whisper_loaded(&full_tools(), Err("sin GPU".into())) else { panic!() };
    assert_eq!((stt, tts), (Some(Stt::Sapi), Some(Tts::Sapi)));
    let notice = notice.unwrap();
    assert!(notice.contains("sin GPU") && notice.contains("voz de Windows"), "{notice}");
}

#[test]
fn the_cloud_without_consent_falls_back_with_the_explanation() {
    let why = "La voz en la nube envía tu audio a Google y está apagada. Autorízalo con /voz nube acepto.";
    assert_eq!(engines_for(Mode::Nube, &Tools::default(), Path::new("d"), &Err(why.into())), Plan::Ready(Some(engines(Stt::Sapi, Tts::Sapi, Some(why)))));
    assert_eq!(
        engines_for(Mode::Nube, &Tools::default(), Path::new("d"), &Ok(())),
        Plan::Ready(Some(Input::Engines { stt: Some(Stt::Cloud), tts: Some(Tts::Cloud), notice: None }))
    );
}

#[test]
fn the_indicator_is_sent_only_when_it_changes() {
    let mut last = Indicator { mode: Mode::Economico, ..Indicator::default() };
    let same = last;
    assert_eq!(indicator_change(&mut last, same), None);
    let ready = Indicator { status: Status::Ready, ..last };
    assert_eq!(indicator_change(&mut last, ready), Some(Update::Indicator(ready)));
    assert_eq!(last, ready);
    assert_eq!(indicator_change(&mut last, ready), None);
}

#[test]
fn off_never_starts_and_a_listen_command_gets_the_wav() {
    assert!(VoiceHandle::start(&Settings::default(), PathBuf::from("d")).is_none());
    let line = with_input_wav(&super::super::host::encode(&HostCmd::Listen { capture: true }), Path::new("a.wav"));
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!((value["cmd"].as_str(), value["capture"].as_bool(), value["input_wav"].as_str()), (Some("listen"), Some(true), Some("a.wav")));
}

#[test]
fn dropping_the_handle_does_not_wait_for_the_thread() {
    // A thread stuck for good: `Drop` must return anyway.
    let (inputs, _keep) = channel();
    let (_tx, updates) = channel();
    let thread = std::thread::spawn(|| std::thread::sleep(std::time::Duration::from_secs(30)));
    let handle = VoiceHandle { inputs, updates, indicator: Indicator::default(), shared: Arc::default(), thread: Some(thread) };
    let started = std::time::Instant::now();
    drop(handle);
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
}

/// The voice of a control session in the economic mode, with no host behind it, and what it tells the chat.
fn controlling() -> (Runtime, Receiver<Update>) {
    let (updates, told) = channel();
    let machine = Machine::new(Mode::Economico, &Settings { mode: Mode::Economico, ..Settings::default() });
    let last = machine.indicator();
    let mut runtime = Runtime {
        machine, host: None, last, updates, feedback: channel().0, shared: Arc::default(), tools: Tools::default(), whisper: Arc::default(), gemini: None, seam: None,
    };
    runtime.handle(Input::Host(HostEvent::Ready(Probe { recognizers: vec!["es-ES".into()], microphones: 1, ..Probe::default() })));
    runtime.handle(Input::Control(true));
    told.try_iter().count();
    (runtime, told)
}

fn hear(runtime: &mut Runtime, text: &str) { runtime.handle(Input::Host(HostEvent::Heard { text: text.into(), confidence: 0.9 })); }

#[test]
fn an_urgent_word_calls_who_acts_on_it_and_never_reaches_the_chat() {
    let (mut runtime, told) = controlling();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let (seen, thread) = (calls.clone(), std::thread::current().id());
    *runtime.shared.on_urgent.lock().unwrap() = Some(Arc::new(move |urgent| seen.lock().unwrap().push((urgent, std::thread::current().id() == thread))));
    for words in ["espera", "sigue", "¡para!"] { hear(&mut runtime, words); }
    assert_eq!(*calls.lock().unwrap(), [(Urgent::Pause, true), (Urgent::Resume, true), (Urgent::Stop, true)], "on the thread that heard them");
    assert_eq!(told.try_iter().count(), 0);
    hear(&mut runtime, "no, el otro botón");
    assert_eq!(told.try_iter().collect::<Vec<_>>(), [Update::Heard("no, el otro botón".into())]);
}

#[test]
fn a_stop_word_nobody_acts_on_still_cancels_the_turn() {
    let (mut runtime, told) = controlling();
    hear(&mut runtime, "espera");
    assert_eq!(told.try_iter().count(), 0);
    hear(&mut runtime, "para");
    assert_eq!(told.try_iter().collect::<Vec<_>>(), [Update::Cancel]);
}

#[test]
fn the_handle_passes_control_on_and_changes_who_acts_on_urgent_words() {
    let (handle, _tx, inputs) = VoiceHandle::detached(Mode::Economico);
    handle.control(true);
    handle.control(false);
    assert_eq!(inputs.try_iter().collect::<Vec<_>>(), [Input::Control(true), Input::Control(false)]);
    assert!(!handle.urge(Urgent::Stop), "nobody yet");
    let calls = Arc::new(Mutex::new(0));
    let (seen, shared) = (calls.clone(), Arc::downgrade(&handle.shared));
    handle.on_urgent(Some(Arc::new(move |_| {
        *seen.lock().unwrap() += 1;
        // Whoever acts may be done with it: replacing itself from inside must not hang the voice.
        if let Some(shared) = shared.upgrade() { *shared.on_urgent.lock().unwrap() = None; }
    })));
    assert!(handle.urge(Urgent::Stop));
    assert!(!handle.urge(Urgent::Stop));
    assert_eq!(*calls.lock().unwrap(), 1);
}

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::voice::text::normalize;
    use crate::voice::wav;
    use std::process::Command;
    use std::time::{Duration, Instant};

    const PHRASE: &str = "Buenos días, quiero abrir el proyecto de música";
    const REPLY: &str = "Hola Diego, esta es una prueba de voz.";

    /// `-EncodedCommand` takes base64 of UTF-16LE, which keeps the accents intact.
    fn powershell(script: &str) -> String {
        let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let out = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &wav::base64(&bytes)])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// A 16 kHz mono WAV of `PHRASE` in a fresh temp folder.
    fn speech_wav(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("aether-runtime-test-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("phrase.wav");
        powershell(&format!(
            "Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
             $v = $s.GetInstalledVoices() | Where-Object {{ $_.VoiceInfo.Culture.Name -like 'es-*' }} | Select-Object -First 1; \
             $s.SelectVoice($v.VoiceInfo.Name); \
             $f = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono); \
             $s.SetOutputToWaveFile('{}', $f); $s.Speak('{}'); $s.Dispose()",
            wav.to_string_lossy().replace('\'', "''"),
            PHRASE.replace('\'', "''")
        ));
        wav
    }

    fn cleanup(wav: &Path) { let _ = std::fs::remove_dir_all(wav.parent().unwrap()); }

    fn shared_words(heard: &str) -> usize {
        let heard = normalize(heard);
        normalize(PHRASE).split_whitespace().filter(|w| heard.split_whitespace().any(|h| h == *w)).count()
    }

    fn assert_heard(heard: &str) {
        assert!(shared_words(heard) * 2 >= normalize(PHRASE).split_whitespace().count(), "heard {heard:?}");
    }

    /// Everything the handle sent, in order, so a test can look back at the indicator's path.
    struct Watch { handle: VoiceHandle, log: Vec<(Instant, Update)> }

    impl Watch {
        fn new(handle: VoiceHandle) -> Self { Self { handle, log: Vec::new() } }

        fn pump(&mut self) {
            let now = Instant::now();
            let updates = self.handle.poll();
            self.log.extend(updates.into_iter().map(|u| (now, u)));
        }

        /// Waits (from the log's start) for an update `pick` accepts after index `from`; returns it and the next index.
        fn wait<T>(&mut self, from: usize, secs: u64, mut pick: impl FnMut(&Update) -> Option<T>) -> (T, usize, Instant) {
            let end = Instant::now() + Duration::from_secs(secs);
            let mut at = from;
            loop {
                self.pump();
                while at < self.log.len() {
                    if let Some(v) = pick(&self.log[at].1) { return (v, at + 1, self.log[at].0); }
                    at += 1;
                }
                assert!(Instant::now() < end, "no expected update within {secs}s; saw {:?}", &self.log[from..]);
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        fn status(&mut self, from: usize, secs: u64, status: Status) -> (usize, Instant) {
            let (_, next, at) = self.wait(from, secs, |u| matches!(u, Update::Indicator(i) if i.status == status).then_some(()));
            (next, at)
        }
    }

    fn settings(mode: Mode) -> Settings { Settings { mode, ..Settings::default() } }

    fn voice_dir() -> PathBuf { crate::voice::dir().expect("a voice folder") }

    /// `pid name` of the processes of ours: Whisper servers, and PowerShell hosts (their command line names the
    /// script variable; the query itself is built so it does not match).
    fn processes() -> Vec<String> {
        let out = powershell(
            "$k = 'AETHER_VOICE_HOST_' + 'SCRIPT'; \
             Get-CimInstance Win32_Process | Where-Object { $_.ProcessId -ne $PID -and ($_.Name -eq 'whisper-server.exe' -or \
             ($_.Name -eq 'powershell.exe' -and $_.CommandLine -like ('*' + $k + '*'))) } | ForEach-Object { '{0} {1}' -f $_.ProcessId, $_.Name }",
        );
        out.lines().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect()
    }

    #[test]
    #[ignore = "needs Windows speech; run: cargo test --lib voice::runtime -- --ignored --nocapture --test-threads=1"]
    fn economic_hears_a_wav_and_speaks_a_reply() {
        let wav = speech_wav("economic");
        let mut w = Watch::new(VoiceHandle::start_with_input(&settings(Mode::Economico), voice_dir(), wav.clone()).unwrap());
        let (at, _) = w.status(0, 60, Status::Ready);
        w.handle.talk();
        let talked = Instant::now();
        let (heard, at, when) = w.wait(at, 60, |u| if let Update::Heard(t) = u { Some(t.clone()) } else { None });
        eprintln!("economic heard {heard:?} after {:?}", when.duration_since(talked));
        assert_heard(&heard);
        w.handle.speak(REPLY);
        w.handle.turn_ended();
        let spoke = Instant::now();
        let (at, _) = w.status(at, 30, Status::Speaking);
        let (_, back) = w.status(at, 60, Status::Ready);
        eprintln!("economic spoke in {:?} (an error notice instead means no audio output)", back.duration_since(spoke));
        eprintln!("economic updates: {:?}", w.log.iter().map(|(_, u)| u).collect::<Vec<_>>());
        cleanup(&wav);
    }

    #[test]
    #[ignore = "needs Windows speech, Whisper and Piper; run: cargo test --lib voice::runtime -- --ignored --nocapture --test-threads=1"]
    fn advanced_hears_with_whisper_and_speaks_with_piper() {
        let wav = speech_wav("advanced");
        let mut w = Watch::new(VoiceHandle::start_with_input(&settings(Mode::Avanzado), voice_dir(), wav.clone()).unwrap());
        let began = Instant::now();
        let (_, at, loaded) = w.wait(0, 60, |u| matches!(u, Update::Notice(n) if n == "Reconocimiento avanzado listo.").then_some(()));
        eprintln!("whisper ready after {:?}", loaded.duration_since(began));
        let (at, _) = w.status(at, 60, Status::Ready);
        w.handle.talk();
        let talked = Instant::now();
        let (heard, at, when) = w.wait(at, 60, |u| if let Update::Heard(t) = u { Some(t.clone()) } else { None });
        eprintln!("whisper heard {heard:?}; talk -> Heard {:?}", when.duration_since(talked));
        assert_heard(&heard);
        assert!(w.log.iter().any(|(_, u)| matches!(u, Update::Indicator(i) if i.status == Status::Transcribing)), "never transcribing");
        w.handle.speak("Hola Diego, esta es una prueba de voz. Ahora leo la segunda frase con Piper.");
        w.handle.turn_ended();
        let spoke = Instant::now();
        let (at, first) = w.status(at, 30, Status::Speaking);
        let (_, back) = w.status(at, 90, Status::Ready);
        eprintln!("piper: speak -> Speaking {:?}; speak -> Ready {:?}", first.duration_since(spoke), back.duration_since(spoke));
        assert!(!w.log.iter().any(|(_, u)| matches!(u, Update::Notice(n) if n.contains("falló"))), "{:?}", w.log);
        cleanup(&wav);
    }

    #[test]
    #[ignore = "needs Windows speech; run: cargo test --lib voice::runtime -- --ignored --nocapture --test-threads=1"]
    fn stop_while_listening_delivers_nothing() {
        let wav = speech_wav("stop");
        let mut w = Watch::new(VoiceHandle::start_with_input(&settings(Mode::Economico), voice_dir(), wav.clone()).unwrap());
        let (at, _) = w.status(0, 60, Status::Ready);
        w.handle.talk();
        let (at, _) = w.status(at, 10, Status::Listening);
        w.handle.stop();
        let (at, _) = w.status(at, 10, Status::Ready);
        std::thread::sleep(Duration::from_secs(6));
        w.pump();
        assert!(!w.log[at..].iter().any(|(_, u)| matches!(u, Update::Heard(_))), "{:?}", &w.log[at..]);
        assert_eq!(w.handle.indicator().status, Status::Ready);
        cleanup(&wav);
    }

    #[test]
    #[ignore = "needs Windows speech and Whisper; run: cargo test --lib voice::runtime -- --ignored --nocapture --test-threads=1"]
    fn dropping_the_handle_leaves_no_process_behind() {
        let before = processes();
        let wav = speech_wav("drop");
        let mut w = Watch::new(VoiceHandle::start_with_input(&settings(Mode::Avanzado), voice_dir(), wav.clone()).unwrap());
        let (_, at, _) = w.wait(0, 60, |u| matches!(u, Update::Notice(n) if n == "Reconocimiento avanzado listo.").then_some(()));
        w.status(at, 60, Status::Ready);
        let during: Vec<String> = processes().into_iter().filter(|p| !before.contains(p)).collect();
        eprintln!("running while the voice lives: {during:?}");
        assert!(during.iter().any(|p| p.ends_with("whisper-server.exe")) && during.iter().any(|p| p.ends_with("powershell.exe")), "{during:?}");
        let dropped = Instant::now();
        drop(w);
        assert!(dropped.elapsed() < Duration::from_millis(500), "drop blocked for {:?}", dropped.elapsed());
        std::thread::sleep(Duration::from_secs(3));
        let after: Vec<String> = processes().into_iter().filter(|p| !before.contains(p)).collect();
        eprintln!("running 3 s after the drop: {after:?}");
        assert!(after.is_empty(), "{after:?}");
        cleanup(&wav);
    }
}
