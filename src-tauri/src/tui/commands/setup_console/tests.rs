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
    assert!(shown(&c).contains("[S/n]"), "{}", shown(&c));
    let mut c = console("\n");
    c.yes_no("¿Seguro?", false).unwrap();
    assert!(shown(&c).contains("[s/N]"), "{}", shown(&c));
}

#[test]
fn the_end_of_input_cancels_every_kind_of_question() {
    assert_eq!(console("").choice("q", &opts(), 0), Err(Aborted));
    assert_eq!(console("").yes_no("q", true), Err(Aborted));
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
fn prompts_share_one_glyph_and_show_the_default() {
    let mut c = console("\n");
    c.choice("¿Cuál?", &opts(), 1).unwrap();
    assert!(shown(&c).contains("› Elige 1-3 [2]: "), "{}", shown(&c));
    let mut c = console("\n");
    c.yes_no("¿Seguro?", true).unwrap();
    assert!(shown(&c).contains("› ¿Seguro? [S/n] "), "{}", shown(&c));
    let mut c = console("");
    c.hidden("Clave").unwrap();
    assert!(shown(&c).contains("› Clave: ") && !shown(&c).contains("sk-test"), "{}", shown(&c));
}

#[test]
fn color_is_for_a_terminal_without_no_color_only() {
    use std::ffi::OsString;
    assert!(color_enabled(true, None));
    assert!(!color_enabled(false, None), "a pipe or a file gets plain text");
    assert!(!color_enabled(true, Some(OsString::from("1"))), "NO_COLOR set");
    assert!(color_enabled(true, Some(OsString::new())), "an empty NO_COLOR counts as unset");
}

#[test]
fn tones_are_coloured_only_when_asked_and_the_text_is_the_same() {
    use crate::setup::Tone;
    let mut plain = console("");
    plain.emit(Tone::Ok, "  ✓ listo");
    assert_eq!(shown(&plain), "  ✓ listo\n");
    let mut coloured = console("").with_color(true);
    coloured.emit(Tone::Ok, "  ✓ listo");
    coloured.emit(Tone::Plain, "sin color");
    let out = shown(&coloured);
    assert!(out.contains("\u{1b}[") && out.contains("  ✓ listo") && out.ends_with("sin color\n"), "{out:?}");
    let stripped: String = {
        let mut keep = String::new();
        let mut chars = out.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\u{1b}' { for n in chars.by_ref() { if n.is_ascii_alphabetic() { break; } } } else { keep.push(ch); }
        }
        keep
    };
    assert_eq!(stripped, "  ✓ listo\nsin color\n");
}

#[test]
fn the_whole_flow_runs_over_scripted_input() {
    let fx = Fx::new();
    let memory = crate::persistence::Memory::open_in_memory().unwrap();
    // auto; no Claude Code merge; do not open the TUI.
    let mut c = console("1\nn\nn\n");
    assert_eq!(run(&memory, &mut c, &fx.env()), Outcome::Done { open_tui: false });
    let out = shown(&c);
    for needle in ["Paso 1 de 5", "Paso 5 de 5", "Proveedor", "auto", "¿Abrir AETHER ahora?", "[S/n]"] { assert!(out.contains(needle), "{needle}\n{out}"); }
    assert!(!out.contains('\u{1b}'), "no colour in a test: {out:?}");
    assert!(!fx.settings().exists());
}

/// The plain text of one realistic run (shown to the user as a sample of the look): `cargo test --lib a_realistic_run -- --nocapture`.
#[test]
fn a_realistic_run_renders_as_a_cared_for_console_flow() {
    let mut fx = Fx::new();
    fx.statusline();
    fx.install("claude");
    fx.install("gh");
    fx.install("codex");
    fx.session("claude");
    fx.engram.store(true, std::sync::atomic::Ordering::SeqCst);
    let memory = crate::persistence::Memory::open_in_memory().unwrap();
    // provider 2 (claude), no model, merge Claude Code, do not open the TUI.
    let mut c = console("2\nn\ns\nn\n");
    assert_eq!(run(&memory, &mut c, &fx.env()), Outcome::Done { open_tui: false });
    let out = shown(&c).replace(&fx.root().to_string_lossy().into_owned(), "<tmp>");
    println!("{out}");
    for needle in ["AETHER", "✓ listo", "○ falta iniciar sesión", "· no instalado", "Todo listo", "Claude Code", "✓ integrado", "escribe `aether`"] { assert!(out.contains(needle), "{needle}\n{out}"); }
    assert!(!out.contains("sk-"));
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
