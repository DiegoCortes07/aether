//! The short, stable name of an agent in the panel and the one-cell chip of what it does now (panel-agentes-apodos).
//!
//! Pure functions: the board decides when to fix a nickname (`Board::rebuild`), these only say what it is.
//!
//! Chip glyphs (S3, S6, D3). Each is one scalar value and measures one cell with ratatui's own width function
//! (`every_chip_glyph_is_one_cell_wide`); none is an emoji-presentation character. `⏸` and `⌨` are text-default
//! symbols (no variation selector is written). `⚙` and `✕` and `?` are the ones `theme::state_glyph` already uses.
//!
//! | chip | meaning | when |
//! |---|---|---|
//! | `✎` | edits | an edit-like tool is open |
//! | `⌕` | reads or searches | a read/search-like tool is open |
//! | `⌨` | runs a command | a command-like tool is open |
//! | `⚙` | runs another tool | any other tool, or `running-tool` with no name |
//! | `⏸` | waits for your permission | `waiting-permission` |
//! | `?` | waits for your answer | `waiting-answer` |
//! | `✕` | error | `error` |
//! | `z` | rests | `idle`, `interrupted`, `ended` |

use super::radar::clean;

#[cfg(test)]
mod tests;

/// The most characters a nickname keeps (without the `·N` suffix `disambiguate` adds).
pub(super) const MAX_CHARS: usize = 14;
/// The maximum readable task title held by the roster before its layout cuts it to available cells.
const TASK_CHARS: usize = 72;
/// Significant words a nickname is made of.
const WORDS: usize = 2;

pub(super) const EDIT: &str = "✎";
pub(super) const SEARCH: &str = "⌕";
pub(super) const COMMAND: &str = "⌨";
pub(super) const TOOL: &str = "⚙";
pub(super) const PAUSE: &str = "⏸";
pub(super) const ASK: &str = "?";
pub(super) const ERROR: &str = "✕";
pub(super) const REST: &str = "z";
/// Every chip glyph, for the width check.
#[cfg(test)]
pub(super) const GLYPHS: [&str; 8] = [EDIT, SEARCH, COMMAND, TOOL, PAUSE, ASK, ERROR, REST];

/// Articles, prepositions, pronouns, politeness and filler (Spanish and English) that say nothing about the task.
const STOPWORDS: &[&str] = &[
    "el", "la", "los", "las", "un", "una", "unos", "unas", "de", "del", "al", "a", "en", "y", "o", "u", "que", "por", "para", "con",
    "sin", "se", "me", "mi", "mis", "tu", "te", "lo", "le", "les", "nos", "su", "sus", "es", "este", "esta", "esto", "eso", "ese",
    "hay", "hola", "favor", "porfa", "puedes", "podrías", "podrias", "quiero", "necesito", "ayúdame", "ayudame", "the", "an", "to",
    "of", "in", "on", "for", "and", "or", "with", "my", "you", "your", "please", "can", "could", "would", "i", "we", "it", "this",
    "that", "is", "are", "be",
];

/// The nickname of the words in `text`: the first two that are not stopwords or single characters, lowercase, one space
/// apart, at most `MAX_CHARS` characters (the last whole word that fits; a first word alone that is longer is cut).
fn words(text: &str) -> Option<String> {
    let kept: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 1)
        .map(str::to_lowercase)
        .filter(|w| !STOPWORDS.contains(&w.as_str()))
        .take(WORDS)
        .collect();
    let first = kept.first()?;
    let joined = kept.join(" ");
    if joined.chars().count() <= MAX_CHARS {
        return Some(joined);
    }
    Some(first.chars().take(MAX_CHARS).collect())
}

/// `text` without terminal escape sequences (`ESC [ … final` and `ESC x`): their parameters are not words.
fn unescaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
        } else if chars.next() == Some('[') {
            for f in chars.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&f) {
                    break;
                }
            }
        }
    }
    out
}

/// The nickname a prompt gives; `None` when nothing significant is left.
pub(super) fn from_text(text: &str) -> Option<String> {
    words(&clean(&unescaped(text), 400))
}

/// Use only leading prose. A path may contain spaces, so do not resume inside it.
fn leading_prose(text: &str) -> String {
    let safe = crate::assistant::clean(&unescaped(text), 480);
    safe.split_whitespace().take_while(|w| !w.contains(['/', '\\']) && !w.contains("[redacted"))
        .collect::<Vec<_>>().join(" ")
}

/// Unlike a nickname, a recorded assignment can keep its casing and the object of the verb.
fn task_from_text(text: &str) -> Option<String> {
    let prose = leading_prose(text);
    let first = prose.split_once(". ").map_or(prose.as_str(), |(sentence, _)| sentence).trim_end_matches('.');
    first.chars().any(char::is_alphanumeric).then(|| clean(first, TASK_CHARS))
}

/// The assignment recorded when Aether launched a mission; never use its worktree, branch, or rationale as a title.
pub(super) fn task_from_brief(brief: &crate::persistence::MissionBrief) -> Option<String> {
    let objective = brief.objective.trim();
    (!objective.starts_with(crate::aether::agents::HANDOFF_TASK)).then(|| task_from_text(objective)).flatten()
        .or_else(|| task_from_text(&brief.slug).map(|slug| slug.replace('-', " ")))
}

fn mission_prose(text: &str) -> Option<String> {
    words(&leading_prose(text))
}

pub(super) fn from_brief(brief: &crate::persistence::MissionBrief) -> Option<String> {
    let objective = brief.objective.trim();
    (!objective.starts_with(crate::aether::agents::HANDOFF_TASK)).then(|| mission_prose(objective)).flatten()
        .or_else(|| from_slug(&brief.slug))
}

/// The nickname a mission slug (kebab case) gives.
pub(super) fn from_slug(slug: &str) -> Option<String> {
    mission_prose(slug)
}

/// `nick`, or `nick·2`, `nick·3`… the first not in `taken` (the nicknames of the other sessions of the same project and
/// program).
pub(super) fn disambiguate(nick: &str, taken: &[&str]) -> String {
    if !taken.contains(&nick) {
        return nick.to_owned();
    }
    (2..).map(|n| format!("{nick}·{n}")).find(|c| !taken.contains(&c.as_str())).unwrap_or_else(|| nick.to_owned())
}

/// What the tool does, by its name (ASCII case-insensitive).
fn tool_chip(tool: &str) -> &'static str {
    let t = tool.to_ascii_lowercase();
    let has = |names: &[&str]| names.iter().any(|n| t.contains(n));
    if has(&["edit", "write", "patch"]) {
        EDIT
    } else if has(&["read", "grep", "glob", "search", "find", "fetch", "list"]) || t == "ls" {
        SEARCH
    } else if has(&["bash", "shell", "exec", "command", "terminal"]) {
        COMMAND
    } else {
        TOOL
    }
}

/// The one-cell chip of a row: what it does now, from its `session_rows` state and its open tool. `None` when there is
/// nothing current to say: the host does not vouch for the observation (`host-stale`), the process has no telemetry, or
/// it works with no tool open.
pub(super) fn chip(state: &str, tool: Option<&str>) -> Option<&'static str> {
    match state {
        "waiting-permission" => Some(PAUSE),
        "waiting-answer" => Some(ASK),
        "error" => Some(ERROR),
        "working" | "running-tool" => match tool {
            Some(t) => Some(tool_chip(t)),
            None => (state == "running-tool").then_some(TOOL),
        },
        "idle" | "interrupted" | "ended" => Some(REST),
        _ => None,
    }
}
