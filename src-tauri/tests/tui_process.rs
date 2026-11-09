//! Process-level pins for `aether-tui` when it is NOT attached to a terminal (tests/CI): it must
//! refuse before touching raw mode or the alternate screen, and never block waiting for keys.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const DEADLINE: Duration = Duration::from_secs(20);
const REFUSAL: &[u8] = b"aether-tui needs an interactive terminal\n";

/// Kills the child on drop so a regression that blocks can never hang the suite.
struct Kill(Child);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn drain(mut pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = pipe.read_to_end(&mut v);
        v
    })
}

fn run(stdin: Stdio) -> (Option<i32>, Vec<u8>, Vec<u8>) {
    let child = Command::new(env!("CARGO_BIN_EXE_aether-tui"))
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn aether-tui");
    let mut child = Kill(child);
    let out = drain(child.0.stdout.take().unwrap());
    let err = drain(child.0.stderr.take().unwrap());
    let start = Instant::now();
    let code = loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            break status.code();
        }
        assert!(start.elapsed() < DEADLINE, "aether-tui did not exit without a terminal");
        std::thread::sleep(Duration::from_millis(20));
    };
    (code, out.join().unwrap(), err.join().unwrap())
}

#[test]
fn piped_stdout_and_null_stdin_refuse_with_exit_2() {
    let (code, out, err) = run(Stdio::null());
    assert_eq!(code, Some(2));
    assert!(out.is_empty(), "stdout must stay empty, got {out:?}");
    assert_eq!(err, REFUSAL);
}

#[test]
fn piped_stdin_also_refuses_and_prints_nothing_on_stdout() {
    let (code, out, err) = run(Stdio::piped());
    assert_eq!(code, Some(2));
    assert!(out.is_empty(), "stdout must stay empty, got {out:?}");
    assert_eq!(err, REFUSAL);
}
