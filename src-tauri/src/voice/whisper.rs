//! Whisper: `whisper-server` (whisper.cpp, CUDA) kept loaded in a child process on a free loopback port. The model loads
//! once at start; each phrase then travels as an in-memory WAV over HTTP to 127.0.0.1, so the audio never touches disk (S7).

use std::io::Read;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::wav;

/// Windows process flag: no console window for the child.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// How long `start` waits for the server to accept connections (the model loads onto the GPU first).
const START_TIMEOUT_SECS: u64 = 60;

/// A running `whisper-server`; the child is killed on drop.
pub(crate) struct WhisperServer {
    base: String,
    child: Option<std::process::Child>,
    /// Windows kills the server with this job when Aether's process ends, even abruptly: the voice thread is detached
    /// on drop (`VoiceHandle`), so a quit right after could otherwise leave the model holding the GPU.
    #[cfg(windows)]
    _job: Option<kill_on_close::Job>,
}

impl WhisperServer {
    /// Spawns `exe -m model` on a free port and waits until it accepts connections.
    pub(crate) fn start(exe: &Path, model: &Path) -> Result<Self, String> {
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map_err(|e| format!("no encontré un puerto libre para Whisper: {e}"))?
            .port();
        let mut command = Command::new(exe);
        command
            .arg("-m").arg(model)
            .args(["--host", "127.0.0.1", "--port", &port.to_string(), "-l", "es", "-nt"])
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // The server finds its CUDA libraries next to itself.
        if let Some(dir) = exe.parent().filter(|d| !d.as_os_str().is_empty()) { command.current_dir(dir); }
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
        let child = command.spawn().map_err(|e| format!("no pude iniciar whisper-server ({}): {e}", exe.display()))?;
        // From here the server owns the child: any early return kills it on drop.
        #[cfg(windows)]
        let _job = kill_on_close::Job::holding(&child);
        let mut server = Self {
            base: format!("http://127.0.0.1:{port}"),
            child: Some(child),
            #[cfg(windows)]
            _job,
        };
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let deadline = Instant::now() + Duration::from_secs(START_TIMEOUT_SECS);
        loop {
            if TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok() { return Ok(server); }
            if let Some(status) = server.child.as_mut().and_then(|c| c.try_wait().ok().flatten()) {
                return Err(format!("whisper-server se cerró al iniciar ({status}); revisa el modelo y los controladores de la GPU."));
            }
            if Instant::now() >= deadline {
                return Err(format!("whisper-server no respondió en {START_TIMEOUT_SECS} s."));
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    /// A server that is already running at `base` (e.g. `http://127.0.0.1:8080`); no child. For tests.
    #[cfg(test)]
    pub(crate) fn at(base: &str) -> Self {
        Self {
            base: base.trim_end_matches('/').to_owned(),
            child: None,
            #[cfg(windows)]
            _job: None,
        }
    }

    /// The Spanish text of `wav`, trimmed. The audio is converted to 16 kHz mono in memory first.
    pub(crate) fn transcribe(&self, wav: &[u8]) -> Result<String, String> {
        let pcm = wav::decode(wav).map_err(|e| format!("audio no válido: {e}"))?;
        let file = wav::encode(&wav::for_whisper(&pcm));
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let boundary = format!("aether-{nanos:x}");
        let fields = [("response_format", "json"), ("temperature", "0.0"), ("language", "es")];
        let body = multipart(&boundary, &fields, &file);
        let response = ureq::post(&format!("{}/inference", self.base))
            .timeout(Duration::from_secs(120))
            .set("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
            .send_bytes(&body);
        let text = match response {
            Ok(r) => {
                let mut out = String::new();
                r.into_reader().take(1 << 20).read_to_string(&mut out).map_err(|e| format!("respuesta ilegible de Whisper: {e}"))?;
                out
            }
            Err(ureq::Error::Status(code, r)) => return Err(format!("Whisper respondió {code}: {}", r.into_string().unwrap_or_default().trim())),
            Err(e) => return Err(format!("no pude hablar con Whisper: {e}")),
        };
        parse_text(&text)
    }
}

/// A Windows job object that kills its processes when its last handle closes: when it is dropped, or when Aether's
/// process ends and Windows closes the handle for it (the pattern of `opencode_process.rs`).
#[cfg(windows)]
mod kill_on_close {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;

    type Handle = *mut c_void;
    #[repr(C)]
    #[derive(Default)]
    struct BasicLimit { process_time: i64, job_time: i64, flags: u32, min: usize, max: usize, active: u32, affinity: usize, priority: u32, scheduling: u32 }
    #[repr(C)]
    #[derive(Default)]
    struct Limits { basic: BasicLimit, io: [u64; 6], process_memory: usize, job_memory: usize, peak_process: usize, peak_job: usize }
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(attributes: Handle, name: *const u16) -> Handle;
        fn SetInformationJobObject(job: Handle, class: u32, info: *const c_void, size: u32) -> i32;
        fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
    }

    pub(super) struct Job(Handle);
    // The handle is only closed, from whichever thread drops the server.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        /// A job holding `child`; `None` when Windows refuses (the server still runs and is killed on drop).
        pub(super) fn holding(child: &std::process::Child) -> Option<Self> {
            let job = Self(unsafe { CreateJobObjectW(std::ptr::null_mut(), std::ptr::null()) });
            if job.0.is_null() { return None; }
            let mut limits = Limits::default();
            limits.basic.flags = 0x2000; // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            // 9: JobObjectExtendedLimitInformation.
            let set = unsafe { SetInformationJobObject(job.0, 9, &limits as *const _ as _, std::mem::size_of::<Limits>() as u32) } != 0;
            let assigned = set && unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle()) } != 0;
            assigned.then_some(job)
        }
    }

    impl Drop for Job {
        fn drop(&mut self) { if !self.0.is_null() { unsafe { CloseHandle(self.0); } } }
    }
}

impl Drop for WhisperServer {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// The body of a multipart/form-data request: text `fields` and one WAV `file` named `audio.wav`.
pub(crate) fn multipart(boundary: &str, fields: &[(&str, &str)], file: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(file.len() + 512);
    for (name, value) in fields {
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
    }
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\n").as_bytes());
    body.extend_from_slice(file);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

/// The `text` of whisper-server's JSON answer, trimmed; the error carries the server's own message when it sent one.
pub(crate) fn parse_text(json: &str) -> Result<String, String> {
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("respuesta no válida de Whisper: {e}"))?;
    if let Some(error) = value.get("error") {
        return Err(format!("Whisper falló: {}", error.as_str().map_or_else(|| error.to_string(), str::to_owned)));
    }
    value.get("text").and_then(|t| t.as_str()).map(|t| t.trim().to_owned()).ok_or_else(|| "Whisper no devolvió texto.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::wav::{encode, Pcm};

    fn sample_wav() -> Vec<u8> {
        encode(&Pcm { rate: 8000, channels: 1, samples: (0..800).map(|i| (i * 20) as i16).collect() })
    }

    #[test]
    fn multipart_has_fields_then_the_wav_file() {
        let body = multipart("XB", &[("language", "es"), ("temperature", "0.0")], b"RIFFdata");
        let text = String::from_utf8_lossy(&body).into_owned();
        assert!(text.starts_with("--XB\r\nContent-Disposition: form-data; name=\"language\"\r\n\r\nes\r\n"));
        assert!(text.contains("name=\"temperature\"\r\n\r\n0.0\r\n"));
        assert!(text.contains("name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFFdata\r\n"));
        assert!(text.ends_with("--XB--\r\n"));
    }

    #[test]
    fn parse_text_trims_the_transcription() {
        assert_eq!(parse_text(r#"{"text": " Hola Diego.\n"}"#), Ok("Hola Diego.".to_owned()));
    }

    #[test]
    fn parse_text_reports_server_errors_and_garbage() {
        assert!(parse_text(r#"{"error":"no model"}"#).unwrap_err().contains("no model"));
        assert!(parse_text("<html>").is_err());
        assert!(parse_text(r#"{"other":1}"#).is_err());
    }

    /// Serves one request, returns what it received (head+body) and answers with `reply`.
    fn fake_server(reply: &'static str, status: u16) -> (String, std::thread::JoinHandle<(String, Vec<u8>)>) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.server_addr().to_ip().unwrap());
        let handle = std::thread::spawn(move || {
            let mut req = server.recv().unwrap();
            let head = format!("{} {} {:?}", req.method(), req.url(), req.headers().iter().map(|h| format!("{}: {}", h.field, h.value)).collect::<Vec<_>>());
            let mut body = Vec::new();
            std::io::Read::read_to_end(req.as_reader(), &mut body).unwrap();
            req.respond(tiny_http::Response::from_string(reply).with_status_code(status)).unwrap();
            (head, body)
        });
        (url, handle)
    }

    #[test]
    fn transcribe_posts_a_16k_wav_to_inference() {
        let (url, handle) = fake_server(r#"{"text":" Hola Diego."}"#, 200);
        let text = WhisperServer::at(&url).transcribe(&sample_wav()).unwrap();
        assert_eq!(text, "Hola Diego.");
        let (head, body) = handle.join().unwrap();
        assert!(head.starts_with("POST /inference"), "{head}");
        assert!(head.contains("multipart/form-data; boundary="), "{head}");
        let text = String::from_utf8_lossy(&body).into_owned();
        for needle in ["name=\"response_format\"\r\n\r\njson", "name=\"temperature\"\r\n\r\n0.0", "name=\"language\"\r\n\r\nes", "filename=\"audio.wav\""] {
            assert!(text.contains(needle), "missing {needle:?}");
        }
        let start = body.windows(4).position(|w| w == b"RIFF").unwrap();
        let pcm = wav::decode(&body[start..]).unwrap();
        assert_eq!((pcm.rate, pcm.channels), (wav::WHISPER_RATE, 1));
        assert_eq!(pcm.samples.len(), 1600);
    }

    #[test]
    fn transcribe_reports_http_errors_and_bad_wav() {
        let (url, handle) = fake_server("boom", 500);
        let err = WhisperServer::at(&url).transcribe(&sample_wav()).unwrap_err();
        assert!(err.contains("500"), "{err}");
        handle.join().unwrap();
        assert!(WhisperServer::at("http://127.0.0.1:1").transcribe(b"not a wav").is_err());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "starts the real whisper-server (GPU) and Piper installed under the voice folder"]
    fn real_whisper_transcribes_real_piper_speech() {
        let tools = crate::voice::Tools::find(&crate::voice::dir().unwrap());
        let spoken = crate::voice::piper::synthesize(&tools.piper.expect("piper"), &tools.piper_voice.expect("voice"), "Hola Diego, tienes dos misiones pendientes.").unwrap();
        let started = Instant::now();
        let server = WhisperServer::start(&tools.whisper_server.expect("whisper-server"), &tools.whisper_model.expect("model")).unwrap();
        eprintln!("whisper startup: {:?}", started.elapsed());
        for round in 1..=2 {
            let started = Instant::now();
            let text = server.transcribe(&spoken).unwrap();
            eprintln!("whisper transcription {round}: {:?} -> {text:?}", started.elapsed());
            assert!(text.to_lowercase().contains("misiones pendientes"), "{text}");
        }
    }

    #[test]
    fn start_fails_clearly_when_the_executable_is_missing() {
        let err = WhisperServer::start(Path::new("no/such/whisper-server.exe"), Path::new("m.bin")).err().unwrap();
        assert!(err.contains("whisper-server"), "{err}");
    }
}
