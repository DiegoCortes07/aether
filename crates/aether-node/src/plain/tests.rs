use super::*;

#[test]
fn colours_titles_and_control_characters_are_not_text() {
    assert_eq!(plain("\u{1b}[1m\u{1b}[31merror\u{1b}[0m: no\u{0}\u{8}"), "error: no");
    assert_eq!(plain("\u{1b}]0;title\u{7}one\u{1b}]8;;https://x\u{1b}\\two\u{1b}(Bthree"), "onetwothree");
    assert_eq!(plain("a\u{1b}[2J\u{1b}[Hb\u{9b}c"), "abc");
    assert_eq!(plain("ñ «dos» 🦀\tfin"), "ñ «dos» 🦀    fin");
    assert_eq!(plain("safe\u{202e}txt.exe\u{2066}"), "safetxt.exe");
    assert_eq!(plain("one\n\u{1b}]never"), "one\n");
    assert_eq!(plain("one\u{1b}"), "one");
}

#[test]
fn a_line_written_over_itself_keeps_its_last_version() {
    assert_eq!(plain("start\r\n 10%\r 50%\r100%\r\ndone\r\n"), "start\n100%\ndone\n");
    assert_eq!(plain("one\rtwo"), "two");
    assert_eq!(plain("one\r"), "one");
}
