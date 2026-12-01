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
    pub(crate) const MESSAGE: Self = Self { echo: Duration::from_secs(3), settle: Duration::from_millis(300), poll: Duration::from_millis(50) };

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

/// What the terminal `hosted` shows now, to tell later what the typing added to it. Nothing when it cannot be read:
/// every line then counts as new.
pub(crate) fn screen(term: &dyn Terminals, hosted: &str) -> Vec<String> { term.tail(hosted, SCREEN_LINES).unwrap_or_default() }

/// `text` was just typed into the terminal `hosted`, over the screen `before`: waits until the terminal shows it, at
/// most `pace.echo`, and then `pace.settle`. True when it showed. The caller presses Enter either way: a screen that
/// never shows the text (a menu that takes one key) still had the whole watch between its text and its Enter.
pub(crate) fn settled(term: &dyn Terminals, hosted: &str, before: &[String], text: &str, pace: Pace) -> bool {
    let typed = Instant::now();
    let mut shown = false;
    while !shown && typed.elapsed() < pace.echo {
        std::thread::sleep(pace.poll);
        shown = term.tail(hosted, SCREEN_LINES).is_ok_and(|now| echoed(before, &now, text));
    }
    std::thread::sleep(pace.settle);
    shown
}
