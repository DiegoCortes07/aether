//! The text typed into an agent's terminal, seen back in it, and the wait between that text and its Enter.
//!
//! An agent's input reads its keys in bursts. Text with an Enter right behind it arrives as one burst, which the input
//! takes for a paste: the Enter becomes a line break inside the pasted text and nothing is sent. So Enter follows only
//! once the terminal shows the text (the input took it) and a moment more has passed.
use super::Terminals;
use std::time::{Duration, Instant};

/// How much of the terminal's end is read for the echo: all the host gives. It is a transcript in the order the bytes
/// arrived, not a screen, so an input drawn early sits above everything painted after it.
const SCREEN_LINES: usize = crate::terminal::protocol::MAX_TAIL_LINES;

/// The waits between a message's text and its Enter.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pace {
    /// How long the typed text is watched for in the terminal.
    pub(crate) echo: Duration,
    /// Between the text showing and Enter: an Enter right behind a burst of text can be read as part of a paste.
    pub(crate) settle: Duration,
    pub(crate) poll: Duration,
}

impl Pace {
    /// For a message to an agent that is already running: its input shows text at once, so the watch is short.
    pub(crate) const MESSAGE: Self = Self { echo: Duration::from_secs(3), settle: Duration::from_millis(300), poll: Duration::from_millis(25) };

    /// The pace a run types at: `MESSAGE`. The tests' terminals answer at once or never, and get a watch as short as
    /// that.
    pub(crate) fn of_run() -> Self {
        if cfg!(test) { return Self { echo: Duration::from_millis(60), settle: Duration::from_millis(5), poll: Duration::from_millis(5) }; }
        Self::MESSAGE
    }
}

/// Text with no whitespace: the transcript drops cursor moves, so words that the screen shows apart arrive glued.
pub(crate) fn squeeze(text: &str) -> String { text.chars().filter(|c| !c.is_whitespace()).collect() }

/// The start of `task` as an input would show it, spaces gone.
pub(crate) fn needle(task: &str) -> String { squeeze(task).chars().take(24).collect() }

/// Whether `line` (spaces gone) shows `needle`: all of it, or all but a few characters in one place. A program that
/// repaints only the cells that changed (Codex) leaves out of the transcript the characters that were already on
/// screen: its «Update available» arrived as «Updat available».
pub(crate) fn carries(line: &str, needle: &str) -> bool {
    if needle.is_empty() { return false; }
    if line.contains(needle) { return true; }
    let (wanted, shown): (Vec<char>, Vec<char>) = (needle.chars().collect(), line.chars().collect());
    if wanted.len() < 12 || shown.len() < wanted.len() * 5 / 6 { return false; }
    // The longest common subsequence with every stretch of the line as long as the needle: scattered letters of a
    // long line are not the task.
    let width = wanted.len().min(shown.len());
    shown.windows(width).any(|window| {
        let mut row = vec![0usize; wanted.len() + 1];
        for c in window {
            let mut diagonal = 0;
            for (j, w) in wanted.iter().enumerate() {
                let above = row[j + 1];
                row[j + 1] = if c == w { diagonal + 1 } else { above.max(row[j]) };
                diagonal = above;
            }
        }
        row[wanted.len()] * 6 >= wanted.len() * 5
    })
}

/// True when a line the terminal did not show before the typing shows the task: its start, or the marker an input
/// folds a long paste into («[Pasted text #1 +3 lines]» in Claude Code, «[Pasted Content 1200 chars]» in Codex,
/// «[paste #1 +12 lines]» in Pi).
pub(crate) fn echoed(before: &[String], now: &[String], task: &str) -> bool {
    let needle = needle(task);
    let old: std::collections::HashSet<&str> = before.iter().map(String::as_str).collect();
    now.iter().filter(|line| !old.contains(line.as_str())).any(|line| {
        let shown = squeeze(line);
        let folded = shown.to_lowercase();
        carries(&shown, &needle) || folded.contains("[pasted") || folded.contains("[paste#")
    })
}

/// The host loses row coordinates at cursor moves: parts of agy's one `> ` input can arrive as separate transcript
/// lines, none carrying even the first 24 characters. Only use a new prompt and the exact one-line task across
/// consecutive fragments, not a fuzzy match that could join unrelated output or parts of a dialog.
pub(crate) fn split_prompt_echo(before: &[String], now: &[String], task: &str) -> bool {
    if task.contains(['\r', '\n']) { return false; }
    let task = squeeze(task);
    now.iter().enumerate().any(|(i, row)| {
        let Some(head) = row.trim_start().strip_prefix('>') else { return false };
        if before.contains(row) { return false; }
        let head = squeeze(head);
        if head.is_empty() { return false; }
        let Some(mut remaining) = task.strip_prefix(&head).filter(|rest| !rest.is_empty()) else { return false };
        for part in &now[i + 1..] {
            let part = squeeze(part);
            if part.is_empty() { break; }
            let Some(rest) = remaining.strip_prefix(&part) else { break };
            if rest.is_empty() { return true; }
            remaining = rest;
        }
        false
    })
}

/// A cell an input draws around its text: the box-drawing block (`│`, `╭`, `─`…).
fn framing(c: char) -> bool { ('\u{2500}'..='\u{257F}').contains(&c) }

/// What a row of a rendered screen says once the input's frame and every space are gone, lowercase.
fn bare(text: &str) -> String { text.chars().filter(|c| !c.is_whitespace() && !framing(*c)).flat_map(char::to_lowercase).collect() }

/// The marks an input puts before what is typed in it (Claude Code, Antigravity, Codex).
const PROMPT_MARKS: [char; 3] = ['>', '❯', '›'];

/// A row of a rendered screen as `task_rows` compares it: bare, and without the prompt mark it may start with.
fn core(row: &str) -> String { bare(row).trim_start_matches(PROMPT_MARKS).to_owned() }

/// Which rows of a rendered screen (`Terminals::screen`) show `task` back. An input wraps a long task over several rows
/// inside its frame, so a row is the task's when a run of consecutive rows (blank ones inside it included), read without
/// the frame, the spaces and a leading prompt mark, is one stretch of the task that holds its start, or one long enough
/// (24 characters) that nothing else would. A short row on its own («│ trust │») is the task's only inside such a run.
/// A row the screen already showed before the typing (`before`) is never the task's and ends any run: a dialog whose
/// words the task repeats stays the dialog (independent verifier, 2026-12-01).
pub(crate) fn task_rows(before: &[String], rows: &[String], task: &str) -> Vec<bool> {
    let whole = bare(task);
    let start: String = whole.chars().take(24).collect();
    let old: std::collections::HashSet<&str> = before.iter().map(String::as_str).filter(|row| !row.trim().is_empty()).collect();
    // A row that was there keeps a core no task holds, so it breaks a run instead of being skipped like a blank one.
    let cores: Vec<String> = rows.iter().map(|row| if old.contains(row.as_str()) { "\u{0}".to_owned() } else { core(row) }).collect();
    let mut marked = vec![false; rows.len()];
    if whole.is_empty() { return marked; }
    let mut i = 0;
    while i < rows.len() {
        if cores[i].is_empty() || !whole.contains(cores[i].as_str()) { i += 1; continue; }
        let (mut joined, mut end) = (String::new(), i);
        for (j, piece) in cores.iter().enumerate().skip(i) {
            if piece.is_empty() { continue; }
            let longer = format!("{joined}{piece}");
            if !whole.contains(longer.as_str()) { break; }
            joined = longer;
            end = j + 1;
        }
        if joined.contains(start.as_str()) || joined.chars().count() >= 24 {
            marked[i..end].iter_mut().for_each(|m| *m = true);
        }
        i = end.max(i + 1);
    }
    marked
}

/// Characters of the end of a task that tell it as well as its start does: longer, as a task can end like another text.
const END_CHARS: usize = 40;

/// The rendered screen shows `task` in an input, where the screen `before` the typing did not: its start, wrapped or
/// not, its end when the input only has room for its last rows (OpenCode's keeps the cursor in view: 2026-12-25, two
/// long tasks typed and never sent), or the marker an input folds a long paste into.
pub(crate) fn screen_shows(before: &[String], rows: &[String], task: &str) -> bool {
    let whole = bare(task);
    let start: String = whole.chars().take(24).collect();
    let end: String = whole.chars().skip(whole.chars().count().saturating_sub(END_CHARS)).collect();
    let joined: String = rows.iter().zip(task_rows(before, rows, task)).filter(|(_, mine)| *mine).map(|(row, _)| core(row)).collect();
    let old: std::collections::HashSet<&str> = before.iter().map(String::as_str).collect();
    (!start.is_empty() && (joined.contains(start.as_str()) || (whole.chars().count() > END_CHARS && joined.contains(end.as_str()))))
        || rows.iter().filter(|row| !old.contains(row.as_str())).any(|row| { let b = bare(row); b.contains("[pasted") || b.contains("[paste#") })
}

/// A rendered screen down to its last written row: a check that reads the end of the rows must reach what is drawn.
pub(crate) fn drawn_end(rows: &[String]) -> &[String] {
    let end = rows.iter().rposition(|row| !row.trim().is_empty()).map_or(0, |i| i + 1);
    &rows[..end]
}

/// The rendered screen without the rows that show `task` back (`task_rows`), down to its last written row: what is
/// left is what the program itself shows.
pub(crate) fn beyond_task(before: &[String], rows: &[String], task: &str) -> Vec<String> {
    let mut left: Vec<String> = rows.iter().zip(task_rows(before, rows, task)).filter(|(_, mine)| !mine).map(|(row, _)| row.clone()).collect();
    while left.last().is_some_and(|row| row.trim().is_empty()) { left.pop(); }
    left
}

/// What the terminal `hosted` shows now, to tell later what the typing added to it. Nothing when it cannot be read:
/// every line then counts as new.
pub(crate) fn screen(term: &dyn Terminals, hosted: &str) -> Vec<String> { term.tail(hosted, SCREEN_LINES).unwrap_or_default() }

/// `text` was just typed into the terminal `hosted`, over the transcript `before` (and optional rendered screen
/// `drawn_before`): waits until the terminal shows it in either the transcript tail or the rendered screen, at most
/// `pace.echo`, and then `pace.settle`. True when it showed. Checking the rendered screen as well avoids waiting out
/// the full `pace.echo` timeout on TUI inputs that repaint in place.
pub(crate) fn settled(term: &dyn Terminals, hosted: &str, before: &[String], drawn_before: Option<&[String]>, text: &str, pace: Pace) -> bool {
    let typed = Instant::now();
    let mut shown = false;
    let mut first_poll = true;
    while !shown && typed.elapsed() < pace.echo {
        let wait = if first_poll { first_poll = false; pace.poll.min(Duration::from_millis(15)) } else { pace.poll };
        std::thread::sleep(wait);
        shown = term.tail(hosted, SCREEN_LINES).is_ok_and(|now| echoed(before, &now, text))
            || drawn_before.is_some_and(|old| term.screen(hosted).is_ok_and(|rows| screen_shows(old, &rows, text)));
    }
    std::thread::sleep(pace.settle);
    shown
}
