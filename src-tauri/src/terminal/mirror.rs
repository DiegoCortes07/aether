//! The host's own picture of a session's screen, so a client that attaches late gets
//! the real state and not just the last bytes the byte ring still holds.
//!
//! The ring keeps the most recent output. Once a session has written more than the
//! ring holds, its replay starts in the middle of the stream: the header, the
//! alternate-screen switch, the cursor visibility and the keyboard, mouse and paste
//! modes were all set earlier and are gone. The mirror parses everything the session
//! writes, with or without clients, and turns that into a short checkpoint the client
//! replays on top of the retained bytes. It never grows the ring and never adds to
//! the bytes already sent: the replay stays within the ring's own capacity.

use std::collections::VecDeque;
use std::num::NonZeroU16;

/// Longest unfinished escape sequence (or character) held back. A longer one is not
/// worth waiting for and is parsed as it is.
const MAX_HELD: usize = 4096;

/// Leaves any alternate screen and puts every mode the checkpoint does not always
/// write back to its default, so it lands the same on whatever the retained bytes left.
/// The mouse and cursor-style codes the screen writes are differences from these defaults.
const RESET: &str = "\x1b[?47l\x1b[m\x1b[r\x1b[?6l\x1b[?9l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1005l\x1b[?1006l\x1b[0 q";

pub struct Mirror {
    screen: vt100::Parser,
    /// The main screen while an alternate one is shown on top of it (it does not change meanwhile).
    main: Option<vt100::Parser>,
    /// A trailing escape sequence or character that is still incomplete: not parsed yet, so
    /// a checkpoint never lands in the middle of it.
    held: Vec<u8>,
    /// Bytes handed to the parser so far; offsets below count the same way as the ring.
    fed: u64,
    /// Where each stay on an alternate screen began and ended (`None`: still there).
    stays: VecDeque<(u64, Option<u64>)>,
    /// How many bytes the ring behind this mirror keeps.
    window: u64,
}

fn side(cells: u16) -> NonZeroU16 {
    NonZeroU16::new(cells).unwrap_or(NonZeroU16::MIN)
}

impl Mirror {
    pub fn new(cols: u16, rows: u16, window: usize) -> Self {
        Mirror {
            screen: vt100::Parser::new(side(rows), side(cols), 0),
            main: None,
            held: Vec::new(),
            fed: 0,
            stays: VecDeque::new(),
            window: window as u64,
        }
    }

    /// Parses output in order. Call it with every chunk pushed to the ring, and only then.
    pub fn feed(&mut self, chunk: &[u8]) {
        self.held.extend_from_slice(chunk);
        let mut ready = complete_prefix(&self.held);
        if self.held.len() - ready > MAX_HELD {
            ready = self.held.len();
        }
        let block: Vec<u8> = self.held.drain(..ready).collect();
        self.apply(&block);
        let oldest = (self.fed + self.held.len() as u64).saturating_sub(self.window);
        while self.stays.front().map_or(false, |&(_, end)| end.map_or(false, |end| end <= oldest)) {
            self.stays.pop_front();
        }
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.screen.set_size(side(rows), side(cols));
        if let Some(main) = &mut self.main {
            main.set_size(side(rows), side(cols));
        }
    }

    /// The rows the session shows now (the alternate screen while a program uses one), down to the last one with
    /// something written and each without its trailing blanks: what a person looking at the terminal reads, wrapped
    /// where the terminal wraps and with nothing it has cleared. The blank rows under a dialog drawn at the top of a
    /// fresh screen are not part of it: a check that reads the end of the rows must reach the dialog.
    pub fn rows(&self) -> Vec<String> {
        let screen = self.screen.screen();
        let (_, cols) = screen.size();
        let mut rows: Vec<String> = screen.rows(0, cols.get()).map(|row| row.trim_end().to_owned()).collect();
        while rows.last().is_some_and(|row| row.is_empty()) { rows.pop(); }
        rows
    }

    fn alternate(&self) -> bool {
        self.screen.screen().alternate_screen()
    }

    /// Parses a block of complete sequences. A switch to or from the alternate screen is parsed
    /// on its own, so the main screen can be kept from just before it hides it.
    fn apply(&mut self, block: &[u8]) {
        let switches = alternate_switches(block);
        let first = switches.first().map_or(block.len(), |&(start, _)| start);
        self.screen.process(&block[..first]);
        for (i, &(start, end)) in switches.iter().enumerate() {
            let next = switches.get(i + 1).map_or(block.len(), |&(start, _)| start);
            let was_alternate = self.alternate();
            let picture = (!was_alternate).then(|| self.picture());
            self.screen.process(&block[start..next]);
            match (was_alternate, self.alternate()) {
                (false, true) => {
                    self.main = picture;
                    self.stays.push_back((self.fed + start as u64, None));
                }
                (true, false) => {
                    self.main = None;
                    if let Some(stay) = self.stays.back_mut() {
                        stay.1 = Some(self.fed + end as u64);
                    }
                }
                _ => {}
            }
        }
        self.fed += block.len() as u64;
    }

    /// A copy of the current screen contents as a parser of its own.
    fn picture(&self) -> vt100::Parser {
        let (rows, cols) = self.screen.screen().size();
        let mut copy = vt100::Parser::new(rows, cols, 0);
        copy.process(self.screen.screen().contents_formatted().as_bytes());
        copy
    }

    /// Escape codes that rebuild the current screen, cursor and modes on any terminal state.
    fn checkpoint(&self) -> Vec<u8> {
        let mut out = String::from(RESET);
        if self.alternate() {
            if let Some(main) = &self.main {
                out.push_str(&main.screen().contents_formatted());
            }
            out.push_str("\x1b[?1049h");
        }
        out.push_str(&self.screen.screen().state_formatted());
        out.into_bytes()
    }

    /// What a client attaching now must replay: the retained output that is still true
    /// history, the checkpoint of the screen, and the unfinished sequence the stream is
    /// in the middle of. Output that arrives later continues it, byte for byte.
    ///
    /// `ring` is the retained output, ending where the mirror's input ends. The result is
    /// never longer than `ring` can be: older history gives way to the checkpoint.
    /// `scrub` drops what must not be replayed (queries a client would answer).
    pub fn replay(&self, ring: &[u8], scrub: impl Fn(&[u8]) -> Vec<u8>) -> Vec<u8> {
        let checkpoint = self.checkpoint();
        let end = self.fed + self.held.len() as u64;
        let start = end.saturating_sub(ring.len() as u64);
        // Output is history up to where the screen's own picture takes over; the bytes of an
        // alternate-screen stay are not main history, and one the ring begins inside of lost its start.
        let (mut from, mut to) = (start, self.fed);
        for &(begin, finish) in &self.stays {
            match finish {
                Some(finish) if begin < from && from < finish => from = finish,
                None => to = to.min(begin),
                _ => {}
            }
        }
        let budget = (self.window as usize).saturating_sub(checkpoint.len() + self.held.len());
        let history = if from < to { &ring[(from - start) as usize..(to - start) as usize] } else { &[][..] };
        let history = &history[history.len().saturating_sub(budget)..];
        let mut out = scrub(history);
        out.extend_from_slice(&checkpoint);
        out.extend_from_slice(&scrub(&self.held));
        out
    }
}

/// Where the escape sequences that switch to or from an alternate screen (`CSI ? 47 / 1047 / 1049 h|l`) start and end.
fn alternate_switches(block: &[u8]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(pos) = block[at..].windows(3).position(|w| w == b"\x1b[?") {
        let start = at + pos;
        let params = start + 3;
        let length = block[params..].iter().take_while(|b| b.is_ascii_digit() || **b == b';').count();
        let end = params + length;
        if matches!(block.get(end), Some(b'h' | b'l')) && block[params..end].split(|b| *b == b';').any(|code| matches!(code, b"47" | b"1047" | b"1049")) {
            found.push((start, end + 1));
        }
        at = params;
    }
    found
}

enum Scan {
    Ground,
    Escape,
    /// After `ESC [`: parameters, then a final byte.
    Csi,
    /// After `ESC` and an intermediate byte: a final byte follows.
    Intermediate,
    /// An operating-system command (ends with BEL or `ESC \`) or another string (ends with `ESC \`).
    Text { osc: bool },
    /// Continuation bytes of a character still to come.
    Character(u8),
}

/// How many leading bytes of `data`, which starts between sequences, end between sequences too.
fn complete_prefix(data: &[u8]) -> usize {
    let mut state = Scan::Ground;
    let mut ready = 0;
    for (i, &byte) in data.iter().enumerate() {
        // CAN and SUB cancel whatever sequence is open.
        if matches!(byte, 0x18 | 0x1a) {
            state = Scan::Ground;
        } else {
            state = match state {
                Scan::Ground | Scan::Character(_) if byte == 0x1b => Scan::Escape,
                Scan::Ground => match byte {
                    0xc2..=0xdf => Scan::Character(1),
                    0xe0..=0xef => Scan::Character(2),
                    0xf0..=0xf4 => Scan::Character(3),
                    _ => Scan::Ground,
                },
                Scan::Character(left) if (0x80..=0xbf).contains(&byte) => if left > 1 { Scan::Character(left - 1) } else { Scan::Ground },
                Scan::Character(_) => Scan::Ground,
                Scan::Escape => match byte {
                    0x1b => Scan::Escape,
                    0x20..=0x2f => Scan::Intermediate,
                    b'[' => Scan::Csi,
                    b']' => Scan::Text { osc: true },
                    b'P' | b'X' | b'^' | b'_' => Scan::Text { osc: false },
                    0x00..=0x1f | 0x7f => Scan::Escape,
                    _ => Scan::Ground,
                },
                Scan::Intermediate => match byte {
                    0x1b => Scan::Escape,
                    0x20..=0x2f | 0x00..=0x1f | 0x7f => Scan::Intermediate,
                    _ => Scan::Ground,
                },
                Scan::Csi => match byte {
                    0x1b => Scan::Escape,
                    0x20..=0x3f | 0x00..=0x1f | 0x7f => Scan::Csi,
                    _ => Scan::Ground,
                },
                Scan::Text { osc } => match byte {
                    0x1b => Scan::Escape,
                    0x07 if osc => Scan::Ground,
                    _ => Scan::Text { osc },
                },
            };
        }
        if matches!(state, Scan::Ground) {
            ready = i + 1;
        }
    }
    ready
}

#[cfg(test)]
mod tests;
