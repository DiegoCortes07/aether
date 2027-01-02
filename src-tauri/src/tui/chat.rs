//! The conversation AETHER panel shows (T16c; S22): an ordered log of what the user said and what AETHER did, fed by the
//! `AetherEvent`s of the running engine. It opens empty on every start (T20b, S27): the turns of earlier sessions stay in
//! the current conversation of the `tui` family, where the engine reads them as context, and are not drawn again until
//! the user asks (`/resume`; aether-tui-terminal-manager S12).
//! `Log` and `rows` are pure; `panel` owns the engine, the events and the background turn.
//!
//! What an entry is, and how it looks (T18a, T19d; S25, S26; margin of one cell, a blank row between turns, full width).
//! A user turn is a borderless surface at the right, a little lighter than the night, with the time it was sent (`Sent`)
//! beside its first row (`speakers`). What AETHER does in a turn is under one signature, `✦ Aether` in bold lavender and
//! the model that answered, muted (`signature`), and its words are indented to it. The usual Markdown of a model's answer
//! (`Say` final) is drawn, not shown raw (`answer_body`: fenced code as a darker slot, headings, list items, `**bold**`
//! and `` `code` ``). While an answer arrives (`SayDelta`) its draft is drawn the same way, with a `▌` after its last
//! word (`provisional`, `push_cursor`), so what is read does not change when it ends. An intermediate `Say` (not final) keeps
//! those rows, all of them muted. The tool calls of a step are its activity (see «Activity»
//! below): one quiet row that counts them, and their trail only when the user opens it. A confirmation is a banner
//! behind a `▌` bar, amber for an ordinary one and ruby under one hazard rule for a dangerous one, with how to answer
//! it; when the engine says its parts apart (chat-prompts-y-estado S1) what will be done, the prompt that will be sent
//! and the agent's data are blocks of their own, and the question AETHER says next, which repeats the card, is not
//! drawn (`Log::asked`). An error is a ruby card whose first line is loud, and says how to send again the message it
//! belongs to; a notice is quiet words behind a `·`. Events that carry
//! no conversation (`State`, `OutsideRead`, plain `Engine`) change nothing here; `State` is the panel's. Every span
//! carries an explicit colour on the night background and the text area is cleared of stars before it is drawn.
//!
//! Colour in an answer. Headings and bullets take the colour of their level (lavender, cyan, emerald), a numbered item
//! keeps its number in cyan, `**bold**` is gold, `` `code` `` a cyan chip, a quote italic behind a bar, and a fenced block
//! colours its strings, numbers, comments and (in a named language) keywords. Colour never changes the text of a row.
//! Every model gets them: the marks AETHER's voice asks for and one left out (the conclusion, the labels, the names of
//! code, the room between the parts) are added when its words are drawn, and only then (`dress`).
//!
//! Activity (2026-12-09: «rediseñar el árbol de herramientas del turno»). The calls a turn made one after another are
//! one row in the conversation, in the user's words: `▸ 14 pasos · agentes, sesiones, git y más`, and « · 1 falló» when
//! one did. While the turn runs its newest calls have a row each instead (`Fold::Live`, `process`), and that row only
//! counts them when there are more. No names of tools: an ordinary turn is the question and the answer. Once the turn is answered, all its work
//! (the calls, what was said on the way, the sources of the answer and how long it took) is one line under the signature
//! (`Run::line`), which opens whole; too narrow, it drops what is worth least and never a failure. Ctrl+O opens the line
//! in focus (`Panel::toggle_activity`) and it becomes `▾ 14 pasos · 1 falló · 6,2 s` over the trail of its calls
//! (`Call`): the fine line that joins each to the next, its state (`✓`, `✕` with «falló», `◆` with what it waits for),
//! its name as a quiet chip, what it acts on and, at the right, how long it took; a row that stands for several calls
//! lists what each acted on under it, with no label. The focus is the nearest activity at or above the bottom of the view, so
//! scrolling chooses which one the key opens; its mark is lavender and it says the key. A call that stopped at a
//! question the user has not answered is never folded away: it keeps a row of its own that leads with what it waits
//! for (`Fold::Pending`), unless that question is an open card right below, which says it. A failure is said in the
//! colour of an error only when the turn itself ended in one (`Run::broke`): one the turn got over is no alarm. Folding is only how the log is drawn: every call stays an `Entry::Tool`, with what `/tools`,
//! the audit and the export read.
//!
//! A running turn. The user sees that AETHER heard and what it is doing: the last row of the conversation is a live row,
//! `✦ Aether ▁▂▄▆▄▂▁ Buscando información…  12 s  ·  Ctrl+X para cancelar`, from Enter until the turn ends. Its words
//! are the engine's state (`phase`). The star, the bars when they fit, and the seconds share the panel's clock
//! (`Panel::animate`, ten frames a second: `motion::FRAME`). Ctrl+X turns the row into «Cancelando…». The live row alone
//! says the phase (2026-12-09: one voice); the state pill of the header says it only where that row has no room. Nothing here is asked of the model: no state, no row. Once
//! the turn ended in a question, that row says how long it still waits (`waiting_line`). While one of the model's tools runs
//! (`AetherEvent::ToolStart`, terminal-manager S14), the row under the calls already made says what it is doing, on what
//! and for how long (`process::now`: `◓ Leyendo chat.rs  4 s`); with the activity open it is the last row of the
//! trail instead (`tool_line`), where its finished row will stay. Its spinner turns with the same clock.
//!
//! Scroll. The view is an offset in rows above the newest one (`Panel::scroll_by`, `Panel::scroll`); 0 is pinned to the
//! bottom, where new content follows. Scrolled up, the view holds still as content arrives and the footer says `↓ N nuevos`.
//! The scroll thumb shows the viewport. The footer says which turn is being read and how to jump between turns.
//! The provider's `{"say":…}` envelope never shows: `say_text` takes the text out of it.
//!
//! Answering a confirmation. AETHER asks and the turn ends; the answer is the user's NEXT message, read by Rust before
//! anything else (`aether::protocol::parse_answer`, `answer_pending`): «sí» (also dale, ok, vale, hazlo, confirmo,
//! adelante...) or «no» (cancela, olvídalo...), and for something dangerous the exact phrase `AUTORIZO PELIGRO`
//! (`assistant::policy::MAX_PHRASE`). Anything else cancels the question and is taken as a new message. The question
//! lasts 60 s in AETHER's memory. The newest card says how it is answered now (`Card`, terminal-manager S14): while the
//! engine still holds it and no turn runs, `y` on an empty input answers «sí» and `n` «no» (`keys` rule 18; a
//! dangerous one takes only `n`: its phrase is typed, or sent by its first button); once it expired the card says so and no key answers it; a
//! cancelled or replaced card keeps only what it asked.
//!
//! The selector (chat-decision-selector; `selector.rs` draws it). What needs the user's decision is a row of numbered
//! buttons inside the conversation, under a strip of sky, each behind a planet of its own colour. It has two sources:
//!
//! - An open card (`Card::Keys`), where its keys' hint was: «Sí», «No» and «Otra respuesta»; for a dangerous card
//!   «Autorizar» and «No», under the row that still names its phrase. «Sí» and «No» send what `y` and `n` send;
//!   «Autorizar» sends the dangerous card's phrase, which the engine still requires: the user's own press of that
//!   button (its digit or a click) or the typed phrase authorizes a dangerous action, and nothing else does. «Otra
//!   respuesta» only gives the input the focus.
//! - The options a final answer of the model leaves to the user (`AetherEvent::Options`, `Entry::Options`): at most three
//!   labels, drawn right under the answer they belong to. Choosing one sends its label as the user's next message.
//!
//! With the input focused and empty, or from the radar, `1`, `2` and `3` choose a button (`keys` rule 25); a left click on one chooses it
//! whatever the focus (`mouse::act_choosing`, over `Panel::buttons`). Both need the button on screen in the last frame
//! (`Panel::choices_on_screen`), and both are the `Submit` of a typed line, so there is one way to answer. Only the
//! newest selector is ever open, and options that arrive while a card of Radar's waits are shown closed. A selector
//! closes when it is answered (the chosen button stays lit and the others dim: `Entry::Confirm::answered`,
//! `Pick::Chosen`), when the user sends anything else, when a new turn starts, on `/clear`, and, a card's, when its
//! question expires or is cancelled; a closed one takes no key and no click.
//!
//! The form (`ask.rs`). The questions AETHER leaves when a request can be read in several ways (`AetherEvent::Questions`)
//! are no entry of the log: they stand under the conversation, over the composer, until they are answered, and the answers
//! enter the log as a message of the user's. It is drawn from what the engine still holds (`Panel::sync_form`), and it
//! authorizes nothing: a card of Radar's comes first and hides it.
//!
//! The queue (S14). A message sent while a turn runs waits in the panel's queue and is drawn under the conversation as
//! «en cola (N)», one row per message (its first line), until the turns before it end; `Panel` sends it then.
//!
//! Text is sanitized by `last::sanitize` before it enters the log, wherever it comes from (history, events, errors): no
//! escape sequences or control characters reach the terminal. Validated memory-save approvals and their exact next
//! question use the same cleaner with a larger bounded budget, so their snapshots stay complete when scrolling.
//! The log keeps the last `MAX_ENTRIES` entries.
use super::interface::{self, Interface};
use super::last;
use super::theme;
use super::universe::{self, NIGHT};
use ratatui::buffer::Buffer;
use crate::aether::{AetherEvent, ConfirmPart, PartKind};
use crate::assistant::policy::MAX_PHRASE;
use crate::persistence::AetherTurn;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};

mod panel;
mod ask;
pub(super) use ask::{Keys as FormKeys, Step as FormStep};
mod engine_feedback;
mod details;
mod dock;
mod dress;
mod brief;
pub(super) mod code_view;
mod speakers;
mod merge;
pub(super) mod orders;
mod context_window;
mod mission_card;
mod process;
mod receipts;
mod constellation;
mod memory_confirmation;
mod selector;
mod table;
pub(super) use table::copy_grid_row;
mod welcome;
mod obsidian;
pub(super) use obsidian::finish_chat;
#[cfg(test)]
pub(super) use obsidian::ink;

/// A slow pass over the welcome stars, sampled on ordinary idle ticks.
pub(super) fn sky_phase() -> usize {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    (START.get_or_init(std::time::Instant::now).elapsed().as_secs() / 2 % 22) as usize
}
pub(super) mod usage_card;
pub(super) mod benchmark_card;
#[cfg(test)]
mod tests;

pub(super) use panel::{Panel, Request, Submit, QUIT_WAIT};
pub(super) use panel::InspectorMemory;
pub(super) use selector::Pick;
pub(super) use usage_card::UsageCard;
use dress::{dress, Part};
use panel::{Activity, Waiting};
#[cfg(test)]
pub(super) use panel::Engine;
#[cfg(test)]
use super::assistant;

/// Most entries kept in memory.
pub(super) const MAX_ENTRIES: usize = 500;
/// AETHER's colour: its label, its marks, its state.
pub(super) const LAVENDER: Color = theme::LAVENDER;
/// The user's block: a little lighter than the night.
pub(super) const USER_BG: Color = theme::USER_BG;
/// A fenced code block: darker than the night, like a slot cut into it.
pub(super) const CODE_BG: Color = Color::Rgb(5, 6, 15);
/// Code, fenced or inline: a cool white, apart from the prose.
pub(super) const CODE: Color = Color::Rgb(186, 222, 255);
/// The background of inline code.
pub(super) const CHIP_BG: Color = Color::Rgb(28, 33, 62);
/// `**bold**` in an answer: a warm gold, distinct from prose and the amber of a warning.
pub(super) const STRONG: Color = Color::Rgb(255, 214, 140);
/// Inline code: a brighter cyan than a fenced block's text, on its chip.
pub(super) const INLINE_CODE: Color = Color::Rgb(137, 221, 255);
/// The prompt a confirmation will send to an agent: a surface of its own inside the card, tinted with AETHER's colour.
pub(super) const PROMPT_BG: Color = Color::Rgb(27, 26, 52);
/// A string and a number inside a fenced block.
pub(super) const CODE_STRING: Color = Color::Rgb(158, 230, 180);
pub(super) const CODE_NUMBER: Color = Color::Rgb(255, 196, 128);
/// The colour of a heading, a bullet or any other mark at nesting `level` (0 is the outermost): lavender, cyan, then emerald.
fn level_colour(level: usize) -> Color {
    [LAVENDER, theme::CYAN, theme::EMERALD][level.min(2)]
}
/// Words a fenced block in a named language paints as keywords: the common ones of the languages an answer about agents
/// quotes (Rust, TypeScript, Python, Go, shell). A light pass, not a parser: a word is a keyword wherever it stands.
const KEYWORDS: [&str; 62] = [
    "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "def", "default", "do", "done", "elif", "else", "enum", "export",
    "false", "False", "fi", "finally", "fn", "for", "from", "func", "function", "if", "impl", "import", "in", "interface", "let", "loop", "match",
    "mod", "mut", "new", "nil", "None", "null", "package", "pub", "return", "self", "static", "struct", "switch", "then", "this", "throw", "trait",
    "true", "True", "try", "type", "use", "var", "void", "where", "while", "with", "yield",
];
/// Language names of a fence that mean «not code»: such a block gets no keywords.
const NOT_CODE: [&str; 7] = ["text", "txt", "plain", "plaintext", "output", "log", "console"];
/// Plain text and dim text, both explicit so no star colour is ever inherited.
const TEXT: Color = theme::TEXT;
const MUTED: Color = theme::MUTED;
/// Cells of margin at the left of every row.
const MARGIN: usize = 1;
/// Cells the body of an answer and a tool pill are indented: the width of AETHER's mark, which heads the first row.
const INDENT: usize = 2;
/// What heads each suggested reply under an answer (chat-suggested-replies).
const SUGGESTION_MARK: &str = "↳ ";
/// Widest line of an agent's message in the detail panel. AETHER's own chat has no such cap: its answers, options and
/// cards wrap at the panel's width, so a wide screen is used whole.
pub(super) const READ_MAX: usize = 100;
const AETHER_MARK: &str = "✦ ";
/// AETHER's signature: once over everything it says and does in a turn (`signature`).
const SIGNATURE: &str = "✦ Aether";
/// What the empty chat says: every session starts without the earlier conversation on screen.
const EMPTY_HINT: &str = "sesión nueva · pulsa i y pregunta por tus agentes";
/// The rule above a dangerous confirmation.
const HAZARD: &str = "▞";
/// What the row of a tool that failed says; one that went well says nothing.
const TOOL_FAILED: &str = "falló";
/// What heads the detail of a call: what it acted on.
const ARGUMENT: &str = "Argumento: ";
/// What heads the summary of an activity (and of a finished turn) that is closed, and of one that is open.
const ACTIVITY_CLOSED: &str = "▸ ";
const ACTIVITY_OPEN: &str = "▾ ";
/// The key that opens and closes the activity in focus, as its summary says it.
const ACTIVITY_KEY: &str = "Ctrl+O";
/// Most subjects the summary of an activity names; with more it says «y más».
const ACTIVITY_TOPICS: usize = 3;
/// What an open dangerous card says above its selector, before its phrase: its first button sends it, or it is typed.
const CARD_PHRASE: &str = "pulsa 1 para autorizar, o escribe";
/// The engine's name for the question that launches an agent on a mission, and what its card is called.
const LAUNCH_KIND: &str = "aether_dispatch_mission";
const LAUNCH_TITLE: &str = "Lanzar un agente";
/// What a question says of itself while it waits: its live row, and a turn that stopped at it.
const WAITING: &str = "Esperando tu respuesta";
/// What an expired card says instead of how to answer it.
const CARD_EXPIRED: &str = "la pregunta venció: no se hizo nada; pídelo otra vez si aún lo quieres";
/// The head of the queue rows (S14).
const QUEUE_HEAD: &str = "en cola";
/// Queued messages drawn one per row; the rest are counted.
const QUEUE_ROWS: usize = 3;
/// Rows of the panel one queued message may take: its own words, wrapped, before it is cut with «…».
const QUEUE_TEXT_ROWS: usize = 4;

/// How the newest confirmation card says it is answered (terminal-manager S14). The panel sets it from the engine's
/// question once no turn runs (`Panel::poll`); every older card is `Closed`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Card {
    /// What a card always said: answer with the words («sí» or «no», or the phrase). An engine that does not tell
    /// whether its question is still open (a fake) leaves the card here.
    #[default]
    Ask,
    /// The engine still holds the question and no turn runs: its keys answer it (`y` «sí», `n` «no»; a dangerous
    /// one takes only `n`), and its selector is open under what it asks (chat-decision-selector S1a).
    Keys,
    /// It expired unanswered: nothing was done and no key answers it.
    Expired,
    /// Answered, cancelled or replaced: the card keeps what it asked and, when a button of its selector was the
    /// answer, that selector with the button lit (`Entry::Confirm::answered`).
    Closed,
}

/// A message of the user's, and the hour and minute of this machine's clock it was sent at when that is known
/// (chat-design-proposals, proposal 5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Sent {
    pub(super) text: String,
    at: Option<(u16, u16)>,
}

impl Sent {
    /// `text` sent at `epoch_ms`; a stored turn without a time has a zero there.
    pub(super) fn at(text: &str, epoch_ms: u64) -> Self {
        let at = (epoch_ms > 0).then(|| super::quota::local_clock(epoch_ms)).flatten().map(|(_, hour, minute)| (hour, minute));
        Self { text: text.to_owned(), at }
    }
}

/// A message whose time is not known.
#[cfg(test)]
impl From<String> for Sent {
    fn from(text: String) -> Self {
        Self { text, at: None }
    }
}

#[cfg(test)]
impl From<&str> for Sent {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

#[cfg(test)]
impl Entry {
    /// The entry, a message of the user without its time: what a test compares when the clock gave it one.
    fn untimed(&self) -> Entry {
        match self {
            Entry::User(sent) => Entry::User(sent.text.clone().into()),
            entry => entry.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    User(Sent),
    Context(context_window::Divider),
    Plan(constellation::plan::Plan),
    Aether { text: String, is_final: bool },
    /// What the answer just before it leaves to the user to choose (`AetherEvent::Options`, chat-decision-selector
    /// S1b): the labels of its buttons, and how they are lit. Drawn as a selector that hugs its answer. Never sent to
    /// the model nor stored with the conversation.
    Options { labels: Vec<String>, pick: Pick },
    /// What the user could write next after the answer just before it (`AetherEvent::Suggestions`,
    /// chat-suggested-replies): one row each under the answer while `open`; a click copies it into the input (keys rule
    /// 26) and sends nothing. Closed ones are not drawn. Never sent to the model nor stored with the conversation.
    Suggestions { labels: Vec<String>, open: bool },
    /// `waiting`: what the call stopped at when it ended in a question for the user (a card, a choice): neither done nor
    /// failed. Its words are the engine's (`AetherEvent::ToolWaiting`).
    /// `times`: how many calls in a row this row stands for (`Log::complete_tool` folds a call that went fine into the
    /// row of the same tool right before it), drawn as «×N» after the name when more than one.
    /// `expanded`: the activity it belongs to is open (Ctrl+O), so its row is drawn. The calls of one activity share it.
    Tool { tool: String, ok: bool, waiting: Option<String>, summary: String, detail: String, duration_ms: Option<u128>, expanded: bool, times: u32 },
    Diff(String),
    MissionCard(crate::aether::mission_card::MissionCard),
    Check { header: String, body: String, truncated: bool },
    ConsolePermission(String),
    /// `parts` is the card said apart (what will be done, the prompt that will be sent, the agent's data); empty when
    /// the engine gave only `what`, which is then all the card says. `answered` is the button of its selector the
    /// user's answer lit (chat-decision-selector S2d; 0 is the first), once it was answered with one.
    Confirm { title: String, what: String, danger: Vec<String>, parts: Vec<ConfirmPart>, answered: Option<usize> },
    Notice(String),
    /// A root session finished its task: who (as the radar names it) and its project. Drawn as a gold card of its own, so
    /// it is not lost among the conversation's quiet lines. Never sent to the model nor stored with the conversation.
    ///
    /// `unchanged`: the session worked in a mission's worktree and left no commit and no diff since this commit. Then
    /// there is no finished task to announce: the card says «sin cambios» and is not gold.
    Done { who: String, project: String, unchanged: Option<String> },
    /// A root session closed its turn but only paused: it waits for `what` («espera 2 subagentes», a process in the
    /// background) and goes on by itself (chat-prompts-y-estado S3, S4). One quiet row, apart from `Done`'s card, so a
    /// pause never reads as a finished task. Never sent to the model nor stored with the conversation.
    Paused { who: String, project: String, what: String },
    Error(String),
    /// What a command printed (S11/S12: `/agents`, `/help`, …): a title and readable lines, line breaks kept. Shown,
    /// never stored with the conversation and never sent to the model.
    Output { title: String, body: String },
    Integrator { id: String, title: String, body: String },
    /// What an observed subprocess left once it was over: it stays visible even when the tool trail is folded. While it
    /// runs it is in the `dock`.
    Receipt(receipts::Row),
    /// Structured cosmic usage & spend breakdown printed by `/usage` and `/cost`.
    Usage(UsageCard),
    /// The measured answers compared by `/benchmarks`.
    Benchmarks(benchmark_card::BenchmarkCard),
    /// What the user chose in the launch picker (agent, model and effort, profile, task), drawn as the «Elección de inicio»
    /// card with the start still to confirm. Never sent to the model nor stored with the conversation.
    Choice(crate::aether::ChosenLaunch),
}

/// Characters an `Output` keeps (the tail, like every entry): a full `/tail` of 60 lines fits.
pub(crate) const OUTPUT_CHARS: usize = 16_000;

pub(super) fn tool_ui_text(text: &str, cap: usize) -> String {
    let clean = last::sanitize_head(text, last::MAX_CHARS);
    let clean = crate::assistant::redact(&clean).replace('\n', " ");
    let mut chars = clean.chars();
    let mut head: String = chars.by_ref().take(cap).collect();
    if chars.next().is_some() && cap > 0 {
        head.pop();
        head.push('…');
    }
    head
}

/// `text` in at most `width` cells, cut with «…» wherever they end: a path or an option keeps as much as fits.
fn tool_cell_clip(text: &str, width: usize) -> String {
    if width == 0 { return String::new(); }
    if cells(text) <= width { return text.to_owned(); }
    let mut used = 1;
    let mut head: String = text.chars().take_while(|c| { used += last::cells(*c); used <= width }).collect();
    // An emoji may be wider than its characters one by one: «⚠️» is two cells, of one and none.
    while cells(&head) >= width { head.pop(); }
    format!("{}…", head.trim_end())
}

#[derive(Debug, Default)]
pub(super) struct Log {
    entries: VecDeque<Entry>,
    details: details::Details,
    /// The exact redundant success message of an already visible launch, consumed once.
    launch_echo: Option<String>,
    plan_open: bool,
    /// Entries ever pushed (not reduced when the oldest are dropped): the panel counts what is new with it.
    pushed: usize,
    /// Strictly monotonic mutation revision for `ChatFrame` validation (never decremented, immune to ABA).
    revision: u64,
    /// `pushed` when the running turn started; nothing at rest. Its newest calls have a row of their own (`Fold::Live`).
    live_from: Option<usize>,
    /// The terminal text filter for a `SayDelta` draft awaiting `Say`.
    draft: Option<last::ReplyText>,
    /// How the newest `Confirm` entry is answered (S14); a new card starts at `Card::Ask`.
    card: Card,
    /// What AETHER says next for the newest card (`AetherEvent::Confirm::question`): that `Say` repeats the card, so it
    /// is not drawn (chat-prompts-y-estado S2). Forgotten once anything else is said or the card is no longer the
    /// newest entry.
    asked: Option<String>,
    /// The newest error is of the last message the user sent, so it says that `/retry` sends it again. Forgotten with the
    /// next message or error.
    resend: bool,
    /// The rows of the entries as the last frames laid them out (`Laid`).
    laid: RefCell<Laid>,
    /// Only coordinates and a change marker from the last frame, never a copy of its text.
    last_view: std::cell::Cell<Option<ChatFrame>>,
}

#[derive(Clone, Copy, Debug)]
struct ChatFrame {
    revision: u64,
    offset: usize,
    error: Option<usize>,
    banner: Option<u64>,
    choices: Option<usize>,
    confirm: Option<usize>,
    progress: Option<(usize, usize, u64)>,
    dispatch_refusal: Option<&'static str>,
}

impl ChatFrame {
    fn progress_key(lines: &[ratatui::text::Line<'_>]) -> u64 {
        let mut marker = std::collections::hash_map::DefaultHasher::new();
        for line in lines {
            for span in &line.spans { span.content.hash(&mut marker); }
        }
        marker.finish()
    }

    /// The header also holds ordinary status and command results. Recognize short local
    /// diagnostics/refusals/blockers only. A changed note must be painted again before it can be quoted.
    fn banner_key(text: &str) -> Option<u64> {
        if text.len() > 640 || text.chars().any(char::is_control) { return None; }
        let lower = text.trim_start().to_lowercase();
        let diagnostic_prefix = [
            "no pude ", "no se pudo ", "no se pudieron ", "no encontré ", "no encuentro ",
            "no hay ", "sin chat ", "error:", "error al ", "falló ", "fallo ", "failed to ",
            "warning:", "aviso:", "advertencia:", "uso:", "hay una confirmación pendiente",
            "resuelve la pregunta pendiente", "la prueba no se ejecutó", "despacho rechazado",
            "tu mensaje tiene ", "blocked:", "refused:", "denied:",
        ].iter().any(|start| lower.starts_with(start));
        let diagnostic_phrase = [
            "bloquea la red", "requiere /", "requires a local", "no está disponible",
            "no es válido", "no permitido", "rechazado", "denegado", "caducado",
        ].iter().any(|needle| lower.contains(needle));
        if !diagnostic_prefix && !diagnostic_phrase { return None; }
        let mut marker = std::collections::hash_map::DefaultHasher::new();
        text.hash(&mut marker);
        Some(marker.finish())
    }
}

/// The rows of the entries as they were last laid out (`entry_lines`), kept between frames. An entry draws the same rows
/// while its content, the width and the state of its card stay the same, and laying one out (Markdown, wrapping,
/// colours) costs far more than finding it here. One slot can remember the rows for two widths without duplicating
/// its entry. A whole walk forgets the identities it did not ask for (`sweep`), and even partial walks cannot keep
/// more than `LAID_MAX` renderings in total.
#[derive(Debug, Default)]
struct Laid {
    /// By `Laid::key` of the entry. A slot answers only for an entry equal to its own, so two entries that share a
    /// key never share rows.
    slots: HashMap<u64, Vec<Slot>>,
    /// The walk over the log in course (`lay`): a slot used in it carries its number.
    pass: u64,
    /// How many entry/place identities there are.
    kept: usize,
    /// How many width-specific renderings those identities hold.
    renderings: usize,
    /// The live draft's bucket, so even a partial walk can forget its previous text.
    draft_key: Option<u64>,
}

/// Stable rendered prefix of the live streaming draft, split only at `\n\n` boundaries outside fenced code blocks.
#[derive(Debug)]
struct DraftPrefix {
    width: usize,
    /// Exact text prefix of `Entry::Aether.text` ending in `\n\n` with even fence count.
    prefix: String,
    /// Laid-out lines for `&prefix[..prefix.len() - 1]` with `mute_sources_footer` and `headed` already applied.
    lines: Vec<Line<'static>>,
    /// Whether `mute_sources_footer` already matched inside `prefix`.
    in_footer: bool,
}

/// What the rows of an entry depend on besides the entry itself and the width: where it stands in the conversation and
/// what the log knows about it. Part of what a `Slot` answers for, so it only holds what changes with the conversation,
/// never with the clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Place {
    /// How a confirmation is answered.
    card: Card,
    /// The answer that is arriving now (`Log::draft`), not a step that already closed.
    draft: bool,
    /// The error whose message `/retry` sends again (`Log::resend`).
    resend: bool,
    /// A tool call followed by another one: the line of their trail goes on under it.
    joined: bool,
    /// How a tool call is drawn.
    fold: Fold,
    /// Entry position for presentation-only folds and annotations.
    index: usize,
    user_expanded: bool,
    /// The design the entry is dressed for, `None` with the interfaces that are not one of them.
    look: Option<Interface>,
    /// The missions that share a row with this one, itself included, in a design; 0 for anything else.
    beside: usize,
}

/// How a tool call is drawn inside its activity. A call of an activity that is closed, waits for nothing and is not one
/// of the newest of a running turn has no rows at all: the summary of the activity counts it (`Run`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Fold {
    /// The activity is open: a row of its trail.
    #[default]
    Open,
    /// It stopped at a question the user has not answered: a row of its own, whatever the activity.
    Pending,
    /// One of the newest calls of the turn that runs, closed: a row that says it in words (`process`).
    Live,
    /// The activity is closed: no row, its summary counts it.
    Hidden,
}

#[derive(Debug)]
struct Slot {
    entry: Entry,
    place: Place,
    latest: Rendering,
    alternate: Option<Rendering>,
    seen: u64,
}

#[derive(Debug, Default)]
struct Rendering {
    width: usize,
    lines: Vec<Line<'static>>,
    headings: Vec<details::Heading>,
    hits: Vec<selector::Hit>,
    user_fold: Option<speakers::FoldLabel>,
    /// Only a live incremental rendering owns a prefix. Its `lines` hold just the active tail.
    draft_prefix: Option<Box<DraftPrefix>>,
}

impl Rendering {
    fn new(entry: &Entry, width: usize, place: Place) -> Self {
        let mut rendering = Self { width, ..Self::default() };
        rendering.lines = entry_lines(entry, place, &mut rendering);
        #[cfg(test)]
        super::perf::layout_entry_miss(entry, rendering.lines.len());
        rendering
    }

    fn draw(&self, hits: &mut Vec<selector::Hit>, view: &mut details::View<'_>) -> (Vec<Line<'static>>, Option<speakers::FoldLabel>) {
        hits.extend_from_slice(&self.hits);
        let lines = if let Some(prefix) = &self.draft_prefix {
            let mut out = Vec::with_capacity(prefix.lines.len() + self.lines.len());
            out.extend(prefix.lines.iter().chain(&self.lines).cloned());
            // An empty tail can put the cursor on the last completed row. Never mutate that cached row.
            push_cursor(&mut out);
            out
        } else if self.headings.is_empty() {
            self.lines.clone()
        } else {
            view.project(&self.lines, &self.headings, self.width.saturating_sub(MARGIN))
        };
        (lines, self.user_fold)
    }
}

impl Laid {
    /// Where the slots of `entry` are: its kind and the text that tells it from the others of its kind.
    fn key(entry: &Entry) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        std::mem::discriminant(entry).hash(&mut hasher);
        match entry {
            Entry::User(Sent { text, .. }) | Entry::Notice(text) | Entry::Error(text) | Entry::Diff(text) | Entry::Aether { text, .. } => text.hash(&mut hasher),
            Entry::Tool { tool, summary, duration_ms, times, .. } => (tool, summary, duration_ms, times).hash(&mut hasher),
            Entry::Output { title, body } => (title, body).hash(&mut hasher),
            Entry::Integrator { id, body, .. } => (id, body).hash(&mut hasher),
            Entry::Receipt(row) => row.id().hash(&mut hasher),
            Entry::Check { header, body, .. } => (header, body).hash(&mut hasher),
            Entry::ConsolePermission(body) => body.hash(&mut hasher),
            Entry::MissionCard(card) => card.hash(&mut hasher),
            Entry::Options { labels, .. } => labels.hash(&mut hasher),
            Entry::Suggestions { labels, open } => (labels, open).hash(&mut hasher),
            Entry::Confirm { title, what, .. } => (title, what).hash(&mut hasher),
            Entry::Done { who, project, .. } | Entry::Paused { who, project, .. } => (who, project).hash(&mut hasher),
            Entry::Plan(plan) => plan.hash(&mut hasher),
            Entry::Context(_) | Entry::Usage(_) | Entry::Benchmarks(_) | Entry::Choice(_) => {}
        }
        hasher.finish()
    }

    /// `entry_lines`, laid out once for an entry, a width and a place.
    fn lines(&mut self, entry: &Entry, width: usize, place: Place, hits: &mut Vec<selector::Hit>, view: &mut details::View<'_>) -> (Vec<Line<'static>>, Option<speakers::FoldLabel>) {
        let (pass, key) = (self.pass, Self::key(entry));
        if let Some(slot) = self.slots.get_mut(&key).and_then(|slots| slots.iter_mut().find(|slot| slot.place == place && slot.entry == *entry)) {
            slot.seen = pass;
            if slot.latest.width != width {
                if let Some(other) = slot.alternate.as_mut().filter(|other| other.width == width) {
                    std::mem::swap(&mut slot.latest, other);
                } else {
                    let previous = std::mem::replace(&mut slot.latest, Rendering::new(entry, width, place));
                    if slot.alternate.is_some() || self.renderings < LAID_MAX {
                        self.renderings += usize::from(slot.alternate.replace(previous).is_none());
                    }
                }
            }
            return slot.latest.draw(hits, view);
        }

        // No exact entry/place match: this draft supersedes the previously cached one, even on a partial walk.
        let prefix = if place.draft { self.forget_draft() } else { None };
        if self.renderings == LAID_MAX {
            // Prefer losing one second width to losing an identity's only rendering. If partial walks collected a
            // full cache of single-width identities without sweeping, fall back to the same bounded reset as before.
            if let Some(slot) = self.slots.values_mut().flatten().find(|slot| slot.alternate.is_some()) {
                slot.alternate = None;
                self.renderings -= 1;
            } else {
                #[cfg(test)]
                super::perf::layout_capacity_reset();
                self.slots.clear();
                self.kept = 0;
                self.renderings = 0;
                self.draft_key = None;
            }
        }
        let latest = if place.draft {
            if let Entry::Aether { text, is_final: false } = entry {
                Self::render_draft(entry, text, width, prefix)
            } else {
                Rendering::new(entry, width, place)
            }
        } else {
            Rendering::new(entry, width, place)
        };
        let lines = latest.draw(hits, view);
        self.slots.entry(key).or_default().push(Slot { entry: entry.clone(), place, latest, alternate: None, seen: pass });
        if place.draft { self.draft_key = Some(key); }
        self.kept += 1;
        self.renderings += 1;
        lines
    }

    /// Renders a live streaming draft incrementally by caching the laid-out lines of completed `\n\n` blocks
    /// outside fenced code blocks, so each `SayDelta` only parses and wraps the active trailing block.
    fn render_draft(_entry: &Entry, text: &str, width: usize, previous: Option<Box<DraftPrefix>>) -> Rendering {
        let inner = width.saturating_sub(2 * MARGIN).max(1);
        let mut draft_prefix = previous.filter(|dp| dp.width == width && text.starts_with(&dp.prefix))
            .or_else(|| safe_draft_split(text).map(|cut| {
                let prefix_body = &text[..cut - 1];
                let mut lines = spoken(prefix_body, Part { opens: true, goes_on: true }, inner);
                let in_footer = contains_ascii_ci(prefix_body, b"fuentes") && mute_sources_footer_checked(&mut lines);
                let lines = said(lines);
                Box::new(DraftPrefix { width, prefix: text[..cut].to_owned(), lines, in_footer })
            }));
        let lines = if let Some(dp) = draft_prefix.as_mut() {
            let tail = &text[dp.prefix.len()..];
            if let Some(rel_cut) = safe_draft_split(tail) {
                let add_body = &tail[..rel_cut - 1];
                let mut add_lines = if dp.in_footer { markdown(add_body, inner, Paper::CHAT) } else { spoken(add_body, Part { opens: false, goes_on: true }, inner) };
                if dp.in_footer {
                    mute_all(&mut add_lines);
                } else if contains_ascii_ci(add_body, b"fuentes") && mute_sources_footer_checked(&mut add_lines) {
                    dp.in_footer = true;
                }
                dp.prefix.push_str(&tail[..rel_cut]);
                dp.lines.extend(add_lines);
            }
            let active = &text[dp.prefix.len()..];
            let shown = provisional(active);
            let mut tail_lines = if dp.in_footer { markdown(&shown, inner, Paper::CHAT) } else { spoken(&shown, Part { opens: false, goes_on: false }, inner) };
            if dp.in_footer {
                mute_all(&mut tail_lines);
            } else if contains_ascii_ci(&shown, b"fuentes") {
                mute_sources_footer(&mut tail_lines);
            }
            tail_lines
        } else {
            let shown = provisional(text);
            let mut lines = spoken(&shown, Part::WHOLE, inner);
            if contains_ascii_ci(&shown, b"fuentes") {
                mute_sources_footer(&mut lines);
            }
            let mut lines = said(lines);
            push_cursor(&mut lines);
            lines
        };
        #[cfg(test)]
        super::perf::layout_entry_miss(_entry, lines.len() + draft_prefix.as_ref().map_or(0, |dp| dp.lines.len()));
        Rendering { width, lines, draft_prefix, ..Rendering::default() }
    }

    /// Move the completed blocks to the next draft rather than cloning their rows into every cache slot.
    fn forget_draft(&mut self) -> Option<Box<DraftPrefix>> {
        let key = self.draft_key.take()?;
        let mut prefix = None;
        if let std::collections::hash_map::Entry::Occupied(mut bucket) = self.slots.entry(key) {
            bucket.get_mut().retain_mut(|slot| {
                if !slot.place.draft { return true; }
                prefix = slot.latest.draft_prefix.take().or_else(|| slot.alternate.as_mut()?.draft_prefix.take());
                self.kept -= 1;
                self.renderings -= 1 + usize::from(slot.alternate.is_some());
                false
            });
            if bucket.get().is_empty() { bucket.remove(); }
        }
        prefix
    }

    /// A walk over the log starts: the slots it uses carry its number, and no other walk's.
    fn begin(&mut self, has_draft: bool) {
        self.pass += 1;
        if !has_draft {
            self.forget_draft();
        }
    }

    /// The end of a walk that asked for every entry of the log: a slot it did not use is of an entry that left the log
    /// or changed.
    fn sweep(&mut self) {
        let pass = self.pass;
        self.slots.retain(|_, slots| {
            slots.retain(|slot| {
                if slot.seen == pass { return true; }
                self.kept -= 1;
                self.renderings -= 1 + usize::from(slot.alternate.is_some());
                false
            });
            !slots.is_empty()
        });
    }
}

/// The most retained width-specific row/hit lists (and therefore identities): twice a full log, as before.
/// This bounds cached renderings, not terminal rows or bytes within one rendering.
const LAID_MAX: usize = 2 * MAX_ENTRIES;

/// Where a button of the open selector is in the drawn conversation (`drawn`): `width` cells from column `x` of the
/// row `up` rows above the newest one. The panel turns it into cells of the screen (`Panel::buttons`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Spot {
    pub(super) up: usize,
    pub(super) x: usize,
    pub(super) width: usize,
    /// Which button: 0 is the one numbered `1`.
    pub(super) button: usize,
    /// Whose button. The panel never mixes them: a label of the model's must not be read as an answer to a card, and
    /// a suggested reply only fills the input.
    pub(super) owner: Owner,
}

/// What a `Spot` belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Owner {
    /// A confirmation card's buttons.
    Card,
    /// An answer's options: choosing one sends its label.
    Options,
    /// The replies suggested under an answer: choosing one copies it into the input, nothing is sent.
    Suggestions,
}

impl Log {
    /// Stored turns as a log, oldest first (the chat itself opens empty; `/resume` and `Panel::show_current` show a
    /// conversation's turns with this, and the tests and the preview seed one).
    pub(super) fn from_history(turns: &[AetherTurn]) -> Self {
        let mut log = Log::default();
        log.show_history(turns);
        log
    }

    /// Empties what is on screen and shows `turns` instead (oldest first). `pushed` keeps counting, like `clear`.
    pub(super) fn show_history(&mut self, turns: &[AetherTurn]) {
        self.clear();
        for t in turns {
            self.push(if t.role == "user" { Entry::User(Sent::at(&t.text, t.ts)) } else { Entry::Aether { text: t.text.clone(), is_final: true } });
        }
        self.resume_window();
    }

    pub(super) fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }

    /// The user's messages, oldest first.
    pub(super) fn sent_messages(&self) -> Vec<String> {
        self.entries.iter().filter_map(|entry| match entry { Entry::User(sent) => Some(sent.text.clone()), _ => None }).collect()
    }

    /// Whether some message of the user's carries images: their markers stay in the text (`aether::images`).
    pub(super) fn has_images(&self) -> bool {
        self.entries.iter().any(|entry| matches!(entry, Entry::User(sent) if sent.text.contains("[Imagen #")))
    }

    /// Whether the newest entry is a tool call: the one in course is of the same activity.
    fn ends_in_tool(&self) -> bool {
        matches!(self.entries.back(), Some(Entry::Tool { .. }))
    }

    /// Whether the newest entry is a call of an open activity: the tool in course goes on with its trail.
    fn trail_open(&self) -> bool {
        matches!(self.entries.back(), Some(Entry::Tool { expanded: true, .. }))
    }

    /// How many entries were ever pushed.
    pub(super) fn pushed(&self) -> usize {
        self.pushed
    }

    /// Strictly monotonic mutation revision for visible-frame validation.
    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    /// A turn starts here, or the one that ran ended.
    pub(super) fn follow_turn(&mut self, running: bool) {
        self.live_from = running.then_some(self.pushed);
    }

    /// The first entry that can be work of the running turn, after the message it answers; the end of the log at rest.
    fn live_start(&self) -> usize {
        let Some(from) = self.live_from else { return self.entries.len() };
        let own = self.entries.len().saturating_sub(self.pushed.saturating_sub(from));
        let asked = self.entries.iter().rposition(|entry| matches!(entry, Entry::User(_))).map_or(0, |at| at + 1);
        own.max(asked)
    }

    /// How the newest card is answered now (S14). True when that changed what it draws.
    pub(super) fn set_card(&mut self, card: Card) -> bool {
        // Open (again, when the engine kept the question): whatever an earlier answer lit was not its answer.
        if card == Card::Keys {
            self.answer_card(None);
        }
        let changed = std::mem::replace(&mut self.card, card) != card;
        if changed { self.bump_revision(); }
        changed
    }

    /// How the newest card is answered (S14).
    #[cfg(test)]
    pub(super) fn card(&self) -> Card {
        self.card
    }

    /// The button the answer to the newest card lit (chat-decision-selector S2d), or none: once closed, its selector
    /// keeps that one lit. True when that changed what it draws.
    pub(super) fn answer_card(&mut self, button: Option<usize>) -> bool {
        let Some(Entry::Confirm { answered, .. }) = self.entries.iter_mut().rev().find(|e| matches!(e, Entry::Confirm { .. })) else { return false };
        let changed = std::mem::replace(answered, button) != button;
        if changed { self.bump_revision(); }
        changed
    }

    /// The title and the words of the newest card (bandeja S2), whatever its state: the caller knows whether it waits.
    pub(super) fn last_confirm(&self) -> Option<(&str, &str)> {
        self.entries.iter().rev().find_map(|e| match e { Entry::Confirm { title, what, .. } => Some((title.as_str(), what.as_str())), _ => None })
    }

    /// Whether a card of Radar's still waits for its answer: the newest one, asked with words or open with its keys.
    pub(super) fn card_waits(&self) -> bool {
        matches!(self.card, Card::Ask | Card::Keys) && self.entries.iter().any(|e| matches!(e, Entry::Confirm { .. }))
    }

    /// The labels of the options that still wait for the user (chat-decision-selector S1b), if any do: only the
    /// newest selector is ever open.
    pub(super) fn open_options(&self) -> Option<&[String]> {
        self.entries.iter().rev().find_map(|e| match e {
            Entry::Options { labels, pick: Pick::Open } => Some(labels.as_slice()),
            _ => None,
        })
    }

    /// Closes the options that wait for the user (S2d): with `chosen`, that button of the newest options stays lit;
    /// without, open ones go dim. True when that changed what is drawn.
    pub(super) fn close_options(&mut self, chosen: Option<usize>) -> bool {
        let Some(Entry::Options { pick, .. }) = self.entries.iter_mut().rev().find(|e| matches!(e, Entry::Options { .. })) else { return false };
        let next = match (chosen, *pick) {
            (Some(button), _) => Pick::Chosen(button),
            (None, Pick::Open) => Pick::Closed,
            (None, kept) => kept,
        };
        let changed = std::mem::replace(pick, next) != next;
        if changed { self.bump_revision(); }
        changed
    }

    /// The replies suggested under the newest answer that are still shown (chat-suggested-replies), if any: only the
    /// newest ones are ever open.
    pub(super) fn open_suggestions(&self) -> Option<&[String]> {
        self.entries.iter().rev().find_map(|e| match e {
            Entry::Suggestions { labels, open: true } => Some(labels.as_slice()),
            _ => None,
        })
    }

    /// Closes the suggested replies still shown: the user said something, a card of Radar's asks, newer ones arrived.
    /// True when that changed what is drawn.
    pub(super) fn close_suggestions(&mut self) -> bool {
        let mut changed = false;
        for entry in &mut self.entries {
            if let Entry::Suggestions { open, .. } = entry {
                changed |= std::mem::replace(open, false);
            }
        }
        changed
    }

    /// AETHER's answers on screen (final `Say`s, as shown), the last first: what `/copy` takes.
    pub(super) fn replies(&self) -> Vec<&str> {
        self.entries.iter().rev().filter_map(|e| match e { Entry::Aether { text, is_final: true } => Some(text.as_str()), _ => None }).collect()
    }

    /// `/undo` on screen: drops the last `User` entry whose text is `user` (as the log keeps it) and the conversation
    /// that followed it (answers, tools, cards, notices), keeping what commands printed. False when that message is not
    /// on screen (cleared, or older than what the log keeps): nothing is dropped then.
    pub(super) fn drop_exchange(&mut self, user: &str) -> bool {
        let user = last::sanitize_bounded(user, last::MAX_CHARS);
        // What they typed while its turn ran is stored with it, and has lines of its own here.
        let typed = |at: &usize| {
            let mut left = user.as_str();
            for text in self.entries.iter().skip(*at).filter_map(|e| match e { Entry::User(sent) => Some(sent.text.as_str()), _ => None }) {
                let Some(rest) = left.strip_prefix(text) else { return false };
                if rest.is_empty() { return true; }
                let Some(rest) = rest.strip_prefix("\n\n") else { return false };
                left = rest;
            }
            false
        };
        let Some(at) = (0..self.entries.len()).rev().filter(|at| matches!(self.entries[*at], Entry::User(_))).find(typed) else { return false };
        let tail: Vec<Entry> = self.entries.drain(at..).skip(1).filter(|e| matches!(e, Entry::Output { .. } | Entry::Usage(_) | Entry::Benchmarks(_))).collect();
        self.entries.extend(tail);
        self.entries.retain(|e| !matches!(e, Entry::Context(_)));
        self.details.replies.truncate(self.replies().len());
        self.details.focus = None;
        self.details.answer_meta.clear();
        self.details.user_expanded.clear();
        self.details.picked = None;
        self.plan_open = false;
        self.draft = None;
        self.last_view.set(None);
        self.bump_revision();
        true
    }

    /// Empties what is on screen (`/clear`). Only the view: the stored turns are not this log's, and `pushed` keeps
    /// counting so «nuevos» stays right.
    pub(super) fn clear(&mut self) {
        self.last_view.set(None);
        self.bump_revision();
        self.entries.clear();
        self.details.replies.clear();
        self.details.focus = None;
        self.asked = None;
        self.details.answer_meta.clear();
        self.details.user_expanded.clear();
        self.details.picked = None;
        self.details.copied = None;
        self.launch_echo = None;
        self.plan_open = false;
        self.draft = None;
        self.resend = false;
    }

    /// The error of the last message the user sent: it says how to send it again.
    pub(super) fn push_resendable(&mut self, why: String) {
        self.push(Entry::Error(why));
        self.resend = true;
    }

    /// Appends `entry` with its text sanitized, dropping the oldest beyond `MAX_ENTRIES`.
    pub(super) fn push(&mut self, entry: Entry) {
        self.push_bounded(entry, last::MAX_CHARS);
    }

    fn push_bounded(&mut self, entry: Entry, max_chars: usize) {
        if matches!(entry, Entry::User(_) | Entry::Error(_)) { self.resend = false; }
        let clean = |s: String| last::sanitize_bounded(&s, max_chars);
        let entry = match entry {
            Entry::User(sent) => Entry::User(Sent { text: last::sanitize_head(&sent.text, max_chars), at: sent.at }),
            Entry::Aether { text, is_final: true } => Entry::Aether { text: last::sanitize_reply(&say_text(&text)), is_final: true },
            Entry::Aether { text, is_final: false } => Entry::Aether { text: clean(say_text(&text)), is_final: false },
            Entry::Tool { tool, ok, waiting, summary, detail, duration_ms, expanded, times } => Entry::Tool {
                tool: clean(tool).replace('\n', " "), ok, waiting: waiting.map(|words| tool_ui_text(&words, 40)), summary: tool_ui_text(&summary, 80),
                detail: tool_ui_text(&detail, 240), duration_ms, expanded, times: times.max(1),
            },
            // The model's words: only what the engine's rule offers, cleaned like every text of the log.
            Entry::Options { labels, pick } => Entry::Options { labels: option_labels(&labels), pick },
            Entry::Suggestions { labels, open } => Entry::Suggestions { labels: suggestion_labels(&labels), open },
            Entry::Confirm { title, what, danger, parts, answered } => Entry::Confirm {
                title: clean(title),
                what: clean(what),
                danger: danger.into_iter().map(clean).collect(),
                parts: parts.into_iter().map(|p| ConfirmPart { kind: p.kind, label: clean(p.label).replace('\n', " "), text: clean(p.text) }).collect(),
                answered,
            },
            Entry::Notice(t) => Entry::Notice(clean(t)),
            Entry::Done { who, project, unchanged } => Entry::Done {
                who: clean(who).replace('\n', " "), project: clean(project).replace('\n', " "), unchanged: unchanged.map(|base| tool_ui_text(&base, 12)),
            },
            Entry::Paused { who, project, what } => Entry::Paused { who: clean(who).replace('\n', " "), project: clean(project).replace('\n', " "), what: clean(what).replace('\n', " ") },
            Entry::Error(t) => Entry::Error(clean(t)),
            Entry::Output { title, body } => Entry::Output { title: clean(title).replace('\n', " "), body: last::sanitize_bounded(&body, max_chars.max(OUTPUT_CHARS)) },
            // A permission is already bounded, plain text with controls and
            // secrets rejected. Never shorten it and leave a usable challenge.
            Entry::ConsolePermission(body) => {
                let plain = last::sanitize_head(&body, OUTPUT_CHARS);
                if plain != body || crate::assistant::redact(&body) != body {
                    Entry::Error("No pude mostrar el permiso completo. Pulsa Esc para cancelarlo.".into())
                } else { Entry::ConsolePermission(body) }
            }
            Entry::Integrator { id, title, body } => Entry::Integrator { id, title: clean(title), body: clean(body) },
            Entry::Usage(card) => Entry::Usage(card.sanitize(max_chars)),
            Entry::Benchmarks(card) => Entry::Benchmarks(card.sanitize()),
            Entry::Choice(c) => {
                let line = |s: String| clean(s).replace('\n', " ");
                Entry::Choice(crate::aether::ChosenLaunch {
                    agent: line(c.agent), model: line(c.model), effort: c.effort.map(line), profile: c.profile.map(line), task: line(c.task),
                    purpose: line(c.purpose), mode: c.mode,
                })
            }
            Entry::MissionCard(card) => Entry::MissionCard(sanitize_mission_card(card)),
            Entry::Plan(_) | Entry::Context(_) | Entry::Diff(_) | Entry::Check { .. } | Entry::Receipt(_) => entry,
        };
        // An in-flight reply must stay last so the next delta still appends
        // to it. Apply the normal tool sanitization before inserting the row.
        if self.draft.is_some() && matches!(entry, Entry::Tool { .. }) {
            self.push_background(entry);
        } else {
            self.push_clean(entry);
        }
    }

    /// A root session paused (`Entry::Paused`). Deduplicates per `(who, project)` across recent interleaved entries
    /// (not only the immediately preceding row): identical repeated pauses are suppressed, and a changed wait state
    /// replaces the earlier pause row instead of stacking duplicates.
    pub(super) fn note_paused(&mut self, who: &str, project: &str, what: &str) {
        let clean = |s: &str| last::sanitize_bounded(s, last::MAX_CHARS).replace('\n', " ");
        let (c_who, c_project, c_what) = (clean(who), clean(project), clean(what));
        let start = self.entries.len().saturating_sub(24);
        if let Some(pos) = (start..self.entries.len()).rev().find(|&i| {
            matches!(&self.entries[i], Entry::Paused { who: a, project: b, .. } if a == &c_who && b == &c_project)
        }) {
            if let Entry::Paused { what: prev_what, .. } = &self.entries[pos] {
                if prev_what == &c_what {
                    return;
                }
            }
            self.details.entry_shift(pos, false);
            self.entries.remove(pos);
        }
        self.push_clean(Entry::Paused { who: c_who, project: c_project, what: c_what });
    }

    fn push_background(&mut self, entry: Entry) {
        // These live rows must not become the last entry over a streaming draft or a confirmation awaiting its Say.
        if matches!(self.entries.back(), Some(Entry::Aether { is_final: false, .. })) ||
            (self.asked.is_some() && matches!(self.entries.back(), Some(Entry::Confirm { .. }))) {
            let at = self.entries.len() - 1;
            self.details.entry_shift(at, true);
            if matches!(entry, Entry::Aether { is_final: true, .. }) {
                let reply_pos = self.entries.iter().take(at).filter(|e| matches!(e, Entry::Aether { is_final: true, .. })).count();
                self.details.replies.insert(reply_pos.min(self.details.replies.len()), Default::default());
            }
            self.entries.insert(at, entry);
            self.pushed += 1;
            self.bump_revision();
            self.trim();
        } else { self.push_clean(entry); }
    }

    fn expect_launch_echo(&mut self, id: &str, text: String) {
        self.launch_echo = self.entries.iter().any(|e| matches!(e, Entry::MissionCard(c) if c.id == id)).then_some(text);
    }

    /// Late asynchronous status/delivery/background notice: inserted without dropping an active draft or stealing confirmation state.
    /// Of one that ends with the question of the card on screen, only its own words are drawn: the card says the rest.
    pub(super) fn push_background_say(&mut self, text: &str) {
        let asked = self.asked.as_deref().filter(|_| matches!(self.entries.back(), Some(Entry::Confirm { .. })));
        let text = asked.and_then(|asked| text.strip_suffix(asked)).map_or(text, str::trim_end);
        if text.is_empty() { return; }
        self.push_background(Entry::Aether { text: last::sanitize_reply(&say_text(text)), is_final: true });
    }

    /// A delayed watch update must not resurrect a card after /clear or a conversation switch.
    pub(super) fn apply_mission_card(&mut self, card: crate::aether::mission_card::MissionCard, launch: bool) -> bool {
        let mut card = sanitize_mission_card(card);
        let mine = self.entries.iter_mut().find_map(|e| match e {
            Entry::MissionCard(current) if current.id == card.id => Some(current),
            _ => None,
        });
        if let Some(current) = mine {
            // The clock is this log's (`refresh_mission_age`): the watch that sends the card does not keep it.
            card.age_at_ms = card.age_at_ms.max(current.age_at_ms);
            if *current == card { return false; }
            *current = card;
            self.bump_revision();
            return true;
        }
        if !launch { return false; }
        self.push_background(Entry::MissionCard(card));
        true
    }

    /// Refreshes the coarse ages, at most once a second, so the normal laid-row cache remains useful between ticks: the
    /// agent's, and that of the call it is at.
    pub(super) fn refresh_mission_age(&mut self, now_ms: u64) -> bool {
        // When a clock that began at `since` last said something new: it counts seconds, then minutes, then hours.
        let ticked = |since: u64| {
            let age = now_ms.saturating_sub(since);
            let unit = if age < 60_000 { 1_000 } else if age < 3_600_000 { 60_000 } else { 3_600_000 };
            since + age / unit * unit
        };
        let mut changed = false;
        for entry in &mut self.entries {
            if let Entry::MissionCard(card) = entry {
                let at = card.call_ms().map_or(0, ticked).max(ticked(card.started_ms));
                if card.age_at_ms != at { card.age_at_ms = at; changed = true; }
            }
        }
        changed
    }

    fn push_clean(&mut self, entry: Entry) {
        if matches!(entry, Entry::Aether { is_final: true, .. }) { self.details.replies.push_back(Default::default()); }
        self.entries.push_back(entry);
        self.pushed += 1;
        self.bump_revision();
        self.trim();
    }

    /// Bound aggregate answer storage as well as each reply. Keep the newest entries whole.
    fn trim(&mut self) {
        const ANSWER_BUDGET: usize = 8 * last::REPLY_BYTES;
        let bytes = |entry: &Entry| match entry { Entry::Aether { text, .. } => text.len(), _ => 0 };
        let mut total = self.entries.iter().map(bytes).sum::<usize>();
        while self.entries.len() > MAX_ENTRIES || total > ANSWER_BUDGET {
            if let Some(entry) = self.entries.pop_front() {
                self.details.entry_shift(0, false);
                total -= bytes(&entry);
                if matches!(entry, Entry::Aether { is_final: true, .. }) {
                    self.details.replies.pop_front();
                    self.details.focus = None;
                }
            }
        }
    }

    fn drop_draft(&mut self) -> bool {
        if self.draft.take().is_none() { return false; }
        if matches!(self.entries.back(), Some(Entry::Aether { is_final: false, .. })) {
            self.entries.pop_back();
            self.pushed = self.pushed.saturating_sub(1);
        }
        self.last_view.set(None);
        self.bump_revision();
        true
    }

    /// A final Say normally closes the preview before the question arrives.
    /// A direct card or waiting row can also be the first event to close it.
    fn close_draft_for_question(&mut self) {
        if self.draft.is_none() { return; }
        let answer = match self.entries.back() {
            Some(Entry::Aether { text, is_final: false }) => crate::aether::turn_progress::answer_before_question(text),
            _ => None,
        };
        self.drop_draft();
        if let Some(text) = answer { self.push(Entry::Aether { text, is_final: true }); }
    }

    pub(super) fn push_diff(&mut self, diff: &str) {
        self.drop_draft();
        // The user just said yes to this very diff on its card, which is still there.
        let on_its_card = self.entries.iter().rev().find_map(|e| match e { Entry::Confirm { parts, .. } => Some(parts), _ => None })
            .is_some_and(|parts| parts.iter().any(|part| part.text.trim() == diff.trim()));
        if on_its_card { return; }
        self.push_clean(Entry::Diff(last::sanitize_head(diff, OUTPUT_CHARS)));
    }

    pub(super) fn push_check(&mut self, header: &str, body: &str, truncated: bool) {
        self.drop_draft();
        let body = crate::assistant::redact(body);
        let limit = 4_000;
        self.push_clean(Entry::Check {
            header: tool_ui_text(header, 720),
            body: last::sanitize_head(&body, limit),
            truncated: truncated || body.chars().count() > limit,
        });
    }

    /// A failed dispatch has a reason in the result, not in the call hint.
    /// Keep it outside the collapsed trail and never render either raw string.
    fn tool_result(&mut self, tool: &str, ok: bool, summary: &str, argument: Option<&str>, duration_ms: Option<u128>) -> Option<&'static str> {
        if tool != "dispatch_mission" || ok {
            self.complete_tool(tool, ok, argument, duration_ms);
            return None;
        }
        let category = crate::aether::Aether::dispatch_refusal_category(summary);
        self.push_background(Entry::Tool {
            tool: tool.into(), ok, waiting: None, summary: category.into(), detail: String::new(),
            duration_ms, expanded: self.trail_open(), times: 1,
        });
        Some(category)
    }

    pub(super) fn complete_tool(&mut self, tool: &str, ok: bool, argument: Option<&str>, duration_ms: Option<u128>) {
        // The same tool again right after itself, and fine both times: one row that counts the calls («read_file ×9»),
        // with the newest argument beside it, every argument in its detail and the time of all of them. A turn that reads
        // nine files is one line of its trail, not nine (2026-12-01: «reestructurar la vista del chat»). A failure and a
        // call that waits for the user always keep a row of their own.
        if ok && self.draft.is_none() {
            if let Some(Entry::Tool { tool: last, ok: true, waiting: None, summary, detail, duration_ms: spent, times, .. }) = self.entries.back_mut() {
                if last == tool {
                    // A call with nothing to tell it by is counted and timed, and adds no label of its own (chat-mejoras
                    // S8: a `#2` said nothing the count beside the name does not).
                    if argument.is_none() {
                        *times += 1;
                        *spent = spent.zip(duration_ms).map(|(a, b)| a.saturating_add(b));
                        return;
                    }
                    if let Some(ms) = spent.filter(|_| *times == 1) {
                        detail.push_str(&format!(" ({})", self::spent(ms)));
                    }
                    let label = argument.map(|s| tool_ui_text(s, 80)).unwrap_or_default();
                    let time = duration_ms.map_or_else(String::new, |ms| format!(" ({})", self::spent(ms)));
                    let joined = format!("{detail} · {label}{time}");
                    // Start another group instead of silently truncating older calls.
                    if joined.chars().count() > 2_048 {
                        self.push_tool(tool, ok, argument, duration_ms);
                        return;
                    }
                    *times += 1;
                    *summary = label;
                    *detail = joined;
                    *spent = spent.zip(duration_ms).map(|(a, b)| a.saturating_add(b));
                    return;
                }
            }
        }
        self.push_tool(tool, ok, argument, duration_ms);
    }

    fn push_tool(&mut self, tool: &str, ok: bool, argument: Option<&str>, duration_ms: Option<u128>) {
        // A call that follows another one is of the same activity: open like it, or closed like it.
        let expanded = self.trail_open();
        self.push(Entry::Tool {
            tool: tool.into(), ok, waiting: None, summary: argument.unwrap_or_default().into(),
            detail: argument.map_or_else(String::new, |text| format!("{ARGUMENT}{text}")), duration_ms, expanded, times: 1,
        });
    }

    /// The row of a tool call that stopped at a question for the user: it says what it waits for, never «falló», and
    /// carries no duration (the call is not over).
    pub(super) fn wait_tool(&mut self, tool: &str, waiting: &str, argument: Option<&str>) {
        self.close_draft_for_question();
        self.push_tool(tool, true, argument, None);
        if let Some(Entry::Tool { waiting: slot, .. }) = self.entries.back_mut() { *slot = Some(tool_ui_text(waiting, 40)); }
    }

    /// The model of the last answer before the entry `index`, when its engine reported one.
    fn model_before(&self, index: usize) -> Option<&str> {
        let before = (0..index).rev().find(|&at| matches!(self.entries.get(at), Some(Entry::Aether { is_final: true, .. })))?;
        self.details.answer_meta.get(&before)?.model.as_deref()
    }

    /// Opens the activity whose calls are the entries `first..=last`, or closes it when it is open (Ctrl+O): where it
    /// is comes from the drawn conversation (`Shown`). True when that changed what is drawn.
    fn toggle_activity(&mut self, shown: &Shown) -> bool {
        if shown.first > shown.last || shown.last >= self.entries.len() { return false; }
        let open = !shown.open;
        let mut changed = false;
        for entry in self.entries.range_mut(shown.first..=shown.last) {
            if let Entry::Tool { expanded, .. } = entry {
                changed |= std::mem::replace(expanded, open) != open;
            }
        }
        if let Some((reply, source)) = shown.sources {
            if let Some(replied) = self.details.replies.get_mut(reply) {
                changed |= if open { replied.toggles.insert(source) } else { replied.toggles.remove(&source) };
            }
        }
        changed
    }

    /// The work that led to the final answer `answer`, right before it: none when no call was made (`waits` says which
    /// ones still wait for the user, which are no work done).
    fn work_before(&self, answer: usize, waits: impl Fn(usize) -> bool) -> Option<Work> {
        let (mut first, mut open, mut calls) = (answer, false, false);
        for at in (0..answer).rev() {
            match &self.entries[at] {
                Entry::Tool { expanded, waiting, .. } => {
                    open |= *expanded;
                    calls |= waiting.is_none() || !waits(at);
                }
                Entry::Aether { is_final: false, .. } | Entry::Diff(_) => {}
                _ => break,
            }
            first = at;
        }
        calls.then_some(Work { first, answer, open })
    }

    /// Attach facts reported for one finished assistant entry. Missing values stay unknown.
    pub(super) fn annotate_answer(&mut self, index: usize, model: Option<String>, effort: Option<String>, elapsed_ms: Option<u64>) -> bool {
        if !matches!(self.entries.get(index), Some(Entry::Aether { is_final: true, .. })) { return false; }
        let meta = details::AnswerMeta { model, effort, elapsed_ms };
        if self.details.answer_meta.get(&index) == Some(&meta) { return false; }
        self.details.answer_meta.insert(index, meta);
        self.laid.borrow_mut().slots.clear();
        self.laid.borrow_mut().kept = 0;
        self.laid.borrow_mut().renderings = 0;
        true
    }

    /// Toggle a long user message, the documents of a card or the output of a job, using its position in the currently
    /// shown log.
    pub(super) fn toggle_user_fold(&mut self, index: usize) -> bool {
        if !matches!(self.entries.get(index), Some(Entry::User(_) | Entry::Confirm { .. } | Entry::Receipt(_))) { return false; }
        if !self.details.user_expanded.insert(index) { self.details.user_expanded.remove(&index); }
        self.laid.borrow_mut().slots.clear();
        self.laid.borrow_mut().kept = 0;
        self.laid.borrow_mut().renderings = 0;
        true
    }

    /// `toggle_activity` on the newest activity of the conversation.
    #[cfg(test)]
    pub(super) fn toggle_newest_activity(&mut self) -> bool {
        let Some(shown) = laid_out(self, 80).1.activity.first().copied() else { return false };
        self.toggle_activity(&shown)
    }

    /// Applies one engine event; true when the log changed. `State` is not conversation.
    pub(super) fn apply(&mut self, event: &AetherEvent) -> bool {
        match event {
            AetherEvent::SayDelta { text } => {
                if text.is_empty() { return false; }
                if let (Some(draft), Some(Entry::Aether { text: cur, is_final: false })) = (self.draft.as_mut(), self.entries.back_mut()) {
                    draft.append(cur, text);
                    self.trim();
                } else {
                    let mut draft = last::ReplyText::default();
                    let mut clean = String::new();
                    draft.append(&mut clean, text);
                    self.push_clean(Entry::Aether { text: clean, is_final: false });
                    self.draft = Some(draft);
                }
            }
            AetherEvent::Say { text, is_final } => {
                let draft = self.drop_draft();
                if *is_final {
                    if self.launch_echo.as_deref() == Some(text.as_str()) {
                        self.launch_echo = None;
                        return draft;
                    }
                    // The question of the card just above says the card again: the card is enough (S2).
                    let repeats = self.asked.as_deref() == Some(text.as_str());
                    if repeats && matches!(self.entries.back(), Some(Entry::Confirm { .. })) {
                        self.asked = None;
                        return draft;
                    }
                    self.asked = None;
                }
                let entry = Entry::Aether { text: text.clone(), is_final: *is_final };
                if memory_confirmation::question(self.entries.back(), text, *is_final) {
                    self.push_bounded(entry, memory_confirmation::MAX_CHARS);
                } else { self.push(entry); }
            },
            // A recommendation's reason is not repeated here: the launch choice explains it on the agent's own tab.
            AetherEvent::Integrator { id, title, body, .. } => {
                let next = Entry::Integrator { id: id.clone(), title: last::sanitize_head(title, 160), body: last::sanitize_head(body, 1200) };
                if let Some(slot) = self.entries.iter_mut().find(|e| matches!(e, Entry::Integrator { id: found, .. } if found == id)) {
                    *slot = next;
                } else { self.push_background(next); }
            }
            AetherEvent::IntegratorResult { text } => self.push_background(Entry::Aether { text: last::sanitize_reply(&say_text(text)), is_final: true }),
            AetherEvent::Tool { tool, ok, summary } => { self.tool_result(tool, *ok, summary, None, None); }
            AetherEvent::ToolWaiting { tool, summary } => self.wait_tool(tool, summary, None),
            AetherEvent::Confirm { title, what, danger, parts, question, .. } => {
                self.close_draft_for_question();
                // A new question: the card before it is no longer the open one, and this one is answered with words
                // until the panel knows the engine holds it. Options that still waited are closed: only the newest
                // selector is ever open (chat-decision-selector S2d).
                self.close_options(None);
                self.close_suggestions();
                self.card = Card::Ask;
                self.asked = (!question.is_empty()).then(|| question.clone());
                let entry = Entry::Confirm { title: title.clone(), what: what.clone(), danger: danger.clone(), parts: parts.clone(), answered: None };
                if memory_confirmation::approval(title, what, danger) {
                    self.push_bounded(entry, memory_confirmation::MAX_CHARS);
                } else if launch_parts(parts) {
                    // Preserve the complete bounded handoff rather than only its last 4k characters.
                    self.push_bounded(entry, 128 * 1024);
                } else { self.push(entry); }
            },
            AetherEvent::Cleared => {
                self.draft = None;
                self.asked = None;
                self.launch_echo = None;
                self.clear();
                self.push(Entry::Notice("conversación borrada".into()));
            }
            AetherEvent::Engine { engine, fell_back_from: Some(from), reason } => {
                let why = reason.as_deref().map(|r| format!(": {r}")).unwrap_or_default();
                self.push(Entry::Notice(format!("respondió {engine}; {from} falló{why}")));
            }
            AetherEvent::State { state } if *state == "reposo" || *state == "parado" => return self.drop_draft(),
            // The tool in use is the panel's live row (S14), not an entry: its `Tool` lands when it ends.
            AetherEvent::Tasks { .. } => return false,
            // The form itself is not of the log (`ask`): it takes the place of what the answer could be answered with.
            AetherEvent::Questions { .. } => {
                let shown = self.open_options().is_some() || self.open_suggestions().is_some();
                self.close_options(None);
                self.close_suggestions();
                return shown;
            }
            AetherEvent::Options { options } => {
                // What the answer just said leaves to the user (chat-decision-selector S1b), by the engine's own rule
                // (`option_labels`); with no label left there is nothing to offer.
                let labels = option_labels(options);
                if labels.is_empty() {
                    return false;
                }
                self.close_options(None);
                // One selector is open at a time: while a card of Radar's waits, these are only shown, closed, and
                // take no key and no click, now or once the card is answered.
                let pick = if self.card_waits() { Pick::Closed } else { Pick::Open };
                self.push_clean(Entry::Options { labels, pick });
            }
            AetherEvent::Suggestions { suggestions } => {
                // What the user could write next (chat-suggested-replies), by the engine's own rule (`suggestion_labels`).
                let labels = suggestion_labels(suggestions);
                if labels.is_empty() {
                    return false;
                }
                self.close_suggestions();
                // While a card of Radar's waits, the input answers it: nothing is suggested over it.
                let open = !self.card_waits();
                self.push_clean(Entry::Suggestions { labels, open });
            }
            AetherEvent::State { .. } | AetherEvent::OutsideRead { .. } | AetherEvent::Engine { .. } | AetherEvent::ToolStart { .. } => return false,
        }
        true
    }
}

impl Log {
    /// One receipt per request; never turn queued user messages into steps.
    fn update_plan(&mut self, event: &AetherEvent) -> bool {
        if !matches!(event, AetherEvent::Tasks { .. } | AetherEvent::ToolStart { .. }
            | AetherEvent::Tool { .. } | AetherEvent::ToolWaiting { .. }) { return false; }
        if let Some(plan) = self.active_plan() {
            let previous = plan.clone();
            plan.update(event);
            if *plan == previous { return false; }
            // A retracted queue with no observed activity is not a completed plan.
            if plan.steps_len() == 0 {
                if let Some(i) = self.entries.iter().rposition(|e| matches!(e, Entry::Plan(_))) {
                    self.details.entry_shift(i, false);
                    self.entries.remove(i);
                }
                self.plan_open = false;
            }
            return true;
        }
        let AetherEvent::Tasks { tasks } = event else { return false };
        if tasks.iter().filter(|t| !t.trim().is_empty()).count() < constellation::plan::MIN_STEPS { return false; }
        let mut plan = constellation::plan::Plan::default();
        plan.update(event);
        self.push_background(Entry::Plan(plan));
        self.plan_open = true;
        true
    }

    /// All the steps of the request, as the model that does them counts them. True when that changes something.
    fn declare_plan(&mut self, steps: &[String], done: usize) -> bool {
        if let Some(plan) = self.active_plan() {
            let previous = plan.clone();
            plan.declare(steps, done);
            return *plan != previous;
        }
        if steps.len() < constellation::plan::MIN_STEPS { return false; }
        let mut plan = constellation::plan::Plan::default();
        plan.declare(steps, done);
        self.push_background(Entry::Plan(plan));
        self.plan_open = true;
        true
    }

    fn active_plan(&mut self) -> Option<&mut constellation::plan::Plan> {
        if !self.plan_open { return None; }
        self.entries.iter_mut().rev().find_map(|entry| match entry {
            Entry::Plan(plan) => Some(plan),
            _ => None,
        })
    }

    pub(super) fn progress_plan(&self) -> Option<&constellation::plan::Plan> {
        self.plan_open.then(|| self.entries.iter().rev().find_map(|entry| match entry {
            Entry::Plan(plan) => Some(plan),
            _ => None,
        })).flatten()
    }
}

fn sanitize_mission_card(mut card: crate::aether::mission_card::MissionCard) -> crate::aether::mission_card::MissionCard {
    card.name = tool_ui_text(&card.name, 120);
    card.program = tool_ui_text(&card.program, 40);
    card.chosen_model = card.chosen_model.map(|s| tool_ui_text(&s, 80));
    card.chosen_effort = card.chosen_effort.map(|s| tool_ui_text(&s, 40));
    card.observed_model = card.observed_model.map(|s| tool_ui_text(&s, 80));
    card.observed_effort = card.observed_effort.map(|s| tool_ui_text(&s, 40));
    card.warning = card.warning.map(|s| tool_ui_text(&s, 180));
    if let Some(crate::aether::mission_card::Doing::Call(call)) = &mut card.doing {
        call.tool = tool_ui_text(&call.tool, 60);
        call.on = call.on.take().map(|s| tool_ui_text(&s, 160));
        call.by = call.by.take().map(|s| tool_ui_text(&s, 40));
    }
    card
}

/// The options of an answer as choosing one sends them; a button shows the first `protocol::OPTION_CHARS` characters
/// (`Entry::Options`). Which ones are offered is
/// the engine's own rule, applied again to whatever arrives (`protocol::offered`: the first three of the list, none
/// that says yes to a confirmation, no invisible characters); each is then the model's text cleaned like every text of
/// the log (`last::sanitize`: no escape sequences, no control characters), on one line and cut with «…» at
/// `protocol::OPTION_SENT_CHARS` characters. The engine already sends them so (`Reply::choices`); the screen does not rely
/// on it.
fn option_labels(options: &[String]) -> Vec<String> {
    crate::aether::protocol::offered(options).iter()
        .map(|label| {
            let flat = last::sanitize(label).split_whitespace().collect::<Vec<_>>().join(" ");
            super::commands::clip(&flat, crate::aether::protocol::OPTION_SENT_CHARS)
        })
        .filter(|label| !label.is_empty())
        .collect()
}

/// The suggested replies as the chat shows them (and as choosing one copies it into the input): the engine's own rule
/// applied again to whatever arrives (`protocol::suggested`), each cleaned like every text of the log, on one line and
/// cut with «…» at `protocol::SUGGESTION_CHARS` characters.
fn suggestion_labels(suggestions: &[String]) -> Vec<String> {
    crate::aether::protocol::suggested(suggestions).iter()
        .map(|label| {
            let flat = last::sanitize(label).split_whitespace().collect::<Vec<_>>().join(" ");
            super::commands::clip(&flat, crate::aether::protocol::SUGGESTION_CHARS)
        })
        .filter(|label| !label.is_empty())
        .collect()
}

/// The text AETHER shows for a stored or live answer. The provider is asked for `{"say":"…","calls":[…]}`; when its reply was
/// not strict JSON the engine keeps the raw text, so the object can arrive whole, with literal newlines, or as a tail that
/// ends in the `"}` remnant. Here the `say` string is taken out of all of those; ordinary text is returned untouched, and
/// braces or escape remnants of the envelope are never shown.
pub(super) fn say_text(raw: &str) -> String {
    let t = raw.trim();
    let t = t.strip_prefix("```json").or_else(|| t.strip_prefix("```")).unwrap_or(t);
    let t = t.trim().strip_suffix("```").unwrap_or(t).trim();
    if t.starts_with('{') {
        // A turn kept from a model that wrote its envelope twice: the first one is the answer, as the engine reads it.
        let first = crate::assistant::first_json_value(t).unwrap_or(t);
        if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(first) {
            if let Some(say) = map.get("say").and_then(|v| v.as_str()) {
                return say.trim().to_owned();
            }
            return raw.to_owned();
        }
        return lenient_say(t).unwrap_or_else(|| raw.to_owned());
    }
    if let Some(body) = t.strip_suffix("\"}") {
        if !t.contains('{') {
            return body.trim_end().to_owned();
        }
    }
    raw.to_owned()
}

/// The `say` of an object that is not valid JSON (raw newlines or quotes inside the string): from `{"say":"` up to the
/// closing `"}` or the member after it (`,"calls"`, `,"options"`), with the JSON escapes undone.
fn lenient_say(t: &str) -> Option<String> {
    let rest = t.strip_prefix('{')?.trim_start().strip_prefix("\"say\"")?.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    // The member after `say`: the calls of a step, or the options of a final answer (chat-decision-selector S1b).
    let end = ["\",\"calls\"", "\", \"calls\"", "\",\"options\"", "\", \"options\""].iter().filter_map(|member| rest.find(member)).min();
    let body = match end {
        Some(at) => &rest[..at],
        None => rest.trim_end().strip_suffix('}').unwrap_or(rest).trim_end().strip_suffix('"').unwrap_or(rest),
    };
    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push(' '),
            Some('r') => {}
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                out.push(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).unwrap_or('�'));
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    Some(out.trim().to_owned())
}

/// Text on the night sky, never the terminal's own colour.
fn base() -> Style {
    Paper::CHAT.base()
}

/// Where the Markdown of a message is drawn: the colour under it and the blank cells before every row. The chat is
/// `Paper::CHAT` (the night sky, its margin and the indent AETHER's mark takes); another panel draws the same look flush on
/// its own background (`Paper::flush`). Only code slots and chips keep a colour of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Paper {
    ground: Color,
    margin: usize,
    indent: usize,
    /// The widest line of prose on it.
    widest: usize,
}

impl Paper {
    const CHAT: Paper = Paper { ground: NIGHT, margin: MARGIN, indent: INDENT, widest: usize::MAX };

    /// No margin and no indent, on `ground`, at most `READ_MAX` wide.
    pub(super) const fn flush(ground: Color) -> Paper {
        Paper { ground, margin: 0, indent: 0, widest: READ_MAX }
    }

    fn base(self) -> Style {
        Style::new().fg(TEXT).bg(self.ground)
    }

    /// The margin cell(s) at the left of a row; nothing on a flush paper.
    fn margin(self) -> Option<Span<'static>> {
        (self.margin > 0).then(|| Span::styled(" ".repeat(self.margin), self.base()))
    }

    /// What every row starts with: the margin, then the indent (the span the chat replaces with AETHER's mark).
    fn lead(self) -> Vec<Span<'static>> {
        let indent = (self.indent > 0).then(|| Span::styled(" ".repeat(self.indent), self.base()));
        self.margin().into_iter().chain(indent).collect()
    }
}

/// The margin cell(s) at the left of a row.
fn margin() -> Span<'static> {
    Span::styled(" ".repeat(MARGIN), base())
}

/// Last byte offset in `text` right after a `\n\n` boundary where fenced code block parity is even.
fn safe_draft_split(text: &str) -> Option<usize> {
    let mut in_fence = false;
    let mut offset = 0usize;
    let mut last_safe = None;
    for chunk in text.split_inclusive('\n') {
        let has_nl = chunk.ends_with('\n');
        let line = if has_nl { &chunk[..chunk.len() - 1] } else { chunk };
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
        } else if !in_fence && has_nl && line.is_empty() && offset > 0 {
            last_safe = Some(offset + chunk.len());
        }
        offset += chunk.len();
    }
    last_safe
}

fn contains_ascii_ci(haystack: &str, needle_lower: &[u8]) -> bool {
    let h = haystack.as_bytes();
    let n = needle_lower.len();
    h.len() >= n && h.windows(n).any(|w| w.iter().zip(needle_lower).all(|(&a, &b)| a.to_ascii_lowercase() == b))
}

fn cells(text: &str) -> usize {
    if text.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
        return text.len();
    }
    Span::raw(text).width()
}

/// `lines`, the Markdown of something AETHER says: at least one row, so a message with no words yet has its place. The
/// rows carry no mark of their own: the signature over the turn says whose they are.
fn said(mut lines: Vec<Line<'static>>) -> Vec<Line<'static>> {
    if lines.is_empty() { lines.push(Line::from(vec![margin(), Span::styled(" ".repeat(INDENT), base())])); }
    lines
}

/// The row over what AETHER says and does in a turn, once for all of it: its star and its name and, quiet beside them,
/// the model that gave the answer when the engine reported one. The effort and the time are in the line of the turn
/// (`Run`), not here.
fn signature(model: Option<&str>, width: usize) -> Line<'static> {
    let mut spans = vec![margin(), Span::styled(SIGNATURE, base().fg(LAVENDER).add_modifier(Modifier::BOLD))];
    let room = width.saturating_sub(2 * MARGIN + cells(SIGNATURE) + 2);
    // The provider the model is served by is in the model picker, not in every answer.
    let model = model.map(|model| model.trim().rsplit('/').next().unwrap_or_default());
    if let Some(model) = model.filter(|model| !model.is_empty() && room >= HINT_MIN) {
        spans.push(Span::styled(format!("  {}", tool_cell_clip(model, room)), base().fg(MUTED)));
    }
    Line::from(spans)
}

/// The text of an answer that is still arriving, as it is drawn: what `text` will most likely be once its last line is
/// whole. Only that line changes, and only outside a block of code: an open `` ` `` or `**` is closed, half of a `**` waits
/// for its other half, and a line that is nothing but marks so far (`#`, `- `, `**`, ` `` `) waits for its words, so no mark
/// flashes on screen before it means something.
fn provisional(text: &str) -> std::borrow::Cow<'_, str> {
    let start = text.rfind('\n').map_or(0, |at| at + 1);
    let last = &text[start..];
    let words = last.trim();
    if text[..start].lines().filter(|line| line.trim_start().starts_with("```")).count() % 2 == 1 {
        // In a block of code every mark is code, but for the first backticks of the fence that closes it.
        return if matches!(words, "`" | "``") { text[..start - 1].into() } else { text.into() };
    }
    if words.starts_with("```") { return text.into(); }
    // A row of a table waits until it is whole, and its titles until the line under them says they are ones: until then
    // a table is not told from prose with bars in it.
    let bar = |line: &str| line.trim_start().starts_with('|');
    if bar(last) || words.is_empty() {
        let mut above = text[..start].lines().rev().take_while(|line| bar(line));
        if let (Some(titles), None) = (above.next(), above.next()) {
            let from = text[..start].trim_end_matches('\n').len() - titles.len();
            if start - from == titles.len() + 1 { return text[..from].into(); }
        }
        return text[..start].into();
    }
    if words.chars().all(|c| "*_-+#>` ".contains(c)) { return text[..start].into(); }
    let half = last.chars().rev().take_while(|c| *c == '*').count() % 2;
    let trimmed = &text[..text.len() - half];
    let odd_code = trimmed[start..].matches('`').count() % 2 == 1;
    let odd_bold = trimmed[start..].matches("**").count() % 2 == 1;
    if !odd_code && !odd_bold {
        return trimmed.into();
    }
    let mut shown = String::with_capacity(trimmed.len() + 3);
    shown.push_str(trimmed);
    if odd_code { shown.push('`'); }
    if odd_bold { shown.push_str("**"); }
    shown.into()
}

/// What marks the end of an answer that is still arriving.
const CURSOR: &str = "▌";

/// The cursor after the last cell of `lines`: in the padding of a block of code, which keeps its width, or after the
/// words of a row of prose. A row of prose as wide as the panel lends it the cell of its right margin.
fn push_cursor(lines: &mut [Line<'static>]) {
    let Some(last) = lines.last_mut() else { return };
    let slot = last.spans.last().filter(|span| span.style.bg == Some(CODE_BG) && !span.content.is_empty() && span.content.trim().is_empty()).cloned();
    if let Some(padding) = slot {
        last.spans.pop();
        last.spans.push(Span::styled(CURSOR, padding.style.fg(LAVENDER)));
        last.spans.push(Span::styled(" ".repeat(padding.content.len().saturating_sub(1)), padding.style));
        return;
    }
    if last.spans.len() == 1 { last.spans.push(Span::styled(" ".repeat(INDENT), base())); }
    last.spans.push(Span::styled(CURSOR, base().fg(LAVENDER)));
}

/// Which inline marks of a paragraph are open at the end of a row, carried to its next row.
#[derive(Clone, Copy, Default)]
struct Marks {
    bold: bool,
    code: bool,
}

/// The marks a paragraph holds an even number of: the ones that are read as marks (`inline`).
fn pairs_of(words: &str) -> Marks {
    Marks { bold: words.matches("**").count() % 2 == 0, code: words.matches('`').count() % 2 == 0 }
}

/// One wrapped row of prose as spans: `**bold**` wears `strong` (bold gold in prose; a heading passes its own style, so
/// the marks go and its colour stays) and `` `code` `` the code colour on its chip, both without their marks. A kind of
/// mark is read only when `pairs` says the paragraph holds an even number of it, so a lone `*` or backtick is drawn as
/// it is and never restyles the rest of the answer.
fn inline(row: &str, style: Style, strong: Style, pairs: Marks, open: &mut Marks) -> Vec<Span<'static>> {
    let look = |m: &Marks| match (m.code, m.bold) {
        (true, _) => style.fg(INLINE_CODE).bg(CHIP_BG),
        (false, true) => strong,
        (false, false) => style,
    };
    // Most rows have no delimiter, even when their paragraph has matched pairs. Use
    // the incoming style for the entire row, including marks opened on an earlier row.
    if (!pairs.code || !row.contains('`')) && (!pairs.bold || !row.contains("**")) {
        return if row.is_empty() { Vec::new() } else { vec![Span::styled(row.to_owned(), look(open))] };
    }
    let mut spans = Vec::new();
    let mut text = String::new();
    let mut rest = row;
    while let Some(c) = rest.chars().next() {
        let mark = if pairs.code && c == '`' {
            1
        } else if pairs.bold && !open.code && rest.starts_with("**") {
            2
        } else {
            0
        };
        if mark == 0 {
            text.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        }
        if !text.is_empty() {
            spans.push(Span::styled(std::mem::take(&mut text), look(open)));
        }
        if mark == 1 { open.code = !open.code } else { open.bold = !open.bold }
        rest = &rest[mark..];
    }
    if !text.is_empty() {
        spans.push(Span::styled(text, look(open)));
    }
    spans
}

/// The colour of every character of one code line, on `plain`: a quoted string (only when its quote closes on the line),
/// a number, a comment to the end of the line (`//` or `# ` at the start of the line or after a space, so a URL is not
/// one) and, when `keywords` says the block is in a named language, the words of `KEYWORDS` in lavender.
pub(super) fn code_colours(line: &str, plain: Style, keywords: bool) -> Vec<Style> {
    let chars: Vec<char> = line.chars().collect();
    let mut styles = vec![plain; chars.len()];
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let after_space = i == 0 || chars[i - 1].is_whitespace();
        let comment = after_space && ((c == '/' && chars.get(i + 1) == Some(&'/')) || (c == '#' && chars.get(i + 1).is_none_or(|n| *n == ' ' || *n == '!')));
        if comment {
            styles[i..].fill(plain.fg(MUTED));
            break;
        }
        if matches!(c, '"' | '\'' | '`') {
            // The closing quote, skipping escaped ones; without it this is an apostrophe or a lifetime, not a string.
            let mut end = i + 1;
            while end < chars.len() && chars[end] != c {
                end += if chars[end] == '\\' { 2 } else { 1 };
            }
            if end < chars.len() {
                styles[i..=end].fill(plain.fg(CODE_STRING));
                i = end + 1;
                continue;
            }
        }
        if word(c) && (i == 0 || !word(chars[i - 1])) {
            let end = (i..chars.len()).find(|at| !word(chars[*at]) && !(c.is_ascii_digit() && chars[*at] == '.')).unwrap_or(chars.len());
            let text: String = chars[i..end].iter().collect();
            if c.is_ascii_digit() {
                styles[i..end].fill(plain.fg(CODE_NUMBER));
            } else if keywords && KEYWORDS.contains(&text.as_str()) {
                styles[i..end].fill(plain.fg(LAVENDER));
            }
            i = end;
            continue;
        }
        i += 1;
    }
    styles
}

/// The first row of a fenced block that names its language: the name at the left and, once the block is whole, how many
/// lines it has at the right (chat-design-proposals, proposal 7). Neither is ever cut into two rows.
fn code_head(language: &str, lines: Option<usize>, room: usize, plain: Style, paper: Paper) -> Line<'static> {
    let language = tool_cell_clip(language, room);
    let count = match lines { Some(1) => "1 línea".to_owned(), Some(n) => format!("{n} líneas"), None => String::new() };
    let count = if cells(&language) + 2 + cells(&count) <= room { count } else { String::new() };
    let pad = room - cells(&language) - cells(&count);
    let mut spans = paper.lead();
    spans.extend([
        Span::styled("▎", Style::new().fg(theme::mix(paper.ground, LAVENDER, 0.5)).bg(CODE_BG)), Span::styled(" ", plain),
        Span::styled(language, code_label()), Span::styled(" ".repeat(pad), plain), Span::styled(count, plain.fg(MUTED)), Span::styled(" ", plain),
    ]);
    Line::from(spans)
}

/// How a fenced block says its language; no other words wear it.
fn code_label() -> Style {
    Style::new().fg(theme::mix(CODE_BG, LAVENDER, 0.85)).bg(CODE_BG).add_modifier(Modifier::BOLD)
}

/// What the header of a block of code offers at its right end (chat-mejoras S2), and what it says there once that block
/// is the last one copied.
const COPY: &str = " Copiar ";
const COPIED: &str = " ✓ Copiado ";

/// «Copiar» written over the blanks of `line`, the header of a block of code, after its count of lines; `done`: this
/// block is the last one copied. Says where it is on the row (its first cell and how many it takes), or nothing where
/// the header has no room for it. Only on the rows of a frame, never on the kept ones: a selection and a search read
/// those, and they do not change when a block is copied.
fn offer_copy(line: &mut Line<'static>, done: bool) -> Option<(usize, usize)> {
    let at = line.spans.iter().position(|span| span.style == code_label())?;
    let blank = line.spans.get(at + 1).filter(|span| span.content.trim().is_empty()).cloned()?;
    let words = if done { COPIED } else { COPY };
    // One blank stays after the language, and two set the offer apart from the count.
    let free = blank.width().checked_sub(cells(words) + 2).filter(|free| *free >= 1)?;
    let ink = if done { Style::new().fg(theme::EMERALD).bg(theme::PILL_BG).add_modifier(Modifier::BOLD) } else { Style::new().fg(theme::NEUTRAL).bg(theme::PILL_BG) };
    line.spans[at + 1] = Span::styled(" ".repeat(free), blank.style);
    // Before the blank that closes the row.
    let end = line.spans.len().saturating_sub(1).max(at + 2);
    line.spans.splice(end..end, [Span::styled("  ", blank.style), Span::styled(words, ink)]);
    Some((line.spans[..=end].iter().map(Span::width).sum(), cells(words)))
}

/// The content of every block of code of `text` that has a header (`code_head`: its fence names a language), in the
/// order they are drawn, by the fence rules of `markdown_tracked`. Each line loses the indent of its opening fence, as
/// `/copy código` takes it; a fence left open runs to the end.
fn named_blocks_count(text: &str) -> usize {
    let mut count = 0usize;
    let mut open: Option<bool> = None;
    for line in text.split('\n') {
        if let Some(language) = line.trim_start().strip_prefix("```") {
            match open.take() {
                Some(true) => count += 1,
                Some(false) => {}
                None => open = Some(!language.trim().is_empty()),
            }
        }
    }
    count + usize::from(open == Some(true))
}

fn named_blocks(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    // The open block: whether it is named, its fence's indent and its lines so far.
    let mut open: Option<(bool, usize, Vec<&str>)> = None;
    for line in text.split('\n') {
        let bare = line.trim_start();
        if let Some(language) = bare.strip_prefix("```") {
            match open.take() {
                Some((true, _, lines)) => out.push(lines.join("\n")),
                Some((false, ..)) => {}
                None => open = Some((!language.trim().is_empty(), line.len() - bare.len(), Vec::new())),
            }
            continue;
        }
        if let Some((_, indent, lines)) = &mut open {
            let own = line.len() - line.trim_start_matches(' ').len();
            lines.push(&line[own.min(*indent)..]);
        }
    }
    if let Some((true, _, lines)) = open { out.push(lines.join("\n")); }
    out
}

/// The rows of one code line: cut every `room` cells (never re-flowed, its indentation kept), each behind the block's
/// bar and padded to the block's width in `plain`. A row that goes on with the line before it has `↳` in the place of
/// the bar, so a cut is told from a line break. `colours` is one style per character (`code_colours`).
fn code_rows(line: &str, colours: &[Style], room: usize, plain: Style, paper: Paper, out: &mut Vec<Line<'static>>) {
    let bar = Span::styled("▎", Style::new().fg(theme::mix(paper.ground, LAVENDER, 0.5)).bg(CODE_BG));
    let cut = Span::styled("↳", Style::new().fg(theme::mix(paper.ground, LAVENDER, 0.75)).bg(CODE_BG));
    // Each row is its runs of one colour, so a string or a comment cut by the edge keeps its colour on the next row.
    let mut rows: Vec<Vec<(String, Style)>> = vec![Vec::new()];
    let mut used = 0;
    for (c, style) in line.chars().zip(colours) {
        let w = last::cells(c);
        if used + w > room && used > 0 {
            rows.push(Vec::new());
            used = 0;
        }
        let row = rows.last_mut().expect("never empty");
        match row.last_mut() {
            Some((text, last)) if last == style => text.push(c),
            _ => row.push((c.to_string(), *style)),
        }
        used += w;
    }
    for (n, row) in rows.into_iter().enumerate() {
        let pad = room.saturating_sub(row.iter().map(|(text, _)| cells(text)).sum());
        let mut spans = paper.lead();
        spans.extend([if n == 0 { bar.clone() } else { cut.clone() }, Span::styled(" ", plain)]);
        spans.extend(row.into_iter().map(|(text, style)| Span::styled(text, style)));
        spans.push(Span::styled(" ".repeat(pad + 1), plain));
        out.push(Line::from(spans));
    }
}

/// `1. ` or `12) ` at the start of `body`: the marker of a numbered item (up to three digits, then `.` or `)`, then a
/// space) and the words after it. A year or a decimal that starts a sentence is not one.
fn numbered(body: &str) -> Option<(&str, &str)> {
    let digits = body.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &body[digits..];
    ((1..=3).contains(&digits) && (rest.starts_with(". ") || rest.starts_with(") "))).then(|| (&body[..digits + 1], &rest[2..]))
}

/// The body of a final answer (S26): prose wrapped to a readable width and indented, with the common Markdown of a
/// model's answer drawn in colour instead of shown raw.
///
/// - A fenced block (```) is a darker slot with a bar, its language and how many lines it has on the first row and its
///   lines never re-flowed (`↳` where one is cut by the width); strings, numbers and comments are coloured, and keywords
///   too when the fence names a language (`code_colours`).
/// - A table has its columns lined up, or is one record per row when they do not fit (`table`).
/// - `#` headings are bold in the colour of their level (`level_colour`: lavender, cyan, emerald).
/// - `-`, `*` and `+` items get a `•` in the colour of their depth and a hanging indent; `1.` / `1)` items keep their
///   number, in bold cyan.
/// - `> ` is a quote: italic behind a bar. A line of only `---`, `***` or `___` is a faint rule.
/// - `**bold**` is bold gold and `` `code` `` a cyan chip, inline. Anything else is plain text.
///
/// The marks a model left out are there too (`dress`): the answer of any of them has the same look.
fn answer_body(text: &str, inner: usize, headings: &mut Vec<details::Heading>) -> Vec<Line<'static>> {
    let text = &*dress(text, Part::WHOLE);
    let mut lines = markdown_tracked(text, inner, Paper::CHAT, Some(headings));
    details::eligible(text, lines.len(), headings);
    // Decoration belongs only to final prose, never to the shared detail/approval renderer.
    if text.chars().count() >= 180 && !text.starts_with("Para esto necesito tu OK:") {
        accent_prose(&mut lines);
    }
    if contains_ascii_ci(text, b"fuentes") {
        mute_sources_footer(&mut lines);
    }
    lines
}

/// The rows of a piece of what AETHER says on the way to its answer, in the look of the answer.
fn spoken(text: &str, part: Part, inner: usize) -> Vec<Line<'static>> {
    markdown(&dress(text, part), inner, Paper::CHAT)
}

fn mute_all(lines: &mut [Line<'static>]) {
    let quiet = base().fg(MUTED);
    for line in lines {
        for span in &mut line.spans {
            span.style = quiet;
        }
    }
}

/// Visually recedes the provenance footer (`### Fuentes consultadas (este turno)`) into a muted footnote, with no bold
/// and no colour of its own, so it never competes with AETHER's actual answer while keeping every source identifier
/// intact for reading, copy and export. Muted and not `theme::FAINT`: these are words, and faint is for rules.
fn mute_sources_footer(lines: &mut [Line<'static>]) {
    mute_sources_footer_checked(lines);
}

fn mute_sources_footer_checked(lines: &mut [Line<'static>]) -> bool {
    let Some(start) = lines.iter().position(|line| {
        let plain: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        plain.trim().to_ascii_lowercase().starts_with("fuentes consultadas")
    }) else {
        return false;
    };
    mute_all(&mut lines[start..]);
    true
}

/// A few stable, single-letter star notes, not rainbow words. Work on existing spans, so Markdown,
/// stored text and copy stay unchanged. Only wholly ASCII prose tokens are split: combining marks,
/// emoji and wide graphemes remain in their original spans and are measured by ratatui as before.
pub(super) const PROSE_ACCENTS: [Color; 3] = [Color::Rgb(194, 177, 236), Color::Rgb(153, 203, 219), Color::Rgb(225, 189, 163)];
fn accent_prose(lines: &mut [Line<'static>]) {
    let (mut words, mut painted) = (0, 0);
    for line in lines {
        if painted >= 4 { break; }
        let plain: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        if plain.trim().to_ascii_lowercase().starts_with("fuentes consultadas") { break; }
        // Conservatively leave technical rows alone, including wrapped URLs and identifiers.
        if plain.contains("://") || plain.contains(['/', '_', '=', '@', '{', '}', '│', '┊']) || plain.trim().contains("   ") { continue; }
        let mut out = Vec::new();
        for span in std::mem::take(&mut line.spans) {
            if span.style != base() || painted >= 4 {
                out.push(span);
                continue;
            }
            let mut start = 0;
            let text = span.content.as_ref();
            for (at, token) in text.split_inclusive(char::is_whitespace).scan(0, |at, token| {
                let next = (*at, token);
                *at += token.len();
                Some(next)
            }) {
                let word = token.trim_end();
                // Require whitespace on both sides, avoiding pieces split at wraps or style boundaries.
                if at == 0 || word.len() == token.len() || word.len() < 6 || !word.bytes().all(|c| c.is_ascii_alphabetic()) { continue; }
                words += 1;
                if words % 28 != 12 || painted >= 4 { continue; }
                let letter = at + word.len() / 2;
                out.push(Span::styled(text[start..letter].to_owned(), span.style));
                let colour = if painted < 2 { PROSE_ACCENTS[0] } else { PROSE_ACCENTS[1 + painted % 2] };
                out.push(Span::styled(text[letter..letter + 1].to_owned(), span.style.fg(colour)));
                start = letter + 1;
                painted += 1;
            }
            out.push(Span::styled(text[start..].to_owned(), span.style));
        }
        line.spans = out;
    }
}

/// `answer_body` on any `paper`: the same Markdown look for `inner` columns, on the paper's ground and behind its lead.
/// The detail panel draws an agent's last message with it (`Paper::flush`), so an agent's words and AETHER's read alike.
pub(super) fn markdown(text: &str, inner: usize, paper: Paper) -> Vec<Line<'static>> {
    markdown_tracked(text, inner, paper, None)
}

fn markdown_tracked(text: &str, inner: usize, paper: Paper, mut headings: Option<&mut Vec<details::Heading>>) -> Vec<Line<'static>> {
    let room = inner.saturating_sub(paper.indent).clamp(1, paper.widest);
    let code_room = inner.saturating_sub(paper.indent + 3).max(1);
    let code = Style::new().fg(CODE).bg(CODE_BG);
    let base = || paper.base();
    let mut out = Vec::new();
    // `Some(keywords)` inside a fenced block.
    let mut fenced: Option<bool> = None;
    let all: Vec<&str> = text.split('\n').collect();
    let fence = |line: &str| line.trim_start().starts_with("```");
    let mut at = 0;
    while let Some(line) = all.get(at).copied() {
        if let Some((table, taken)) = (fenced.is_none() && !fence(line)).then(|| table::read(&all[at..])).flatten() {
            out.extend(table.rows(room, paper));
            at += taken;
            continue;
        }
        at += 1;
        if let Some(language) = line.trim_start().strip_prefix("```") {
            let language = language.trim();
            fenced = match fenced {
                Some(_) => None,
                None => Some(!language.is_empty() && !NOT_CODE.contains(&language.to_ascii_lowercase().as_str())),
            };
            if fenced.is_some() && !language.is_empty() {
                // How many lines it has is known once its closing fence is here.
                out.push(code_head(language, all[at..].iter().position(|line| fence(line)), code_room, code, paper));
            }
            continue;
        }
        if let Some(keywords) = fenced {
            code_rows(line, &code_colours(line, code, keywords), code_room, code, paper, &mut out);
            continue;
        }
        let body = line.trim_start();
        let depth = cells(line).saturating_sub(cells(body)).min(6);
        let heading = body.trim_start_matches('#');
        let level = body.len() - heading.len();
        if (1..=6).contains(&level) && heading.starts_with(' ') {
            let first = out.len();
            let mut style = base().fg(level_colour(level - 1)).add_modifier(Modifier::BOLD);
            // Set off the title without adding a prefix to selected text or shifting fold targets.
            if level == 1 { style = style.bg(theme::PILL_BG); }
            let (pairs, mut open) = (pairs_of(heading), Marks::default());
            for row in last::wrap(heading.trim(), room) {
                let mut spans = paper.lead();
                spans.extend(inline(&row, style, style, pairs, &mut open));
                out.push(Line::from(spans));
            }
            if let Some(sections) = headings.as_deref_mut() {
                sections.push(details::Heading { source: at - 1, first, body: out.len(), end: 0, source_count: None });
            }
            continue;
        }
        if body.len() >= 3 && ['-', '*', '_'].iter().any(|mark| body.trim_end().chars().all(|c| c == *mark)) {
            let mut spans = paper.lead();
            spans.push(Span::styled("─".repeat(room), base().fg(theme::FAINT)));
            out.push(Line::from(spans));
            continue;
        }
        // What heads the first row of the paragraph (a bullet, a number, the bar of a quote), and the words after it.
        let bullet = ["- ", "* ", "+ "].iter().find_map(|mark| body.strip_prefix(mark));
        let quote = body.strip_prefix("> ").or_else(|| (body == ">").then_some(""));
        let (head, words, style) = match (bullet, numbered(body), quote) {
            (Some(words), _, _) => (Some(Span::styled("• ", base().fg(level_colour(depth / 2)))), words, base()),
            (None, Some((number, words)), _) => (Some(Span::styled(format!("{number} "), base().fg(theme::CYAN).add_modifier(Modifier::BOLD))), words, base()),
            (None, None, Some(words)) => (Some(Span::styled("▎ ", base().fg(theme::mix(paper.ground, LAVENDER, 0.6)))), words, base().fg(theme::NEUTRAL).add_modifier(Modifier::ITALIC)),
            (None, None, None) => (None, body, base()),
        };
        // A quote keeps its bar on every row; a list item hangs its next rows under its words.
        let lead = head.as_ref().map_or(0, |h| depth + h.width());
        let (pairs, mut open) = (pairs_of(words), Marks::default());
        let rows = last::wrap(words, room.saturating_sub(lead).max(1));
        if rows.is_empty() {
            out.push(Line::from(paper.margin().into_iter().collect::<Vec<_>>()));
        }
        for (i, row) in rows.into_iter().enumerate() {
            let mut spans = paper.lead();
            if let Some(head) = &head {
                if i == 0 || quote.is_some() {
                    if depth > 0 {
                        spans.push(Span::styled(" ".repeat(depth), base()));
                    }
                    spans.push(head.clone());
                } else {
                    spans.push(Span::styled(" ".repeat(lead), base()));
                }
            }
            spans.extend(inline(&row, style, style.fg(STRONG).add_modifier(Modifier::BOLD), pairs, &mut open));
            out.push(Line::from(spans));
        }
    }
    out
}

/// A confirmation (S26): a banner on a tinted block behind a `▌` bar, amber for an ordinary question and ruby, under
/// one hazard rule, for a dangerous one (tui-constelacion S6: the bar on every row closes the block, so no second rule
/// follows it). It says what will be done, why it is dangerous and how to answer; the exact phrase a dangerous one
/// needs is drawn as a badge. How it says to answer follows `card` (S14): the words, its selector while its keys answer
/// it (chat-decision-selector S1a: the buttons, whose cells go to `hits`), that it expired, or, once closed, nothing
/// but the selector with the button it was `answered` with still lit.
///
/// Its title names the decision in the user's words (`card_title`) and, while it waits, says at the right of the same row
/// that it needs their authorization; that row has the same height once it is answered.
///
/// When the engine said the card apart (`parts`, chat-prompts-y-estado S1b) each part is a block of its own instead of
/// one paragraph: what will be done as plain words, the prompt that will be sent on a surface of its own behind a
/// lavender bar and under who receives it, the agent's data as quoted rows under what they are, and what follows from a
/// yes (`PartKind::Consequence`) as the last block, right over the buttons; a blank row sets each block apart. A card
/// that starts an agent says its decision and its facts as a table (`brief::action`).
///
/// A blank row sets the title apart from what will be done. A card that no longer waits recedes: a weaker bar and tint
/// and its words in the neutral tone, with the button it was answered with still lit; one that expired swaps the waiting
/// glyph for `○`. How long an open one still waits is not here but in the live row (`waiting_line`): rows that changed
/// every second would be laid out again and would break a selection.
fn launch_parts(parts: &[ConfirmPart]) -> bool {
    parts.iter().any(|part| part.kind == PartKind::Prompt && part.label.starts_with("Tarea para "))
}

/// Rows of a check's output the chat shows.
const CHECK_ROWS: usize = 12;

/// The part of a check's output that says what happened, and how many lines were left out: neither the frames of a stack,
/// nor the counts that are zero, nor a time.
fn worth_reading(body: &str) -> (String, usize) {
    fn noise(line: &str) -> bool {
        let text = line.trim();
        let count = text.trim_start_matches(['ℹ', '#', ' ']);
        text.is_empty() || text.starts_with("at ") || text.starts_with("(file:") || text.starts_with("> ")
            || count.starts_with("duration_ms") || (count.len() < text.len() && count.ends_with(" 0"))
    }
    let lines: Vec<&str> = body.lines().collect();
    let kept: Vec<&str> = lines.iter().copied().filter(|line| !noise(line)).take(CHECK_ROWS).collect();
    let left = lines.iter().filter(|line| !line.trim().is_empty()).count() - kept.len();
    (kept.join("\n"), left)
}

/// What an open card says of itself at the right of its title.
const NEEDS_YOU: &str = "necesita tu autorización";

/// A decision as its card names it: the engine's own name of the operation is for its log and its tests, not to be read.
/// A title it already said in words stays as it is.
fn card_title(title: &str) -> &str {
    match title {
        "action_batch" => "Acciones en conjunto",
        "aether_agent_integration" => "Integrar proyectos en main",
        "web_search" => "Buscar en la web",
        "web_fetch" => "Leer una página web",
        "memory_save" | "aether_memory_save" => "Guardar en la memoria",
        "aether_root_add" => "Añadir una carpeta de trabajo",
        "aether_root_remove" => "Quitar una carpeta de trabajo",
        "aether_create_project" => "Crear un proyecto",
        "aether_github_repo" => "Crear un repositorio en GitHub",
        "aether_git_push" => "Subir el proyecto a GitHub",
        "aether_git_publish" => "Publicar ramas",
        "aether_worktrees_integrate" => "Integrar ramas",
        "aether_resolve_conflicts" => "Resolver conflictos",
        "aether_schedule_integration" => "Programar una integración",
        LAUNCH_KIND => LAUNCH_TITLE,
        "aether_compare_missions" => "Comparar dos agentes",
        "aether_delete_agent" => "Borrar un agente",
        "aether_merge_mission" => "Integrar una misión",
        "aether_discard_mission" => "Descartar una misión",
        "aether_deliver_mission" => "Entregar la tarea a una misión",
        "aether_edit" => "Editar un archivo",
        "aether_run" => "Ejecutar un comando",
        "aether_live_test" => "Hacer una prueba local",
        "aether_resolve_mission" => "Lanzar un integrador",
        "aether_resolve_stop" => "Detener un integrador",
        "ask_mission_agent" => "Preguntar al agente de una misión",
        "aether_message_agents" => "Escribir a varios agentes",
        "aether_stop_agents" => "Detener varios agentes",
        "aether_pipeline" => "Iniciar un pipeline",
        "aether_pipeline_resume" => "Continuar un pipeline",
        "aether_pipeline_cancel" => "Cancelar un pipeline",
        "aether_workbench" => "Dejar un encargo trabajando",
        "aether_workbench_limits" => "Cambiar los límites de un encargo",
        "aether_workbench_resume" => "Reanudar un encargo",
        "aether_cloud_machine" => "Máquina en la nube",
        "aether_cloud_delivery" => "Entrega verificada en la nube",
        "aether_cloud_vm" => "Máquina virtual (gcloud)",
        "aether_cloud_auth" => "Autenticación en la nube",
        "mcp_call" => "Usar una herramienta MCP",
        other => other,
    }
}

#[allow(clippy::too_many_arguments)]
fn confirm_lines(title: &str, what: &str, danger: &[String], parts: &[ConfirmPart], inner: usize, card: Card, answered: Option<usize>, opened: bool, hits: &mut Vec<selector::Hit>) -> Vec<Line<'static>> {
    let accent = if danger.is_empty() { theme::AMBER } else { theme::RUBY };
    let over = matches!(card, Card::Closed | Card::Expired);
    let bg = theme::mix(NIGHT, accent, if over { 0.07 } else { 0.14 });
    // Keep the accent at the edges of the decision. The body, which can run to several screens,
    // sits on the same neutral surface as the rest of the interface.
    let band = Style::new().fg(if over { theme::NEUTRAL } else { TEXT }).bg(bg);
    let on = band.bg(theme::SURFACE);
    let loud = band.fg(if over { theme::NEUTRAL } else { accent }).add_modifier(Modifier::BOLD);
    let room = inner.saturating_sub(3).max(1);
    let glyph = if card == Card::Expired { "○" } else { "◆" };
    let mut heading: Vec<Vec<Span<'static>>> = last::wrap(&format!("{glyph} {}", card_title(title)), room).into_iter().map(|row| vec![Span::styled(row, loud)]).collect();
    if !over {
        if let Some(first) = heading.first_mut() {
            if let Some(gap) = room.checked_sub(first[0].width() + cells(NEEDS_YOU)).filter(|gap| *gap >= 2) {
                first.extend([Span::styled(" ".repeat(gap), band), Span::styled(NEEDS_YOU, loud)]);
            }
        }
    }
    let mut rows = vec![Vec::new()];
    if parts.is_empty() {
        rows.extend(last::wrap(what, room).into_iter().map(|l| vec![Span::styled(l, on)]));
    } else {
        // What makes a dangerous card dangerous may be in its documents: there they are never folded.
        rows.extend(part_rows(parts, room, on, danger.is_empty().then_some(opened)));
    }
    rows.extend(danger.iter().flat_map(|d| last::wrap(&format!("peligro: {d}"), room)).map(|l| vec![Span::styled(l, loud.bg(theme::SURFACE))]));
    let answer = match (card, danger.is_empty()) {
        (Card::Ask, true) if matches!(title, "action_batch" | "aether_agent_integration" | "aether_cloud_delivery" | "aether_cloud_vm") =>
            Some("«sí» para aprobar el plan completo · «no» para cancelar".to_owned()),
        (Card::Ask, true) => Some("responde «sí» o «no»".to_owned()),
        (Card::Ask, false) => Some(format!("escribe exactamente {MAX_PHRASE} o «no»")),
        // Open: the selector under these rows is how it is answered (chat-decision-selector S1a). A dangerous card
        // still names the phrase its first button sends, for whoever would rather type it.
        (Card::Keys, true) => None,
        (Card::Keys, false) => Some(format!("{CARD_PHRASE} {MAX_PHRASE}")),
        (Card::Expired, _) => None,
        (Card::Closed, _) => None,
    };
    if card == Card::Expired {
        rows.extend(last::wrap(CARD_EXPIRED, room).into_iter().map(|l| vec![Span::styled(l, on.fg(theme::NEUTRAL).add_modifier(Modifier::ITALIC))]));
    }
    for row in answer.iter().flat_map(|answer| last::wrap(answer, room)) {
        let bold = on.add_modifier(Modifier::BOLD);
        rows.push(match row.split_once(MAX_PHRASE) {
            Some((before, after)) => vec![Span::styled(before.to_owned(), bold), Span::styled(MAX_PHRASE, bold.fg(NIGHT).bg(theme::RUBY)), Span::styled(after.to_owned(), bold)],
            None => vec![Span::styled(row, bold)],
        });
    }
    // A quoted block that closes the card needs no blank row after it.
    while rows.last().is_some_and(Vec::is_empty) { rows.pop(); }
    // The selector (chat-decision-selector S1a, S2d): open while the card takes its keys, and kept, its button lit,
    // once it was answered with one. Its rows are the card's last ones, on the card's own tint behind its bar.
    let pick = match (card, answered) {
        (Card::Keys, _) => Some(Pick::Open),
        (Card::Closed, Some(button)) => Some(Pick::Chosen(button)),
        _ => None,
    };
    let mut buttons = Vec::new();
    if let Some(pick) = pick {
        let labels: &[&str] = if !danger.is_empty() { &selector::CARD_DANGER }
            else if launch_parts(parts) { &selector::LAUNCH }
            else { &selector::CARD_PLAIN };
        // As key caps on the card's own tint (chat-mejoras S7): the sky and the planets are for an answer's options.
        let drawn = selector::draw_caps(labels, pick, room, bg);
        if rows.last().is_some_and(|row| !row.is_empty()) { rows.push(Vec::new()); }
        if pick == Pick::Open {
            // In the entry's rows: after the hazard rule, past the margin and the bar.
            let (top, left) = (heading.len() + rows.len() + usize::from(!danger.is_empty()), MARGIN + 2);
            hits.extend(drawn.hits.iter().map(|hit| selector::Hit { row: hit.row + top, x: hit.x + left, ..*hit }));
        }
        buttons = drawn.rows;
    }
    let edge = if over { theme::mix(NIGHT, accent, 0.45) } else { accent };
    let bar = Span::styled("▌ ", band.fg(edge));
    let mut lines = Vec::new();
    if !danger.is_empty() {
        lines.push(Line::from(vec![margin(), Span::styled(HAZARD.repeat(inner), Style::new().fg(theme::mix(NIGHT, accent, if over { 0.35 } else { 0.7 })).bg(bg))]));
    }
    lines.extend(barred(heading, bar.clone(), band, inner));
    lines.extend(barred(rows, Span::styled("▌ ", on.fg(edge)), on, inner));
    lines.extend(barred(buttons, bar, band, inner));
    lines
}

/// The rows of a card: each behind `bar` and padded in `on` to `inner` cells, so the card is one block.
fn barred(rows: Vec<Vec<Span<'static>>>, bar: Span<'static>, on: Style, inner: usize) -> impl Iterator<Item = Line<'static>> {
    rows.into_iter().map(move |row| {
        let used: usize = bar.width() + row.iter().map(Span::width).sum::<usize>();
        let mut spans = vec![margin(), bar.clone()];
        spans.extend(row);
        spans.push(Span::styled(" ".repeat(inner.saturating_sub(used)), on));
        Line::from(spans)
    })
}

/// How an error says the message it belongs to is sent again: the command, then the words after it.
const RETRY_COMMAND: &str = "/retry";
const RETRY_WORDS: &str = " lo envía otra vez";

/// An error: a card behind a ruby bar, its first line loud and the rest of it plain words under that line
/// (chat-design-proposals, proposal 9). With `resend`, its last row says which command sends the message again; nothing
/// ever sends it by itself. Its tint is the quiet one, so it is not taken for a dangerous question.
fn error_lines(text: &str, inner: usize, resend: bool) -> Vec<Line<'static>> {
    let on = Style::new().fg(TEXT).bg(theme::mix(NIGHT, theme::RUBY, 0.07));
    let loud = on.fg(theme::RUBY).add_modifier(Modifier::BOLD);
    let room = inner.saturating_sub(2 + INDENT + 1).max(1);
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    let mut rows: Vec<Vec<Span<'static>>> = last::wrap(first, room).into_iter().enumerate()
        .map(|(i, row)| vec![Span::styled(format!("{}{row}", if i == 0 { "✕ " } else { "  " }), loud)]).collect();
    if rows.is_empty() { rows.push(vec![Span::styled("✕", loud)]); }
    rows.extend(last::wrap(rest, room).into_iter().map(|row| vec![Span::styled(format!("  {row}"), on)]));
    if resend && cells(RETRY_COMMAND) + cells(RETRY_WORDS) <= room {
        rows.push(vec![Span::styled("  ", on), Span::styled(RETRY_COMMAND, on.fg(theme::CYAN)), Span::styled(RETRY_WORDS, on.fg(theme::NEUTRAL))]);
    }
    barred(rows, Span::styled("▌ ", on.fg(theme::RUBY)), on, inner).collect()
}

/// A notice: quiet words hanging behind a `·`, so it does not read as loose prose.
fn notice_lines(text: &str, inner: usize) -> Vec<Line<'static>> {
    let quiet = base().fg(MUTED);
    last::wrap(text, inner.saturating_sub(INDENT).max(1)).into_iter().enumerate()
        .map(|(i, row)| Line::from(vec![margin(), Span::styled(if i == 0 { "· " } else { "  " }, quiet), Span::styled(row, quiet)])).collect()
}

/// `line` as rows of at most `width` cells that, put end to end, read exactly as `line`: a break goes after the last
/// space that fits and keeps it, so a card never makes "ab cd" and "ab   cd" look the same.
fn wrap_keeping_spaces(line: &str, width: usize) -> Vec<String> {
    let (mut rows, mut cur, mut used, mut space) = (Vec::new(), String::new(), 0, None);
    for c in line.chars() {
        let w = last::cells(c);
        if w > width { continue; }
        if used + w > width {
            let (head, rest) = match space.take() {
                Some(at) => { let (h, r) = cur.split_at(at + 1); (h.to_owned(), r.to_owned()) }
                None => (std::mem::take(&mut cur), String::new()),
            };
            used = rest.chars().map(last::cells).sum();
            cur = rest;
            rows.push(head);
        }
        if c == ' ' { space = Some(cur.len()); }
        cur.push(c);
        used += w;
    }
    rows.push(cur);
    rows
}

/// The parts of a card as rows `room` cells wide, on the card's own style `on` (an empty row is a blank one). An action
/// is plain words. A prompt and the agent's data are quoted blocks: a blank row, the label, then every row behind a bar;
/// the prompt on `PROMPT_BG`, so the text that leaves for an agent is the one block that looks like no other.
///
/// A long document (`PartKind::Document`) is quoted the same way, as its outline until the user opens it (`brief`):
/// `open` is whether they did, or `None` in a card that never folds one.
///
/// Where an action says its facts apart (`brief::has_facts`: an agent is being started) they are a table, what the agent
/// is for is its first row in place of a block of its own, and a rule sets each document, which is there to be read,
/// apart from what is being decided.
fn part_rows(parts: &[ConfirmPart], room: usize, on: Style, open: Option<bool>) -> Vec<Vec<Span<'static>>> {
    let starts = parts.iter().any(|part| part.kind == PartKind::Action && brief::has_facts(&part.text));
    let Some(open) = open.filter(|_| starts) else { return part_rows_as(parts, room, on, open, None).0 };
    // What a start hands its agent, the task it types and its documents, folds as one thing (chat-mejoras S7): one row
    // while the card is folded, all of it and one row that folds it again once open. Too little to fold stays as it is.
    let (whole, handed) = part_rows_as(parts, room, on, None, Some(Handed::Open));
    if handed <= brief::SHORT { return part_rows_as(parts, room, on, None, None).0; }
    if open { whole } else { part_rows_as(parts, room, on, None, Some(Handed::Folded(handed))).0 }
}

/// How a card that starts an agent draws what it hands over: whole under one row that folds it, or as the one row that
/// stands for the rows it took.
#[derive(Clone, Copy)]
enum Handed {
    Open,
    Folded(usize),
}

/// Separate a recipient's readable name from its terminal reference without changing the text.
/// The offsets are in the original line, so a long id stays secondary even across several wraps.
fn recipient_rows(line: &str, room: usize, on: Style) -> Vec<Vec<Span<'static>>> {
    let snap = |text: &str, at: usize| {
        let mut i = at.min(text.len());
        while i > 0 && !text.is_char_boundary(i) { i -= 1; }
        i
    };
    let name = line.find(" · ").map_or(0, |at| at + " · ".len());
    let id = line.rfind("(t-").filter(|&at| at >= name).unwrap_or(line.len());
    let quiet = on.fg(theme::NEUTRAL);
    let mut offset = 0;
    wrap_keeping_spaces(line, room.saturating_sub(2).max(1)).into_iter().map(|row| {
        let mut spans = vec![Span::styled("│ ", on.fg(theme::FAINT))];
        let start = snap(&row, name.saturating_sub(offset));
        let end = snap(&row, id.saturating_sub(offset)).max(start);
        for (text, ink) in [(&row[..start], quiet), (&row[start..end], on), (&row[end..], quiet)] {
            if !text.is_empty() { spans.push(Span::styled(text.to_owned(), ink)); }
        }
        offset += row.len();
        spans
    }).collect()
}

/// `part_rows` in one of its forms, and how many rows what is handed over took in it.
fn part_rows_as(parts: &[ConfirmPart], room: usize, on: Style, open: Option<bool>, handed: Option<Handed>) -> (Vec<Vec<Span<'static>>>, usize) {
    let start = parts.iter().position(|part| part.kind == PartKind::Action && brief::has_facts(&part.text));
    let purpose = start.and_then(|start| parts.iter().enumerate().skip(start).find(|(_, part)| part.kind == PartKind::Data && part.label.starts_with(brief::PURPOSE))).map(|(at, _)| at);
    let mut rows: Vec<Vec<Span<'static>>> = Vec::new();
    // Where the rows of the part handed over that the walk is in start, how many such rows there were, where the last
    // of them ends, and whether the row that stands for them is drawn.
    let (mut since, mut counted, mut end, mut stood) = (None::<usize>, 0, None::<usize>, false);
    for (at, part) in parts.iter().enumerate() {
        if let Some(from) = since.take() { counted += rows.len() - from; end = Some(rows.len()); }
        if purpose == Some(at) { continue; }
        if handed.is_some() && matches!(part.kind, PartKind::Prompt | PartKind::Document) {
            if let Some(Handed::Folded(count)) = handed {
                if !std::mem::replace(&mut stood, true) {
                    if rows.last().is_some_and(|row| !row.is_empty()) { rows.push(Vec::new()); }
                    rows.extend([brief::handed_fold(parts, count, room, on), Vec::new()]);
                }
                continue;
            }
            since = Some(rows.len());
        }
        if part.kind == PartKind::Action && brief::has_facts(&part.text) {
            // Two agents on one card: the second one's decision stands apart from what the first is sent.
            if rows.last().is_some_and(|row| !row.is_empty()) { rows.push(Vec::new()); }
            let purpose = purpose.filter(|_| start == Some(at)).map(|at| parts[at].text.as_str());
            rows.extend(brief::action(&part.text, purpose, room, on));
            continue;
        }
        if part.kind == PartKind::Action {
            let numbered = part.text.split_once(". ").is_some_and(|(n, _)| n.parse::<usize>().is_ok());
            if numbered && !rows.is_empty() && !rows.last().is_some_and(Vec::is_empty) {
                rows.push(Vec::new());
            }
            let emphasis = on.add_modifier(Modifier::BOLD);
            rows.extend(last::wrap(&part.text, room).into_iter().map(|line| vec![Span::styled(line, emphasis)]));
            continue;
        }
        if part.kind == PartKind::Consequence {
            if rows.last().is_some_and(|row| !row.is_empty()) { rows.push(Vec::new()); }
            let label = on.fg(LAVENDER).add_modifier(Modifier::BOLD);
            rows.extend(last::wrap(&part.label, room).into_iter().map(|l| vec![Span::styled(l, label)]));
            for line in part.text.split('\n') {
                rows.extend(last::wrap(line, room.saturating_sub(2).max(1)).into_iter().enumerate().map(|(i, l)| vec![Span::styled(if i == 0 { "· " } else { "  " }, on.fg(theme::NEUTRAL)), Span::styled(l, on)]));
            }
            rows.push(Vec::new());
            continue;
        }
        let (bar, label, ink) = match part.kind {
            PartKind::Prompt => (Span::styled("▎ ", on.fg(LAVENDER).bg(PROMPT_BG)), on.fg(LAVENDER), on.bg(PROMPT_BG)),
            PartKind::Data => (Span::styled("│ ", on.fg(theme::FAINT)), on.fg(theme::NEUTRAL), on),
            // The muted grey falls under AA on a card's tint, so what is secondary here is the neutral one.
            _ => (Span::styled("│ ", on.fg(theme::FAINT)), on.fg(theme::NEUTRAL), on.fg(theme::NEUTRAL)),
        };
        // One blank row before the block and one after it; two blocks in a row share theirs.
        if rows.last().is_some_and(|row| !row.is_empty()) { rows.push(Vec::new()); }
        rows.extend(last::wrap(&part.label, room).into_iter().map(|l| vec![Span::styled(l, label.add_modifier(Modifier::BOLD))]));
        if part.kind == PartKind::Data || (part.kind == PartKind::Document && start.is_some()) {
            if let Some(label) = rows.last_mut() {
                let rule = room.saturating_sub(label.iter().map(Span::width).sum::<usize>() + 1);
                if rule > 0 { label.push(Span::styled(format!(" {}", "─".repeat(rule)), on.fg(theme::FAINT))); }
            }
        }
        // Only use source offsets when the text column can fit a double-width character.
        if room >= 4 && part.kind == PartKind::Data && (part.label.starts_with("Destinatarios (") || part.label.starts_with("Omitidos (")) {
            rows.extend(part.text.split('\n').flat_map(|line| recipient_rows(line, room, on)));
            rows.push(Vec::new());
            continue;
        }
        if part.kind == PartKind::Document {
            rows.extend(brief::rows(part, &parts[..at], &bar, room, on, open));
            rows.push(Vec::new());
            continue;
        }
        let text_room = room.saturating_sub(bar.width()).max(1);
        for row in part.text.split('\n').flat_map(|line| if line.is_empty() { vec![String::new()] } else { wrap_keeping_spaces(line, text_room) }) {
            let pad = " ".repeat(text_room.saturating_sub(cells(&row)));
            rows.push(vec![bar.clone(), Span::styled(row, ink), Span::styled(pad, ink)]);
        }
        rows.push(Vec::new());
    }
    if let Some(from) = since.take() { counted += rows.len() - from; end = Some(rows.len()); }
    if let (Some(Handed::Open), Some(end)) = (handed, end) {
        // Before the blank row that closes the last block handed over.
        let at = end - usize::from(rows.get(end.wrapping_sub(1)).is_some_and(Vec::is_empty));
        rows.insert(at, brief::handed_close(room, on));
    }
    (rows, counted)
}

/// The card of a root session that finished its task: a gold bar on every row, the check and who finished in bold, the
/// project under it. It is the only gold in the chat, so it reads as news at a glance.
///
/// `unchanged` (the commit a mission's worktree is still at, with no diff): the turn closed and left no result. That is
/// not a finished task, so the card is amber, has no check and says «sin cambios».
fn done_lines(who: &str, project: &str, unchanged: Option<&str>, inner: usize) -> Vec<Line<'static>> {
    let accent = if unchanged.is_some() { theme::AMBER } else { theme::GOLD };
    let bg = theme::mix(NIGHT, accent, DONE_TINT);
    let on = Style::new().fg(TEXT).bg(bg);
    let room = inner.saturating_sub(3).max(1);
    let head = match unchanged { Some(_) => format!("○ {who} cerró su turno sin cambios"), None => format!("✓ {who} terminó su tarea") };
    let mut rows: Vec<Vec<Span<'static>>> = last::wrap(&head, room).into_iter().map(|l| vec![Span::styled(l, on.fg(accent).add_modifier(Modifier::BOLD))]).collect();
    if !project.is_empty() {
        rows.extend(last::wrap(&format!("proyecto {project}"), room).into_iter().map(|l| vec![Span::styled(l, on.fg(theme::NEUTRAL))]));
    }
    if let Some(base) = unchanged {
        let detail = format!("la misión sigue en {base}: sin commits ni diff, nada que revisar ni integrar");
        rows.extend(last::wrap(&detail, room).into_iter().map(|l| vec![Span::styled(l, on.fg(theme::NEUTRAL))]));
    }
    barred(rows, Span::styled("▌ ", on.fg(accent)), on, inner).collect()
}

/// What the card of a launch choice is called on its upper edge.
pub(super) const CHOICE_TITLE: &str = "Elección de inicio";
/// The cells of the label column of the choice card («Agente», «Modelo», «Perfil», «Tarea» and the gap after them).
const CHOICE_LABEL: usize = 9;

/// How the choice card says an effort level; a level it does not know, as it came.
pub(super) fn effort_words(level: &str) -> &str {
    match level {
        "off" => "sin razonamiento",
        "minimal" => "mínimo",
        "low" => "bajo",
        "medium" => "medio",
        "high" => "alto",
        "xhigh" => "muy alto",
        "max" => "máximo",
        "persistent" => "persistente",
        other => other,
    }
}

/// The «Elección de inicio» card: a lavender frame with one row per fact (agent, model with its effort, profile when
/// there is one, task) and the model lit. It asks for nothing: choosing was the confirmation, and what the launch does
/// comes under it. Long values wrap under their own column. As wide as the panel. Not drawn beside the confirmation card
/// of a start that still asks for one, which says the same (`lay`, chat-mejoras S7).
fn choice_lines(c: &crate::aether::ChosenLaunch, inner: usize) -> Vec<Line<'static>> {
    let frame = base().fg(LAVENDER);
    let width = inner.saturating_sub(INDENT).max(CHOICE_LABEL + 8);
    let room = width.saturating_sub(4 + CHOICE_LABEL).max(1);
    let model = match &c.effort { Some(e) => format!("{} · {}", c.model, effort_words(e)), None => c.model.clone() };
    let quoted = |text: &str| if text.is_empty() { "sin tarea".to_owned() } else { format!("«{text}»") };
    let mut facts = vec![("Agente", c.agent.clone(), false), ("Modelo", model, true)];
    if let Some(mode) = c.mode { facts.push(("Modo", format!("/{}", mode.as_str()), false)); }
    if let Some(profile) = &c.profile { facts.push(("Perfil", profile.clone(), false)); }
    // What the agent is for, and the task typed into it only when that is something else (a delegation's pointer to
    // its handoff).
    let purpose = if c.purpose.is_empty() { &c.task } else { &c.purpose };
    facts.push(("Para qué", quoted(purpose), false));
    if !c.task.is_empty() && c.task != *purpose { facts.push(("Tarea", quoted(&c.task), false)); }
    let lead = || vec![margin(), Span::styled(" ".repeat(INDENT), base())];
    let mut top = lead();
    top.extend([
        Span::styled("╭ ", frame), Span::styled(CHOICE_TITLE, frame.add_modifier(Modifier::BOLD)),
        Span::styled(format!(" {}╮", "─".repeat(width.saturating_sub(2 + cells(CHOICE_TITLE) + 2))), frame),
    ]);
    let mut lines = vec![Line::from(top)];
    for (label, value, lit) in facts {
        let value_style = if lit { base().fg(LAVENDER).add_modifier(Modifier::BOLD) } else { base().fg(TEXT) };
        for (i, chunk) in last::wrap(&value, room).into_iter().enumerate() {
            let label = if i == 0 { format!("{label:<width$}", width = CHOICE_LABEL) } else { " ".repeat(CHOICE_LABEL) };
            let pad = room.saturating_sub(cells(&chunk));
            let mut spans = lead();
            spans.extend([
                Span::styled("│ ", frame), Span::styled(label, base().fg(MUTED)), Span::styled(chunk, value_style),
                Span::styled(" ".repeat(pad), base()), Span::styled(" │", frame),
            ]);
            lines.push(Line::from(spans));
        }
    }
    let mut bottom = lead();
    bottom.push(Span::styled(format!("╰{}╯", "─".repeat(width.saturating_sub(2))), frame));
    lines.push(Line::from(bottom));
    lines
}

/// What heads the row of a paused session: two bars, the pause sign every player uses, one cell wide everywhere.
const PAUSED_MARK: &str = "‖ ";

/// The row of a root session that only paused: its mark, the mascot of who paused in its own colour (chat-mejoras S9: the
/// same sign the rail and the cards know that agent by) and its name in the neutral tone of a status, then what it waits
/// for and its project in the muted tone of a notice. No bar, no background and none of the finished card's gold: it
/// is a state that passes, not news to act on.
fn paused_lines(who: &str, project: &str, what: &str, inner: usize) -> Vec<Line<'static>> {
    let key = who.to_lowercase();
    let sign = format!("{} ", theme::identity(&key).icon);
    let head = format!("{PAUSED_MARK}{sign}{who} en pausa");
    let mut tail = String::new();
    for part in [what.to_owned(), if project.is_empty() { String::new() } else { format!("proyecto {project}") }] {
        if !part.is_empty() { tail.push_str(" · "); tail.push_str(&part); }
    }
    // The head keeps its tone on the rows it reaches; what follows it is muted.
    let mut left = head.chars().count();
    last::wrap(&format!("{head}{tail}"), inner).into_iter().enumerate().map(|(n, row)| {
        let cut = row.char_indices().nth(left).map_or(row.len(), |(at, _)| at);
        left = left.saturating_sub(row.chars().count() + 1);
        let (lead, rest) = row.split_at(cut);
        let mut spans = vec![margin()];
        match lead.strip_prefix(PAUSED_MARK).and_then(|lead| lead.strip_prefix(sign.as_str())).filter(|_| n == 0) {
            Some(name) => spans.extend([Span::styled(PAUSED_MARK, base().fg(theme::NEUTRAL)), Span::styled(sign.clone(), base().fg(theme::identity_ink(&key))), Span::styled(name.to_owned(), base().fg(theme::NEUTRAL))]),
            None => spans.push(Span::styled(lead.to_owned(), base().fg(theme::NEUTRAL))),
        }
        spans.push(Span::styled(rest.to_owned(), base().fg(MUTED)));
        Line::from(spans)
    }).collect()
}

/// The line that joins the calls of a trail (chat-design-proposals, proposal 6), on the row of a call that is not the
/// last one and on that of the last one; and on the rows of an open detail, under a call of each kind.
const TRAIL_ON: &str = "├ ";
const TRAIL_END: &str = "╰ ";
const TRAIL_PAST: &str = "│ ";
const TRAIL_OVER: &str = "  ";
/// Cells of the name's chip: the arguments of a trail start at the same column. A longer name takes what it needs.
const TOOL_COLUMN: usize = 18;
/// Narrowest row that keeps that column, and the fewest cells an argument is worth drawing in.
const TOOL_COLUMN_MIN: usize = 48;
const HINT_MIN: usize = 4;
/// Cells of the column of the times, right after that of the names: a time alone ends there (`840 ms`, `59,9 s`).
const TIME_COLUMN: usize = 7;
/// Blank cells between how long a call took and what it acted on.
const TIME_GAP: usize = 3;

/// What the calls a row stands for acted on, from the detail that keeps them (`Log::complete_tool`: each followed by how
/// long it took, ` · ` between two).
fn acted_on(detail: &str) -> Vec<&str> {
    detail.strip_prefix(ARGUMENT).unwrap_or(detail).split(" · ").map(|item| {
        item.rsplit_once(" (").filter(|(_, time)| time.ends_with(')') && time.starts_with(|c: char| c.is_ascii_digit())).map_or(item, |(what, _)| what)
    }).filter(|what| !what.is_empty()).collect()
}

/// The folder every one of `paths` is in, with its last separator; nothing when they are fewer than two or share none.
fn shared_folder<'a>(paths: &[&'a str]) -> &'a str {
    let Some((first, rest)) = paths.split_first().filter(|(_, rest)| !rest.is_empty()) else { return "" };
    let mut shared = first.len();
    for path in rest {
        shared = first.char_indices().zip(path.chars()).find(|((_, a), b)| a != b).map_or(shared.min(path.len()), |((at, _), _)| shared.min(at));
    }
    first[..shared].rfind(['/', '\\']).map_or("", |at| &first[..=at])
}

/// What a row that stands for several calls says they acted on (chat-mejoras S8): each of them, the folder they share
/// said once before them.
fn acted_on_together(detail: &str) -> String {
    let whats = acted_on(detail);
    let shared = shared_folder(&whats);
    let each: Vec<&str> = whats.iter().map(|what| &what[shared.len()..]).collect();
    if shared.is_empty() { each.join(" · ") } else { format!("{shared}  {}", each.join(" · ")) }
}

/// One tool call as a row of the trail, running or finished: its state's glyph, its name, then what became of it and how
/// long it took in a column of their own beside the names, and what it acts on (chat-mejoras S8: a time at the far
/// edge of a wide row was read apart from its call).
struct Call<'a> {
    glyph: &'a str,
    colour: Color,
    name: &'a str,
    hint: &'a str,
    /// What became of it in words, in the state's colour: «falló», what it waits for. Nothing when it went well: the
    /// glyph is enough.
    said: &'a str,
    time: &'a str,
}

impl Call<'_> {
    /// The row in `width` cells after the indent, behind `line`, the trail's. What does not fit goes in this order: the
    /// argument, the line, the time, and only then the end of the name; what became of it stays.
    fn row(&self, line: &'static str, width: usize) -> Line<'static> {
        self.drawn(line, width).0
    }

    /// `row`, and whether it says the whole of what the call acts on.
    fn drawn(&self, line: &'static str, width: usize) -> (Line<'static>, bool) {
        let mut whole = self.hint.is_empty();
        let said = tool_cell_clip(self.said, width.saturating_sub(6));
        let mut time = match (said.is_empty(), self.time.is_empty()) {
            (_, true) => String::new(),
            (true, false) => self.time.to_owned(),
            (false, false) => format!(" · {}", self.time),
        };
        let mut line = Some(line);
        // The cells of everything but the name's chip and the argument, with the blank before what is at the right.
        let around = |line: Option<&str>, time: &str| {
            let right = cells(&said) + cells(time);
            line.map_or(0, cells) + cells(self.glyph) + if right > 0 { right + 1 } else { 0 }
        };
        let chip = cells(self.name) + 2;
        if around(line, &time) + chip > width { line = None; }
        if around(line, &time) + chip > width { time.clear(); }
        let name = tool_cell_clip(self.name, width.saturating_sub(around(line, &time) + 2));
        let chip = cells(&name) + 2;
        let free = width.saturating_sub(around(line, &time) + chip);
        let mut spans = vec![margin(), Span::styled(" ".repeat(INDENT), base())];
        spans.extend(line.map(|line| Span::styled(line, base().fg(theme::FAINT))));
        spans.push(Span::styled(self.glyph.to_owned(), base().fg(self.colour)));
        spans.push(Span::styled(format!(" {name} "), Style::new().fg(theme::NEUTRAL).bg(theme::PILL_BG)));
        // After the column of the names: what became of it and how long it took, a time alone ending at the column of
        // the times; then what it acted on.
        let wide = width >= TOOL_COLUMN_MIN;
        let column = if wide { TOOL_COLUMN.saturating_sub(chip) } else { 0 };
        let status = cells(&said) + cells(&time);
        let mut used = 0;
        if status > 0 {
            let align = if wide && said.is_empty() { TIME_COLUMN.saturating_sub(cells(&time)) } else { 0 };
            used = (column + align).min(free);
            spans.push(Span::styled(" ".repeat(used + 1), base()));
            if !said.is_empty() { spans.push(Span::styled(said, base().fg(self.colour))); }
            if !time.is_empty() { spans.push(Span::styled(time, base().fg(MUTED))); }
        }
        let gap = if status > 0 { TIME_GAP } else { 1 + column };
        let room = free.saturating_sub(used + gap);
        if line.is_some() && !self.hint.is_empty() && room >= HINT_MIN.min(cells(self.hint)) {
            let hint = tool_cell_clip(self.hint, room);
            whole = hint == self.hint;
            spans.extend([Span::styled(" ".repeat(gap), base()), Span::styled(hint, base().fg(MUTED))]);
        }
        (Line::from(spans), whole)
    }
}

/// What a tool is about, in the user's words: the summary of an activity names subjects, never tools. A tool this does
/// not know (another server's, a new one) is counted without a name.
fn topic(tool: &str) -> Option<&'static str> {
    Some(match tool {
        "agent_tree" | "agent_status" | "terminal_agents" | "hidden_agents" | "recommend_agent" | "start_agent" | "resume_agent" | "stop_agent"
        | "message_agent" | "delete_agent" | "hide_agent" | "unhide_agent" | "aether_dispatch_mission" => "agentes",
        "session_list" | "session_read" | "source_coverage" => "sesiones",
        "read_file" | "list_dir" | "search" | "edit_file" | "aether_edit" | "aether_undo" => "archivos",
        "git" | "git_status" | "publish_branches" | "create_github_repo" => "git",
        "mission_status" | "mission_handoff" | "dispatch_mission" | "dispatch_pipeline" => "misiones",
        "start_order" | "order_tell" | "orders_status" => "encargos",
        "verification_status" => "verificación",
        "terminal_tail" | "run_command" | "aether_run" => "terminales",
        "cloud_machine" | "aether_cloud_machine" | "aether_cloud_delivery" | "aether_cloud_vm" | "aether_cloud_auth" | "cloud_integration" | "aether_cloud_integration" => "nube",
        "project_process" | "aether_project_process" | "run_operation" | "stop_process" | "background_status" | "pc_status" => "procesos",
        "project_card" | "list_projects" | "scan_projects" | "create_project" | "add_root" | "list_workspaces" => "proyectos",
        "audit" => "auditoría",
        "memory" => "memoria",
        _ if tool.starts_with("memory_") => "memoria",
        _ if tool.starts_with("mcp_") => "MCP",
        _ if tool.starts_with("pipeline_") => "misiones",
        _ if tool.starts_with("web_") => "web",
        _ if tool.starts_with("computer_") => "escritorio",
        // What was done to an agent's terminal once the user approved it (`Op::kind`).
        _ if tool.starts_with("term_") => "agentes",
        _ if tool.contains("worktree") || tool.contains("integration") => "worktrees",
        _ => return None,
    })
}

/// What a turn did, as the walk over the log counts it from the newest entry back (`lay`): what its one line says.
/// While the turn runs that is the calls made one after another. Once the answer is there it is all the work that led to
/// it (`Work`), with the sources the answer gives and what the engine reported about it.
#[derive(Debug, Default)]
struct Run {
    /// The newest of its entries.
    last: usize,
    open: bool,
    /// Some of its calls have no row on the screen, so its line has something to count.
    folded: bool,
    steps: u32,
    failed: u32,
    spent: Option<u128>,
    /// The turn it is of ended in an error: only then its failures are said in the colour of one.
    broke: bool,
    /// What each call was about, the newest first; none for a tool `topic` does not know.
    topics: Vec<Option<&'static str>>,
    /// The fold the sources of the answer are (`details::Title::id`), and how many there are.
    sources: Option<((usize, usize), usize)>,
    /// The effort the answer was given with and how long the whole turn took, when the engine reported them.
    effort: Option<String>,
    took: Option<u128>,
}

impl Run {
    /// The subjects of its calls in the order they first came up: «agentes», «agentes y git», «agentes, sesiones y
    /// git», and «… y más» beyond `ACTIVITY_TOPICS` of them or with a call that has no name here.
    fn subjects(&self) -> String {
        let (mut named, mut more) = (Vec::<&str>::new(), false);
        for topic in self.topics.iter().rev() {
            match topic {
                Some(topic) if named.contains(topic) => {}
                Some(topic) if named.len() < ACTIVITY_TOPICS => named.push(topic),
                _ => more = true,
            }
        }
        match (named.as_slice(), more) {
            ([], _) => String::new(),
            (all, true) => format!("{} y más", all.join(", ")),
            ([one], false) => (*one).to_owned(),
            ([head @ .., tail], false) => format!("{} y {tail}", head.join(", ")),
        }
    }

    /// The line in `width` cells after its mark, on the column of an answer's words. Closed: how many calls, what they
    /// were about and how long it took; a call that failed is said only when the turn did too, for one the answer went on
    /// without asks nothing of the user. Open, over all of it: how many sources and how many calls failed, without the
    /// subjects, which are there to be read, and with the effort. The time is the whole turn's when the engine reported
    /// it, else that of its calls. Too narrow, the effort goes first, then the subjects, the time and the sources; the
    /// count and the failures stay.
    fn line(&self, width: usize, live_engine: bool) -> Line<'static> {
        let quiet = base().fg(MUTED);
        let some = |one: &str, many: &str, count: usize| if count == 1 { format!("1 {one}") } else { format!("{count} {many}") };
        // One engine step can issue several calls. Don't show two conflicting step counts.
        let (one, many) = if live_engine { ("llamada", "llamadas") } else { ("paso", "pasos") };
        // What each part is worth: the lowest goes first, 0 never does.
        let count = (self.steps > 0).then(|| (some(one, many, self.steps as usize), quiet, 0));
        let failed = (self.failed > 0).then(|| (some(TOOL_FAILED, "fallaron", self.failed as usize), base().fg(if self.broke { theme::RUBY } else { theme::NEUTRAL }), 0));
        let sources = self.sources.map(|(_, count)| (some("fuente", "fuentes", count), quiet, if self.steps > 0 { 4 } else { 0 }));
        let time = self.took.or(self.spent).map(|ms| (spent(ms), base().fg(theme::NEUTRAL), 3));
        let subjects = Some(self.subjects()).filter(|words| !self.open && !words.is_empty()).map(|words| (words, quiet, 2));
        let effort = self.effort.as_deref().map(str::trim).filter(|effort| self.open && !effort.is_empty()).map(|effort| (format!("esfuerzo {effort}"), quiet, 1));
        let mut shown: Vec<(String, Style, u8)> = if self.open { [count, failed, sources, time, effort] } else {
            // With no call to count, the sources are all there is to open.
            [count, subjects, sources.filter(|_| self.steps == 0), time, failed.filter(|_| self.broke)]
        }.into_iter().flatten().collect();
        let wide = |parts: &[(String, Style, u8)]| parts.iter().map(|(words, ..)| cells(words)).sum::<usize>() + 3 * parts.len().saturating_sub(1);
        while wide(&shown) > width {
            let Some((at, _)) = shown.iter().enumerate().filter(|(_, (.., worth))| *worth > 0).min_by_key(|(_, (.., worth))| *worth) else { break };
            shown.remove(at);
        }
        let mut spans = vec![margin(), Span::styled(if self.open { ACTIVITY_OPEN } else { ACTIVITY_CLOSED }, quiet)];
        let mut left = width;
        for (at, (words, style, _)) in shown.into_iter().enumerate() {
            if at > 0 {
                if left <= 3 { break; }
                left -= 3;
                spans.push(Span::styled(" · ", base().fg(theme::FAINT)));
            }
            let words = tool_cell_clip(&words, left);
            left = left.saturating_sub(cells(&words));
            spans.push(Span::styled(words, style));
        }
        Line::from(spans)
    }
}

/// The work that led to a final answer: the calls of its turn, the steps AETHER said on the way and the changes they
/// made, from the entry `first` to the one before `answer`. Once the answer is there all of it folds into one line
/// (`Run`), which opens it whole.
#[derive(Clone, Copy, Debug)]
struct Work {
    first: usize,
    answer: usize,
    open: bool,
}

/// Whether `entry` is AETHER speaking or working: what one signature stands over, from the question to the answer.
fn speaks(entry: &Entry) -> bool {
    matches!(entry, Entry::Aether { .. } | Entry::Tool { .. } | Entry::Diff(_))
}

/// The summary of the activity Ctrl+O acts on: its mark in AETHER's colour, its count brighter and, while it fits, the
/// key. Only on the rows of a frame, never on the kept ones: the focus follows the scroll, and a copy never takes it.
/// The key also opens an activity with no summary, whose calls all have a row (`Fold::Live`): those rows stay as they are.
fn focus_activity(line: &mut Line<'static>, width: usize) {
    if line.spans.len() < 3 || ![ACTIVITY_CLOSED, ACTIVITY_OPEN].contains(&line.spans[1].content.as_ref()) { return; }
    line.spans[1].style = base().fg(LAVENDER).add_modifier(Modifier::BOLD);
    line.spans[2].style = base().fg(theme::TEXT).add_modifier(Modifier::BOLD);
    let key = format!("  ·  {ACTIVITY_KEY}");
    if line.width() + cells(&key) + MARGIN <= width { line.spans.push(Span::styled(key, base().fg(MUTED))); }
}

/// What a call that waits for the user is about, in the user's words and never the tool's name nor a whole path: the
/// agent it starts and the last folder of where, else only that folder.
fn awaited(tool: &str, hint: &str) -> String {
    let place = if hint.contains(['/', '\\']) { hint.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(hint) } else { hint };
    let what = match tool {
        "start_agent" | "dispatch_mission" => "nuevo agente",
        "dispatch_pipeline" => "nuevos agentes",
        "run_command" => "comprobación",
        "edit_file" => "cambio",
        _ => "",
    };
    match (what, place) {
        ("", place) => place.to_owned(),
        (what, "") => what.to_owned(),
        (what, place) => format!("{what} en {place}"),
    }
}

/// The row of a call that stopped at a question the user has not answered, in `width` cells after its mark: what it
/// waits for first, in the colour of a question, then what it is about while it fits.
fn pending_line(waiting: &str, tool: &str, hint: &str, width: usize) -> Line<'static> {
    let mut chars = waiting.chars();
    let said: String = chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default();
    let said = tool_cell_clip(&said, width);
    let what = awaited(tool, hint);
    let room = if what.is_empty() { 0 } else { width.saturating_sub(cells(&said) + 3) };
    let mut spans = vec![margin(), Span::styled("◆ ", base().fg(theme::AMBER)), Span::styled(said, base().fg(theme::AMBER))];
    if room >= HINT_MIN {
        spans.extend([Span::styled(" · ", base().fg(theme::FAINT)), Span::styled(tool_cell_clip(&what, room), base().fg(MUTED))]);
    }
    Line::from(spans)
}

/// How long a call took, in the unit a person would say it in: `840 ms`, `4,2 s`, `1 min 05 s`. Never rounded up.
fn spent(ms: u128) -> String {
    match ms {
        0..1_000 => format!("{ms} ms"),
        1_000..60_000 => format!("{},{} s", ms / 1_000, ms % 1_000 / 100),
        _ => elapsed(u64::try_from(ms / 1_000).unwrap_or(u64::MAX)),
    }
}

/// The trail that ends in `lines` goes on under them: its last call is no longer the last one. Only on the rows of this
/// frame, never on the kept ones: they change when the call in course becomes an entry.
fn extend_trail(lines: &mut [Line<'static>]) {
    for line in lines.iter_mut().rev() {
        let Some(span) = line.spans.get_mut(INDENT) else { return };
        match span.content.as_ref() {
            TRAIL_OVER => *span = Span::styled(TRAIL_PAST, base().fg(theme::FAINT)),
            TRAIL_END => { span.content = TRAIL_ON.into(); return }
            _ => return,
        }
    }
}

/// Lay out the entry and keep hit targets in its own coordinates. Only the walk knows the distance from the bottom.
fn entry_lines(entry: &Entry, place: Place, rendering: &mut Rendering) -> Vec<Line<'static>> {
    let width = rendering.width;
    let Rendering { hits, headings, user_fold, .. } = rendering;
    let inner = width.saturating_sub(2 * MARGIN).max(1);
    let muted = Style::new().fg(MUTED).bg(NIGHT);
    let aether = base().fg(LAVENDER);
    match entry {
        Entry::User(sent) => {
            let user = match place.look {
                Some(Interface::Horizon) => speakers::prompted(sent, inner, place.user_expanded, false),
                Some(Interface::Colony) => speakers::prompted(sent, inner, place.user_expanded, true),
                _ => speakers::user(sent, inner, place.user_expanded),
            };
            *user_fold = user.fold;
            user.rows
        }
        Entry::Context(divider) => divider.lines(inner),
        Entry::Plan(plan) if place.look.is_some() => plan.bare_lines(inner.saturating_sub(INDENT)).into_iter().map(|mut line| {
            line.spans.splice(0..0, [margin(), Span::styled(" ".repeat(INDENT), base())]);
            line
        }).collect(),
        Entry::Plan(plan) => plan.lines(inner).into_iter().map(|mut line| {
            line.spans.insert(0, margin());
            line
        }).collect(),
        // An answer is its words. Who gave it is the signature over the turn, and what it took the line under that one:
        // both are `lay`'s, since they are about the turn and not about these rows.
        Entry::Aether { text, is_final: true } => said(answer_body(text, inner, headings)),
        Entry::Aether { text, is_final: false } if place.draft => {
            let mut lines = spoken(&provisional(text), Part::WHOLE, inner);
            mute_sources_footer(&mut lines);
            let mut lines = said(lines);
            push_cursor(&mut lines);
            lines
        }
        // A step on the way, already closed: the rows its draft had, all in grey, so nothing moves when it closes and it
        // does not compete with the answer.
        Entry::Aether { text, is_final: false } => {
            let mut lines = spoken(text, Part::WHOLE, inner);
            for span in lines.iter_mut().flat_map(|line| &mut line.spans) { span.style = muted; }
            said(lines)
        }
        Entry::Options { labels, pick } => {
            // Under the answer they belong to: indented like its words and as wide as they are.
            let shown: Vec<String> = labels.iter().map(|label| super::commands::clip(label, crate::aether::protocol::OPTION_CHARS)).collect();
            let room = inner.saturating_sub(INDENT).max(1);
            let drawn = if place.look.is_some() { selector::draw_caps(&shown, *pick, room, NIGHT) } else { selector::draw(&shown, *pick, room, NIGHT) };
            if *pick == Pick::Open {
                hits.extend(drawn.hits.iter().map(|hit| selector::Hit { x: hit.x + MARGIN + INDENT, ..*hit }));
            }
            drawn.rows.into_iter().map(|row| {
                let mut spans = vec![margin(), Span::styled(" ".repeat(INDENT), base())];
                spans.extend(row);
                Line::from(spans)
            }).collect()
        }
        // Closed suggestions leave no trace: they were a draft for that moment only.
        Entry::Suggestions { open: false, .. } => Vec::new(),
        Entry::Suggestions { labels, open: true } => labels.iter().enumerate().map(|(button, label)| {
            // One row each, under the answer and indented like its words; the whole row is the target of a click.
            let room = inner.saturating_sub(INDENT + SUGGESTION_MARK.chars().count()).max(1);
            let shown = Span::styled(super::commands::clip(label, room), base().fg(LAVENDER));
            let mark = Span::styled(SUGGESTION_MARK, muted);
            hits.push(selector::Hit { row: button, x: MARGIN + INDENT, width: mark.width() + shown.width(), button });
            Line::from(vec![margin(), Span::styled(" ".repeat(INDENT), base()), mark, shown])
        }).collect(),
        Entry::Tool { tool, ok, waiting, summary, detail, duration_ms, times, .. } => {
            let width = inner.saturating_sub(INDENT);
            if let (Fold::Pending, Some(words)) = (place.fold, waiting) {
                return vec![pending_line(words, tool, summary, width)];
            }
            if place.fold == Fold::Live { return vec![process::ended(tool, *ok, detail, *times, *duration_ms, width)]; }
            let tool = &if *times > 1 { format!("{tool} ×{times}") } else { tool.clone() };
            let (glyph, colour, said) = match (waiting, ok) {
                (Some(words), _) => ("◆ ", theme::AMBER, words.as_str()),
                (None, true) => ("✓ ", theme::EMERALD, ""),
                (None, false) => ("✕ ", theme::RUBY, TOOL_FAILED),
            };
            let time = duration_ms.filter(|_| waiting.is_none()).map(spent).unwrap_or_default();
            // A row that stands for several calls says what each acted on, the folder they share once.
            let together = (*times > 1).then(|| acted_on_together(detail)).filter(|all| !all.is_empty());
            let call = Call { glyph, colour, name: tool, hint: together.as_deref().unwrap_or(summary), said, time: &time };
            let (row, whole) = call.drawn(if place.joined { TRAIL_ON } else { TRAIL_END }, width);
            let mut rows = vec![row];
            // What the row could not say: what every call it stands for acted on, or the one that did not fit in it.
            let more = !whole || (together.is_none() && detail.strip_prefix(ARGUMENT).is_some_and(|acted_on| acted_on != summary));
            if more && !detail.is_empty() && width > 0 {
                // Under the name, on the trail's line while it goes on.
                let line = Span::styled(if place.joined { TRAIL_PAST } else { TRAIL_OVER }, base().fg(theme::FAINT));
                rows.extend(last::wrap(detail.strip_prefix(ARGUMENT).unwrap_or(detail), width.saturating_sub(4).max(1)).into_iter().map(|text| Line::from(vec![margin(), Span::styled(" ".repeat(INDENT), base()), line.clone(), Span::styled("  ", base()), Span::styled(text, muted)])));
            }
            rows
        }
        Entry::Diff(diff) => {
            let width = inner.saturating_sub(INDENT).max(1);
            let mut in_hunk = false;
            let mut lines = diff.lines().flat_map(|line| {
                if line.starts_with("diff --git ") { in_hunk = false; }
                if line.starts_with("@@ ") { in_hunk = true; }
                let color = if !in_hunk && (line.starts_with("+++ ") || line.starts_with("--- ")) { MUTED }
                    else if line.starts_with('+') { theme::EMERALD }
                    else if line.starts_with('-') { theme::RUBY }
                    else { MUTED };
                last::wrap(line, width).into_iter().map(move |text| (text, color))
            });
            let mut rows: Vec<_> = lines.by_ref().take(200).collect();
            if lines.next().is_some() {
                rows.pop();
                rows.push((tool_cell_clip("[diff truncado]", width), MUTED));
            }
            rows.into_iter().map(|(text, color)| Line::from(vec![margin(), Span::styled(" ".repeat(INDENT), base()), Span::styled(text, base().fg(color))])).collect()
        }
        Entry::MissionCard(card) if place.look.is_some() => card.plate(inner, place.beside),
        Entry::MissionCard(card) => card.lines(inner),
        Entry::ConsolePermission(body) => {
            let mut lines: Vec<_> = last::wrap("Permiso de consola · una vez", inner).into_iter()
                .map(|text| Line::from(vec![margin(), Span::styled(text, aether.add_modifier(Modifier::BOLD))])).collect();
            let width = inner.saturating_sub(INDENT).max(1);
            for text in body.lines().flat_map(|line| wrap_keeping_spaces(line, width)) {
                lines.push(Line::from(vec![margin(), Span::styled(" ".repeat(INDENT), base()), Span::styled(text, base().fg(TEXT))]));
            }
            lines
        }
        Entry::Check { header, body, truncated } => {
            let mut lines: Vec<_> = last::wrap(header, inner).into_iter().map(|text| Line::from(vec![margin(), Span::styled(text, aether)])).collect();
            let width = inner.saturating_sub(INDENT).max(1);
            let (body, left) = worth_reading(body);
            for text in last::wrap(&body, width).into_iter().chain((left > 0).then(|| tool_cell_clip(&format!("… {left} líneas de detalle más"), width))).chain(truncated.then(|| tool_cell_clip("[salida truncada]", width))) {
                lines.push(Line::from(vec![margin(), Span::styled(" ".repeat(INDENT), base()), Span::styled(text, muted)]));
            }
            lines
        }
        Entry::Confirm { title, what, danger, parts, answered } => confirm_lines(title, what, danger, parts, inner, place.card, *answered, place.user_expanded, hits),
        Entry::Notice(text) => notice_lines(text, inner),
        Entry::Receipt(row) => row.lines(inner, place.user_expanded),
        Entry::Done { who, project, unchanged } => done_lines(who, project, unchanged.as_deref(), inner),
        Entry::Paused { who, project, what } => paused_lines(who, project, what, inner),
        Entry::Error(text) => error_lines(text, inner, place.resend),
        Entry::Output { title, body } | Entry::Integrator { title, body, .. } => {
            // A head in AETHER's colour, then the lines as they came, indented under it.
            let mut lines: Vec<Line<'static>> = last::wrap(&format!("▸ {title}"), inner).into_iter()
                .map(|l| Line::from(vec![margin(), Span::styled(l, aether.add_modifier(Modifier::BOLD))])).collect();
            lines.extend(last::wrap(body, inner.saturating_sub(INDENT).max(1)).into_iter()
                .map(|l| Line::from(vec![margin(), Span::styled(" ".repeat(INDENT), base()), Span::styled(l, base().fg(TEXT))])));
            lines
        }
        Entry::Usage(card) => usage_card::render(card, inner),
        Entry::Benchmarks(card) => benchmark_card::render(card, inner),
        Entry::Choice(c) => choice_lines(c, inner),
    }
}

/// `height` rows of the log wrapped to `width`, ending `offset` rows above the newest one (0: the newest at the bottom).
/// Turns are told apart by a blank row; a tool line, and the options of an answer, hug the entry before them. Entries
/// are laid out from the newest back and the walk stops once the rows are enough, so the cost follows what is shown,
/// not the log. Fewer rows come back when the log does not reach that far.
pub(super) fn window(log: &Log, width: usize, height: usize, offset: usize) -> Vec<Line<'static>> {
    lay(log, width, height, offset, false, None)
}


/// The rows of the conversation an entry was drawn on, counted from the newest one back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Block {
    /// The entry this block belongs to, for actions that must target what was actually drawn.
    pub(super) index: usize,
    /// How many rows above the newest one its first row is.
    pub(super) up: usize,
    pub(super) rows: usize,
}

/// What just arrived in the conversation and settles into its look (chat-design-proposals, proposal 10): one short pass
/// of colour, in the place it keeps. Its words are readable from the first frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arrival {
    /// The final answer: the star of its signature goes from the colour of the words to lavender.
    Answer,
    /// A confirmation: its bar goes from faint to its colour.
    Card,
    /// An agent finished its task: the gold of its card comes down to the usual tint.
    Done,
}

/// How strong the tint of a finished task's card is, and how strong when it has just arrived: the words on it keep
/// their contrast in the three themes.
const DONE_TINT: f32 = 0.14;
const DONE_FRESH: f32 = 0.24;

impl Arrival {
    /// How many frames it takes (`motion::FRAME` each); after them the entry is as it stays.
    fn frames(self) -> usize {
        match self { Arrival::Answer => 4, Arrival::Card => 3, Arrival::Done => 6 }
    }

    /// `lines`, the rows of the entry, at `frame`. Only on the rows of a frame, never on the kept ones: a selection
    /// compares those whole, styles included.
    fn paint(self, lines: &mut [Line<'static>], frame: usize) {
        let part = frame as f32 / self.frames() as f32;
        match self {
            Arrival::Answer => {
                let Some(line) = lines.first_mut() else { return };
                let Some(at) = line.spans.iter().position(|span| span.content.starts_with('✦') && span.style.fg == Some(LAVENDER)) else { return };
                let (words, style) = (line.spans[at].content['✦'.len_utf8()..].to_owned(), line.spans[at].style);
                line.spans.splice(at..=at, [Span::styled("✦", style.fg(theme::mix(TEXT, LAVENDER, part))), Span::styled(words, style)]);
            }
            Arrival::Card => for span in lines.iter_mut().filter_map(|line| line.spans.get_mut(1)) {
                // A card that was answered meanwhile has its bar faint already.
                let Some(accent) = span.style.fg.filter(|fg| span.content.starts_with('▌') && [theme::AMBER, theme::RUBY].contains(fg)) else { continue };
                // From a quarter of the way between the card's own tint and the accent.
                let shown = 0.25 + 0.75 * part;
                span.style.fg = Some(theme::mix(NIGHT, accent, DONE_TINT + (1.0 - DONE_TINT) * shown));
            },
            Arrival::Done => {
                let (rest, now) = (theme::mix(NIGHT, theme::GOLD, DONE_TINT), theme::mix(NIGHT, theme::GOLD, DONE_FRESH + (DONE_TINT - DONE_FRESH) * part));
                for span in lines.iter_mut().flat_map(|line| &mut line.spans).filter(|span| span.style.bg == Some(rest)) { span.style.bg = Some(now); }
            }
        }
    }
}

/// Where the newest entries a frame paints over are in the drawn conversation (`drawn`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Newest {
    /// The live tool question may have scrolled above its confirmation card.
    pending: Option<Block>,
    /// The signature over the newest final answer, the newest confirmation and the newest finished task.
    answer: Option<Block>,
    card: Option<Block>,
    done: Option<Block>,
}

/// The header of a block of code of a final answer in the drawn conversation: the block of the entry it heads (0 is the
/// first with a header) and how many rows above the newest one it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CodeSpot {
    pub(super) index: usize,
    pub(super) block: usize,
    pub(super) up: usize,
}

/// What a walk over the whole log notes besides its rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Noted {
    /// Only complete error, open selector and open confirmation blocks can ground a question about the chat view.
    errors: Vec<Block>,
    choices: Vec<Block>,
    confirm: Option<Block>,
    /// The questions that missions wait on, where their cards say so.
    mission_links: Vec<Link>,
    /// Final reply bounds for quoting, excluding the separator below each reply.
    answers: Vec<Block>,
    /// The rows of each message of the user's, the newest first.
    asked: Vec<Block>,
    draft_rows: usize,
    titles: Vec<details::Title>,
    /// First row of each user message, counting from the bottom, newest first.
    questions: Vec<usize>,
    /// The buttons of every open selector.
    spots: Vec<Spot>,
    newest: Newest,
    /// The summary of every activity, the newest first.
    activity: Vec<Shown>,
    /// Clickable long-user-message fold labels, positioned in rows from the bottom.
    user_folds: Vec<UserFold>,
    /// The headers of the blocks of code that offer «Copiar», the newest answer's first.
    codes: Vec<CodeSpot>,
}

/// The question a mission waits on: its row, counted from the newest one, the cells of its card (every one, but where
/// several share the row) and the entry of the mission.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Link {
    up: usize,
    cells: std::ops::Range<usize>,
    index: usize,
}

/// How the plate of a mission stands with the ones launched with it: how many share a row, and whether the one before
/// it and the one after it are in its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Beside {
    row: usize,
    before: bool,
    after: bool,
}

/// Whether the entry at `at` is only a part of launching a mission, closed and done well: the call that asked for it, the
/// approved launch or, right before its card, the terminal that opened. The plate of the mission says all of it.
fn launched(entries: &VecDeque<Entry>, at: usize) -> bool {
    let Some(Entry::Tool { tool, ok: true, expanded: false, times, .. }) = entries.get(at) else { return false };
    match tool.strip_prefix("aether_").unwrap_or(tool) {
        "start_agent" | "dispatch_mission" | "resume_agent" => true,
        // Any other terminal is of an agent with no card.
        "term_spawn" => *times == 1 && matches!(entries.get(at + 1), Some(Entry::MissionCard(_))),
        _ => false,
    }
}

impl Beside {
    /// Whether the entry at `index` is only the call of a launch, between two missions: it has no row there, or each
    /// plate would stand on its own.
    fn hides(entries: &VecDeque<Entry>, index: usize) -> bool {
        let mission = |at: usize| matches!(entries.get(at), Some(Entry::MissionCard(_)));
        launched(entries, index)
            && (0..index).rev().find(|at| !launched(entries, *at)).is_some_and(mission)
            && (index + 1..entries.len()).find(|at| !launched(entries, *at)).is_some_and(mission)
    }

    /// Of the mission at `index`, in `room` cells. The calls that launched them do not part two missions (`hides`).
    fn of(entries: &VecDeque<Entry>, index: usize, room: usize) -> Self {
        let mission = |at: &usize| matches!(entries.get(*at), Some(Entry::MissionCard(_)));
        let together = |at: &usize| mission(at) || launched(entries, *at);
        let before = (0..index).rev().take_while(together).filter(mission).count();
        let after = (index + 1..entries.len()).take_while(together).filter(mission).count();
        let row = (before + 1 + after).min(mission_card::fit(room)).max(1);
        Self { row, before: before % row != 0, after: after > 0 && (before + 1) % row != 0 }
    }
}

/// The row of plates the walk of `lay` is in: its chunk, its rows without the blank one under them, and the first of
/// its links.
struct Plates {
    chunk: usize,
    rows: usize,
    links: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct UserFold {
    pub(super) index: usize,
    pub(super) up: usize,
    pub(super) x: usize,
    pub(super) width: usize,
}

/// Where the line of an activity (or of a finished turn) is in the drawn conversation, and what it opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shown {
    /// How many rows above the newest one its line is.
    up: usize,
    /// The entries its calls are among.
    first: usize,
    last: usize,
    open: bool,
    /// The fold of the answer's sources, which open and close with the calls.
    sources: Option<(usize, usize)>,
}

/// `window`, which also notes in `noted` where it drew what a click or a frame looks for.
fn lay(log: &Log, width: usize, height: usize, offset: usize, live_engine: bool, noted: Option<&mut Noted>) -> Vec<Line<'static>> {
    lay_inner(log, width, height, offset, live_engine, noted, false).0
}

struct VisibleLay {
    lines: Vec<Line<'static>>,
    noted: Noted,
    total_rows: usize,
    whole: bool,
    remaining_entries: usize,
}

fn lay_visible(log: &Log, width: usize, height: usize, offset: usize, live_engine: bool) -> VisibleLay {
    let mut noted = Noted::default();
    let (lines, total_rows, whole, remaining_entries) = lay_inner(log, width, height, offset, live_engine, Some(&mut noted), true);
    VisibleLay { lines, noted, total_rows, whole, remaining_entries }
}

fn exceeds_height(log: &Log, width: usize, height: usize) -> bool {
    if log.entries.is_empty() || height == usize::MAX {
        return false;
    }
    lay_inner(log, width, height.saturating_add(1), 0, false, None, false).0.len() > height
}

fn visible_rows_count(log: &Log, width: usize, height: usize) -> usize {
    if log.entries.is_empty() || height == 0 {
        return 0;
    }
    lay_inner(log, width, height, 0, false, None, false).0.len()
}

fn lay_inner(log: &Log, width: usize, height: usize, offset: usize, live_engine: bool, mut noted: Option<&mut Noted>, check_overflow: bool) -> (Vec<Line<'static>>, usize, bool, usize) {
    #[cfg(test)]
    let _full_layout = (height == usize::MAX).then(super::perf::FullLayout::start).flatten();
    let need = height.saturating_add(offset);
    let look = interface::design();
    // Where the user's words stand out at the left, what is not theirs is AETHER's: only the other looks sign it.
    let signs = !matches!(look, Some(Interface::Horizon | Interface::Colony));
    let mut chunks: Vec<Vec<Line<'static>>> = Vec::new();
    let mut total_rows = 0usize;
    let mut remaining_entries = 0usize;
    let mut newer: Option<&Entry> = None;
    // Only the newest card can still be open (one question at a time, S14); the ones before it were answered or replaced.
    let open_card = log.entries.iter().rposition(|e| matches!(e, Entry::Confirm { .. }));
    // A launch is answered on its screen, with no message of the user's: by its choice, unless a card still asks after it,
    // and by the start of the mission for the ones that start with another's choice.
    let newest_choice = log.entries.iter().rposition(|e| matches!(e, Entry::Choice(_))).filter(|choice| open_card.is_none_or(|card| card < *choice));
    let newest_mission = log.entries.iter().rposition(|e| matches!(e, Entry::MissionCard(_)));
    let started = |at: usize| newest_choice.max(newest_mission).is_some_and(|start| start > at)
        && matches!(&log.entries[at], Entry::Tool { tool, .. } if matches!(tool.as_str(), "start_agent" | "dispatch_mission" | "resume_agent"));
    let newest_error = log.entries.iter().rposition(|e| matches!(e, Entry::Error(_)));
    let newest_answer = log.entries.iter().rposition(|e| matches!(e, Entry::Aether { is_final: true, .. }));
    let newest_done = log.entries.iter().rposition(|e| matches!(e, Entry::Done { unchanged: None, .. }));
    let has_draft = log.draft.is_some() && matches!(log.entries.back(), Some(Entry::Aether { is_final: false, .. }));
    let mut laid = log.laid.borrow_mut();
    laid.begin(has_draft);
    // Whether the walk reached the oldest entry: then every entry of the log was asked for.
    let mut whole = true;
    // The activity the walk is inside of, and whether the user said anything after the entry it is at.
    let mut run: Option<Run> = None;
    let mut answered = false;
    // The work that led to the answer the walk last met, while the walk is inside of it.
    let mut work: Option<Work> = None;
    // Of what AETHER says and does together, as far as the walk has seen it: whether any of it is words, the model that
    // gave its answer and whether that is the newest one. Its signature goes over the oldest entry of it.
    let (mut words, mut model, mut newest) = (false, None::<String>, false);
    // Whether the turn of the entry the walk is at ended in an error.
    let mut broke = false;
    // The running turn's own entries, and how many of its calls can still have a row of their own.
    let (live_start, mut live) = (log.live_start(), process::ROWS);
    let mut reply = log.details.replies.len();
    // In a design: the row of plates in course, and whether a plate of it is still to come.
    let (mut plates, mut owed) = (None::<Plates>, false);
    for (index, entry) in log.entries.iter().enumerate().rev() {
        let answer = matches!(entry, Entry::Aether { is_final: true, .. });
        // Still a question: nothing of the user's came after it, and the card it opened (if one did) still waits.
        let waits = |at: usize| !answered && !started(at) && open_card.is_none_or(|card| card < at || matches!(log.card, Card::Ask | Card::Keys));
        if answer { work = log.work_before(index, waits); }
        // Whether this entry is part of that work, and then whether the work is open.
        let inside = work.filter(|work| (work.first..work.answer).contains(&index)).map(|work| work.open);
        let fold = match entry {
            Entry::Tool { .. } if inside == Some(true) => Fold::Open,
            Entry::Tool { expanded: true, .. } => Fold::Open,
            Entry::Tool { waiting: Some(_), .. } if waits(index) => Fold::Pending,
            Entry::Tool { waiting: None, .. } if index >= live_start && inside.is_none() && live > 0 => { live -= 1; Fold::Live }
            Entry::Tool { .. } => Fold::Hidden,
            _ => Fold::Open,
        };
        // A step said on the way is folded with the work it was part of; a search still finds what it says.
        let aside = inside == Some(false) && !log.details.searching && matches!(entry, Entry::Aether { .. });
        let beside = if look.is_some() && matches!(entry, Entry::MissionCard(_)) {
            Beside::of(&log.entries, index, width.saturating_sub(2 * MARGIN + INDENT))
        } else { Beside::default() };
        let hidden = look.is_some() && Beside::hides(&log.entries, index);
        let place = Place {
            resend: log.resend && Some(index) == newest_error,
            joined: fold == Fold::Open && matches!((entry, newer), (Entry::Tool { .. }, Some(Entry::Tool { .. }))),
            card: if Some(index) == open_card { log.card } else { Card::Closed },
            draft: has_draft && index + 1 == log.entries.len(),
            fold,
            index,
            user_expanded: log.details.user_expanded.contains(&index),
            look,
            beside: beside.row,
        };
        let mut hits = Vec::new();
        // A call that waits says so on its row, unless its question is an open card below it: then the card says it.
        let carded = fold == Fold::Pending && open_card.is_some_and(|card| card > index);
        if answer { reply = reply.saturating_sub(1); }
        let meta = log.details.answer_meta.get(&index);
        let mut view = details::View { reply, state: &log.details, titles: Vec::new(), sources: None };
        // A start chosen in the picker whose confirmation follows it: the card says the same agent, model, effort and
        // task and takes the decision, so the box of the choice is not drawn a second time (chat-mejoras S7). After a card,
        // it is a choice made again («cambiar modelo»): what starts is what it says, not what the card said.
        let merged = matches!(entry, Entry::Choice(_)) && [index + 1, index + 2].into_iter()
            .any(|at| matches!(log.entries.get(at), Some(Entry::Confirm { parts, .. }) if launch_parts(parts)));
        let (mut lines, user_fold) = if fold == Fold::Hidden || carded || aside || merged {
            (Vec::new(), None)
        } else {
            laid.lines(entry, width, place, &mut hits, &mut view)
        };
        if live_engine && fold == Fold::Live {
            if let (Entry::Tool { tool, .. }, Some(row)) = (entry, lines.first_mut()) {
                process::identify(row, tool, width);
            }
        }
        let previous = index.checked_sub(1).and_then(|i| log.entries.get(i));
        let content_rows = lines.len();
        // How many rows of the turn go over the entry's own: its signature, its line and, once open, the sources.
        let mut head = 0;
        if answer {
            let sources = view.sources.take();
            let open = work.is_some_and(|work| work.open) || sources.as_ref().is_some_and(|sources| sources.open);
            if let Some(work) = &mut work { work.open = open; }
            if work.is_some() || sources.is_some() {
                run = Some(Run {
                    last: index.saturating_sub(usize::from(work.is_some())),
                    open,
                    sources: sources.as_ref().map(|sources| (sources.id, sources.count)),
                    effort: meta.and_then(|meta| meta.effort.clone()),
                    took: meta.and_then(|meta| meta.elapsed_ms).map(u128::from),
                    ..Run::default()
                });
            }
            if let Some(sources) = sources.filter(|_| open || log.details.searching) {
                // By kind where they are the engine's own (chat-mejoras S8); as they came where they are not.
                let mut rows = details::by_kind(&sources.rows, width.saturating_sub(2 * MARGIN).max(1)).unwrap_or(sources.rows);
                // Under a trail they need a name; alone under their own line they do not.
                if work.is_some() { rows.insert(0, Line::from(vec![margin(), Span::styled(" ".repeat(INDENT), base()), Span::styled("Fuentes", base().fg(theme::NEUTRAL))])); }
                rows.push(Line::default());
                head = rows.len();
                lines.splice(0..0, rows);
            }
        }
        // A blank row under every entry but the calls inside one activity and the entry an answer's options or its open
        // suggestions hug. (Nor under a call with no row and no summary above it, nor under closed suggestions or what is
        // folded in the line of its turn: they stand for nothing on the screen.)
        // A question opens a turn: a second blank row above it parts it from the turn before, which the single row
        // between the parts of one turn does not. Above the question, so the rows of every other entry stay its own.
        let lead = usize::from(matches!(entry, Entry::User(_)) && index > 0 && !lines.is_empty());
        if lead > 0 { lines.insert(0, Line::default()); }
        // What was over at once is one line after another.
        let hugs = |entry: &Entry| matches!(entry, Entry::Receipt(row) if row.is_quiet());
        let unseen = merged || hidden || (hugs(entry) && newer.is_some_and(hugs)) || (carded && !matches!(previous, Some(Entry::Tool { .. }))) || matches!(entry, Entry::Suggestions { open: false, .. }) || (inside.is_some() && lines.is_empty());
        if !unseen && newer.is_some_and(|n| !matches!((entry, n), (Entry::Tool { .. }, Entry::Tool { .. }) | (_, Entry::Options { .. } | Entry::Suggestions { open: true, .. }))) {
            lines.push(Line::default());
        }
        if let Some(Entry::Tool { tool, ok, duration_ms, expanded, times, .. }) = (!hidden).then_some(entry) {
            let run = run.get_or_insert_with(|| Run { last: index, open: *expanded, broke, ..Run::default() });
            // A call that still waits for the user says so on its own row: the summary is of what was done.
            if fold != Fold::Pending {
                run.spent = if run.steps == 0 { *duration_ms } else {
                    run.spent.zip(*duration_ms).map(|(a, b)| a.saturating_add(b))
                };
                run.folded |= fold == Fold::Hidden;
                run.steps += *times;
                run.failed += u32::from(!*ok);
                run.topics.push(topic(tool));
            }
        }
        // The oldest entry of what the line is about: the line heads it.
        let heads = match work {
            Some(work) => index == work.first,
            None => answer || (matches!(entry, Entry::Tool { .. }) && !matches!(previous, Some(Entry::Tool { .. }))),
        };
        let mut summary = None;
        if heads {
            if let Some(run) = run.take().filter(|run| run.steps > 0 || run.sources.is_some()) {
                // Over a finished turn that is closed there is nothing else of it but the answer: a blank row parts them.
                let closed = (work.is_some() || answer) && !run.open;
                // While each call of a running turn has its row there is nothing left to count over them.
                if run.folded || run.open || closed {
                    let line = run.line(width.saturating_sub(2 * MARGIN).max(1).saturating_sub(INDENT), live_engine && !answered);
                    lines.splice(0..0, std::iter::once(line).chain(closed.then(Line::default)));
                    head += 1 + usize::from(closed);
                }
                summary = Some(Shown { up: 0, first: index, last: run.last, open: run.open, sources: run.sources.map(|(id, _)| id) });
            }
            work = None;
        }
        let mut signed = 0;
        if speaks(entry) {
            words |= content_rows > 0 && matches!(entry, Entry::Aether { .. });
            if answer {
                // The model is news only when it is not the one of the answer before.
                model = model.or_else(|| meta.and_then(|meta| meta.model.clone())).filter(|model| log.model_before(index) != Some(model.as_str()));
                newest |= Some(index) == newest_answer;
            }
            // An answer ends what it was the answer of: what AETHER says after it is signed again.
            if !previous.is_some_and(|previous| speaks(previous) && !matches!(previous, Entry::Aether { is_final: true, .. })) {
                if std::mem::take(&mut words) && signs && width >= 2 * MARGIN + cells(SIGNATURE) {
                    // Its line is about the answer, as the name is: they stand together.
                    signed = 1 + usize::from(summary.is_none());
                    lines.splice(0..0, std::iter::once(signature(model.as_deref(), width)).chain(summary.is_none().then(Line::default)));
                    head += signed;
                }
                model = None;
            }
        }
        // Missions launched together stand side by side: this one goes before the ones after it, in their rows.
        if beside.after && head == 0 {
            if let Some(row) = plates.take().filter(|row| chunks[row.chunk + 1..].iter().all(Vec::is_empty)) {
                lines.truncate(content_rows);
                let question = mission_card::question_row(&lines);
                let cells = lines.first().map_or(0, Line::width);
                let mut right = std::mem::take(&mut chunks[row.chunk]);
                let under = right.split_off(row.rows);
                let mut all = mission_card::beside(lines, right);
                let (rows, grown) = (all.len(), all.len() - row.rows);
                all.extend(under);
                chunks[row.chunk] = all;
                total_rows += grown;
                if let Some(noted) = noted.as_deref_mut() {
                    for link in &mut noted.mission_links[row.links..] {
                        let moved = cells + mission_card::PLATE_GAP - (MARGIN + INDENT);
                        link.up += grown;
                        link.cells = link.cells.start.max(MARGIN + INDENT) + moved..link.cells.end.saturating_add(moved);
                    }
                    if let Some(question) = question.filter(|_| matches!(entry, Entry::MissionCard(card) if card.waiting)) {
                        noted.mission_links.push(Link { up: total_rows - question - 1, cells: 0..cells, index });
                    }
                }
                plates = Some(Plates { rows, ..row });
                owed = beside.before;
                newer = Some(entry);
                continue;
            }
        }
        if beside.row > 1 && head == 0 {
            plates = Some(Plates { chunk: chunks.len(), rows: content_rows, links: noted.as_deref().map_or(0, |noted| noted.mission_links.len()) });
            owed = beside.before;
        } else if !lines.is_empty() {
            (plates, owed) = (None, false);
        }
        let pending = matches!(entry, Entry::Tool { waiting: Some(_), .. }) && waits(index);
        answered |= matches!(entry, Entry::User(_));
        broke = match entry { Entry::Error(_) => true, Entry::User(_) => false, _ => broke };
        if let Some(noted) = noted.as_deref_mut() {
            // Counted from the newest row: the last of these rows is `total_rows` rows above it.
            let below = total_rows + lines.len();
            if pending {
                noted.newest.pending.get_or_insert(Block { index, up: below.saturating_sub(1 + head), rows: content_rows });
            }
            if matches!(entry, Entry::MissionCard(card) if card.waiting) {
                if let Some(row) = mission_card::question_row(&lines) {
                    noted.mission_links.push(Link { up: below - row - 1, cells: 0..usize::MAX, index });
                }
            }
            if place.draft { noted.draft_rows = lines.len(); }
            if answer {
                noted.answers.push(Block { index, up: below.saturating_sub(1 + head), rows: content_rows });
            }
            if matches!(entry, Entry::Error(_)) && content_rows > 0 {
                noted.errors.push(Block { index, up: below.saturating_sub(1 + head), rows: content_rows });
            }
            if matches!(entry, Entry::Options { pick: Pick::Open, .. }) && content_rows > 0 {
                noted.choices.push(Block { index, up: below.saturating_sub(1 + head), rows: content_rows });
            }
            for mut title in view.titles.into_iter().rev() {
                title.up = below - 1 - head - title.up;
                noted.titles.push(title);
            }
            if let Some(summary) = summary {
                let up = below - 1 - signed;
                noted.activity.push(Shown { up, ..summary });
                if let Some(id) = summary.sources { noted.titles.push(details::Title { id, up, height: 1 }); }
            }
            if matches!(entry, Entry::Confirm { .. }) {
                if Some(index) == open_card && log.card_waits() && content_rows > 0 {
                    noted.confirm = Some(Block { index, up: below.saturating_sub(1 + head), rows: content_rows });
                }
                noted.user_folds.extend(brief::folds(&lines).into_iter().map(|(row, x, width)| UserFold { index, up: below - 1 - row, x, width }));
            }
            if matches!(entry, Entry::Receipt(row) if row.folds()) {
                let (x, width) = receipts::Row::presses(width);
                noted.user_folds.extend((0..content_rows).map(|row| UserFold { index, up: below - 1 - row, x, width }));
            }
            if matches!(entry, Entry::User(_)) && !lines.is_empty() {
                // The first row of the bubble, under the row that parts the turns.
                noted.questions.push(below - 1 - lead);
                noted.asked.push(Block { index, up: below - 1 - lead, rows: content_rows });
                if let Some(fold) = user_fold {
                    noted.user_folds.push(UserFold { index, up: below - 1 - lead - fold.row, x: fold.x, width: fold.width });
                }
            }
            let owner = match entry {
                Entry::Confirm { .. } => Owner::Card,
                Entry::Suggestions { .. } => Owner::Suggestions,
                _ => Owner::Options,
            };
            noted.spots.extend(hits.iter().map(|hit| Spot { up: below.saturating_sub(1 + head + hit.row), x: hit.x, width: hit.width, button: hit.button, owner }));
            let block = Some(Block { index, up: below.saturating_sub(1), rows: lines.len() });
            if Some(index) == open_card { noted.newest.card = block; }
            if Some(index) == newest_done { noted.newest.done = block; }
            if signed > 0 && newest { noted.newest.answer = Some(Block { index, up: below - 1, rows: 1 }); }
            if let Entry::Aether { text, is_final: true } = entry {
                let heads: Vec<usize> = lines.iter().enumerate().filter(|(_, line)| line.spans.iter().any(|span| span.style == code_label())).map(|(row, _)| row).collect();
                // The nth header is the nth block only while every one is drawn: none under a folded section.
                if !heads.is_empty() && heads.len() == named_blocks_count(text) {
                    noted.codes.extend(heads.into_iter().enumerate().map(|(block, row)| CodeSpot { index, block, up: below - 1 - row }));
                }
            }
        }
        if signed > 0 { newest = false; }
        total_rows += lines.len();
        chunks.push(lines);
        // A choice that is not drawn is no neighbour: the entry over it gets no blank row for it.
        if !merged { newer = Some(entry); }
        // A row of plates is finished before the walk stops at what fits.
        let enough = if check_overflow { total_rows > need } else { total_rows >= need };
        if enough && !owed {
            whole = index == 0;
            remaining_entries = index;
            break;
        }
    }
    if whole {
        laid.sweep();
    }
    let mut out = Vec::with_capacity(total_rows);
    for chunk in chunks.into_iter().rev() {
        out.extend(chunk);
    }
    let end = out.len().saturating_sub(offset);
    out.drain(end..);
    (out.split_off(out.len().saturating_sub(height)), total_rows, whole, remaining_entries)
}

/// The whole conversation drawn at `width` (`window` with no bound) and what is where in it: the buttons of its open
/// selector (chat-decision-selector S2b; no spots when none is open) and the newest entries a frame paints over.
fn laid_out(log: &Log, width: usize) -> (Vec<Line<'static>>, Noted) {
    let mut noted = Noted::default();
    let lines = lay(log, width, usize::MAX, 0, false, Some(&mut noted));
    (lines, noted)
}

/// `laid_out` with the buttons alone.
#[cfg(test)]
pub(super) fn drawn(log: &Log, width: usize) -> (Vec<Line<'static>>, Vec<Spot>) {
    let (lines, noted) = laid_out(log, width);
    (lines, noted.spots)
}

pub(super) fn user_fold_spots(log: &Log, width: usize) -> Vec<UserFold> {
    laid_out(log, width).1.user_folds
}

/// The last `height` rows of the log (see `window`).
#[cfg(test)]
pub(super) fn rows(log: &Log, width: usize, height: usize) -> Vec<Line<'static>> {
    window(log, width, height, 0)
}

/// How many rows the whole log takes at `width`.
pub(super) fn total_rows(log: &Log, width: usize) -> usize {
    window(log, width, usize::MAX, 0).len()
}

/// Blanks `area` (a space on the night colour, explicit text colour) so nothing painted under it, a star above all, can show
/// through the text drawn over it.
fn clear(buf: &mut Buffer, area: Rect) {
    let area = area.intersection(buf.area);
    if area.is_empty() { return; }
    let style = base();
    let stride = usize::from(buf.area.width);
    let x_off = usize::from(area.x - buf.area.x);
    let w = usize::from(area.width);
    let y0 = usize::from(area.y - buf.area.y);
    let y1 = usize::from(area.bottom() - buf.area.y);
    for row in y0..y1 {
        let start = row * stride + x_off;
        for cell in &mut buf.content[start..start + w] {
            cell.set_symbol(" ").set_style(style);
        }
    }
}


/// What a running turn is doing, in the user's words, and the colour it is said in. The engine's states are a closed
/// list (`AetherEvent::State`); a state outside it still says that work is going on, never that nothing is.
fn phase(state: &str) -> (&'static str, Color) {
    match state {
        "escuchando" => ("Escuchando", theme::EMERALD),
        "pensando" => ("Pensando", LAVENDER),
        "herramienta" => ("Ejecutando herramienta", theme::CYAN),
        "resultado" => ("Esperando resultado", theme::CYAN),
        "investigando" => ("Buscando información", theme::CYAN),
        "actuando" => ("Ejecutando la acción", theme::AMBER),
        "hablando" => ("Escribiendo la respuesta", LAVENDER),
        "esperando" | "peligro" => (WAITING, theme::AMBER),
        "parado" => ("Deteniendo", theme::AMBER),
        "reposo" => ("Terminando", theme::EMERALD),
        _ => ("Trabajando", LAVENDER),
    }
}

/// The words and the colour of a running turn: its phase, or «Cancelando» after explicit cancellation.
fn doing(activity: &Activity) -> (&'static str, Color) {
    if activity.cancelling { ("Cancelando", theme::AMBER) } else { phase(activity.state) }
}

/// The live row's spinner at `frame`: a quarter turn each, one cell wide (`◐` is the HUD's own glyph; `motion.rs`).
fn spinner(frame: usize) -> &'static str {
    super::motion::spinner(frame as u64)
}

/// `7 s`, `1 min 05 s`: how long the turn has been running.
fn elapsed(secs: u64) -> String {
    if secs < 60 { format!("{secs} s") } else { format!("{} min {:02} s", secs / 60, secs % 60) }
}

/// One breath of the live star and bars, in ticks of the running turn's clock.
const BREATH: usize = 16;

fn breath_depth(frame: usize) -> usize {
    let at = frame % BREATH;
    at.min(BREATH - at)
}

/// The star dims from lavender to the violet of the sky without changing shape.
fn breathing_star(frame: usize) -> Span<'static> {
    let part = breath_depth(frame) as f32 / (BREATH / 2) as f32;
    Span::styled(AETHER_MARK.trim_end(), base().fg(theme::mix(LAVENDER, theme::CALM, part)).add_modifier(Modifier::BOLD))
}

/// As the star dims, lower one bar or a mirrored pair at a time. Every shape takes seven cells.
fn breathing_mark(frame: usize) -> &'static str {
    const STEPS: [&str; 5] = [
        " Aether ▁▂▄▆▄▂▁",
        " Aether ▁▂▄▅▄▂▁",
        " Aether ▁▂▃▅▃▂▁",
        " Aether ▁▁▃▅▃▁▁",
        " Aether ▁▁▃▄▃▁▁",
    ];
    STEPS[breath_depth(frame) * (STEPS.len() - 1) / (BREATH / 2)]
}

/// The live row of a running turn, where its answer will land: AETHER's star, breathing (`breathing_star`), and the phase
/// in its colour, then, while they fit, the seconds it has been running and how to cancel it. The phase itself is never
/// dropped.
fn activity_line(activity: &Activity, width: usize) -> Line<'static> {
    if let Some(step) = activity.step { return engine_feedback::line(activity, step, width); }
    let (words, accent) = doing(activity);
    let quiet = Style::new().fg(MUTED).bg(NIGHT);
    // Keep the separator out of the animated span: a colour change also redraws an empty cell.
    let mut spans = vec![margin(), breathing_star(activity.frame), Span::styled(format!(" {words}…"), base().fg(accent))];
    let used: usize = spans.iter().map(Span::width).sum();
    let mut room = width.saturating_sub(used + MARGIN);
    let time = Span::styled(format!("  {}", elapsed(activity.secs)), quiet);
    if time.width() <= room {
        room -= time.width();
        spans.push(time);
        let cancel = Span::styled("  ·  Ctrl+X para cancelar", quiet);
        let compact = Span::styled("  ·  Ctrl+X", quiet);
        if !activity.cancelling {
            if let Some(progress) = &activity.progress {
                let engine = progress.split(" · ").next().unwrap_or(progress);
                for label in [progress.as_str(), engine] {
                    let hint = Span::styled(format!("  {label}"), quiet);
                    if hint.width() + compact.width() <= room {
                        room -= hint.width();
                        spans.push(hint);
                        break;
                    }
                }
            }
            if cancel.width() <= room { spans.push(cancel); }
            else if activity.progress.is_some() && compact.width() <= room { spans.push(compact); }
        }
    }
    Line::from(spans)
}

/// The live row of an open question, in the place of a running turn's (chat-design-proposals, proposal 8): the waiting
/// glyph where AETHER's star was and, while they fit, how long it still waits in the Bandeja's words and a short bar that empties
/// beside them. Too narrow, the bar goes first and the seconds next. The last ten seconds are bold; nothing blinks.
fn waiting_line(waiting: &Waiting, step: Option<crate::aether::EngineStep>, width: usize) -> Line<'static> {
    let mut on = base().fg(theme::AMBER);
    if waiting.left.is_some_and(|left| left <= 10) { on = on.add_modifier(Modifier::BOLD); }
    let mut spans = vec![margin(), Span::styled(format!("◆ {WAITING}"), on)];
    if let Some(step) = step {
        let used = spans.iter().map(Span::width).sum::<usize>() + MARGIN;
        let deadline = waiting.left.map_or(0, |left| cells(&format!("  ·  caduca en {left} s")));
        let room = width.saturating_sub(used);
        // Preserve a deadline that would otherwise have fitted.
        let room = if room >= deadline { room - deadline } else { room };
        for compact in [false, true] {
            let label = format!("  {}", engine_feedback::label(step, compact));
            if cells(&label) <= room { spans.push(Span::styled(label, base().fg(MUTED))); break; }
        }
    }
    let Some(left) = waiting.left else { return Line::from(spans) };
    let bar = vec![
        Span::styled(format!("  {}", "━".repeat(waiting.lit)), base().fg(theme::AMBER)),
        Span::styled("╌".repeat(Waiting::BAR - waiting.lit), base().fg(theme::FAINT)),
    ];
    let mut used: usize = spans.iter().map(Span::width).sum();
    for extra in [vec![Span::styled(format!("  ·  caduca en {left} s"), on)], bar] {
        let more: usize = extra.iter().map(Span::width).sum();
        if used + more + MARGIN > width { break; }
        used += more;
        spans.extend(extra);
    }
    Line::from(spans)
}

/// The row of the tool the running turn uses now (S14) while its activity is open: the last row of the trail, as its
/// finished row will be (`Call`), with a spinner for its state that turns with the live row's clock. What it acts on is
/// cleaned like every text of the log. (With the activity closed it is said in words: `process::now`.)
fn tool_line(tool: &str, summary: &str, guide: &'static str, frame: usize, width: usize, seconds: Option<u64>) -> Line<'static> {
    let glyph = format!("{} ", spinner(frame + 1));
    let limit = crate::aether::turn_progress::TOOL_TIMEOUT.as_secs();
    let time = seconds.map_or_else(String::new, |s| format!("{s} s / {limit} s"));
    let (name, hint) = (tool_ui_text(tool, 40), tool_ui_text(summary, 80));
    Call { glyph: &glyph, colour: theme::CYAN, name: &name, hint: &hint, said: "", time: &time }
        .row(guide, width.saturating_sub(2 * MARGIN + INDENT))
}

/// The live row of a running `!` line (S14): a spinner, «ejecutando `!<línea>`», then, while they fit, its seconds and
/// how to stop it. The line is cleaned like every text of the log and cut to the width with «…».
fn shell_line(line: &str, frame: usize, secs: u64, width: usize) -> Line<'static> {
    let room = width.saturating_sub(2 * MARGIN);
    let quiet = Style::new().fg(MUTED).bg(NIGHT);
    let lit = base().fg(theme::AMBER).add_modifier(Modifier::BOLD);
    let shown = last::sanitize(line).replace('\n', " ");
    let head = super::commands::clip(&format!("{} ejecutando !{}", spinner(frame), shown.trim()), room);
    let mut spans = vec![margin(), Span::styled(head.clone(), lit)];
    let mut used = MARGIN + head.chars().count();
    for extra in [format!("  {}", elapsed(secs)), "  ·  Ctrl+C lo detiene".to_owned()] {
        if used + extra.chars().count() + MARGIN > width {
            break;
        }
        used += extra.chars().count();
        spans.push(Span::styled(extra, quiet));
    }
    Line::from(spans)
}

/// The queue under the conversation (S14): `en cola (N)` and how to take one back, then the first line of each queued
/// message, oldest first, at most `QUEUE_ROWS` of them and a count of the rest. `paused`: a question waits for its
/// answer, which no queued line gives, so the queue says it waits too. Nothing while the queue is empty.
fn queue_lines(queued: &[&str], paused: bool, width: usize) -> Vec<Line<'static>> {
    if queued.is_empty() || width <= 2 * MARGIN {
        return Vec::new();
    }
    let room = width - 2 * MARGIN;
    let quiet = Style::new().fg(MUTED).bg(NIGHT);
    let why = if paused { " · espera a que respondas la pregunta" } else { " · ↑ edita el último" };
    let head = super::commands::clip(&format!("{QUEUE_HEAD} ({}){why}", queued.len()), room);
    let count = head.chars().take_while(|c| *c != ')').count() + 1;
    let (lit, rest): (String, String) = (head.chars().take(count).collect(), head.chars().skip(count).collect());
    let mut lines = vec![Line::from(vec![margin(), Span::styled(lit, base().fg(theme::AMBER).add_modifier(Modifier::BOLD)), Span::styled(rest, quiet)])];
    for text in queued.iter().take(QUEUE_ROWS) {
        // What the user typed, wrapped and cleaned like every text that reaches the screen: a queued message is read in
        // the panel (up to `QUEUE_TEXT_ROWS` rows), not cut to the start of its first line.
        let wrapped = last::wrap(&last::sanitize(text), room.saturating_sub(4).max(1));
        let cut = wrapped.len() > QUEUE_TEXT_ROWS;
        for (i, row) in wrapped.iter().take(QUEUE_TEXT_ROWS).enumerate() {
            let tail = if cut && i + 1 == QUEUE_TEXT_ROWS { " …" } else { "" };
            let row = super::commands::clip(&format!("{}{}{tail}", if i == 0 { "  › " } else { "    " }, row.trim_end()), room);
            lines.push(Line::from(vec![margin(), Span::styled(row, base().fg(theme::NEUTRAL))]));
        }
    }
    if queued.len() > QUEUE_ROWS {
        lines.push(Line::from(vec![margin(), Span::styled(super::commands::clip(&format!("  … y {} más", queued.len() - QUEUE_ROWS), room), quiet)]));
    }
    lines
}

/// An active turn or confirmation has a pill in its phase's colour; at rest the sky is left alone. It stands beside the
/// figure; with no figure the live row says the same, so the header keeps it only when that row has no room
/// (chat-design-proposals, proposal 4).
fn state_pill(panel: &Panel) -> Option<Span<'static>> {
    if panel.asking() {
        return Some(theme::pill("esperando tu respuesta", theme::AMBER));
    }
    panel.activity().map(|activity| {
        let (words, accent) = doing(&activity);
        theme::pill(format!("{}…", words.to_lowercase()), accent)
    })
}

/// Which turn the top one of `height` rows is in and how many there are, oldest first. `None` with fewer than two.
fn turn_now(questions: &[usize], older: usize, height: usize, scroll: usize) -> Option<(usize, usize)> {
    let of = older + questions.len();
    let top = scroll.saturating_add(height);
    (of > 1).then(|| ((older + questions.iter().filter(|up| **up + 1 >= top).count()).max(1), of))
}

/// What the footer says while the view is scrolled up: that it is, which turn of the conversation it shows (`turn`) and
/// the keys that jump between turns and come back, in their caps; in `room` cells, losing the keys before the turn.
/// Without turns to tell apart, the words it always had.
fn scrolled_footer(turn: Option<(usize, usize)>, room: usize) -> Vec<Span<'static>> {
    let quiet = Style::new().fg(MUTED).bg(NIGHT);
    let Some((at, of)) = turn else { return vec![Span::styled(" ↑ historial · End para volver", quiet)] };
    let said = Span::styled(format!(" ↑ historial · turno {at} de {of}"), quiet);
    let jump = [Span::styled("   ", quiet), theme::key("Alt+K"), Span::styled(" ", quiet), theme::key("Alt+J"), Span::styled(" entre turnos", quiet)];
    let back = [Span::styled("   ", quiet), theme::key("End"), Span::styled(" volver", quiet)];
    let fits = |spans: &[Span<'static>]| spans.iter().map(Span::width).sum::<usize>() <= room;
    let whole: Vec<Span<'static>> = std::iter::once(said.clone()).chain(jump).chain(back.clone()).collect();
    if fits(&whole) { return whole; }
    let short: Vec<Span<'static>> = std::iter::once(said.clone()).chain(back).collect();
    if fits(&short) { short } else { vec![said] }
}

/// Show the viewport in the last column of `body` only when the conversation overflows.
fn scroll_thumb(buf: &mut Buffer, body: Rect, hidden: usize, scroll_offset: usize) {
    let height = usize::from(body.height);
    if hidden == 0 || height < 3 || body.width < 4 {
        return;
    }
    let size = (height * height / (height + hidden)).clamp(1, height - 1);
    // Offset 0 is the bottom of the conversation: the thumb sits at the bottom of the track.
    let top = (hidden - scroll_offset.min(hidden)) * (height - size) / hidden;
    let x = body.x + body.width - 1;
    for row in 0..height {
        let lit = (top..top + size).contains(&row);
        let style = Style::new().fg(if lit { theme::mix(NIGHT, LAVENDER, 0.6) } else { theme::mix(NIGHT, LAVENDER, 0.12) }).bg(NIGHT);
        if let Some(cell) = buf.cell_mut((x, body.y + row as u16)) {
            cell.set_symbol(if lit { "┃" } else { "│" }).set_style(style);
        }
    }
}

/// The message chosen to act on (`panel::pick`): a thin rail down the rows `ys` of it in view, in the margin of an
/// answer and on the edge of the surface of a message of the user's. Only on a frame, never on the kept rows.
fn picked_rail(buf: &mut Buffer, area: Rect, ys: std::ops::Range<u16>, user: bool) {
    // Horizonte gives the user's words no surface: their rail is in the margin too.
    let user = user && interface::design() != Some(Interface::Horizon);
    for y in ys {
        let x = if user { (area.x..area.right()).find(|x| buf[(*x, y)].bg == USER_BG) } else { Some(area.x) };
        if let Some(cell) = x.and_then(|x| buf.cell_mut((x, y))) { cell.set_symbol("▎").set_fg(LAVENDER); }
    }
}

pub(super) struct PinnedLayout { pub(super) parts: universe::Parts, pub(super) progress: Rect }

/// Reserve the same progress strip for drawing and hit testing. On figure layouts it occupies the top of the existing
/// header; compact rail layouts get a separate strip above a fresh universe layout.
pub(super) fn pinned_layout(area: Rect, panel: &Panel) -> PinnedLayout {
    let mut parts = universe::layout(area);
    // The box at the top right already tells the steps.
    let rows = if panel.plan_boxed(parts.body, parts.figure.is_some()) { 0 } else { panel.progress_rows(parts.figure.is_some()) };
    // Keep the header, optional footer and two transcript lines: a user's
    // message ends with a border, so a one-line transcript hides its text.
    let reserved = 3 + u16::from(area.height >= 6 && area.width >= 24);
    let height = (rows as u16).min(area.height.saturating_sub(reserved));
    if height == 0 { return PinnedLayout { parts, progress: Rect::default() }; }
    let progress = if parts.figure.is_some() {
        let rect = Rect::new(parts.head.x, parts.head.y, parts.head.width, height.min(parts.head.height));
        let taken = rect.height;
        parts.head.y = parts.head.y.saturating_add(taken);
        parts.head.height = parts.head.height.saturating_sub(taken);
        rect
    } else {
        let rect = Rect::new(area.x, area.y, area.width, height);
        parts = universe::layout(Rect::new(area.x, area.y.saturating_add(height), area.width, area.height.saturating_sub(height)));
        rect
    };
    PinnedLayout { parts, progress }
}

/// Draws the panel into `inner` (the block's inside): the universe and, when it fits, the figure; the state pill beside the
/// figure; the conversation below it, over a star-free text area, with its scroll thumb at the right edge; and the footer
/// (what the conversation itself has to say: content below the view, or that the view is scrolled). The keys are the
/// input row's alone (tui-remodel S3: one row of key hints on the screen, not two). The name is the block's title, not
/// repeated here.
pub(super) fn render(frame: &mut Frame, inner: Rect, panel: &Panel) { render_beside(frame, inner, panel, 0) }

/// `render` where the list of agents will be drawn over the last `taken` columns: the list of orders hangs beside it.
pub(super) fn render_beside(frame: &mut Frame, inner: Rect, panel: &Panel, taken: u16) {
    panel.log().last_view.set(None);
    panel.dock_unseen();
    if panel.render_integrations(frame, inner) { panel.form_unseen(); return; }
    let (inner, spectator) = panel.live_test.areas(inner);
    let inner = panel.render_form(frame, inner);
    if let Some(area) = spectator {
        panel.live_test.render(frame, area);
    }
    // The sky and, where it fits, the large figure whatever the conversation holds (tui-five-adjustments S1 restores the
    // look from before tui-constelacion S6). `layout` is the one decision for the drawing and for the text, so the text
    // never runs under the figure.
    universe::paint(frame.buffer_mut(), inner);
    panel.orders.beside(taken);
    let pinned = pinned_layout(inner, panel);
    let parts = pinned.parts;
    // Before the view, which goes up a little further with the list over its first rows (`Panel::clear_rows`).
    let orders = panel.orders.place(parts.body, taken);
    let mut progress = None;
    if pinned.progress.height > 0 {
        let lines = panel.progress_lines(usize::from(pinned.progress.width), usize::from(pinned.progress.height));
        if !lines.is_empty() {
            progress = Some((usize::from(pinned.progress.width), usize::from(pinned.progress.height), ChatFrame::progress_key(&lines)));
        }
        if !lines.is_empty() { frame.render_widget(Paragraph::new(lines).style(base()), pinned.progress); }
    }
    let footer = (inner.height >= 6 && inner.width >= 24).then(|| Rect::new(parts.body.x, inner.y + inner.height - 1, parts.body.width, 1));
    let mut body = parts.body;
    if footer.is_some() && body.height > 1 {
        body.height -= 1;
    }

    let quiet = Style::new().fg(MUTED).bg(NIGHT);
    let note = Style::new().fg(theme::AMBER).bg(NIGHT);
    let head_width = usize::from(parts.head.width).saturating_sub(2 * MARGIN).max(1);
    let head_height = usize::from(parts.head.height);
    // What is pending is drawn as a constellation (`constellation`): the star of the task in course twinkles on the
    // running turn's own clock, so it is still at rest and never wakes the loop by itself.
    let pending = panel.header_tasks(pinned.progress.height > 0 || panel.plan_boxed(parts.body, parts.figure.is_some()));
    let (width, height) = (usize::from(body.width), usize::from(body.height));
    let room_for_live = height > 0 && width > 2 * MARGIN;
    let said_below = room_for_live && (panel.activity().is_some() || panel.waiting().is_some());
    // The live row says the state of the turn; the pill says it only where that row has no room (2026-12-09: one voice).
    let pill = state_pill(panel).filter(|_| !said_below);
    let sky = constellation::Pending { tasks: &pending, queued: panel.queue_len(), frame: panel.activity().map(|activity| activity.frame) };
    // The voice line (voz-windows D4): one line like the state pill, only while the voice is on.
    let voice = panel.voice_label();
    let mut head = Vec::new();
    let mut banner = None;
    if parts.figure.is_some() {
        if let Some(pill) = pill {
            head.push(Line::from(vec![margin(), pill]));
        }
        if let Some(label) = &voice {
            head.push(Line::from(vec![margin(), Span::styled(label.clone(), quiet)]));
        }
        if let Some(text) = panel.note() {
            // Leave room for the heading and at least one task or overflow count when work is pending.
            let reserve = if pending.is_empty() { 0 } else { 2 };
            let room = head_height.saturating_sub(head.len() + reserve);
            let wrapped = last::wrap(text, head_width);
            if head_width >= 2 && !wrapped.is_empty() && wrapped.len() <= room {
                banner = ChatFrame::banner_key(text);
            }
            head.extend(wrapped.into_iter().take(room).map(|l| Line::from(vec![margin(), Span::styled(l, note)])));
        }
        let room = head_height.saturating_sub(head.len());
        head.extend(constellation::lines(sky, head_width, room).into_iter().map(|mut line| {
            line.spans.insert(0, margin());
            line
        }));
    } else {
        let mut spans = Vec::new();
        if let Some(pill) = pill {
            spans.push(pill);
        }
        if let Some(label) = &voice {
            if !spans.is_empty() {
                spans.push(Span::styled(" · ", quiet));
            }
            spans.push(Span::styled(label.clone(), quiet));
        }
        if !pending.is_empty() {
            if !spans.is_empty() {
                spans.push(Span::styled(" · ", quiet));
            }
            spans.extend(constellation::heading(pending.len()));
        }
        if let Some(text) = panel.note() {
            if !spans.is_empty() {
                spans.push(Span::styled(" · ", quiet));
            }
            spans.push(Span::styled(text.to_owned(), note));
            if head_height > 0 && MARGIN + spans.iter().map(|s| cells(&s.content)).sum::<usize>() <= usize::from(parts.head.width) {
                banner = ChatFrame::banner_key(text);
            }
        }
        if !spans.is_empty() {
            spans.insert(0, margin());
            head.push(Line::from(spans));
        }
    }
    head.truncate(head_height);
    if !head.is_empty() {
        let head_area = Rect::new(parts.head.x, parts.head.y, parts.head.width, head.len() as u16);
        clear(frame.buffer_mut(), head_area);
        frame.render_widget(Paragraph::new(head).style(base()), head_area);
    }

    // Conversation: newest at the bottom (or `scroll` rows above it); a short one sits on the last rows, sky above it.
    // A running turn, or an open question, keeps the last rows of the body for its live row, and the queued messages
    // under it (S14), with a
    // blank row above them when there is room, so what AETHER is doing and what waits stay in view wherever the
    // conversation is scrolled. Every one of those rows is out of the conversation's view (`set_view`).
    let activity = panel.activity().filter(|_| room_for_live);
    // What the turn is at, right above the live row (S14): the last rows of an open trail, or the ones that say it in words
    // under those of the calls it already made.
    let trail_open = panel.log().trail_open();
    let mut tool = activity.as_ref().map(|activity| process::now(panel, activity, width)).unwrap_or_default();
    // The calls in course go on with the trail; the parts of an action are under it.
    let in_trail = trail_open && panel.running().is_some_and(|running| running.stages.is_empty() && !running.calls.is_empty());
    // Until the next call, why the last launch was turned down stays over whom the turn waits for.
    let at_rest = activity.is_some() && panel.running().is_some_and(|running| running.is_empty());
    let mut painted_refusal = None;
    if let Some(reason) = panel.dispatch_refusal().filter(|_| at_rest) {
        painted_refusal = Some(reason);
        tool.insert(0, Line::from(vec![margin(), Span::styled(format!("Despacho rechazado: {reason}."), note)]));
    }
    let live = activity.as_ref().map(|activity| {
        let mut line = activity_line(activity, width);
        // Never displace the cancellation key or time. Once text arrives the answer owns the signature.
        if panel.log().draft.is_none() && activity.state != "hablando" && !activity.cancelling {
            let extra = width.saturating_sub(line.width() + MARGIN);
            let mark = [breathing_mark(activity.frame), " Aether ·"].into_iter().find(|mark| cells(mark) <= extra);
            if let Some(mark) = mark {
                line.spans.insert(2, Span::styled(mark, base().fg(LAVENDER)));
            }
        }
        line
    })
        .or_else(|| panel.waiting().filter(|_| room_for_live).map(|waiting| waiting_line(&waiting, panel.waiting_step(), width)));
    // A running `!` line (S14) has a live row of its own, above AETHER's, whether or not a turn runs.
    let shell = panel.shell_activity().filter(|_| room_for_live).map(|(line, frame, elapsed)| shell_line(line, frame, elapsed.as_secs(), width));
    // And so does the user's task on the desktop: it goes on by itself once the turn that started it is over.
    let mut desktop = panel.desktop().filter(|_| room_for_live).map(|task| process::desktop(task, width)).unwrap_or_default();
    let queued = panel.queued();
    let mut queue = queue_lines(&queued, panel.queue_paused(), width);
    // A short body keeps the live row first, then the `!` row, the desktop and the tool, then as much of the queue as fits.
    let live: Vec<Line<'static>> = live.into_iter().take(height).collect();
    let shell: Vec<Line<'static>> = shell.into_iter().take(height - live.len()).collect();
    // Of several rows, the newest: what is in course. Between both they leave half of a short body to the conversation, where
    // a task on the desktop asks what it needs to go on; the acts that are over give way first.
    let most = height.div_ceil(2).min(height - live.len() - shell.len());
    desktop.drain(..desktop.len().saturating_sub(most.saturating_sub(tool.len()).max(1).min(most)));
    let tool_dropped = tool.len().saturating_sub(most - desktop.len());
    if tool_dropped > 0 { painted_refusal = None; }
    tool.drain(..tool_dropped);
    let free = height - live.len() - shell.len() - desktop.len() - tool.len();
    let merges = panel.merges.lines(width, free.min((height / 2).clamp(1, 7)));
    // What was left running is the last thing over the composer. Of a short body it takes no more than half.
    let left = free - merges.len();
    let mut dock = if room_for_live { panel.docked(width, left.saturating_sub(4).min(height / 2)) } else { dock::Rows::default() };
    queue.truncate(left - dock.lines.len());
    let others = tool.len() + shell.len() + desktop.len() + live.len() + queue.len() + merges.len();
    // A blank row of its own parts it from what Aether is doing now.
    let parted = !dock.lines.is_empty() && others > 0 && height >= others + dock.lines.len() + 5;
    let rows = others + dock.lines.len() + usize::from(parted);
    // The tool in use hangs under the calls of its activity. Before the first one ends there is none yet: a blank row
    // sets it apart from what came before, as it will set the row it leaves.
    let apart = !tool.is_empty() && !trail_open && !panel.log().ends_in_tool() && panel.scroll_offset() == 0 && height >= rows + 4;
    let reserved = match rows {
        0 => 0,
        rows if height >= rows + 3 => rows + 1 + usize::from(apart),
        rows => rows,
    };
    let talk = height.saturating_sub(reserved);
    panel.set_view(width, talk);
    let live_engine = activity.as_ref().is_some_and(|a| a.step.is_some()) || panel.waiting_step().is_some();
    let visible = lay_visible(panel.log(), width, talk, panel.scroll_offset(), live_engine);
    let mut lines = visible.lines;
    let visible_noted = visible.noted;
    panel.note_draft_rows(visible_noted.draft_rows);
    if visible.whole {
        panel.note_total_rows(width, visible.total_rows);
    }
    // With the newest row in view the tool in course closes the trail, right under it and over the blank row: the place
    // where its finished row will stay (chat-design-proposals, proposal 6). Scrolled up, it is with the live rows.
    let (trail, tool) = if reserved > rows && panel.scroll_offset() == 0 { (tool, Vec::new()) } else { (Vec::new(), tool) };
    if !trail.is_empty() && in_trail { extend_trail(&mut lines); }
    // What is painted over the rows of this frame alone. They end `scroll_offset` rows above the newest one.
    let (shown, below) = (lines.len(), panel.scroll_offset());
    let seen = |up: usize| (below + shown).checked_sub(up + 1).filter(|row| *row < shown);
    if talk > 0 && width > 2 * MARGIN {
        let error = visible_noted.errors.iter()
            .find(|block| seen(block.up).is_some_and(|row| row + block.rows <= shown))
            .map(|block| block.index);
        let choices = visible_noted.choices.iter()
            .find(|block| seen(block.up).is_some_and(|row| row + block.rows <= shown))
            .map(|block| block.index);
        let confirm = visible_noted.confirm
            .filter(|block| seen(block.up).is_some_and(|row| row + block.rows <= shown))
            .map(|block| block.index);
        panel.log().last_view.set(Some(ChatFrame {
            revision: panel.log().revision(),
            offset: below,
            error,
            banner,
            choices,
            confirm,
            progress,
            dispatch_refusal: painted_refusal,
        }));
    }
    if let Some(row) = visible_noted.activity.iter().copied().find(|shown| shown.up >= below).and_then(|activity| seen(activity.up)) {
        focus_activity(&mut lines[row], width);
    }
    let focused_detail = panel.log().details.focus
        .and_then(|id| visible_noted.titles.iter().find(|t| t.id == id).map(|t| t.up))
        .or_else(|| panel.focused_detail());
    if let Some(row) = focused_detail.and_then(seen) {
        // Its words alone: an underline from edge to edge reads as a rule.
        for span in lines[row].spans.iter_mut().filter(|span| !span.content.trim().is_empty()) { span.style = span.style.add_modifier(Modifier::UNDERLINED); }
    }
    // Reuse the spacer above the live row rather than moving the transcript,
    // selection or card when the user scrolls.
    let asks = panel.waiting().is_some() && panel.waiting_step().is_some();
    let pending = visible_noted.newest.pending.or_else(|| asks.then(|| panel.newest().pending).flatten());
    let context = pending.filter(|block| asks && seen(block.up).is_none()).and_then(|block| {
        let Entry::Tool { tool, waiting: Some(words), .. } = panel.log().entries.get(block.index)? else { return None };
        Some(pending_line(words, tool, "", width.saturating_sub(2 * MARGIN + INDENT)))
    });
    for spot in &visible_noted.codes {
        if let Some(row) = seen(spot.up) { offer_copy(&mut lines[row], panel.log().details.copied == Some((spot.index, spot.block))); }
    }
    for (arrival, at) in panel.arriving() {
        let block = match arrival { Arrival::Answer => visible_noted.newest.answer, Arrival::Card => visible_noted.newest.card, Arrival::Done => visible_noted.newest.done };
        // A block whose first row is out of view is left as it stays: it is being read already.
        let Some((first, block)) = block.and_then(|block| Some((seen(block.up)?, block))) else { continue };
        let end = (first + block.rows).min(lines.len());
        arrival.paint(&mut lines[first..end], at);
    }
    let docked = std::mem::take(&mut dock.lines);
    let tall = docked.len() as u16;
    let tail: Vec<Line<'static>> = shell.into_iter().chain(desktop).chain(tool).chain(live).chain(queue).chain(merges)
        .chain(parted.then(Line::default)).chain(docked).collect();
    // The matches of the chat search on the rows in view (S14, Ctrl+F): these rows end `scroll_offset` rows above the
    // newest drawn row, so row `i` here is row `start + i` of the whole drawn conversation the matches were found in.
    if let Some((hits, current)) = panel.find_view() {
        let start = panel.rendered_rows().len().saturating_sub(panel.scroll_offset()).saturating_sub(lines.len());
        for (i, line) in lines.iter_mut().enumerate() {
            let row = start + i;
            let first = hits.partition_point(|hit| hit.row < row);
            let marks: Vec<(usize, usize, bool)> = hits[first..].iter().enumerate().take_while(|(_, hit)| hit.row == row).map(|(n, hit)| (hit.start, hit.len, first + n == current)).collect();
            if !marks.is_empty() {
                *line = super::search::highlight(std::mem::take(line), &marks);
            }
        }
    }
    if !tail.is_empty() || !trail.is_empty() {
        if apart && !lines.is_empty() {
            lines.push(Line::default());
        }
        if let Some(context) = context.filter(|_| reserved > rows) {
            lines.push(context);
            lines.extend(trail);
        } else {
            lines.extend(trail);
            if reserved > rows && !lines.is_empty() { lines.push(Line::default()); }
        }
        lines.extend(tail);
    } else if lines.is_empty() && width > 2 * MARGIN {
        // Nothing said yet in this session: the quiet line where the conversation will start and, when there is room,
        // what AETHER can do (`welcome`), so the panel is not a void.
        lines = welcome::lines(width, usize::from(body.height));
    }
    let top = body.height.saturating_sub(lines.len() as u16);
    let text_area = Rect::new(body.x, body.y + top, body.width, body.height - top);
    clear(frame.buffer_mut(), text_area);
    frame.render_widget(Paragraph::new(lines).style(base()), text_area);
    if tall > 0 { panel.dock_drawn(&dock, Rect { y: text_area.bottom() - tall, height: tall, ..text_area }); }
    if let Some((rows, user)) = panel.picked_rows() {
        let start = panel.rendered_rows().len().saturating_sub(below + shown);
        let y = |row: usize| text_area.y + row.saturating_sub(start).min(shown) as u16;
        picked_rail(frame.buffer_mut(), text_area, y(rows.start)..y(rows.end), user);
    }
    let hidden = if let Some(exact) = panel.cached_rendered_len() {
        exact.saturating_sub(talk)
    } else if visible.whole {
        visible.total_rows.saturating_sub(talk)
    } else if let Some(prev) = panel.last_total_rows(width) {
        prev.max(visible.total_rows).saturating_sub(talk).max(1)
    } else {
        visible.total_rows.saturating_add(visible.remaining_entries.saturating_mul(4)).saturating_sub(talk).max(1)
    };
    scroll_thumb(frame.buffer_mut(), Rect { height: talk as u16, ..body }, hidden, below);
    // Over the conversation, which was laid out without it. Its last row, which is the footer's, is never under it.
    if let Some(orders) = orders { orders.render(frame.buffer_mut()); }

    if let Some(footer) = footer {
        clear(frame.buffer_mut(), footer);
        let unseen = panel.unseen();
        let left = if unseen > 0 {
            vec![theme::pill(format!("↓ {unseen} nuevos"), theme::AMBER)]
        } else if panel.scroll_offset() > 0 {
            // All turns outside the layout prefix are above the viewport. Count their
            // user entries without wrapping every message just to paint the footer.
            let older = panel.log().entries.iter().take(visible.remaining_entries)
                .filter(|entry| matches!(entry, Entry::User(_))).count();
            let turn = turn_now(&visible_noted.questions, older, panel.clear_rows(), below);
            scrolled_footer(turn, usize::from(footer.width).saturating_sub(MARGIN + 1))
        } else {
            Vec::new()
        };
        if !left.is_empty() {
            frame.render_widget(Paragraph::new(Line::from(std::iter::once(margin()).chain(left).collect::<Vec<_>>())).style(base()), footer);
        }
    }
}
