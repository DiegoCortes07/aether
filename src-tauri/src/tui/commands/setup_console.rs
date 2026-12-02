//! The console front end of the guided setup (`aether-tui --setup`): line-based questions on stdin/stdout, and a key typed
//! without echo through crossterm's raw mode. The flow itself is `crate::setup`.
use crate::setup::{Aborted, Ask, Prompter};
use crossterm::event::KeyEvent;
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

pub(crate) struct Console<R, W> {
    pub(crate) input: R,
    pub(crate) out: W,
    hidden: HiddenReader,
}

impl<R: BufRead, W: Write> Console<R, W> {
    pub(crate) fn new(input: R, out: W, hidden: HiddenReader) -> Self { Self { input, out, hidden } }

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
    fn say(&mut self, text: &str) { let _ = writeln!(self.out, "{text}"); }

    fn choice(&mut self, question: &str, options: &[String], default: usize) -> Ask<usize> {
        let _ = writeln!(self.out, "{question}");
        for (i, option) in options.iter().enumerate() { let _ = writeln!(self.out, "  {}) {option}", i + 1); }
        loop {
            let _ = write!(self.out, "Elige 1-{} [{}]: ", options.len(), default + 1);
            let answer = self.line()?;
            let answer = answer.trim();
            if answer.is_empty() { return Ok(default); }
            match answer.parse::<usize>() {
                Ok(n) if (1..=options.len()).contains(&n) => return Ok(n - 1),
                _ => self.say("Opción no válida."),
            }
        }
    }

    fn yes_no(&mut self, question: &str, default: bool) -> Ask<bool> {
        loop {
            let _ = write!(self.out, "{question} ({}): ", if default { "S/n" } else { "s/N" });
            match self.line()?.trim().to_lowercase().as_str() {
                "" => return Ok(default),
                "s" | "si" | "sí" | "y" | "yes" => return Ok(true),
                "n" | "no" => return Ok(false),
                _ => self.say("Responde s o n."),
            }
        }
    }

    fn text(&mut self, question: &str) -> Ask<String> {
        let _ = write!(self.out, "{question}: ");
        self.line()
    }

    fn hidden(&mut self, question: &str) -> Ask<String> {
        let _ = write!(self.out, "{question}: ");
        let _ = self.out.flush();
        let entered = (self.hidden)();
        let _ = writeln!(self.out);
        match entered { Ok(Some(secret)) => Ok(secret), _ => Err(Aborted) }
    }
}

/// `aether-tui --setup`: the guided setup over the real console and the database the TUI uses. Continues into the TUI when the
/// user says yes at the end; otherwise 0. A cancelled run is 1 (what was confirmed before stays saved).
#[cfg(windows)]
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
        let mut console = Console::new(io::stdin().lock(), io::stdout(), Box::new(read_hidden));
        crate::setup::run(&memory, &mut console, &env)
    };
    drop(memory);
    match outcome {
        crate::setup::Outcome::Done { open_tui: true } => crate::tui::run(),
        crate::setup::Outcome::Done { open_tui: false } => 0,
        crate::setup::Outcome::Aborted => 1,
    }
}

#[cfg(test)]
mod tests;
