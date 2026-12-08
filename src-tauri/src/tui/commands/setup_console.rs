//! The console front end of the guided setup (`aether-tui --setup`): line-based questions on stdin/stdout, and a key typed
//! without echo through crossterm's raw mode. The flow itself is `crate::setup`.
use crate::setup::{Aborted, Ask, Prompter, Tone};
use crossterm::event::KeyEvent;
use crossterm::style::{Attribute, Color, Print, SetAttribute, SetForegroundColor};
use std::io::{self, BufRead, Write};

/// What one key does to a line typed without echo.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Feed { More, Done, Cancel }

/// A line typed without echo: the characters are kept, nothing is drawn.
#[derive(Default)]
pub(crate) struct HiddenLine(String);

impl HiddenLine {
    /// Ctrl+C cancels the whole entry, Esc is an empty entry, Enter ends it; releases and other keys do nothing.
    pub(crate) fn feed(&mut self, key: KeyEvent) -> Feed {
        use crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};
        if key.kind == KeyEventKind::Release { return Feed::More; }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('c') if ctrl => Feed::Cancel,
            // AltGr reaches Windows as Ctrl+Alt and types a character; a bare Ctrl combination types nothing.
            KeyCode::Char(c) if !ctrl || key.modifiers.contains(KeyModifiers::ALT) => { self.0.push(c); Feed::More }
            KeyCode::Backspace => { self.0.pop(); Feed::More }
            KeyCode::Enter => Feed::Done,
            KeyCode::Esc => { self.0.clear(); Feed::Done }
            _ => Feed::More,
        }
    }

    pub(crate) fn take(&mut self) -> String { std::mem::take(&mut self.0) }
}

/// Reads one line without echo through the console's raw mode, restored on every exit; `None` when the user pressed Ctrl+C.
pub(crate) fn read_hidden() -> io::Result<Option<String>> {
    struct Raw;
    impl Drop for Raw {
        fn drop(&mut self) { let _ = crossterm::terminal::disable_raw_mode(); }
    }
    crossterm::terminal::enable_raw_mode()?;
    let _raw = Raw;
    let mut line = HiddenLine::default();
    loop {
        if let crossterm::event::Event::Key(key) = crossterm::event::read()? {
            match line.feed(key) {
                Feed::More => {}
                Feed::Done => return Ok(Some(line.take())),
                Feed::Cancel => return Ok(None),
            }
        }
    }
}

type HiddenReader = Box<dyn FnMut() -> io::Result<Option<String>>>;

/// The glyph every question starts with.
const PROMPT: &str = "  ›";

/// Colour only on a terminal, and never when `NO_COLOR` is set to something (https://no-color.org).
pub(crate) fn color_enabled(is_terminal: bool, no_color: Option<std::ffi::OsString>) -> bool {
    is_terminal && no_color.is_none_or(|v| v.is_empty())
}

/// The TUI's own palette (`tui::theme`), so the setup looks like the app it opens.
fn palette(tone: Tone) -> Option<(Color, bool)> {
    use crate::tui::theme;
    let rgb = |c: ratatui::style::Color| match c { ratatui::style::Color::Rgb(r, g, b) => Color::Rgb { r, g, b }, _ => Color::Reset };
    match tone {
        Tone::Plain => None,
        Tone::Title => Some((rgb(theme::LAVENDER), true)),
        Tone::Step => Some((rgb(theme::CYAN), true)),
        Tone::Ok => Some((rgb(theme::EMERALD), false)),
        Tone::Warn => Some((rgb(theme::AMBER), false)),
        Tone::Info => None,
        Tone::Dim => Some((rgb(theme::MUTED), false)),
        Tone::Command => Some((rgb(theme::CYAN), false)),
    }
}

pub(crate) struct Console<R, W> {
    pub(crate) input: R,
    pub(crate) out: W,
    hidden: HiddenReader,
    color: bool,
}

impl<R: BufRead, W: Write> Console<R, W> {
    /// Plain text; `with_color` turns the palette on.
    pub(crate) fn new(input: R, out: W, hidden: HiddenReader) -> Self { Self { input, out, hidden, color: false } }

    pub(crate) fn with_color(mut self, color: bool) -> Self {
        self.color = color;
        self
    }

    /// Writes `text` and a line break, in the colour of `tone` when colour is on.
    fn paint(&mut self, tone: Tone, text: &str, newline: bool) {
        let end = if newline { "
" } else { "" };
        match palette(tone).filter(|_| self.color) {
            Some((color, bold)) => {
                let _ = crossterm::queue!(self.out, SetForegroundColor(color));
                if bold { let _ = crossterm::queue!(self.out, SetAttribute(Attribute::Bold)); }
                let _ = crossterm::queue!(self.out, Print(text), SetAttribute(Attribute::Reset), SetForegroundColor(Color::Reset), Print(end));
            }
            None => { let _ = write!(self.out, "{text}{end}"); }
        }
    }

    /// The start of a question line: the glyph in the accent colour, then the text.
    fn prompt(&mut self, text: &str) {
        self.paint(Tone::Step, PROMPT, false);
        let _ = write!(self.out, " {text}");
    }

    /// One line of input without its line break; the end of input (Ctrl+Z, a closed pipe) is the user leaving.
    fn line(&mut self) -> Ask<String> {
        let _ = self.out.flush();
        let mut buf = String::new();
        match self.input.read_line(&mut buf) {
            Ok(0) | Err(_) => Err(Aborted),
            Ok(_) => Ok(buf.trim_end_matches(['\r', '\n']).to_owned()),
        }
    }
}

impl<R: BufRead, W: Write> Prompter for Console<R, W> {
    fn say(&mut self, text: &str) { self.paint(Tone::Plain, text, true); }

    fn emit(&mut self, tone: Tone, text: &str) { self.paint(tone, text, true); }

    fn choice(&mut self, question: &str, options: &[String], default: usize) -> Ask<usize> {
        self.paint(Tone::Plain, question, true);
        for (i, option) in options.iter().enumerate() { let _ = writeln!(self.out, "  {}) {option}", i + 1); }
        loop {
            self.prompt(&format!("Elige 1-{} [{}]: ", options.len(), default + 1));
            let answer = self.line()?;
            let answer = answer.trim();
            if answer.is_empty() { return Ok(default); }
            match answer.parse::<usize>() {
                Ok(n) if (1..=options.len()).contains(&n) => return Ok(n - 1),
                _ => self.emit(Tone::Warn, &format!("  ! Opción no válida; escribe un número del 1 al {}.", options.len())),
            }
        }
    }

    fn yes_no(&mut self, question: &str, default: bool) -> Ask<bool> {
        loop {
            self.prompt(&format!("{question} [{}] ", if default { "S/n" } else { "s/N" }));
            match self.line()?.trim().to_lowercase().as_str() {
                "" => return Ok(default),
                "s" | "si" | "sí" | "y" | "yes" => return Ok(true),
                "n" | "no" => return Ok(false),
                _ => self.emit(Tone::Warn, "  ! Responde s o n."),
            }
        }
    }

    fn hidden(&mut self, question: &str) -> Ask<String> {
        self.prompt(&format!("{question}: "));
        let _ = self.out.flush();
        let entered = (self.hidden)();
        let _ = writeln!(self.out);
        match entered { Ok(Some(secret)) => Ok(secret), _ => Err(Aborted) }
    }
}

/// `aether-tui --setup`: the guided setup over the real console and the database the TUI uses. Continues into the TUI when the
/// user says yes at the end; otherwise 0. A cancelled run is 1 (what was confirmed before stays saved).
pub(crate) fn main(_args: &[std::ffi::OsString]) -> i32 {
    use std::io::IsTerminal;
    if !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        eprintln!("aether-tui --setup necesita una terminal interactiva.");
        return 2;
    }
    let root = match crate::tui::root::data_root() {
        Ok(root) => root,
        Err(e) => {
            eprintln!("aether-tui: {e}");
            return 1;
        }
    };
    let Ok(memory) = crate::persistence::Memory::open(&root.memory_path()) else {
        eprintln!("aether-tui: no se pudo abrir la base de datos de AETHER.");
        return 1;
    };
    let env = crate::setup::Env::system();
    let outcome = {
        let color = color_enabled(io::stdout().is_terminal(), std::env::var_os("NO_COLOR"));
        let mut console = Console::new(io::stdin().lock(), io::stdout(), Box::new(read_hidden)).with_color(color);
        crate::setup::run(&memory, &mut console, &env)
    };
    drop(memory);
    match outcome {
        crate::setup::Outcome::Done { open_tui: true } => crate::tui::run(),
        crate::setup::Outcome::Done { open_tui: false } => 0,
        crate::setup::Outcome::Aborted => 1,
    }
}

/// `aether-tui --agy-quota [status|install|uninstall|refresh]`: the Antigravity quota reading (`crate::setup::agy`) over the
/// real console. `install` and `uninstall` ask before they write, so they need an interactive terminal; `status` and
/// `refresh` only print. 0 done (a «no» included), 1 failed, refused or cancelled, 2 bad usage or no terminal to ask on.
pub(crate) fn agy_quota(args: &[std::ffi::OsString]) -> i32 {
    use crate::setup::agy::{self, Action, Paths};
    use std::io::IsTerminal;
    let Some(action) = Action::parse(args.first().and_then(|a| a.to_str())).filter(|_| args.len() <= 1) else {
        eprintln!("{}", agy::USAGE);
        return 2;
    };
    if action.asks() && !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        eprintln!("aether-tui --agy-quota {} necesita una terminal interactiva: pregunta antes de escribir.", args[0].to_string_lossy());
        return 2;
    }
    let Some(paths) = Paths::system() else {
        eprintln!("aether-tui: no se pudo ubicar la carpeta de datos de AETHER o la de agy.");
        return 1;
    };
    let color = color_enabled(io::stdout().is_terminal(), std::env::var_os("NO_COLOR"));
    let mut console = Console::new(io::stdin().lock(), io::stdout(), Box::new(read_hidden)).with_color(color);
    agy::run(&mut console, &paths, action).unwrap_or(1)
}

#[cfg(test)]
mod tests;
