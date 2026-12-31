//! The small windows the radar opens to manage its terminals (terminal-manager S8): the new-terminal picker of `n` and
//! the name prompt of `r` (`Rename`).
//! Pure state and drawing: while one is open the loop hands it every key (`Board::manage`), and what it hands back as
//! `Outcome::Run` is a line of the input bar the loop runs as if it had been typed (`Panel::run_command_scoped`), so
//! AETHER's confirmation card still asks «sí» before anything starts.
//!
//! Nube returns an exact approved run, never a command line. Only local programs use the three steps. The programs the host can start (`Launcher::new` gets them): Up/Down or `j`/`k` move,
//! Enter goes on, Esc or `q` close it. The folders (the selected session's project first, so Enter twice starts there,
//! then the hosted terminal's folder, the other projects of the radar and the missions' worktrees), and a last row to
//! type one: Enter on a folder runs `/new <programa> @"<carpeta>"` (no task: the agent opens idle), Esc goes back to the
//! programs. The typed path: every character is text (AltGr too), Backspace deletes, a paste is one line of it, Enter
//! runs `/new` with it (an empty one runs nothing) and Esc goes back to the folders. Ctrl+C closes the picker from any
//! step, as it clears the radar filter. A held key repeats only the arrows and the typing; a release counts for nothing.
use super::select::{self, Columns, Item};
use super::theme;
use crate::aether::compute::CloudTab;
use crate::terminal::protocol::SessionInfo;
use std::sync::mpsc::{Receiver, TryRecvError};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::Line;
use ratatui::widgets::{Clear, Paragraph};
use ratatui::Frame;

#[cfg(test)]
mod tests;

/// Why a folder is offered, as its row says it.
pub(crate) const SESSION_PROJECT: &str = "proyecto de la sesión seleccionada";
pub(crate) const TERMINAL_FOLDER: &str = "carpeta de la terminal seleccionada";
pub(crate) const RADAR_PROJECT: &str = "proyecto del radar";
pub(crate) const MISSION_WORKTREE: &str = "worktree de una misión";
/// The last row of the folders.
pub(crate) const TYPE_FOLDER: &str = "escribir otra carpeta…";
/// What the window says under its rows: nothing starts from here alone.
pub(crate) const ASKS: &str = "AETHER te pedirá «sí» antes de iniciarla.";
const TITLE: &str = "Nueva terminal";
const PATH_PROMPT: &str = "carpeta ❯ ";
const KEYS_PROGRAMS: &str = "↑↓ elige · Enter sigue · Esc cierra";
const KEYS_FOLDERS: &str = "↑↓ elige · Enter inicia · Esc vuelve";
const KEYS_PATH: &str = "Enter inicia · Esc vuelve";
/// The least the window asks for; its rows can widen it up to `MAX_WIDTH`.
const WIDTH: u16 = 78;

/// A program the host can start: its id (what `/new` takes) and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Program {
    pub(crate) id: String,
    pub(crate) label: String,
}

/// A folder the picker offers, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Folder {
    pub(crate) path: String,
    pub(crate) why: &'static str,
}

/// What is open over the radar.
pub(crate) enum Manage {
    New(Launcher),
    Rename(Rename),
}

/// The name prompt of `r` (terminal-manager S8): the name this computer gives one hosted terminal, typed like the radar
/// filter. It starts from the name the terminal has; Enter runs `/alias t-<id> <nombre>` (an empty name takes it away),
/// Esc or Ctrl+C close it and nothing changes.
pub(crate) struct Rename {
    id: String,
    /// What the window's title says of the terminal (its program and title).
    what: String,
    text: String,
}

const RENAME_PROMPT: &str = "nombre ❯ ";
const KEYS_RENAME: &str = "Enter guarda · Esc cancela";
/// What the name prompt says under its line.
pub(crate) const RENAME_NOTE: &str = "Solo en este equipo (tui-settings.json); vacío, le quita el nombre.";

impl Rename {
    /// The prompt for terminal `id` (`what`: its program and title), starting from `current`, its name now.
    pub(crate) fn new(id: &str, what: &str, current: Option<&str>) -> Self {
        Self { id: id.to_owned(), what: what.to_owned(), text: current.unwrap_or_default().to_owned() }
    }

    pub(crate) fn key(&mut self, key: KeyEvent) -> Outcome {
        if key.kind == KeyEventKind::Release {
            return Outcome::None;
        }
        if is_ctrl_c(key) {
            return if key.kind == KeyEventKind::Press { Outcome::Close } else { Outcome::None };
        }
        let held = key.kind == KeyEventKind::Repeat;
        match key.code {
            KeyCode::Char(c) if types_text(key.modifiers) && !c.is_control() => {
                self.text.push(c);
                Outcome::Redraw
            }
            KeyCode::Backspace => if self.text.pop().is_some() { Outcome::Redraw } else { Outcome::None },
            KeyCode::Enter if !held => Outcome::Run(format!("alias t-{} {}", self.id, self.text.trim()).trim_end().to_owned()),
            KeyCode::Esc if !held => Outcome::Close,
            _ => Outcome::None,
        }
    }

    pub(crate) fn paste(&mut self, text: &str) -> Outcome {
        let line = one_line(text);
        if line.is_empty() { return Outcome::None; }
        self.text.push_str(&line);
        Outcome::Redraw
    }
}

/// What the loop does after a key or a paste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    None,
    Redraw,
    /// The window closed and nothing runs.
    Close,
    /// The window closed: run this line (the command without its `/`) as if it had been typed.
    Run(String),
    BrowseCloud,
    Cloud(CloudTab),
}

pub(crate) enum CloudReply {
    Tabs(Vec<CloudTab>),
    Open(Box<SessionInfo>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Program,
    Folder,
    Path,
    Cloud,
}

/// The new-terminal picker of `n`.
pub(crate) struct Launcher {
    programs: Vec<Program>,
    folders: Vec<Folder>,
    cloud: Option<Vec<CloudTab>>,
    tab: usize,
    waiting: Option<Receiver<Result<CloudReply, String>>>,
    step: Step,
    program: usize,
    /// The folder row: one of `folders`, or `folders.len()` for the row that types one.
    folder: usize,
    typed: String,
}

/// Whether a character key with these modifiers is typed text: plain, Shift, or AltGr (Windows reports it as Ctrl+Alt).
fn types_text(mods: KeyModifiers) -> bool {
    mods.contains(KeyModifiers::CONTROL) == mods.contains(KeyModifiers::ALT)
}

/// Ctrl+C, either case.
fn is_ctrl_c(key: KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT) && matches!(key.code, KeyCode::Char('c' | 'C'))
}

/// `text` as one line of a typed field: line breaks become spaces, other control characters go.
fn one_line(text: &str) -> String {
    text.chars().filter_map(|c| match c {
        '\n' | '\r' | '\t' => Some(' '),
        c if c.is_control() => None,
        c => Some(c),
    }).collect()
}

/// `/new` for `program` in `folder`, as the input bar types it: the folder after `@`, quoted, so blanks stay in it.
pub(crate) fn new_command(program: &str, folder: &str) -> String {
    format!("new {program} @\"{}\"", folder.replace('"', ""))
}

impl Launcher {
    pub(crate) fn new(programs: Vec<Program>, folders: Vec<Folder>) -> Self {
        Self { programs, folders, cloud: None, tab: 0, waiting: None, step: Step::Program, program: 0, folder: 0, typed: String::new() }
    }

    /// Direct open from a selected cloud activity row; the worker captures its stable run id.
    pub(crate) fn opening(tab: CloudTab, reply: Receiver<Result<CloudReply, String>>) -> Self {
        let mut launcher = Self::new(Vec::new(), Vec::new()).with_cloud(vec![tab]);
        launcher.step = Step::Cloud;
        launcher.wait_for(reply);
        launcher
    }

    /// The cloud row stays after all local programs, including when there are none.
    pub(crate) fn with_cloud(mut self, choices: Vec<CloudTab>) -> Self {
        self.cloud = Some(choices);
        self
    }

    pub(crate) fn set_tabs(&mut self, tabs: Vec<CloudTab>) {
        self.cloud = Some(tabs);
        self.tab = 0;
    }

    pub(crate) fn wait_for(&mut self, reply: Receiver<Result<CloudReply, String>>) {
        self.waiting = Some(reply);
    }

    /// Dropping the picker drops the receiver too. A late reply cannot steal the keyboard.
    pub(crate) fn poll_cloud(&mut self) -> Option<Result<CloudReply, String>> {
        let reply = match self.waiting.as_ref()?.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("No se pudo consultar la terminal de la nube.".into()),
        };
        self.waiting = None;
        Some(reply)
    }

    fn tabs(&self) -> &[CloudTab] { self.cloud.as_deref().unwrap_or_default() }

    fn chosen(&self) -> Option<&Program> {
        self.programs.get(self.program)
    }

    fn run(&self, folder: &str) -> Outcome {
        match self.chosen() {
            Some(program) => Outcome::Run(new_command(&program.id, folder.trim())),
            None => Outcome::Close,
        }
    }

    /// Moves `at` one row within `rows`, clamped; `Redraw` when it moved.
    fn step_in(at: &mut usize, rows: usize, down: bool) -> Outcome {
        let next = if down { (*at + 1).min(rows.saturating_sub(1)) } else { at.saturating_sub(1) };
        if next == *at { return Outcome::None; }
        *at = next;
        Outcome::Redraw
    }

    pub(crate) fn key(&mut self, key: KeyEvent) -> Outcome {
        if key.kind == KeyEventKind::Release {
            return Outcome::None;
        }
        if is_ctrl_c(key) {
            return if key.kind == KeyEventKind::Press { Outcome::Close } else { Outcome::None };
        }
        let held = key.kind == KeyEventKind::Repeat;
        let down = match key.code {
            KeyCode::Down => Some(true),
            KeyCode::Up => Some(false),
            KeyCode::Char('j') if self.step != Step::Path => Some(true),
            KeyCode::Char('k') if self.step != Step::Path => Some(false),
            _ => None,
        };
        if self.waiting.is_some() {
            return if !held && key.code == KeyCode::Esc { Outcome::Close } else { Outcome::None };
        }
        if self.step == Step::Path {
            return match key.code {
                KeyCode::Char(c) if types_text(key.modifiers) && !c.is_control() => {
                    self.typed.push(c);
                    Outcome::Redraw
                }
                KeyCode::Backspace => if self.typed.pop().is_some() { Outcome::Redraw } else { Outcome::None },
                KeyCode::Enter if !held && !self.typed.trim().is_empty() => self.run(&self.typed.clone()),
                KeyCode::Esc if !held => {
                    self.step = Step::Folder;
                    Outcome::Redraw
                }
                _ => Outcome::None,
            };
        }
        if !key.modifiers.difference(KeyModifiers::SHIFT).is_empty() {
            return Outcome::None;
        }
        if let Some(down) = down {
            return match self.step {
                Step::Program => Self::step_in(&mut self.program, self.programs.len() + usize::from(self.cloud.is_some()), down),
                Step::Cloud => {
                    let n = self.tabs().len();
                    Self::step_in(&mut self.tab, n, down)
                }
                _ => Self::step_in(&mut self.folder, self.folders.len() + 1, down),
            };
        }
        if held {
            return Outcome::None;
        }
        match (self.step, key.code) {
            (Step::Program, KeyCode::Enter) if self.chosen().is_some() => {
                self.step = Step::Folder;
                self.folder = 0;
                Outcome::Redraw
            }
            (Step::Program, KeyCode::Enter) if self.cloud.is_some() => {
                self.step = Step::Cloud;
                if self.tabs().is_empty() { Outcome::BrowseCloud } else { Outcome::Redraw }
            }
            (Step::Cloud, KeyCode::Enter) => self.tabs().get(self.tab).cloned().map_or(Outcome::None, Outcome::Cloud),
            (Step::Program, KeyCode::Esc | KeyCode::Char('q')) => Outcome::Close,
            (Step::Folder, KeyCode::Enter) => match self.folders.get(self.folder) {
                Some(folder) => self.run(&folder.path.clone()),
                None => {
                    self.step = Step::Path;
                    Outcome::Redraw
                }
            },
            (Step::Folder | Step::Cloud, KeyCode::Esc | KeyCode::Char('q')) => {
                self.step = Step::Program;
                Outcome::Redraw
            }
            _ => Outcome::None,
        }
    }

    /// A paste: one line of the typed path; anywhere else it does nothing.
    pub(crate) fn paste(&mut self, text: &str) -> Outcome {
        if self.step != Step::Path {
            return Outcome::None;
        }
        let line = one_line(text);
        if line.is_empty() { return Outcome::None; }
        self.typed.push_str(&line);
        Outcome::Redraw
    }

    fn title(&self) -> String {
        match (self.step, self.chosen()) {
            (Step::Cloud, _) => "Nube · terminales existentes".into(),
            (Step::Program, _) | (_, None) => format!("{TITLE} · programa"),
            (Step::Folder, Some(p)) => format!("{TITLE} · carpeta para {}", p.id),
            (Step::Path, Some(p)) => format!("{TITLE} · escribe la carpeta para {}", p.id),
        }
    }

    /// The colour of the program chosen, once the window is about it; none while the programs are listed.
    fn accent(&self) -> Option<Color> {
        self.chosen().filter(|_| self.step != Step::Program).map(|p| select::brand(&p.id).1)
    }

    /// The rows of the step on screen and the chosen one: a program with its brand and the word `/new` takes, a folder and
    /// why it is offered, and the row that types one.
    fn rows(&self) -> (Vec<Item>, usize) {
        match self.step {
            Step::Program => {
                let row = |p: &Program| Item::new(p.label.as_str()).of_agent(select::brand(&p.id)).cell(p.id.as_str());
                let mut items: Vec<_> = self.programs.iter().map(row).collect();
                if self.cloud.is_some() { items.push(Item::new("Nube").cell("terminales existentes")); }
                (items, self.program)
            }
            Step::Cloud if self.tabs().is_empty() => {
                let label = if self.waiting.is_some() { "Buscando sesiones…" } else { "No hay sesiones disponibles" };
                (vec![Item::new(label)], 0)
            }
            Step::Cloud => {
                let rows = self.tabs().iter().map(|tab| {
                    let folder = tab.root.file_name().unwrap_or_default().to_string_lossy();
                    Item::new(&tab.agent).of_agent(select::brand(&tab.agent.to_ascii_lowercase()))
                        .cell(format!("@{}", tab.machine)).cell(format!("{:.8}", tab.run)).cell(one_line(&folder))
                }).collect();
                (rows, self.tab)
            }
            Step::Folder => (self.folders.iter().map(|f| Item::path(&f.path).cell(f.why)).chain(std::iter::once(Item::new(TYPE_FOLDER))).collect(), self.folder),
            Step::Path => (Vec::new(), 0),
        }
    }
}

impl Manage {
    /// A key while the window is open.
    pub(crate) fn key(&mut self, key: KeyEvent) -> Outcome {
        match self {
            Manage::New(launcher) => launcher.key(key),
            Manage::Rename(rename) => rename.key(key),
        }
    }

    /// A paste while the window is open.
    pub(crate) fn paste(&mut self, text: &str) -> Outcome {
        match self {
            Manage::New(launcher) => launcher.paste(text),
            Manage::Rename(rename) => rename.paste(text),
        }
    }
}

/// The first row in view when `visible` rows fit: the window follows the chosen one.
fn window_start(chosen: usize, visible: usize) -> usize {
    (chosen + 1).saturating_sub(visible)
}

/// Draws the open window centred in `body` (the area between the telemetry bar and the input row), as the pickers of
/// `/model` and the other lists look: a floating window over the dimmed screen, its rows in columns, its keys on the
/// bottom border. On a short screen the free lines go first, then the note.
pub(crate) fn render(frame: &mut Frame, body: Rect, manage: &Manage) {
    // As wide as its rows need, as the other selection windows are.
    let wanted = if let Manage::New(launcher) = manage { Columns::of(&launcher.rows().0).width() + 2 } else { 0 };
    let width = u16::try_from(wanted).unwrap_or(u16::MAX).clamp(WIDTH, super::provider::MAX_WIDTH).min(body.width);
    if width < 12 || body.height < 5 {
        return;
    }
    let inner = usize::from(width - 2);
    let text = select::text_width(inner);
    let field = |prompt: &str, typed: &str| select::indented(select::field(prompt, typed, text));
    let (title, typed, (items, chosen), keys, note) = match manage {
        Manage::New(launcher) => {
            let typed = (launcher.step == Step::Path).then(|| field(PATH_PROMPT, &launcher.typed));
            let keys = match launcher.step {
                Step::Program => KEYS_PROGRAMS,
                Step::Folder => KEYS_FOLDERS,
                Step::Path => KEYS_PATH,
                Step::Cloud if launcher.waiting.is_some() => "Esc cierra",
                Step::Cloud if launcher.tabs().is_empty() => "Esc vuelve",
                Step::Cloud => "↑↓ elige · Enter abre · Esc vuelve",
            };
            let note = match launcher.step {
                Step::Program if launcher.chosen().is_none() => "Abre una sesión existente sin iniciar otro encargo.",
                Step::Cloud if launcher.waiting.is_some() && !launcher.tabs().is_empty() => "Abriendo la terminal…",
                Step::Cloud if launcher.tabs().is_empty() => "Aquí aparecen los agentes con un encargo vigente aprobado en el chat.",
                Step::Cloud => "Ctrl+] vuelve al radar sin cerrar la sesión.",
                _ => ASKS,
            };
            (launcher.title(), typed, launcher.rows(), keys, note)
        }
        Manage::Rename(rename) => (format!("Nombre de t-{} ({})", rename.id, rename.what), Some(field(RENAME_PROMPT, &rename.text)), (Vec::new(), 0), KEYS_RENAME, RENAME_NOTE),
    };
    let rows = items.len() + usize::from(typed.is_some());
    let height = usize::from(body.height) - 2;
    // Free lines at the borders and between the rows and the note; then the note.
    let (pad, noted) = if height >= rows + 4 { (1, true) } else { (0, height >= rows + 2) };
    let room = height.saturating_sub(2 * pad + if noted { 2 } else { 0 }).min(rows).max(1);
    let top = window_start(chosen, room);
    let columns = Columns::of(&items).fit(inner);
    let accent = if let Manage::New(launcher) = manage { launcher.accent() } else { None };
    let mut lines = vec![Line::default(); pad];
    lines.extend(typed);
    lines.extend(items.iter().enumerate().skip(top).take(room).map(|(i, item)| select::line(item, &columns, (i == chosen).then(|| item.mark(accent)), inner)));
    if noted {
        lines.push(Line::default());
        lines.push(select::indented(Line::styled(select::clip(note, text), Style::new().fg(theme::MUTED))));
    }
    lines.extend(vec![Line::default(); pad]);
    let height = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX).min(body.height);
    let area = Rect::new(body.x + (body.width - width) / 2, body.y + (body.height - height) / 2, width, height);
    let place = (room < items.len()).then_some((chosen + 1, items.len()));
    super::provider::dim_backdrop(frame.buffer_mut(), body);
    super::provider::cast_shadow(frame.buffer_mut(), body, area);
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(select::frame(&title, keys, place, width, accent)).style(Style::new().fg(theme::TEXT).bg(theme::SURFACE)), area);
    let from = area.y + 1 + u16::try_from(pad).unwrap_or_default();
    select::thumb(frame.buffer_mut(), area, from, top, room, items.len());
}
