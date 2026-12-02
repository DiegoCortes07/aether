//! The console prompter over scripted input and a captured output: no real terminal, stdin or raw mode.
use super::*;
use crate::setup::tests::Fx;
use crate::setup::{run, Outcome};
use crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};
use std::io::Cursor;

fn console(input: &str) -> Console<Cursor<Vec<u8>>, Vec<u8>> {
    Console::new(Cursor::new(input.as_bytes().to_vec()), Vec::new(), Box::new(|| Ok(Some("sk-test-0123456789".into()))))
}

fn shown(c: &Console<Cursor<Vec<u8>>, Vec<u8>>) -> String { String::from_utf8_lossy(&c.out).into_owned() }

fn opts() -> Vec<String> { vec!["uno".into(), "dos".into(), "tres".into()] }

fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent { KeyEvent::new(code, modifiers) }

#[test]
fn say_prints_the_text_on_its_own_line() {
    let mut c = console("");
    c.say("hola");
    assert_eq!(shown(&c), "hola\n");
}

#[test]
fn a_choice_lists_numbered_options_and_an_empty_answer_takes_the_default() {
    let mut c = console("\n");
    assert_eq!(c.choice("¿Cuál?", &opts(), 1), Ok(1));
    let out = shown(&c);
    assert!(out.contains("¿Cuál?") && out.contains("1) uno") && out.contains("2) dos") && out.contains("3) tres"), "{out}");
    assert!(out.contains("[2]"), "the default is shown: {out}");
}

#[test]
fn a_choice_takes_a_number_and_asks_again_on_anything_else() {
    let mut c = console("3\n");
    assert_eq!(c.choice("q", &opts(), 0), Ok(2));
    let mut c = console("x\n0\n4\n 2 \n");
    assert_eq!(c.choice("q", &opts(), 0), Ok(1));
    assert_eq!(shown(&c).matches("Opción no válida").count(), 3, "{}", shown(&c));
}

#[test]
fn yes_no_understands_spanish_and_english_and_defaults_on_an_empty_line() {
    for (typed, expected) in [("s", true), ("S", true), ("sí", true), ("si", true), ("y", true), ("yes", true), ("n", false), ("N", false), ("no", false)] {
        assert_eq!(console(&format!("{typed}\n")).yes_no("¿?", !expected), Ok(expected), "{typed}");
    }
    assert_eq!(console("\n").yes_no("¿?", true), Ok(true));
    assert_eq!(console("\n").yes_no("¿?", false), Ok(false));
    let mut c = console("quizás\nn\n");
    assert_eq!(c.yes_no("¿?", true), Ok(false));
    assert!(shown(&c).contains("Responde s o n"), "{}", shown(&c));
    let mut c = console("");
    c.yes_no("¿Seguro?", true).unwrap_err();
    assert!(shown(&c).contains("(S/n)"), "{}", shown(&c));
    let mut c = console("\n");
    c.yes_no("¿Seguro?", false).unwrap();
    assert!(shown(&c).contains("(s/N)"), "{}", shown(&c));
}

#[test]
fn text_returns_the_line_without_its_line_break() {
    assert_eq!(console("C:\\work\r\n").text("ruta"), Ok("C:\\work".to_owned()));
    assert_eq!(console("\n").text("ruta"), Ok(String::new()));
}

#[test]
fn the_end_of_input_cancels_every_kind_of_question() {
    assert_eq!(console("").choice("q", &opts(), 0), Err(Aborted));
    assert_eq!(console("").yes_no("q", true), Err(Aborted));
    assert_eq!(console("").text("q"), Err(Aborted));
}

#[test]
fn a_hidden_answer_comes_from_the_reader_and_is_never_written_to_the_output() {
    let mut c = console("");
    assert_eq!(c.hidden("Clave"), Ok("sk-test-0123456789".to_owned()));
    let out = shown(&c);
    assert!(out.contains("Clave") && !out.contains("sk-test"), "{out}");
    assert!(out.ends_with('\n'), "the cursor moves to a new line after the hidden entry");
}

#[test]
fn a_cancelled_or_failed_hidden_entry_aborts() {
    let mut c = Console::new(Cursor::new(Vec::new()), Vec::new(), Box::new(|| Ok(None)));
    assert_eq!(c.hidden("Clave"), Err(Aborted));
    let mut c = Console::new(Cursor::new(Vec::new()), Vec::new(), Box::new(|| Err(io::Error::other("no console"))));
    assert_eq!(c.hidden("Clave"), Err(Aborted));
}

#[test]
fn a_hidden_line_collects_characters_edits_with_backspace_and_ends_on_enter() {
    let mut line = HiddenLine::default();
    for ch in "sk-ab".chars() { assert_eq!(line.feed(key(KeyCode::Char(ch), KeyModifiers::NONE)), Feed::More); }
    assert_eq!(line.feed(key(KeyCode::Char('C'), KeyModifiers::SHIFT)), Feed::More);
    assert_eq!(line.feed(key(KeyCode::Backspace, KeyModifiers::NONE)), Feed::More);
    assert_eq!(line.feed(key(KeyCode::Backspace, KeyModifiers::NONE)), Feed::More);
    assert_eq!(line.feed(key(KeyCode::Enter, KeyModifiers::NONE)), Feed::Done);
    assert_eq!(line.take(), "sk-a");
}

#[test]
fn ctrl_c_cancels_escape_empties_and_releases_and_other_keys_are_ignored() {
    let mut line = HiddenLine::default();
    line.feed(key(KeyCode::Char('x'), KeyModifiers::NONE));
    assert_eq!(line.feed(key(KeyCode::Char('c'), KeyModifiers::CONTROL)), Feed::Cancel);
    let mut line = HiddenLine::default();
    line.feed(key(KeyCode::Char('x'), KeyModifiers::NONE));
    assert_eq!(line.feed(key(KeyCode::Esc, KeyModifiers::NONE)), Feed::Done);
    assert_eq!(line.take(), "", "Esc is an empty entry");
    let mut line = HiddenLine::default();
    let mut release = key(KeyCode::Char('q'), KeyModifiers::NONE);
    release.kind = KeyEventKind::Release;
    assert_eq!(line.feed(release), Feed::More);
    assert_eq!(line.feed(key(KeyCode::Up, KeyModifiers::NONE)), Feed::More);
    assert_eq!(line.feed(key(KeyCode::Char('v'), KeyModifiers::CONTROL)), Feed::More);
    assert_eq!(line.take(), "");
}

#[test]
fn the_whole_flow_runs_over_scripted_input() {
    let fx = Fx::new();
    let memory = crate::persistence::Memory::open_in_memory().unwrap();
    // auto; no folder created; no other root; no Claude Code merge; do not open the TUI.
    let mut c = console("1\nn\nn\nn\nn\n");
    assert_eq!(run(&memory, &mut c, &fx.env()), Outcome::Done { open_tui: false });
    let out = shown(&c);
    for needle in ["Paso 1 de 6", "Paso 6 de 6", "Proveedor activo: auto", "¿Abrir AETHER ahora?"] { assert!(out.contains(needle), "{needle}\n{out}"); }
    assert!(!fx.settings().exists());
}

#[test]
fn the_end_of_input_mid_flow_is_a_clean_cancel() {
    let fx = Fx::new();
    let memory = crate::persistence::Memory::open_in_memory().unwrap();
    let mut c = console("4\nn\n");
    assert_eq!(run(&memory, &mut c, &fx.env()), Outcome::Aborted);
    assert_eq!(memory.engine_settings().engine, "deepseek", "what was confirmed stays");
    assert!(shown(&c).contains("Configuración cancelada"), "{}", shown(&c));
    assert!(!fx.settings().exists());
}
