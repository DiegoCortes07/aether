//! What the host adds to a keystroke's echo, measured on a real console (mejorar-rendimiento-latencia-al-escribir): from
//! the `write` of one key to the `output` event that carries the shell's echo of it. Ignored, never part of the suite,
//! and asserts nothing about time; it prints what it measured:
//!
//! ```text
//! node scripts/verify.mjs full -- --lib terminal::host::echo_measure -- --ignored --nocapture --test-threads=1
//! ```
//!
//! It serves a host of its own from a temporary folder in this process (never the user's host) and starts the console
//! there without the user's profile, so neither a running Aether nor a slow profile is in the numbers.
use super::serve;
use crate::terminal::client::{ClientConfig, TermEvent, TerminalClient};
use crate::terminal::{base64, console};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long the console must print nothing before a key is typed: its prompt is drawn and it waits.
const QUIET: Duration = Duration::from_millis(300);

/// Waits for output until `QUIET` passes without any, or `limit` passes.
fn settle(output: &mpsc::Receiver<(Instant, Vec<u8>)>, limit: Duration) {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if output.recv_timeout(QUIET).is_err() {
            return;
        }
    }
}

#[test]
#[ignore = "measurement: starts a real console and prints timings, asserts nothing about them"]
fn echo_measure() {
    let base = std::env::temp_dir().join(format!("aether-echo-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&base).unwrap();
    std::env::set_var(crate::terminal::ENV_SHELL_NO_PROFILE, "1");
    let served = base.clone();
    std::thread::spawn(move || serve(&served, Duration::from_secs(3600), None));
    let (tx, output) = mpsc::channel();
    let sink = Arc::new(move |event: TermEvent| {
        if let TermEvent::Output { data, snapshot: false, .. } = event {
            let _ = tx.send((Instant::now(), base64::decode(&data).unwrap_or_default()));
        }
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while !crate::terminal::host_file(&base).exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let client = TerminalClient::existing(ClientConfig { exe: base.join("not-an-executable"), base_dir: base.clone(), host_env: vec![] }, sink);
    let cwd = base.to_string_lossy().into_owned();
    let id = client.spawn(console::PROGRAM_SHELL, &cwd, Some("echo"), 120, 30).expect("the console starts").id;
    client.attach(&id).unwrap();
    settle(&output, Duration::from_secs(20));
    let mut times = Vec::new();
    for n in 0..40 {
        // A letter, then the Backspace that takes it away again, so the line never grows.
        for key in [b"x".as_slice(), b"\x7f".as_slice()] {
            while output.try_recv().is_ok() {}
            let at = Instant::now();
            client.write_bytes(&id, key).unwrap();
            if let Ok((when, _)) = output.recv_timeout(Duration::from_secs(2)) {
                if n > 0 {
                    times.push(when - at);
                }
            }
            settle(&output, Duration::from_secs(2));
        }
    }
    let _ = client.kill(&id);
    client.close();
    times.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let at = |q: f64| times[((times.len() - 1) as f64 * q) as usize];
    println!(
        "[echo_measure] write→eco del shell (host real, PowerShell): mediana {:6.2} ms · p95 {:6.2} ms · máx {:6.2} ms · mín {:6.2} ms · n={}",
        ms(at(0.5)), ms(at(0.95)), ms(at(1.0)), ms(at(0.0)), times.len()
    );
    let _ = std::fs::remove_dir_all(&base);
}
