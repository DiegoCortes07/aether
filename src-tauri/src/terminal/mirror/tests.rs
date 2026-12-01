use super::*;
use crate::terminal::protocol::Ring;

const COLS: u16 = 100;
const ROWS: u16 = 32;

fn parser(cols: u16, rows: u16) -> vt100::Parser {
    vt100::Parser::new(side(rows), side(cols), 5000)
}

/// A session as the host sees it: the ring and the mirror fed the same chunks.
struct Host {
    ring: Ring,
    mirror: Mirror,
    cap: usize,
}

impl Host {
    fn new(cap: usize) -> Host {
        Host { ring: Ring::new(cap), mirror: Mirror::new(COLS, ROWS, cap), cap }
    }
    fn output(&mut self, chunk: &[u8]) {
        self.ring.push(chunk);
        self.mirror.feed(chunk);
    }
    /// What a client attaching right now replays into a screen of its own.
    fn attach(&self) -> vt100::Parser {
        let mut client = parser(COLS, ROWS);
        client.process(&self.mirror.replay(&self.ring.contents(), |bytes| bytes.to_vec()));
        client
    }
}

/// Everything a user or a program could tell apart: cells with their styles, cursor, buffer and modes.
fn differences(want: &vt100::Screen, got: &vt100::Screen) -> Vec<String> {
    let mut out = Vec::new();
    let (rows, cols) = (want.size().0.get(), want.size().1.get());
    let cells = (0..rows).flat_map(|r| (0..cols).map(move |c| (r, c))).filter(|&(r, c)| want.cell(r, c) != got.cell(r, c)).count();
    if cells > 0 {
        out.push(format!("{cells} of {} cells differ", rows as u32 * cols as u32));
    }
    let mut check = |name: &str, want: String, got: String| {
        if want != got {
            out.push(format!("{name}: want {want}, got {got}"));
        }
    };
    check("cursor", format!("{:?}", want.cursor_position()), format!("{:?}", got.cursor_position()));
    check("hidden cursor", want.hide_cursor().to_string(), got.hide_cursor().to_string());
    check("alternate screen", want.alternate_screen().to_string(), got.alternate_screen().to_string());
    check("bracketed paste", want.bracketed_paste().to_string(), got.bracketed_paste().to_string());
    check("application cursor", want.application_cursor().to_string(), got.application_cursor().to_string());
    check("application keypad", want.application_keypad().to_string(), got.application_keypad().to_string());
    check("mouse mode", format!("{:?}", want.mouse_protocol_mode()), format!("{:?}", got.mouse_protocol_mode()));
    check("mouse encoding", format!("{:?}", want.mouse_protocol_encoding()), format!("{:?}", got.mouse_protocol_encoding()));
    check("cursor style", format!("{:?}", want.cursor_style()), format!("{:?}", got.cursor_style()));
    out
}

fn assert_same(want: &vt100::Parser, got: &vt100::Parser, what: &str) {
    let diff = differences(want.screen(), got.screen());
    assert!(diff.is_empty(), "{what}: {diff:?}");
}

/// Redraws the interior with deterministic letters, the way a busy full-screen program does.
fn frames(count: usize, seed: &mut u32) -> Vec<u8> {
    let mut out = String::new();
    for _ in 0..count {
        for row in 4..29 {
            out.push_str(&format!("\x1b[{row};1H"));
            for _ in 0..88 {
                *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                out.push((b'A' + ((*seed >> 24) % 26) as u8) as char);
            }
        }
    }
    out.into_bytes()
}

/// A full-screen menu: alternate screen, header, styles, hidden cursor, and the key, mouse and paste modes.
const MENU: &str = "\x1b[?1049h\x1b[2J\x1b[H\x1b[36;1mLIVE MENU: STICKY HEADER\x1b[0m\x1b[2;1H\x1b[48;5;22mChoose 1 or 2.\x1b[0m Selected: TWO\x1b[?1h\x1b[?2004h\x1b[?1002h\x1b[?1006h\x1b[?25l";
const STATUS: &str = "\x1b[30;1H\x1b[2KINPUT=x STEP=8 PID=1\x1b[8;13H";

fn lines(count: usize) -> Vec<u8> {
    (0..count).map(|n| format!("\x1b[3{}mline {n} é\x1b[0m\r\n", n % 8)).collect::<String>().into_bytes()
}

fn continuous(stream: &[u8]) -> vt100::Parser {
    let mut reference = parser(COLS, ROWS);
    reference.process(stream);
    reference
}

fn menu_session(noise: usize) -> Vec<u8> {
    let mut seed = 12345;
    let mut stream = MENU.as_bytes().to_vec();
    stream.extend(frames(noise, &mut seed));
    stream.extend_from_slice(STATUS.as_bytes());
    stream
}

#[test]
fn a_replay_after_the_ring_overflowed_still_matches_the_screen_the_program_drew() {
    let stream = menu_session(40);
    let cap = 16 * 1024;
    assert!(stream.len() > 5 * cap, "the output must overflow the ring several times");
    let mut host = Host::new(cap);
    for chunk in stream.chunks(4096) {
        host.output(chunk);
    }
    let client = host.attach();
    assert_same(&continuous(&stream), &client, "after attaching");
    assert!(client.screen().contents().contains("LIVE MENU: STICKY HEADER"), "the header survives");
    assert!(client.screen().alternate_screen() && client.screen().hide_cursor() && client.screen().bracketed_paste());
}

#[test]
fn the_main_screen_behind_an_alternate_one_comes_back_when_the_program_leaves_it() {
    let mut stream = lines(60);
    stream.extend(menu_session(40));
    let mut host = Host::new(16 * 1024);
    for chunk in stream.chunks(4096) {
        host.output(chunk);
    }
    let mut client = host.attach();
    let mut reference = continuous(&stream);
    assert_same(&reference, &client, "while the alternate screen is up");
    for screen in [&mut reference, &mut client] {
        screen.process(b"\x1b[?1049l\x1b[?25h");
    }
    assert_same(&reference, &client, "after leaving the alternate screen");
    assert!(client.screen().contents().contains("line 59"));
}

#[test]
fn a_program_that_left_the_alternate_screen_replays_as_the_main_one() {
    let mut stream = lines(40);
    stream.extend(menu_session(40));
    stream.extend_from_slice(b"\x1b[?2004l\x1b[?1l\x1b[?1002l\x1b[?1006l\x1b[?25h\x1b[?1049l");
    stream.extend(lines(80));
    let mut host = Host::new(16 * 1024);
    for chunk in stream.chunks(4096) {
        host.output(chunk);
    }
    let client = host.attach();
    assert_same(&continuous(&stream), &client, "after attaching");
    assert!(!client.screen().alternate_screen() && !client.screen().bracketed_paste() && !client.screen().hide_cursor());
}

#[test]
fn modes_the_retained_bytes_set_but_the_program_cleared_are_cleared() {
    // The mouse and paste modes are on inside the ring and off at its end: the replay must not leave them on.
    let mut stream = b"\x1b[?1000h\x1b[?1006h\x1b[?2004h\x1b[?1h\x1b=\x1b[5 q\x1b[?25l".to_vec();
    stream.extend(lines(5));
    stream.extend_from_slice(b"\x1b[?1000l\x1b[?1006l\x1b[?2004l\x1b[?1l\x1b>\x1b[0 q\x1b[?25h");
    let mut host = Host::new(1024 * 1024);
    host.output(&stream);
    assert_same(&continuous(&stream), &host.attach(), "after attaching");
    let tight = {
        let mut host = Host::new(64);
        host.output(&stream);
        host.attach()
    };
    assert_same(&continuous(&stream), &tight, "with a ring that dropped the first half");
}

#[test]
fn cursor_styles_and_wide_text_survive() {
    let mut stream = b"\x1b[1;4;38;2;10;20;30;48;5;200mstyled\x1b[0m\x1b[3;5H\xe6\x97\xa5\xe6\x9c\xac wide\x1b[5 q\x1b[?25h".to_vec();
    stream.extend(vec![b'.'; 300]);
    let mut host = Host::new(128);
    host.output(&stream);
    assert_same(&continuous(&stream), &host.attach(), "after attaching");
}

#[test]
fn output_after_an_attach_continues_the_stream_without_loss_or_duplicates() {
    // Cut the stream at every point (inside escape sequences, strings and characters too), attach there
    // and deliver the rest live: the result must equal never having detached.
    let mut stream = lines(12);
    stream.extend_from_slice(b"\x1b]0;a window title\x07\x1b[?1049h\x1b[2J\x1b[H\x1b[1mabc\xc3\xa9\xe6\x97\xa5\x1b[0m\x1b[?25l\x1b[?2004h");
    stream.extend_from_slice(b"\x1bP1$r0m\x1b\\\x1b[3;4Hxyz\x1b[?1049l\x1b[?25h");
    stream.extend(lines(8));
    let reference = continuous(&stream);
    for cut in 0..=stream.len() {
        let mut host = Host::new(200);
        for chunk in stream[..cut].chunks(3) {
            host.output(chunk);
        }
        let mut client = host.attach();
        client.process(&stream[cut..]);
        assert_same(&reference, &client, &format!("attaching after {cut} of {} bytes", stream.len()));
    }
}

#[test]
fn the_replay_is_never_longer_than_the_ring_can_be() {
    let cap = 16 * 1024;
    let mut host = Host::new(cap);
    let stream = menu_session(40);
    for chunk in stream.chunks(1000) {
        host.output(chunk);
        assert!(host.mirror.replay(&host.ring.contents(), |b| b.to_vec()).len() <= host.cap, "replay outgrew the ring");
    }
}

#[test]
fn history_the_ring_holds_is_still_replayed() {
    // Everything fits in the ring: the replay must scroll the same history into the client as before.
    let stream = lines(300);
    let mut host = Host::new(1024 * 1024);
    host.output(&stream);
    let mut client = host.attach();
    let mut reference = continuous(&stream);
    assert_same(&reference, &client, "after attaching");
    let history = |p: &mut vt100::Parser| {
        p.screen_mut().set_scrollback(usize::MAX);
        let rows = p.screen().scrollback();
        let text = p.screen().contents();
        p.screen_mut().set_scrollback(0);
        (rows, text)
    };
    assert_eq!(history(&mut client), history(&mut reference));
    assert!(history(&mut client).0 > 200);
}

#[test]
fn output_of_a_stay_the_ring_begins_inside_is_not_replayed_as_main_history() {
    let mut stream = lines(100);
    stream.extend(menu_session(40));
    let mut host = Host::new(16 * 1024);
    for chunk in stream.chunks(4096) {
        host.output(chunk);
    }
    let mut client = host.attach();
    client.screen_mut().set_scrollback(usize::MAX);
    assert_eq!(client.screen().scrollback(), 0, "alternate-screen redraws are not scrollback");
}

#[test]
fn a_resize_reaches_the_screen_the_replay_rebuilds() {
    let stream = menu_session(30);
    let mut host = Host::new(16 * 1024);
    for chunk in stream.chunks(4096) {
        host.output(chunk);
    }
    host.mirror.resize(120, 40);
    let mut reference = continuous(&stream);
    reference.screen_mut().set_size(side(40), side(120));
    let mut client = parser(120, 40);
    client.process(&host.mirror.replay(&host.ring.contents(), |b| b.to_vec()));
    assert_eq!(client.screen().size(), (side(40), side(120)));
    assert!(client.screen().alternate_screen() && client.screen().hide_cursor());
    assert!(client.screen().contents().contains("LIVE MENU: STICKY HEADER"));
}

#[test]
fn the_scrub_applies_to_replayed_output_but_not_to_the_checkpoint() {
    let mut host = Host::new(1024);
    host.output(b"hello\x1b[6nworld");
    let replay = host.mirror.replay(&host.ring.contents(), |bytes| {
        let text = String::from_utf8_lossy(bytes).replace("\x1b[6n", "");
        text.into_bytes()
    });
    assert!(!String::from_utf8_lossy(&replay).contains("\x1b[6n"));
}

#[test]
fn only_finished_sequences_are_parsed() {
    for (data, ready) in [
        (&b"abc"[..], 3),
        (b"abc\x1b", 3),
        (b"abc\x1b[", 3),
        (b"abc\x1b[12;3", 3),
        (b"abc\x1b[12;3H", 10),
        (b"\x1b[?1049h\x1b[2", 8),
        (b"x\xc3", 1),
        (b"x\xc3\xa9", 3),
        (b"x\xe6\x97", 1),
        (b"x\xf0\x9f\x98", 1),
        (b"\x1b]0;title", 0),
        (b"\x1b]0;title\x07", 10),
        (b"\x1b]0;title\x1b", 0),
        (b"\x1b]0;title\x1b\\", 11),
        (b"\x1bP1$r0m", 0),
        (b"\x1bP1$r0m\x07", 0),
        (b"\x1bP1$r0m\x1b\\ok", 11),
        (b"\x1b(B", 3),
        (b"\x1b(", 0),
        (b"ab\x1b[1;\x18cd", 9),
        (b"\x1b[31\x1b[0m", 8),
    ] {
        assert_eq!(complete_prefix(data), ready, "{:?}", String::from_utf8_lossy(data));
    }
}

#[test]
fn alternate_screen_switches_are_found_by_their_codes() {
    let block = b"a\x1b[?1049hb\x1b[?25l\x1b[?1;47lc\x1b[?1049";
    assert_eq!(alternate_switches(block), vec![(1, 9), (16, 24)]);
}

#[test]
fn rows_are_what_the_screen_shows_now_wrapped_and_without_what_was_cleared() {
    let mut mirror = Mirror::new(20, 6, 1 << 16);
    // A dialog, then the program clears it and draws its input with a long line the terminal wraps.
    mirror.feed(b"Do you trust this?\r\n> 1. Yes\r\n");
    mirror.feed(b"\x1b[2J\x1b[H> revisa el flujo de login completo");
    let rows = mirror.rows();
    assert_eq!(rows.len(), 6);
    assert_eq!(&rows[..3], ["> revisa el flujo de", " login completo", ""]);
    assert!(!rows.iter().any(|row| row.contains("trust")), "{rows:?}");
}
