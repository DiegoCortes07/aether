//! Non-modal, read-only spectator and the isolated terminal used by approved live tests.

mod journal;
use super::{theme, Board, Panel, Picker, State};
use crate::live_test::Snapshot;
use crate::model::{Agent, AgentEvent, Kind};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::{Frame, Terminal};
use std::io::{self, IsTerminal};

pub(super) const USAGE: &str = "/live [open|close|note <texto>|history|show <ID>|terminal <t-ID>]";
const TITLE: &str = "Pruebas en vivo";
const READY: &str = "Aether live test";
const ISOLATED: &str = "Datos de ejemplo. Chat, terminales, comandos y configuración desactivados.";

#[derive(Default)]
pub(super) struct Viewer {
    open: bool,
    snapshot: Option<Snapshot>,
    hosted: Option<super::live_terminal::Watch>,
    journal: journal::JournalView,
    /// What the rail of «Riel · Órbita» shows of the run in course (bandeja-riel-orbita S13), read on the idle tick.
    progress: Option<crate::live_test::Progress>,
}

impl Viewer {
    pub(super) fn command(
        &mut self,
        arg: &str,
        snapshot: impl FnOnce() -> Option<Snapshot>,
        open: impl FnOnce(&str) -> Result<(), String>,
    ) -> String {
        match arg.trim() {
            "" if !self.open => {
                self.open = true;
                self.snapshot = snapshot();
                "Vista en vivo abierta. /live close la oculta sin detener las pruebas.".into()
            }
            "" | "close" => {
                self.open = false;
                self.snapshot = None;
                self.hosted = None;
                self.journal.forget();
                "Vista en vivo cerrada; las pruebas no se interrumpen.".into()
            }
            "open" if self.hosted.is_some() => "La vista de terminal no es una página web.".into(),
            "open" => match snapshot().and_then(|frame| frame.url) {
                Some(url) => match open(&url) {
                    Ok(()) => "Vista web local solicitada al navegador.".into(),
                    Err(reason) => reason,
                },
                None => "No hay una vista web local aprobada para abrir.".into(),
            },
            _ => format!("Uso: {USAGE}."),
        }
    }

    pub(super) fn observe(&mut self, watch: super::live_terminal::Watch) {
        self.open = true;
        self.journal.forget();
        self.snapshot = Some(watch.snapshot());
        self.hosted = Some(watch);
    }

    /// Called on the chat's idle tick, open or not: how far the run in course has got (`progress`, bandeja-riel-orbita
    /// S13), for the rail. True when that changed.
    pub(super) fn track(&mut self, progress: impl FnOnce() -> Option<crate::live_test::Progress>) -> bool {
        let next = progress();
        std::mem::replace(&mut self.progress, next) != next
    }

    /// How far the run in course has got, as the last idle tick read it; `None` with none running.
    pub(super) fn progress(&self) -> Option<crate::live_test::Progress> {
        self.progress
    }

    /// Called on the chat's existing idle tick. The spectator takes no snapshots while hidden.
    pub(super) fn poll(&mut self) -> bool {
        if self.journal.pinned() { return false; }
        self.update(crate::live_test::snapshot)
    }

    fn update(&mut self, snapshot: impl FnOnce() -> Option<Snapshot>) -> bool {
        if !self.open {
            return false;
        }
        let next = self
            .hosted
            .as_ref()
            .map(super::live_terminal::Watch::snapshot)
            .or_else(snapshot);
        let changed = match (&self.snapshot, &next) {
            (None, None) => false,
            (Some(a), Some(b)) => a.summary != b.summary || a.screen != b.screen || a.url != b.url,
            _ => true,
        };
        self.snapshot = next;
        changed
    }

    /// Both drawing and transcript hit-testing use this layout; neither focus nor the input bar belongs to the spectator.
    pub(super) fn areas(&self, area: Rect) -> (Rect, Option<Rect>) {
        if !self.open || area.height < 5 || area.width < 24 {
            return (area, None);
        }
        if area.width >= 100 {
            let width = (u32::from(area.width) * 3 / 5) as u16;
            let chat = Rect { width, ..area };
            let spectator = Rect::new(chat.right(), area.y, area.width - width, area.height);
            (chat, Some(spectator))
        } else {
            let height = if area.height >= 12 {
                area.height / 2
            } else {
                2
            };
            let spectator = Rect { height, ..area };
            let chat = Rect::new(area.x, spectator.bottom(), area.width, area.height - height);
            (chat, Some(spectator))
        }
    }

    pub(super) fn render(&self, frame: &mut Frame, area: Rect) {
        let heading = format!(" {TITLE} · /live close");
        let style = Style::new().fg(theme::TEXT).bg(theme::CANVAS);
        if area.height <= 2 {
            let status = self
                .snapshot
                .as_ref()
                .and_then(|snap| snap.summary.lines().nth(1))
                .unwrap_or("Sin ejecución");
            frame.render_widget(
                Paragraph::new(vec![Line::from(heading), Line::from(text_row(status))])
                    .style(style),
                area,
            );
            return;
        }
        let block = theme::panel(TITLE, theme::Halo::Idle)
            .style(style)
            .title_bottom(" /live close ");
        let body = block.inner(area);
        frame.render_widget(block, area);
        let Some(snapshot) = &self.snapshot else {
            frame.render_widget(
                Paragraph::new("Sin ejecución de pruebas en vivo.").style(style),
                body,
            );
            return;
        };

        let mut rows = snapshot.summary.lines().map(text_row);
        let target = rows.next().unwrap_or_default();
        let status = rows.next().unwrap_or_default();
        let mut lines = vec![
            Line::from(Span::styled(target, Style::new().fg(theme::MUTED))),
            Line::from(Span::styled(
                status,
                Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD),
            )),
        ];
        let steps: Vec<_> = rows.collect();
        let running = |line: &str| {
            line.split_once(". [")
                .is_some_and(|(_, state)| state.starts_with("Running]"))
        };
        let active = steps.iter().position(|line| running(line));
        let has_screen = !snapshot.screen.is_empty();
        let remaining = usize::from(body.height).saturating_sub(lines.len());
        let budget = if has_screen { remaining / 2 } else { remaining };
        if budget > 0 {
            let shown = if budget >= steps.len() || budget <= 1 {
                budget
            } else {
                budget - 1
            };
            let start = active.map_or(0, |idx| idx.saturating_sub(shown.saturating_sub(1)));
            lines.extend(steps.iter().skip(start).take(shown).map(|line| {
                let color = if running(line) {
                    theme::CYAN
                } else {
                    theme::TEXT
                };
                Line::from(Span::styled(line.clone(), Style::new().fg(color)))
            }));
            let omitted = steps.len().saturating_sub(shown);
            if omitted > 0 && shown < budget {
                lines.push(Line::from(Span::styled(
                    format!("… {omitted} pasos fuera de vista"),
                    Style::new().fg(theme::MUTED),
                )));
            }
        }
        if has_screen && lines.len() < usize::from(body.height) {
            lines.push(Line::from(theme::hint("Pantalla TUI · recorte en vivo")));
            let room = usize::from(body.height).saturating_sub(lines.len());
            // Keep the actual screen's row breaks and spaces. Never send terminal control sequences or interpret them.
            lines.extend(
                snapshot
                    .screen
                    .lines()
                    .take(room)
                    .map(|line| Line::from(text_row(line))),
            );
        } else if snapshot.url.is_some() && lines.len() < usize::from(body.height) {
            lines.push(Line::from(theme::hint(
                "/live open · abrir vista web local",
            )));
        }
        frame.render_widget(Paragraph::new(lines).style(style), body);
    }
}

fn text_row(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

/// Use the normal board, navigation and chat renderer, but not the production startup or event-dispatch loop:
/// those can reach observer, host, provider, clipboard, credential, settings and external command surfaces.
struct Target {
    state: State,
    board: Board,
    picker: Picker,
    panel: Panel,
    now: u64,
}

impl Target {
    fn new() -> Self {
        let now = crate::collector::now_ms();
        let mut board = Board::default();
        // These in-memory fixture events exercise real radar and detail navigation. They are not captured sessions.
        let mut first = AgentEvent::new(Agent::Claude, "example-1", now, Kind::Prompt);
        first.project = Some("live-test-fixture".into());
        let mut second = AgentEvent::new(Agent::Codex, "example-2", now, Kind::Prompt);
        second.project = first.project.clone();
        board.sync(
            Some(super::Mirror {
                key: [1, 0, 0],
                coverage: super::Coverage::Live,
                offset_min: 0,
                events: Some(vec![first, second]),
            }),
            now,
        );
        Self {
            state: State::default(),
            board,
            picker: Picker::default(),
            panel: Panel::unavailable(ISOLATED),
            now,
        }
    }

    /// The production key machine cannot dispatch clipboard, shell, prompt, modal, or host actions from this allowlist.
    fn key(&mut self, key: KeyEvent, area: Rect) -> bool {
        if key.kind == KeyEventKind::Release
            || !key.modifiers.difference(KeyModifiers::SHIFT).is_empty()
            || !matches!(
                key.code,
                KeyCode::Up
                    | KeyCode::Down
                    | KeyCode::Left
                    | KeyCode::Right
                    | KeyCode::Tab
                    | KeyCode::Esc
                    | KeyCode::F(1)
                    | KeyCode::Char('?' | '0'..='9')
            )
        {
            return false;
        }
        self.state.window = self.board.window_open();
        self.state.help_bounds = super::help_bounds(area, &self.state, None);
        match self.state.handle(key) {
            action @ (super::Action::Move(_) | super::Action::ToggleGroup) => {
                self.board.act(&action, self.now)
            }
            super::Action::Window(win) => {
                let rows = super::input_rows(&self.state, area, None);
                let size = super::detail_size_with(area, false, rows, self.state.fit);
                self.board.window(win, size)
            }
            super::Action::Redraw | super::Action::OpenHelp | super::Action::CloseHelp => true,
            _ => false,
        }
    }

    fn render(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let body = target_body(area);
        super::sync_fit(&mut self.state, body, self.board.content(), None);
        super::render_board_chat_in(
            frame,
            body,
            &self.state,
            None,
            self.board.content(),
            &self.picker,
            Some(&self.panel),
        );
        if area.height > 0 {
            let footer = Rect::new(area.x, body.bottom(), area.width, 1);
            frame.render_widget(
                Paragraph::new(format!("{READY} · datos de ejemplo · solo lectura"))
                    .style(Style::new().fg(theme::TEXT).bg(theme::CANVAS)),
                footer,
            );
        }
        theme::repaint(frame.buffer_mut(), Rect::default());
    }
}

fn target_body(area: Rect) -> Rect {
    Rect {
        height: area.height.saturating_sub(1),
        ..area
    }
}

pub(super) fn run_target() -> i32 {
    if !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        eprintln!("{}", super::NOT_INTERACTIVE);
        return 2;
    }
    let guard = match super::Guard::enter(super::Console) {
        Ok(guard) => guard,
        Err(error) => {
            eprintln!("aether-tui: {error}");
            return 1;
        }
    };
    match super::finish(guard, || {
        let mut target = Target::new();
        let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
        terminal.draw(|frame| target.render(frame))?;
        loop {
            let redraw = match event::read()? {
                Event::Resize(..) => true,
                Event::Key(key)
                    if key.kind == KeyEventKind::Press
                        && key.code == KeyCode::Char('c')
                        && key.modifiers == KeyModifiers::CONTROL =>
                {
                    return Ok(())
                }
                Event::Key(key) => {
                    let dimensions = terminal.size()?;
                    target.key(
                        key,
                        target_body(Rect::new(0, 0, dimensions.width, dimensions.height)),
                    )
                }
                _ => false,
            };
            if redraw {
                terminal.draw(|frame| target.render(frame))?;
            }
        }
    }) {
        super::Exit::Quit => 0,
        super::Exit::Failed(error) => {
            eprintln!("aether-tui: {error}");
            1
        }
        super::Exit::RestoreFailed => {
            eprintln!("{}", super::RESTORE_FAILED);
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::keys::Focus;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::{backend::TestBackend, layout::Rect, Terminal};
    use std::cell::Cell;

    #[test]
    fn live_test_viewer_toggles_without_opening_and_only_opens_snapshot_url() {
        let mut viewer = Viewer::default();
        let calls = Cell::new(0);
        let open = |url: &str| {
            assert_eq!(url, "http://127.0.0.1:3000/app");
            calls.set(calls.get() + 1);
            Ok(())
        };
        let snap = || {
            Some(crate::live_test::Snapshot {
                summary: "Local web\nCurrent: 1/2\n1. [Running] open app\n2. [Pending] inspect"
                    .into(),
                screen: String::new(),
                url: Some("http://127.0.0.1:3000/app".into()),
            })
        };
        viewer.command("", snap, open);
        assert!(viewer.open);
        viewer.command("open http://127.0.0.1:4000", snap, open);
        viewer.command("open", || None, open);
        assert_eq!(calls.get(), 0);
        viewer.command("open", snap, open);
        assert_eq!(calls.get(), 1);
        viewer.command("close", snap, open);
        assert!(!viewer.open);
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn live_test_viewer_preserves_room_for_chat_and_keeps_real_screen_separate() {
        let viewer = Viewer {
            open: true,
            snapshot: Some(crate::live_test::Snapshot {
                summary: "Isolated Aether TUI\nCurrent: 2/3\n1. [Passed] ready\n2. [Running] help\n3. [Pending] return".into(),
                screen: "  ╭── Radar ──╮\n  │ actual row │".into(),
                url: None,
            }),
            ..Viewer::default()
        };
        for (width, height) in [(54, 18), (120, 20)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            let area = Rect::new(0, 0, width, height);
            let (chat, spectator) = viewer.areas(area);
            let spectator = spectator.unwrap();
            assert!(!chat.intersects(spectator));
            assert!(chat.height >= 6 && chat.width >= 24);
            terminal
                .draw(|frame| viewer.render(frame, spectator))
                .unwrap();
            let buffer = terminal.backend().buffer();
            let screen = buffer
                .content
                .chunks(usize::from(width))
                .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n");
            assert!(screen.contains("Current: 2/3"));
            assert!(screen.contains("2. [Running] help"));
            assert!(screen.contains("  │ actual row │"));
        }
    }

    #[test]
    fn live_test_refresh_leaves_input_and_the_compact_chat_view_available() {
        let mut state = State::default();
        state.fill("draft still here");
        let before = state.text();
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        assert_eq!(
            state.handle(key(KeyCode::Esc)),
            super::super::Action::LeaveInput
        );
        assert_eq!(state.focus, Focus::Navigation);
        for ch in "/live".chars() {
            state.handle(key(KeyCode::Char(ch)));
        }
        let super::super::Action::Command(text) = state.handle(key(KeyCode::Enter)) else {
            panic!("the existing command mode must route /live");
        };
        let mut panel = Panel::no_session();
        panel.run_command_scoped(&text, None);
        let focus = state.focus;
        let status = || {
            Some(Snapshot {
                summary: "Local web\nCurrent: 1/1\n1. [Running] check".into(),
                screen: String::new(),
                url: None,
            })
        };
        panel.live_test.snapshot = None;
        assert!(panel.live_test.update(status));
        assert!(!panel.live_test.update(status));
        assert_eq!(state.focus, focus);
        assert_eq!(state.text(), before);

        let mut terminal = Terminal::new(TestBackend::new(32, 7)).unwrap();
        let area = Rect::new(0, 0, 32, 7);
        let (chat, spectator) = panel.live_test.areas(area);
        assert_eq!(chat.height, 5);
        terminal
            .draw(|frame| panel.live_test.render(frame, spectator.unwrap()))
            .unwrap();
        let visible = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect::<String>();
        assert!(visible.contains("Current: 1/1"));
        panel.run_command_scoped("live close", None);
        assert!(!panel
            .live_test
            .update(|| panic!("a hidden spectator must not read snapshots")));
        assert_eq!(panel.live_test.areas(area), (area, None));
        assert_eq!(state.text(), before);
    }

    #[test]
    fn live_test_target_uses_help_and_ignores_effectful_keys() {
        let mut target = Target::new();
        let area = Rect::new(0, 0, 100, 34);
        let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        for code in [
            KeyCode::Char('/'),
            KeyCode::Char('n'),
            KeyCode::Char('m'),
            KeyCode::Char('o'),
            KeyCode::Enter,
        ] {
            assert!(!target.key(key(code), area));
        }
        assert_eq!(target.state.focus, Focus::Navigation);
        assert!(target.state.input.is_empty());
        assert!(target.state.modal.is_none());
        terminal.draw(|frame| target.render(frame)).unwrap();
        let before = terminal.backend().buffer().clone();
        assert!(target.key(key(KeyCode::Char('?')), area));
        assert_eq!(target.state.modal, Some(super::super::Modal::Legend));
        terminal.draw(|frame| target.render(frame)).unwrap();
        assert_ne!(&before, terminal.backend().buffer());
        assert!(target.key(key(KeyCode::Esc), area));
        assert!(target.state.modal.is_none());
        terminal.draw(|frame| target.render(frame)).unwrap();
        assert_eq!(&before, terminal.backend().buffer());
        assert!(target.key(key(KeyCode::Down), area));
        assert!(target.key(key(KeyCode::Char('1')), area));
        assert!(target.board.window_open());
    }
}
