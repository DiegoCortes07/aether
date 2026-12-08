use super::editor::*;
use crate::aether::changes::file::{split, Document};
use crossterm::event::{KeyCode as K, KeyEvent, KeyModifiers as M};

fn open(text: &str, line: usize) -> Editor {
    let (bom, lines) = split(text.as_bytes()).unwrap();
    Editor::new(Document { root: "/w".into(), rel: "x.rs".into(), base: text.as_bytes().to_vec(), bom, lines }, line)
}

fn press(e: &mut Editor, code: K, mods: M) -> Did {
    e.key(KeyEvent::new(code, mods), 10)
}

fn text(e: &Editor) -> String {
    String::from_utf8(e.bytes()).unwrap()
}

fn typed(e: &mut Editor, s: &str) {
    for c in s.chars() {
        press(e, K::Char(c), M::NONE);
    }
}

#[test]
fn typing_changes_only_its_line_and_every_other_byte_stays() {
    let mut e = open("\u{feff}a\r\nb\nc\r\n", 2);
    press(&mut e, K::End, M::NONE);
    typed(&mut e, "ñ@");
    assert_eq!(text(&e), "\u{feff}a\r\nbñ@\nc\r\n");
    assert!(e.dirty());
    press(&mut e, K::Backspace, M::NONE);
    press(&mut e, K::Backspace, M::NONE);
    assert!(!e.dirty(), "back to what is on disk");
}

#[test]
fn a_new_line_takes_the_end_and_the_indentation_of_its_own() {
    let mut e = open("  one\r\n  two\nlast", 1);
    press(&mut e, K::End, M::NONE);
    press(&mut e, K::Enter, M::NONE);
    typed(&mut e, "x");
    assert_eq!(text(&e), "  one\r\n  x\r\n  two\nlast");
    e.go((usize::MAX, usize::MAX));
    press(&mut e, K::Enter, M::NONE);
    assert_eq!(text(&e), "  one\r\n  x\r\n  two\nlast\r\n", "the last line had no end: it gets the file's");
}

#[test]
fn deleting_across_lines_joins_them() {
    let mut e = open("ab\r\ncd\nef\n", 2);
    press(&mut e, K::Backspace, M::NONE);
    assert_eq!((text(&e).as_str(), e.line, e.col), ("abcd\nef\n", 0, 2));
    press(&mut e, K::End, M::NONE);
    press(&mut e, K::Delete, M::NONE);
    assert_eq!(text(&e), "abcdef\n");
    press(&mut e, K::Home, M::CONTROL);
    assert_eq!(press(&mut e, K::Backspace, M::NONE), Did::Nothing);
    press(&mut e, K::End, M::CONTROL);
    assert_eq!(press(&mut e, K::Delete, M::NONE), Did::Nothing);
    press(&mut e, K::Home, M::CONTROL);
    press(&mut e, K::Char('k'), M::CONTROL);
    assert_eq!(text(&e), "");
}

#[test]
fn undo_and_redo_go_step_by_step_and_a_typed_run_is_one() {
    let mut e = open("a\nb\n", 1);
    press(&mut e, K::End, M::NONE);
    typed(&mut e, "123");
    press(&mut e, K::Down, M::NONE);
    press(&mut e, K::End, M::NONE);
    typed(&mut e, "456");
    assert_eq!(text(&e), "a123\nb456\n");
    press(&mut e, K::Char('z'), M::CONTROL);
    assert_eq!(text(&e), "a123\nb\n");
    press(&mut e, K::Char('z'), M::CONTROL);
    assert_eq!((text(&e).as_str(), e.dirty()), ("a\nb\n", false));
    assert_eq!(press(&mut e, K::Char('z'), M::CONTROL), Did::Nothing);
    press(&mut e, K::Char('y'), M::CONTROL);
    press(&mut e, K::Char('y'), M::CONTROL);
    assert_eq!(text(&e), "a123\nb456\n");
    press(&mut e, K::Char('z'), M::CONTROL);
    typed(&mut e, "x");
    assert_eq!(press(&mut e, K::Char('y'), M::CONTROL), Did::Nothing, "a new change ends what could be redone");
}

#[test]
fn a_paste_goes_in_whole_with_the_line_ends_of_the_file() {
    let mut e = open("ab\r\n", 1);
    press(&mut e, K::Right, M::NONE);
    e.insert("1\n2\r\n3\u{1b}\0\t", false);
    assert_eq!(text(&e), "a1\r\n2\r\n3\tb\r\n", "no control characters");
    press(&mut e, K::Char('z'), M::CONTROL);
    assert_eq!(text(&e), "ab\r\n");
}

#[test]
fn altgr_types_and_ctrl_letters_do_not() {
    let mut e = open("", 1);
    press(&mut e, K::Char('@'), M::CONTROL | M::ALT);
    press(&mut e, K::Char('q'), M::CONTROL);
    press(&mut e, K::Char('x'), M::ALT);
    assert_eq!(text(&e), "@");
}

#[test]
fn the_tab_key_indents_as_the_file_does() {
    for (file, one) in [("a\n  b\n", "  "), ("a\n\tb\n", "\t"), ("a\n", "    ")] {
        let mut e = open(file, 1);
        press(&mut e, K::Tab, M::NONE);
        assert_eq!(text(&e), format!("{one}{file}"));
        press(&mut e, K::BackTab, M::NONE);
        assert_eq!(text(&e), file);
    }
}

#[test]
fn the_caret_keeps_its_cell_over_tabs_and_wide_characters() {
    assert_eq!((cell_of("\tab", 1), cell_of("日本", 1), col_at("\tab", 4), col_at("日本", 3), col_at("ab", 9)), (4, 2, 1, 1, 2));
    let mut e = open("\tabcd\nx\n日本語日本\n", 1);
    e.go((0, 3));
    press(&mut e, K::Down, M::NONE);
    assert_eq!((e.line, e.col), (1, 1));
    press(&mut e, K::Down, M::NONE);
    assert_eq!((e.line, e.col), (2, 3), "cell 6, past the short line");
}

#[test]
fn words_are_jumped_and_deleted() {
    let mut e = open("let foo_1 = bar;", 1);
    press(&mut e, K::Right, M::CONTROL);
    assert_eq!(e.col, 4);
    press(&mut e, K::Right, M::CONTROL);
    assert_eq!(e.col, 10);
    press(&mut e, K::Left, M::CONTROL);
    assert_eq!(e.col, 4);
    press(&mut e, K::Delete, M::CONTROL);
    assert_eq!(text(&e), "let = bar;");
    press(&mut e, K::Backspace, M::CONTROL);
    assert_eq!(text(&e), "= bar;");
}

#[test]
fn the_window_follows_the_caret() {
    let mut e = open(&"0123456789".repeat(10).repeat(1).lines().map(|l| format!("{l}\n")).collect::<String>().repeat(50), 40);
    e.follow(10, 20);
    assert!(e.top <= 39 && 39 < e.top + 10);
    press(&mut e, K::End, M::NONE);
    e.follow(10, 20);
    assert!(e.left <= 100 && 100 < e.left + 20);
    press(&mut e, K::Home, M::CONTROL);
    e.follow(10, 20);
    assert_eq!((e.top, e.left), (0, 0));
}

#[test]
fn the_version_on_disk_replaces_mine_and_undo_gives_mine_back() {
    let mut e = open("a\nb\n", 2);
    typed(&mut e, "mine ");
    e.stale = true;
    e.take(b"a\nagent\nc\n".to_vec()).unwrap();
    assert_eq!((text(&e).as_str(), e.dirty(), e.stale, e.line), ("a\nagent\nc\n", false, false, 1));
    press(&mut e, K::Char('z'), M::CONTROL);
    assert_eq!((text(&e).as_str(), e.dirty()), ("a\nmine b\n", true));
    assert_eq!(e.doc.base, b"a\nagent\nc\n", "a save now is over the version that was seen");
    assert!(e.take(b"\0".to_vec()).is_err());
}

#[test]
fn a_save_makes_what_was_written_the_new_base() {
    let mut e = open("a\n", 1);
    typed(&mut e, "x");
    let written = e.bytes();
    // Typed while the save ran.
    typed(&mut e, "y");
    e.saved(written);
    assert!(e.dirty());
    press(&mut e, K::Backspace, M::NONE);
    assert!(!e.dirty());
}
