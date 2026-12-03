//! Read-only observer of the host's already-emulated visible screen.

use crate::live_test::Snapshot;
use crate::persistence::Hidden;
use crate::terminal::{
    client::{ClientConfig, TerminalClient},
    protocol::SessionInfo,
};
use std::{
    io,
    sync::{mpsc, Arc, Mutex, PoisonError},
    thread::{self, JoinHandle},
    time::Duration,
};

const TICK: Duration = Duration::from_millis(400);
const UNAVAILABLE: &str = "Vista no disponible · terminal ausente, protegida o sin pantalla";
const WAITING: &str = "Esperando pantalla · solo lectura";

/// No selected row, aliases, raw ids, partial ids, or extra words are accepted.
pub(super) fn exact_id(arg: &str) -> Option<&str> {
    let id = arg.trim().strip_prefix("t-")?;
    (!id.is_empty() && id.len() <= 80 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        .then_some(id)
}

pub(super) struct Watch {
    stop: mpsc::Sender<()>,
    worker: Option<JoinHandle<()>>,
    latest: Arc<Mutex<Snapshot>>,
}

impl Watch {
    pub(super) fn open(
        target: &SessionInfo,
        config: ClientConfig,
        hidden: Hidden,
    ) -> io::Result<Self> {
        let title = format!("Terminal t-{}", target.id);
        let latest = Arc::new(Mutex::new(frame(&title, WAITING, String::new())));
        let worker_latest = Arc::clone(&latest);
        let id = target.id.clone();
        let started = target.started_ms;
        let (stop, receiver) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("aether-terminal-spectator".into())
            .spawn(move || {
                // Unlike attach, screen does not change the host's cursor-query policy for this PTY.
                // This existing-only client never starts a host, attaches a writer, resizes, or sends bytes.
                let client = TerminalClient::existing(config, Arc::new(|_| {}));
                loop {
                    if !matches!(receiver.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                        break;
                    }
                    let next = (|| {
                        let session = client.list().ok()?.into_iter().find(|s| {
                            s.id == id && s.started_ms == started && visible(s, &hidden)
                        })?;
                        if !matches!(receiver.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                            return None;
                        }
                        let rows = client.screen(&id).ok()?;
                        // A local protect/hide decision can change while this bounded request is in flight.
                        if !visible(&session, &hidden) {
                            return None;
                        }
                        let status = if session.alive {
                            "En vivo · solo lectura"
                        } else {
                            "Terminal finalizada · última pantalla"
                        };
                        Some(frame(&title, status, rows.join("\n")))
                    })();
                    let unavailable = next.is_none();
                    *worker_latest.lock().unwrap_or_else(PoisonError::into_inner) =
                        next.unwrap_or_else(|| frame(&title, UNAVAILABLE, String::new()));
                    if unavailable
                        || !matches!(
                            receiver.recv_timeout(TICK),
                            Err(mpsc::RecvTimeoutError::Timeout)
                        )
                    {
                        break;
                    }
                }
            })?;
        Ok(Self {
            stop,
            worker: Some(worker),
            latest,
        })
    }

    pub(super) fn snapshot(&self) -> Snapshot {
        self.latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        // The worker closes its read-only connection after an in-flight request. Never block the chat on it.
        drop(self.worker.take());
    }
}

fn visible(session: &SessionInfo, hidden: &Hidden) -> bool {
    !hidden.internal_terminal(session)
        && !hidden.hides_session_identity(&session.id)
        && !hidden.hides_session_identity(&format!("t-{}", session.id))
        && !session
            .linked_session_id
            .as_ref()
            .is_some_and(|id| hidden.hides_session_identity(id))
        && !session
            .agents
            .iter()
            .filter_map(|agent| agent.session_id.as_deref())
            .any(|id| hidden.hides_session_identity(id))
}

fn frame(title: &str, status: &str, screen: String) -> Snapshot {
    Snapshot {
        summary: format!("{title}\n{status}"),
        screen,
        url: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::terminal_view::{test_session, FakeHost};

    #[test]
    fn live_terminal_reads_only_the_existing_visible_screen_and_stops_polling_on_close() {
        let target = test_session("target", "codex", true);
        let host = FakeHost::start(
            vec![target.clone()],
            &[("target", b"not visible\x1b[2J\x1b[Hscreen only")],
        );
        use crate::tui::{
            keys::{Action, State},
            live_test_view::Viewer,
        };
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        use ratatui::{backend::TestBackend, Terminal};

        let mut watch = Watch::open(&target, host.config(), Hidden::default()).unwrap();
        assert!(host.wait(|_| watch.snapshot().screen.contains("screen only")));
        let frame = watch.snapshot();
        assert!(!frame.screen.contains("not visible"));
        assert!(!frame.screen.contains('\x1b'));
        let worker = watch.worker.take().unwrap();
        let mut viewer = Viewer::default();
        viewer.observe(watch);

        for (width, height) in [(50, 16), (120, 20)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal
                .draw(|frame| {
                    let (_, view) = viewer.areas(frame.area());
                    viewer.render(frame, view.unwrap());
                })
                .unwrap();
        }
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let mut input = State::default();
        input.handle(key(KeyCode::Char('i')));
        for ch in "same chat input".chars() {
            input.handle(key(KeyCode::Char(ch)));
        }
        assert_eq!(
            input.handle(key(KeyCode::Enter)),
            Action::Submit("same chat input".into())
        );
        viewer.command(
            "close",
            || panic!("closing must not fetch the test run"),
            |_| panic!("closing must not open a browser"),
        );
        worker.join().unwrap();
        assert!(host
            .ops()
            .starts_with(&["hello".into(), "list".into(), "screen".into()]));
        assert!(host
            .ops()
            .iter()
            .all(|op| matches!(op.as_str(), "hello" | "list" | "screen")));
        assert!(host.writes().is_empty());
    }

    #[test]
    fn live_terminal_rechecks_exact_identity_and_protected_markers_before_screen() {
        let target = test_session("target", "codex", true);
        let mut linked = test_session("linked", "shell", true);
        linked.linked_session_id = Some("internal-owner".into());
        let host = FakeHost::start(vec![target.clone(), linked.clone()], &[]);
        let mut wrong = target.clone();
        wrong.started_ms += 1;
        let wrong = Watch::open(&wrong, host.config(), Hidden::default()).unwrap();
        assert!(host.wait(|_| wrong.snapshot().summary.contains("no disponible")));
        drop(wrong);

        let hidden = Hidden::default();
        hidden.suppress_integrator_session(&target.id);
        let blocked = Watch::open(&target, host.config(), hidden).unwrap();
        assert!(host.wait(|_| blocked.snapshot().summary.contains("no disponible")));
        drop(blocked);

        let hidden = Hidden::default();
        hidden.suppress_integrator_session("internal-owner");
        let blocked = Watch::open(&linked, host.config(), hidden).unwrap();
        assert!(host.wait(|_| blocked.snapshot().summary.contains("no disponible")));
        drop(blocked);
        assert_eq!(host.count("screen"), 0);
        assert!(exact_id("t-target").is_some_and(|id| id == "target"));
        assert_eq!(exact_id("target"), None);
        assert_eq!(exact_id("t-target extra"), None);
        assert_eq!(exact_id("t-"), None);
    }
}
