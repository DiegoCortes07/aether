use portable_pty::{Child, CommandBuilder, MasterPty, PtySize};
use std::{
    io::{self, Read, Write},
    num::NonZeroU16,
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const ROWS: u16 = 32;
const COLS: u16 = 112;
const STARTUP_LIMIT: Duration = Duration::from_secs(5);
const EXPECT_LIMIT: Duration = Duration::from_secs(2);
const CLEANUP_LIMIT: Duration = Duration::from_secs(1);
const READY: &str = "Aether live test";
const TARGET_LOST: &str = "isolated TUI is no longer available";

type Writer = Arc<Mutex<Option<Box<dyn Write + Send>>>>;

pub(super) fn key(value: &str) -> Option<&'static [u8]> {
    Some(match value {
        "up" => b"\x1b[A",
        "down" => b"\x1b[B",
        "right" => b"\x1b[C",
        "left" => b"\x1b[D",
        "tab" => b"\t",
        "esc" => b"\x1b",
        "?" => b"?",
        "1" => b"1",
        "2" => b"2",
        "3" => b"3",
        "4" => b"4",
        "5" => b"5",
        "6" => b"6",
        "7" => b"7",
        "8" => b"8",
        "9" => b"9",
        _ => return None,
    })
}

struct Frame {
    parser: vt100::Parser,
    closed: bool,
    sealed: bool,
}

impl Frame {
    fn text(&self) -> String {
        self.parser
            .screen()
            .contents()
            .chars()
            .filter(|&c| c == '\n' || super::safe_char(c))
            .collect()
    }
}

pub(super) struct Screen {
    frame: Mutex<Frame>,
    changed: Condvar,
}

impl Screen {
    pub(super) fn new() -> Self {
        Self {
            frame: Mutex::new(Frame {
                parser: vt100::Parser::new(
                    NonZeroU16::new(ROWS).unwrap(),
                    NonZeroU16::new(COLS).unwrap(),
                    0,
                ),
                closed: false,
                sealed: false,
            }),
            changed: Condvar::new(),
        }
    }

    pub(super) fn text(&self) -> String {
        self.frame
            .lock()
            .unwrap_or_else(|lock| lock.into_inner())
            .text()
    }

    fn process(&self, bytes: &[u8]) {
        let mut frame = self.frame.lock().unwrap_or_else(|lock| lock.into_inner());
        if !frame.sealed {
            frame.parser.process(bytes);
            self.changed.notify_all();
        }
    }

    fn close(&self) {
        self.frame
            .lock()
            .unwrap_or_else(|lock| lock.into_inner())
            .closed = true;
        self.changed.notify_all();
    }

    fn seal(&self) {
        self.frame
            .lock()
            .unwrap_or_else(|lock| lock.into_inner())
            .sealed = true;
    }

    fn wait_for(
        &self,
        expected: &str,
        limit: Duration,
        missing: &'static str,
    ) -> Result<(), &'static str> {
        self.wait_until(|text| text.contains(expected), limit, missing)
    }

    fn wait_until(
        &self,
        predicate: impl Fn(&str) -> bool,
        limit: Duration,
        missing: &'static str,
    ) -> Result<(), &'static str> {
        let deadline = Instant::now() + limit;
        let mut frame = self.frame.lock().unwrap_or_else(|lock| lock.into_inner());
        loop {
            if frame.closed {
                return Err(TARGET_LOST);
            }
            if predicate(&frame.text()) {
                return Ok(());
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(missing);
            }
            frame = self
                .changed
                .wait_timeout(frame, remaining)
                .unwrap_or_else(|lock| lock.into_inner())
                .0;
        }
    }
}

pub(super) struct Target {
    child: Box<dyn Child + Send + Sync>,
    writer: Writer,
    master: Option<Box<dyn MasterPty + Send>>,
    pump: Option<JoinHandle<()>>,
    screen: Arc<Screen>,
}

impl Target {
    pub(super) fn open(screen: Arc<Screen>) -> Result<Self, &'static str> {
        let exe =
            std::env::current_exe().map_err(|_| "could not resolve the current Aether TUI")?;
        Self::open_at(&exe, screen)
    }

    fn open_at(exe: &std::path::Path, screen: Arc<Screen>) -> Result<Self, &'static str> {
        if !exe.is_absolute() {
            return Err("the Aether TUI executable path must be absolute");
        }
        let expected = if cfg!(windows) {
            "aether-tui.exe"
        } else {
            "aether-tui"
        };
        if !exe
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                if cfg!(windows) {
                    name.eq_ignore_ascii_case(expected)
                } else {
                    name == expected
                }
            })
        {
            return Err("only the current aether-tui executable can be tested");
        }

        let mut command = CommandBuilder::new(exe);
        command.arg("--live-test-target");
        command.env_clear();
        command.env("TERM", "xterm-256color");
        if let Some(dir) = exe.parent() {
            command.cwd(dir);
        }

        let pair = portable_pty::native_pty_system()
            .openpty(PtySize {
                rows: ROWS,
                cols: COLS,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|_| "could not open an isolated PTY")?;
        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|_| "could not read the isolated PTY")?;
        let writer = Arc::new(Mutex::new(Some(
            pair.master
                .take_writer()
                .map_err(|_| "could not write to the isolated PTY")?,
        )));
        // Drain before spawning: Windows ConPTY may require a start-up cursor response.
        let pump_screen = screen.clone();
        #[cfg(windows)]
        let pump_writer = writer.clone();
        let pump = thread::Builder::new()
            .name("aether-live-pty".into())
            .spawn(move || {
                pump_output(
                    reader,
                    &pump_screen,
                    #[cfg(windows)]
                    &pump_writer,
                );
                pump_screen.close();
            })
            .map_err(|_| "could not start the isolated PTY reader")?;
        let child = match pair.slave.spawn_command(command) {
            Ok(child) => child,
            Err(_) => {
                writer
                    .lock()
                    .unwrap_or_else(|lock| lock.into_inner())
                    .take();
                drop(pair);
                wait_for_reader(pump);
                return Err("could not start the isolated Aether TUI");
            }
        };
        drop(pair.slave);
        Ok(Self {
            child,
            writer,
            master: Some(pair.master),
            pump: Some(pump),
            screen,
        })
    }

    pub(super) fn ready(self) -> Result<Self, &'static str> {
        self.screen
            .wait_for(READY, STARTUP_LIMIT, "isolated TUI did not become ready")?;
        Ok(self)
    }

    pub(super) fn expect(&mut self, expected: &str) -> Result<(), &'static str> {
        self.ensure_alive()?;
        self.screen.wait_for(
            expected,
            EXPECT_LIMIT,
            "expected text was not visible before the deadline",
        )
    }

    pub(super) fn press(&mut self, value: &str) -> Result<(), &'static str> {
        self.ensure_alive()?;
        let key = key(value).ok_or("unsupported navigation key")?;
        // The entire plan can send at most 60 navigation bytes to the controlled child.
        write_input(&self.writer, key)
            .map_err(|_| "navigation key could not be sent to the isolated TUI")
    }

    fn ensure_alive(&mut self) -> Result<(), &'static str> {
        match self.child.try_wait() {
            Ok(None) => Ok(()),
            Ok(Some(_)) | Err(_) => Err(TARGET_LOST),
        }
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        // Retain the final visible frame, not ConPTY's trailing screen restoration.
        self.screen.seal();
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
        }
        self.writer
            .lock()
            .unwrap_or_else(|lock| lock.into_inner())
            .take();
        drop(self.master.take());
        let deadline = Instant::now() + CLEANUP_LIMIT;
        while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        if let Some(pump) = self.pump.take() {
            wait_for_reader(pump);
        }
    }
}

fn wait_for_reader(pump: JoinHandle<()>) {
    let deadline = Instant::now() + CLEANUP_LIMIT;
    while !pump.is_finished() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    if pump.is_finished() {
        let _ = pump.join();
    }
}

fn write_input(writer: &Writer, bytes: &[u8]) -> io::Result<()> {
    let mut locked = writer.lock().unwrap_or_else(|lock| lock.into_inner());
    let writer = locked.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
    writer.write_all(bytes)?;
    writer.flush()
}

fn pump_output(mut reader: impl Read, screen: &Screen, #[cfg(windows)] writer: &Writer) {
    #[cfg(windows)]
    let mut cursor = StartupCursor::new();
    let mut buf = [0_u8; 4096];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => return,
            Ok(n) => {
                #[cfg(windows)]
                if cursor.consume(&buf[..n]) {
                    // Only the fixed ConPTY handshake, never a user action or an arbitrary reply.
                    let _ = write_input(writer, b"\x1b[1;1R");
                }
                screen.process(&buf[..n]);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        }
    }
}

#[cfg(any(windows, test))]
struct StartupCursor {
    matched: usize,
    remaining: usize,
}

#[cfg(any(windows, test))]
impl StartupCursor {
    fn new() -> Self {
        Self {
            matched: 0,
            remaining: 4096,
        }
    }

    fn consume(&mut self, bytes: &[u8]) -> bool {
        const QUERY: &[u8] = b"\x1b[6n";
        for &byte in bytes.iter().take(self.remaining) {
            self.remaining -= 1;
            if byte == QUERY[self.matched] {
                self.matched += 1;
                if self.matched == QUERY.len() {
                    self.remaining = 0;
                    return true;
                }
            } else {
                self.matched = usize::from(byte == QUERY[0]);
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_evidence_is_visible_cells_not_raw_stream() {
        let screen = Screen::new();
        screen.process(b"obsolete\x1b[2J\x1b[H\x1b[31mVisible\x1b[0m\x1b]0;private-title\x07");
        assert_eq!(screen.text(), "Visible");
        assert_eq!(
            screen.wait_for("Visible", Duration::ZERO, "missing"),
            Ok(())
        );
        assert_eq!(
            screen.wait_for("obsolete", Duration::ZERO, "missing"),
            Err("missing")
        );
        screen.close();
        assert_eq!(
            screen.wait_for("Visible", Duration::ZERO, "missing"),
            Err(TARGET_LOST)
        );
    }

    #[test]
    fn answers_only_the_first_bounded_conpty_query_even_if_split() {
        let mut query = StartupCursor::new();
        assert!(!query.consume(b"prefix\x1b["));
        assert!(query.consume(b"6n"));
        assert!(!query.consume(b"\x1b[6n"));
        let mut query = StartupCursor::new();
        assert!(!query.consume(&[b' '; 4096]));
        assert!(!query.consume(b"\x1b[6n"));
    }

    #[test]
    #[ignore = "requires a built native aether-tui and PTY support"]
    fn real_live_test_target() {
        use crate::live_test::engine::{self, Outcome};

        let binary = std::env::var_os("AETHER_LIVE_TEST_SMOKE_EXE")
            .map(std::path::PathBuf::from)
            .expect("set AETHER_LIVE_TEST_SMOKE_EXE to the absolute path of the built aether-tui");
        let screen = Arc::new(Screen::new());
        let mut target = Target::open_at(&binary, screen.clone())
            .unwrap()
            .ready()
            .unwrap();
        let help = "Leyenda del radar";
        let steps = [
            (false, READY),
            (true, "?"),
            (false, help),
            (false, "not present in live-test fixture: 7513c7a049"),
            (true, "esc"),
        ];
        let mut results = Vec::new();
        engine::run(
            &steps,
            |&(press, value)| {
                let result = if press {
                    target.press(value).map(|()| Outcome::KeySent)
                } else {
                    target.expect(value).map(|()| Outcome::Passed)
                };
                result.unwrap_or_else(|reason| Outcome::Failed(reason.into()))
            },
            |_, state| {
                if state != Outcome::Running {
                    results.push(state);
                }
            },
        );
        assert_eq!(
            results,
            [
                Outcome::Passed,
                Outcome::KeySent,
                Outcome::Passed,
                Outcome::Failed("expected text was not visible before the deadline".into()),
                Outcome::KeySent,
            ],
            "last frame:\n{}",
            screen.text()
        );
        screen
            .wait_until(
                |text| text.contains(READY) && !text.contains(help),
                EXPECT_LIMIT,
                "help did not close after Esc",
            )
            .unwrap();
        drop(target);
        assert!(screen.text().contains(READY), "retain final visible cells");
    }
}
