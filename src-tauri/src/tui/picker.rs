//! The small windows the radar opens to manage its terminals (terminal-manager S8): the new-terminal picker of `n` and
//! the name prompt of `r` (`Rename`).
//! Pure state and drawing: while one is open the loop hands it every key (`Board::manage`), and what it hands back as
//! `Outcome::Run` is a line of the input bar the loop runs as if it had been typed (`Panel::run_command_scoped`), so
//! AETHER's confirmation card still asks «sí» before anything starts.
//!
//! The picker has three steps. The programs the host can start (`Launcher::new` gets them): Up/Down or `j`/`k` move,
//! Enter goes on, Esc or `q` close it. The folders (the selected session's project first, so Enter twice starts there,
//! then the hosted terminal's folder, the other projects of the radar and the missions' worktrees), and a last row to
//! type one: Enter on a folder runs `/new <programa> @"<carpeta>"` (no task: the agent opens idle), Esc goes back to the
//! programs. The typed path: every character is text (AltGr too), Backspace deletes, a paste is one line of it, Enter
//! runs `/new` with it (an empty one runs nothing) and Esc goes back to the folders. Ctrl+C closes the picker from any
//! step, as it clears the radar filter. A held key repeats only the arrows and the typing; a release counts for nothing.
use super::commands::clip;
use super::theme;
use super::tree::CURSOR;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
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
const KEYS_PROGRAMS: &str = " ↑↓ elige · Enter sigue · Esc cierra ";
const KEYS_FOLDERS: &str = " ↑↓ elige · Enter inicia · Esc vuelve ";
const KEYS_PATH: &str = " Enter inicia · Esc vuelve ";
/// The widest the window gets.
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
const KEYS_RENAME: &str = " Enter guarda · Esc cancela ";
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Program,
    Folder,
    Path,
}

/// The new-terminal picker of `n`.
pub(crate) struct Launcher {
    programs: Vec<Program>,
    folders: Vec<Folder>,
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
        Self { programs, folders, step: Step::Program, program: 0, folder: 0, typed: String::new() }
    }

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
                Step::Program => Self::step_in(&mut self.program, self.programs.len(), down),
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
            (Step::Program, KeyCode::Esc | KeyCode::Char('q')) => Outcome::Close,
            (Step::Folder, KeyCode::Enter) => match self.folders.get(self.folder) {
                Some(folder) => self.run(&folder.path.clone()),
                None => {
                    self.step = Step::Path;
                    Outcome::Redraw
                }
            },
            (Step::Folder, KeyCode::Esc | KeyCode::Char('q')) => {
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
            (Step::Program, _) | (_, None) => format!("{TITLE} · programa"),
            (Step::Folder, Some(p)) => format!("{TITLE} · carpeta para {}", p.id),
            (Step::Path, Some(p)) => format!("{TITLE} · escribe la carpeta para {}", p.id),
        }
    }

    /// The rows of the step on screen, `(label, rest, chosen)`.
    fn rows(&self) -> Vec<(String, String, bool)> {
        match self.step {
            Step::Program => self.programs.iter().enumerate().map(|(i, p)| (p.id.clone(), format!("  {}", p.label), i == self.program)).collect(),
            Step::Folder => self.folders.iter().enumerate()
                .map(|(i, f)| (f.path.clone(), format!("  {}", f.why), i == self.folder))
                .chain(std::iter::once((TYPE_FOLDER.to_owned(), String::new(), self.folder == self.folders.len())))
                .collect(),
            Step::Path => Vec::new(),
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

/// `text` cut to `width` characters from its start, «…» first when something was dropped: a long folder keeps its end,
/// the part that names it, in view.
fn clip_start(text: &str, width: usize) -> String {
    let count = text.chars().count();
    if count <= width {
        return text.to_owned();
    }
    std::iter::once('…').filter(|_| width > 0).chain(text.chars().skip(count + 1 - width.max(1))).collect()
}

/// One row: the `❯` gutter on the chosen one, the label in lavender, the rest muted, on the selection tint when chosen,
/// as in the provider picker and the command preview. A long label loses its start (`clip_start`), keeping room for the
/// rest when it can.
fn row_line(label: &str, rest: &str, chosen: bool, width: usize) -> Line<'static> {
    let gutter = if chosen { CURSOR } else { "  " };
    let room = width.saturating_sub(2);
    let label = clip_start(label, room.saturating_sub(rest.chars().count()).max(room.min(24)));
    let rest = clip(rest, width.saturating_sub(2 + label.chars().count()));
    let used = 2 + label.chars().count() + rest.chars().count();
    let weight = if chosen { Modifier::BOLD } else { Modifier::empty() };
    let line = Line::from(vec![
        Span::styled(gutter, Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)),
        Span::styled(label, Style::new().fg(theme::LAVENDER).add_modifier(weight)),
        Span::styled(rest, Style::new().fg(if chosen { theme::NEUTRAL } else { theme::MUTED })),
        Span::raw(" ".repeat(width.saturating_sub(used))),
    ]);
    if chosen { line.style(Style::new().bg(theme::SELECTED_BG)) } else { line }
}

/// A typed field: its prompt in cyan, the text, and a cursor bar after it.
fn field_line(prompt: &str, text: &str, width: usize) -> Line<'static> {
    let room = width.saturating_sub(prompt.chars().count() + 1);
    // The end of a long text stays in view: that is where the cursor is.
    let shown: String = text.chars().skip(text.chars().count().saturating_sub(room)).collect();
    Line::from(vec![
        Span::styled(prompt.to_owned(), Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)),
        Span::styled(shown, Style::new().fg(theme::TEXT)),
        Span::styled("▏", Style::new().fg(theme::CYAN)),
    ])
}

/// The first row in view when `visible` rows fit: the window follows the chosen one.
fn window_start(chosen: usize, visible: usize) -> usize {
    (chosen + 1).saturating_sub(visible)
}

/// Draws the open window centred in `body` (the area between the telemetry bar and the input row): a floating window
/// with the lavender halo on the lifted surface, its keys on the bottom border.
pub(crate) fn render(frame: &mut Frame, body: Rect, manage: &Manage) {
    let width = body.width.min(WIDTH);
    if width < 12 || body.height < 5 {
        return;
    }
    let inner = usize::from(width - 2);
    let (title, mut lines, keys, note): (String, Vec<Line>, &str, &str) = match manage {
        Manage::New(launcher) => {
            let (lines, keys) = match launcher.step {
                Step::Path => (vec![field_line(PATH_PROMPT, &launcher.typed, inner)], KEYS_PATH),
                step => {
                    let rows = launcher.rows();
                    let room = usize::from(body.height.saturating_sub(4)).max(1);
                    let chosen = rows.iter().position(|(_, _, chosen)| *chosen).unwrap_or(0);
                    let start = window_start(chosen, room);
                    let lines = rows.iter().skip(start).take(room).map(|(label, rest, chosen)| row_line(label, rest, *chosen, inner)).collect();
                    (lines, if step == Step::Program { KEYS_PROGRAMS } else { KEYS_FOLDERS })
                }
            };
            (launcher.title(), lines, keys, ASKS)
        }
        Manage::Rename(rename) => {
            let title = format!("Nombre de t-{} ({})", rename.id, rename.what);
            (title, vec![field_line(RENAME_PROMPT, &rename.text, inner)], KEYS_RENAME, RENAME_NOTE)
        }
    };
    if usize::from(body.height) >= lines.len() + 4 {
        lines.push(Line::raw(""));
        lines.push(Line::styled(clip(note, inner), Style::new().fg(theme::MUTED)));
    }
    let height = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX).min(body.height);
    let area = Rect::new(body.x + (body.width - width) / 2, body.y + (body.height - height) / 2, width, height);
    let block = theme::panel(&clip(&title, inner.saturating_sub(2)), theme::Halo::Lavender).title_bottom(Span::styled(keys, Style::new().fg(theme::MUTED)));
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block).style(Style::new().fg(theme::TEXT).bg(theme::SURFACE)), area);
}
