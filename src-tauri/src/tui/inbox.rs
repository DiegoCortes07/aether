//! The Bandeja (bandeja S1–S3): one sheet over the interface that gathers everything that waits for the user, most
//! urgent first, and shows what they would otherwise go and read in each terminal.
//!
//! `!` opens it with the first pending item selected; inside, `j`/`k` and the arrows move, `o` opens the item's
//! terminal, `x` dismisses it, `u` takes the last dismissal back and Esc closes. Each item's answers have their own
//! key, the first one lit (S4, `choices`); answering moves on to the next pending item by itself.
//!
//! Answering a permission writes to the agent's terminal, so it holds to S5: only a terminal Aether hosts, only Claude
//! Code's own dialog (`claude_dialog`: its question, the cursor on «1. Yes», a «No» that says it takes Esc), and only
//! while the host's screen is still exactly the one the sheet read: the host checks it and writes under one lock
//! (`write_if_screen`). A screen that changed, an older host, another program's format or a session Aether only
//! observes: nothing is written and the key opens the terminal instead. Restarting and integrating are commands run as
//! if typed (`/restart`, `/merge`): AETHER asks its «sí» before it acts, as it always does. The screen behind steps back
//! (`dim_backdrop`, as the provider modal does). The sheet floats over the classic interface and over an attached
//! terminal alike; when it does not fit as a sheet it takes the whole screen.
//!
//! What waits (S2), from what the board and the chat already hold, never from a guess:
//!
//! - a session waiting at a permission, and a root session that ended in an error (`tree::needs_user`, what the bar's
//!   «avisos» pill counts), with the hook's tool and detail and the session's last event for why;
//! - a mission of this run that failed, or whose branch could be integrated as it stood when it settled
//!   (`Aether::inbox_missions`: the git facts `readiness` reads, not an agent's own claim);
//! - AETHER's question that waits for the user's «sí» (`Panel::open_question`, only while its keys may answer it);
//! - a quota window under `hud::LOW_SHARE` (`HudModel::lows`), ruby under `hud::CRITICAL_SHARE`.
//!
//! An item's id changes when its situation does (a new permission is a new item), so a dismissal only hides the item it
//! was made on. Dismissed ids are kept in memory for this run, bounded (`KEPT`).
//!
//! The sheet is drawn and hit-tested through `Geometry`, so a click lands on what the last frame showed.

#[cfg(test)]
mod tests;

use super::hud::{Low, CRITICAL_SHARE};
use super::radar::{self, RadarRow};
use super::{sprite, theme, tree, universe};
use crate::aether::dispatch::tools::{MissionNote, MissionOutcome, Ready};
use crate::model::{AgentEvent, Kind as EventKind};
use crate::terminal::protocol::{SessionInfo, TermError};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use ratatui::Frame;
use std::collections::VecDeque;

/// Dismissed ids kept at most: the oldest leave first (an item that comes back after that is listed again).
const KEPT: usize = 256;
/// The sheet as the prototype draws it at 140×44, and the margins it keeps around it on a smaller screen.
const SHEET_W: u16 = 116;
const SHEET_H: u16 = 36;
const MARGIN_X: u16 = 4;
const MARGIN_Y: u16 = 2;
/// Under this the sheet takes the whole screen (S1: «cuando no quepa como hoja, ocupa toda la pantalla»).
const MIN_W: u16 = 90;
const MIN_H: u16 = 22;
/// The list's width beside the preview, and the rows one item takes (two, and one of air).
const LIST_W: u16 = 44;
const ITEM_ROWS: u16 = 3;
/// The screen lines the preview shows of a hosted terminal at most.
const SCREEN_LINES: usize = 6;

/// AETHER's question that waits for the user's «sí», as the chat holds it (`Panel::open_question`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Asked {
    pub(super) title: String,
    pub(super) what: String,
    /// It needs the danger phrase, not a plain «sí».
    pub(super) danger: bool,
    pub(super) asked_at: u64,
    pub(super) expires_at: u64,
}

/// What an item needs from the user (S2), with the facts its preview says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Need {
    /// A session waits at a permission: the tool and its detail (the command, the file) as the hook gave them.
    Permission { tool: Option<String>, detail: Option<String> },
    /// A session ended in an error, or a mission failed: why, when something says it.
    Failed { why: Option<String> },
    /// A session's turn ended asking the user something, or a question tool waits for the answer: what it asked, when
    /// text capture kept it. It is answered in the session's own terminal.
    Asks { what: Option<String> },
    Question(Asked),
    /// A mission's branch that could be integrated as it stood when the mission settled.
    Ready { slug: String, branch: String, ready: Ready },
    Quota(Low),
}

impl Need {
    /// Urgency: what blocks an agent first, then what can still be answered, then news.
    fn rank(&self) -> u8 {
        match self {
            Need::Permission { .. } => 0,
            Need::Failed { .. } => 1,
            Need::Asks { .. } => 1,
            Need::Question(_) => 2,
            Need::Ready { .. } => 3,
            Need::Quota(_) => 4,
        }
    }

    /// The mark of the item and its colour: one glyph says what kind of thing waits.
    fn mark(&self) -> (&'static str, Color) {
        match self {
            Need::Permission { .. } => ("◆", theme::AMBER),
            Need::Failed { .. } => ("✕", theme::RUBY),
            Need::Asks { .. } => ("?", theme::AMBER),
            Need::Question(_) => ("?", theme::LAVENDER),
            Need::Ready { .. } => ("↗", theme::EMERALD),
            Need::Quota(low) => ("◔", if low.left < CRITICAL_SHARE { theme::RUBY } else { theme::AMBER }),
        }
    }

    /// What it needs, in two or three words.
    fn line(&self) -> String {
        match self {
            Need::Permission { .. } => "pide permiso".into(),
            Need::Failed { .. } => "se detuvo".into(),
            Need::Asks { .. } => "te pregunta".into(),
            Need::Question(_) => "pregunta".into(),
            Need::Ready { .. } => "rama lista".into(),
            Need::Quota(low) => format!("cuota {}", low.window),
        }
    }

    /// The one fact after the line: what it wants to run, why it stopped, what is asked, what is ready, what is left.
    fn what(&self) -> String {
        match self {
            Need::Permission { tool, detail } => detail.clone().or_else(|| tool.clone()).unwrap_or_default(),
            Need::Failed { why } => why.clone().unwrap_or_else(|| "con error".into()),
            Need::Asks { what } => what.clone().unwrap_or_else(|| "espera tu respuesta".into()),
            Need::Question(asked) => asked.what.clone(),
            Need::Ready { ready, .. } => plural(ready.ahead, "commit", "commits"),
            Need::Quota(low) => format!("queda {} %", low.left),
        }
    }
}

/// One thing that waits for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Item {
    /// Stable while the situation is the same one; a new situation is a new id.
    pub(super) id: String,
    pub(super) need: Need,
    /// Who it is about: an agent (its name and its event source, for the brand) or `None` for AETHER.
    pub(super) agent: Option<(String, Option<String>)>,
    /// Visual identity only; `row` may refer to a parent or be absent for a finished mission.
    pub(super) cloud_profile: Option<&'static str>,
    pub(super) project: Option<String>,
    pub(super) model: Option<String>,
    /// Since when it waits (ms since the epoch), when known.
    pub(super) since: Option<u64>,
    /// The radar line whose terminal `o` opens: the root session of the row that waits.
    pub(super) row: Option<String>,
    /// The host id of that terminal when Aether hosts it: the preview reads its screen, and only then can it be opened.
    pub(super) hosted: Option<String>,
}

/// What the items are read from: the board's radar rows (in the radar's depth-first order), its events and its hosted
/// terminals, and what the chat and the HUD hold. Nothing here queries a process.
pub(super) struct Sources<'a> {
    pub(super) rows: &'a [RadarRow],
    pub(super) events: &'a [AgentEvent],
    pub(super) hosted: &'a [SessionInfo],
    pub(super) question: Option<Asked>,
    pub(super) missions: &'a [MissionNote],
    pub(super) lows: &'a [Low],
}

/// Everything that waits, most urgent first; within one kind, the one that waits longest first.
pub(super) fn items(s: &Sources) -> Vec<Item> {
    let mut items = Vec::new();
    let mut root: Option<&RadarRow> = None;
    for row in s.rows {
        if row.depth == 0 {
            root = Some(row);
        }
        if !tree::needs_user(row) {
            continue;
        }
        let owner = if row.depth == 0 { Some(row) } else { root };
        let hosted = owner.and_then(|owner| s.hosted.iter().find(|h| radar::host_row_id(h) == owner.id)).map(|h| h.id.clone());
        let last = s.events.iter().rev().find(|e| e.session_id == row.id);
        let (need, prefix) = if row.state == "waiting-permission" {
            let asked = s.events.iter().rev().find(|e| e.session_id == row.id && e.kind == EventKind::PermissionRequest);
            (Need::Permission { tool: asked.and_then(|e| e.tool.clone()), detail: asked.and_then(|e| e.detail.as_deref()).map(|d| radar::clean(d, 120)) }, "perm")
        } else if row.state == "waiting-answer" {
            // The question is the session's own last answer that asked, or the question tool it left open.
            let asked = s.events.iter().rev().filter(|e| e.session_id == row.id && crate::assistant::in_session_actor(e).is_none())
                .find(|e| e.asks || (e.kind == EventKind::ToolStart && e.tool.as_deref().is_some_and(crate::model::asks_with_tool)));
            // A message's detail is only its length when capture is off; a tool's detail is what it asks.
            let what = asked.and_then(|e| e.text.as_deref().or(e.detail.as_deref().filter(|_| e.kind == EventKind::ToolStart)));
            (Need::Asks { what: what.map(|what| radar::clean(what, 160)) }, "ask")
        } else {
            let why = last.and_then(|e| e.detail.as_deref().or(e.text.as_deref())).map(|why| radar::clean(why, 160));
            (Need::Failed { why }, "fail")
        };
        let since = last.map(|e| e.ts);
        items.push(Item {
            id: format!("{prefix}:{}:{}", row.id, since.unwrap_or_default()),
            need,
            agent: Some((row.agent.clone(), row.source.clone())),
            cloud_profile: row.cloud_profile,
            project: row.project.clone(),
            model: row.model.clone(),
            since,
            row: owner.map(|owner| owner.id.clone()),
            hosted,
        });
    }
    for mission in s.missions {
        let host = s.hosted.iter().find(|h| !mission.hosted.is_empty() && h.id == mission.hosted);
        let row_id = host.map(radar::host_row_id);
        let row = row_id.as_ref().and_then(|id| s.rows.iter().find(|r| &r.id == id));
        let need = match &mission.outcome {
            MissionOutcome::Failed(why) => {
                // Its session already listed as failed says it once, with the mission's reason.
                if let Some(listed) = items.iter_mut().find(|i| matches!(i.need, Need::Failed { .. }) && i.row.is_some() && i.row == row_id) {
                    listed.need = Need::Failed { why: Some(radar::clean(why, 160)) };
                    continue;
                }
                Need::Failed { why: Some(radar::clean(why, 160)) }
            }
            MissionOutcome::Ready(ready) => Need::Ready { slug: mission.slug.clone(), branch: mission.branch.clone(), ready: ready.clone() },
        };
        items.push(Item {
            id: format!("mission:{}", mission.id),
            need,
            agent: Some(row.map_or_else(|| (agent_key(&mission.label), None), |r| (r.agent.clone(), r.source.clone()))),
            cloud_profile: row.and_then(|r| r.cloud_profile),
            project: Some(crate::assistant::norm(&mission.folder)),
            model: row.and_then(|r| r.model.clone()),
            since: Some(mission.settled_ms),
            row: row_id.filter(|_| host.is_some_and(|h| h.alive)),
            hosted: host.filter(|h| h.alive).map(|h| h.id.clone()),
        });
    }
    if let Some(asked) = &s.question {
        items.push(Item { id: format!("ask:{}", asked.asked_at), since: Some(asked.asked_at), need: Need::Question(asked.clone()), agent: None, cloud_profile: None, project: None, model: None, row: None, hosted: None });
    }
    for low in s.lows {
        items.push(Item {
            id: format!("quota:{}:{}:{}", low.agent, low.window, low.resets_at.unwrap_or_default()),
            need: Need::Quota(low.clone()),
            agent: Some((low.agent.to_owned(), None)),
            cloud_profile: None,
            project: None,
            model: None,
            since: None,
            row: None,
            hosted: None,
        });
    }
    // Stable: a quota keeps the providers' order.
    items.sort_by_key(|item| (item.need.rank(), item.since.unwrap_or(u64::MAX)));
    items
}

/// The agent key a mission's launch label stands for, for its brand (`Claude Code` -> `claude`).
fn agent_key(label: &str) -> String {
    label.split_whitespace().next().unwrap_or(label).to_lowercase()
}

/// An item as the sheet lists it: still pending, or already dealt with on this opening (`done` says how).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) item: Item,
    pub(super) done: Option<String>,
}

/// What a key or a click does in the open sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tray {
    /// One item down (1) or up (-1), wrapping.
    Move(i32),
    /// The item at this position of the list.
    Select(usize),
    /// `o`: open the selected item's terminal.
    Open,
    /// `x`: dismiss the selected item.
    Dismiss,
    /// `u`: take the last dismissal back.
    Undo,
    /// One of the selected item's answers, by its key (`\r` is Enter).
    Answer(char),
    /// Esc, or a click outside the sheet.
    Close,
}

/// The keys of the open sheet (S3). Anything else does nothing under it.
pub(super) fn key(key: KeyEvent) -> Option<Tray> {
    if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
        return None;
    }
    match key.code {
        KeyCode::Esc => Some(Tray::Close),
        KeyCode::Down | KeyCode::Char('j') => Some(Tray::Move(1)),
        KeyCode::Up | KeyCode::Char('k') => Some(Tray::Move(-1)),
        KeyCode::Char('o') => Some(Tray::Open),
        KeyCode::Char('x') => Some(Tray::Dismiss),
        KeyCode::Char('u') => Some(Tray::Undo),
        KeyCode::Enter => Some(Tray::Answer('\r')),
        KeyCode::Char(c @ ('1'..='9' | 's' | 'y' | 'n' | 'R')) => Some(Tray::Answer(c)),
        _ => None,
    }
}

/// The open sheet: which item is selected and what was dealt with since it opened.
#[derive(Clone, Debug, Default)]
pub(super) struct Sheet {
    selected: Option<String>,
    /// Ids dealt with on this opening and what the list says of each.
    done: Vec<(String, String)>,
    /// The dismissals of this opening, newest last: what `u` takes back.
    undo: Vec<String>,
}

/// The Bandeja: the sheet while it is open, and the dismissals of this run.
#[derive(Clone, Debug, Default)]
pub(super) struct Inbox {
    dismissed: VecDeque<String>,
    sheet: Option<Sheet>,
}

impl Inbox {
    pub(super) fn is_open(&self) -> bool {
        self.sheet.is_some()
    }

    /// Opens the sheet with the first pending item selected (S3).
    pub(super) fn open(&mut self, items: Vec<Item>) {
        let mut sheet = Sheet::default();
        sheet.selected = items.iter().find(|item| !self.dismissed.contains(&item.id)).map(|item| item.id.clone());
        self.sheet = Some(sheet);
    }

    /// Navigate only: never answer, dismiss, or silently select an unrelated pending item.
    pub(super) fn open_question_for(&mut self, items: &[Item], hosted: &str) -> bool {
        if hosted.is_empty() { return false; }
        let mut targets = items.iter().filter(|item| {
            item.hosted.as_deref() == Some(hosted)
                && matches!(item.need, Need::Permission { .. } | Need::Asks { .. })
                && !self.dismissed.contains(&item.id)
        });
        let Some(question) = targets.next() else { return false };
        if targets.next().is_some() { return false; }
        self.sheet = Some(Sheet { selected: Some(question.id.clone()), ..Sheet::default() });
        true
    }

    pub(super) fn close(&mut self) {
        self.sheet = None;
    }

    /// The items as the open sheet lists them: the dismissed ones leave, except those dismissed on this opening, which
    /// stay in place as done until it closes.
    pub(super) fn entries(&self, items: Vec<Item>) -> Vec<Entry> {
        let Some(sheet) = &self.sheet else { return Vec::new() };
        items
            .into_iter()
            .filter_map(|item| {
                let done = sheet.done.iter().find(|(id, _)| *id == item.id).map(|(_, said)| said.clone());
                (done.is_some() || !self.dismissed.contains(&item.id)).then_some(Entry { item, done })
            })
            .collect()
    }

    /// The position of the selected entry: the one the sheet selected, or the first pending one once it left.
    pub(super) fn selected(&self, entries: &[Entry]) -> Option<usize> {
        let sheet = self.sheet.as_ref()?;
        sheet
            .selected
            .as_ref()
            .and_then(|id| entries.iter().position(|e| e.item.id == *id))
            .or_else(|| entries.iter().position(|e| e.done.is_none()))
            .or_else(|| (!entries.is_empty()).then_some(0))
    }

    /// Applies a move, a selection, a dismissal or an undo to `entries`; true when what the sheet shows changed.
    /// `Open` and `Close` are the caller's.
    pub(super) fn apply(&mut self, tray: Tray, entries: &[Entry]) -> bool {
        let at = self.selected(entries);
        let Some(sheet) = self.sheet.as_mut() else { return false };
        match tray {
            Tray::Move(step) => {
                let (Some(at), Ok(len)) = (at, i32::try_from(entries.len())) else { return false };
                if len < 2 {
                    return false;
                }
                let next = (i32::try_from(at).unwrap_or(0) + step).rem_euclid(len) as usize;
                sheet.selected = Some(entries[next].item.id.clone());
                true
            }
            Tray::Select(i) => match entries.get(i) {
                Some(entry) if Some(i) != at => {
                    sheet.selected = Some(entry.item.id.clone());
                    true
                }
                _ => false,
            },
            Tray::Dismiss => {
                let Some(at) = at.filter(|&at| entries[at].done.is_none()) else { return false };
                let id = entries[at].item.id.clone();
                sheet.done.push((id.clone(), "descartado".into()));
                sheet.undo.push(id.clone());
                // On to the next pending item, after this one first (S4: «pasa sola al siguiente pendiente»).
                let len = entries.len();
                if let Some(next) = (1..len).map(|step| (at + step) % len).find(|&i| entries[i].done.is_none()) {
                    sheet.selected = Some(entries[next].item.id.clone());
                }
                if self.dismissed.len() == KEPT {
                    self.dismissed.pop_front();
                }
                self.dismissed.push_back(id);
                true
            }
            Tray::Undo => {
                let Some(id) = sheet.undo.pop() else { return false };
                sheet.done.retain(|(done, _)| *done != id);
                self.dismissed.retain(|dismissed| *dismissed != id);
                sheet.selected = Some(id);
                true
            }
            Tray::Open | Tray::Close | Tray::Answer(_) => false,
        }
    }

    /// Marks the selected entry answered (`said` is what the list says of it) and moves on to the next pending one
    /// (S4). An answer has left Aether: it is kept like a dismissal, but `u` cannot take it back.
    pub(super) fn answered(&mut self, entries: &[Entry], said: &str) -> bool {
        let at = self.selected(entries);
        let Some(sheet) = self.sheet.as_mut() else { return false };
        let Some(at) = at.filter(|&at| entries[at].done.is_none()) else { return false };
        let id = entries[at].item.id.clone();
        sheet.done.push((id.clone(), said.to_owned()));
        let len = entries.len();
        if let Some(next) = (1..len).map(|step| (at + step) % len).find(|&i| entries[i].done.is_none()) {
            sheet.selected = Some(entries[next].item.id.clone());
        }
        if self.dismissed.len() == KEPT {
            self.dismissed.pop_front();
        }
        self.dismissed.push_back(id);
        true
    }
}

/// What an answer does (S4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Answer {
    /// Bytes for the hosted terminal, written only while its screen is still the one read (`answer_permission`).
    Keys(&'static [u8]),
    /// AETHER's open question answered with this word, as typing it and Enter would.
    Chat(&'static str),
    /// A command run as if typed (`/restart`, `/merge`): AETHER asks its «sí» before it acts.
    Command(String),
}

/// One answer of an item: its key, its words, what it does and what the list says once it is done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Choice {
    pub(super) key: char,
    pub(super) label: String,
    pub(super) answer: Answer,
    pub(super) said: &'static str,
}

impl Choice {
    fn cap(&self) -> String {
        if self.key == '\r' { "Enter".into() } else { self.key.to_string() }
    }
}

/// Claude Code's permission dialog, as the end of its screen draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Dialog {
    /// The number the «No» option is drawn with (`3` beside «Yes, and don't ask again», `2` without it).
    pub(super) no: char,
}

/// Rows of the screen's end looked at for the dialog, as `aether::screen_prompt` does.
const DIALOG_ROWS: usize = 20;

fn flat(line: &str) -> String {
    line.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect()
}

/// Claude Code's permission dialog at the end of `screen` (S5), the one format answered from here: «Do you want to …?»,
/// then the cursor `❯` on «1. Yes» (Enter takes it), then «N. No, and tell Claude what to do differently (esc)» (Esc
/// takes it). Each of those words is on the screen, so nothing about the program is guessed. Anything else: `None`.
pub(super) fn claude_dialog(screen: &[String]) -> Option<Dialog> {
    let start = screen.len().saturating_sub(DIALOG_ROWS);
    let rows: Vec<String> = screen[start..].iter().map(|row| flat(row)).collect();
    let asked = rows.iter().rposition(|row| row.contains("doyouwantto"))?;
    let yes = asked + 1 + rows[asked + 1..].iter().position(|row| row.contains("1.yes"))?;
    let at = rows[yes].find("1.yes")?;
    let cursor = rows[yes][..at].ends_with('❯');
    let only_yes = !rows[yes][at + "1.yes".len()..].starts_with(',');
    let no_at = yes + 1 + rows[yes + 1..].iter().position(|row| row.contains(".no,andtellclaude"))?;
    let no_row = &rows[no_at];
    let digit = no_row[..no_row.find(".no,andtellclaude")?].chars().last().filter(char::is_ascii_digit)?;
    let others = rows[yes + 1..no_at].iter().all(|row| !row.contains('❯'));
    (cursor && only_yes && others && no_row.contains("(esc)") && digit != '1').then_some(Dialog { no: digit })
}

/// Whether `item` is Claude Code's own session (not Gentle Shell or another program that runs on Claude).
fn claude_code(item: &Item) -> bool {
    exact_agent(item, "claude")
}

/// Whether `item` is the native session of `expected` (not wrapped in another source like Gentle Shell).
fn exact_agent(item: &Item, expected: &str) -> bool {
    matches!(&item.agent, Some((agent, None)) if agent == expected)
}

/// Antigravity's `(y/n)` / `[y/n]` confirmation prompt at the end of `screen`, with no composer below it.
fn yn_dialog(screen: &[String]) -> bool {
    let start = screen.len().saturating_sub(DIALOG_ROWS);
    let rows = crate::pty_wait::after_composer(&screen[start..]);
    let flat_rows: Vec<String> = rows.iter().map(|row| flat(row)).filter(|row| !row.is_empty()).collect();
    if flat_rows.is_empty()
        || flat_rows.iter().any(|row| row.contains("entertoconfirm") || row.contains("entertoselect") || row.contains("1.yes"))
    {
        return false;
    }
    const YN: [&str; 4] = ["(y/n)", "[y/n]", "(yes/no)", "[yes/no]"];
    flat_rows.iter().rev().take(6).any(|row| YN.iter().any(|token| row.contains(token)))
}

/// Codex's permission dialog at the end of `screen`: question header, cursor `›` on `1. Yes…`, and a numbered `No`
/// row backed by Esc (`(esc)` or `esc to cancel`).
fn codex_dialog(screen: &[String]) -> Option<Dialog> {
    let start = screen.len().saturating_sub(DIALOG_ROWS);
    let rows: Vec<String> = crate::pty_wait::after_composer(&screen[start..]).iter().map(|row| flat(row)).collect();
    const ASKS: [&str; 4] = [
        "wouldyouliketorunthefollowingcommand", "wouldyouliketomakethefollowingedits",
        "wouldyouliketograntthesepermissions", "doyouwanttoapprovenetworkaccess",
    ];
    let asked = rows.iter().rposition(|row| ASKS.iter().any(|q| row.contains(q)))?;
    let yes = asked + 1 + rows[asked + 1..].iter().position(|row| row.contains("1.yes"))?;
    let at = rows[yes].find("1.yes")?;
    let cursor = rows[yes][..at].ends_with('›') || rows[yes][..at].ends_with('❯');
    let not_always = !rows[yes][at + "1.yes".len()..].starts_with(",anddon't");
    let no_at = yes + 1 + rows[yes + 1..].iter().position(|row| row.contains(".no,") || row.contains(".no("))?;
    let no_row = &rows[no_at];
    let marker = no_row.find(".no,").or_else(|| no_row.find(".no("))?;
    let digit = no_row[..marker].chars().last().filter(char::is_ascii_digit)?;
    let others = rows[yes + 1..no_at].iter().all(|row| !row.contains('›') && !row.contains('❯'));
    let has_esc = no_row.contains("(esc)") || rows[no_at..].iter().any(|row| row.contains("esctocancel") || row.contains("esctogoback"));
    (cursor && not_always && others && has_esc && digit != '1').then_some(Dialog { no: digit })
}

/// OpenCode's permission modal at the end of `screen`: explicit approval header/option with Deny/Reject and confirm control.
fn opencode_dialog(screen: &[String]) -> bool {
    let start = screen.len().saturating_sub(DIALOG_ROWS);
    let rows: Vec<String> = crate::pty_wait::after_composer(&screen[start..]).iter().map(|row| flat(row)).collect();
    let has_allow = rows.iter().any(|row| row.contains("allowonce") || row.contains("permissionrequired"));
    let has_deny = rows.iter().any(|row| row.contains("deny") || row.contains("reject"));
    let has_confirm = rows.iter().any(|row| row.contains("enterconfirm") || row.contains("entertoconfirm"));
    has_allow && has_deny && has_confirm
}

/// The answers of `item` (S4), the first one lit. `screen` is its hosted terminal's screen as the sheet last read it.
/// A permission has answers only when the screen draws the exact format of that program (`claude_dialog`, `yn_dialog`
/// for Antigravity, `codex_dialog` for Codex, `opencode_dialog` for OpenCode); any other one is answered in its own
/// terminal (`o`).
pub(super) fn choices(item: &Item, screen: Option<&[String]>) -> Vec<Choice> {
    let choice = |key, label: &str, answer, said| Choice { key, label: label.to_owned(), answer, said };
    match &item.need {
        Need::Permission { .. } => match (&item.hosted, screen) {
            (Some(_), Some(screen)) if claude_code(item) => match claude_dialog(screen) {
                Some(dialog) => vec![
                    choice('1', "Sí", Answer::Keys(b"\r"), "respondiste: sí"),
                    choice(dialog.no, "No", Answer::Keys(b"\x1b"), "respondiste: no"),
                ],
                None => Vec::new(),
            },
            (Some(_), Some(screen)) if exact_agent(item, "agy") && yn_dialog(screen) => vec![
                choice('y', "Sí", Answer::Keys(b"y\r"), "respondiste: sí"),
                choice('n', "No", Answer::Keys(b"n\r"), "respondiste: no"),
            ],
            (Some(_), Some(screen)) if exact_agent(item, "codex") => match codex_dialog(screen) {
                Some(dialog) => vec![
                    choice('1', "Sí", Answer::Keys(b"\r"), "respondiste: sí"),
                    choice(dialog.no, "No", Answer::Keys(b"\x1b"), "respondiste: no"),
                ],
                None => Vec::new(),
            },
            (Some(_), Some(screen)) if exact_agent(item, "opencode") && opencode_dialog(screen) => vec![
                choice('1', "Sí", Answer::Keys(b"\r"), "respondiste: sí"),
                choice('n', "No", Answer::Keys(b"\x1b"), "respondiste: no"),
            ],
            _ => Vec::new(),
        },
        Need::Failed { .. } => match &item.hosted {
            Some(id) => vec![choice('R', "reiniciar donde quedó", Answer::Command(format!("restart t-{id}")), "pedido a AETHER: reiniciar")],
            None => Vec::new(),
        },
        Need::Asks { .. } => Vec::new(),
        Need::Question(asked) if asked.danger => vec![choice('n', "no", Answer::Chat("no"), "respondiste: no")],
        Need::Question(_) => vec![choice('s', "sí", Answer::Chat("sí"), "respondiste: sí"), choice('n', "no", Answer::Chat("no"), "respondiste: no")],
        Need::Ready { slug, ready, .. } => vec![choice('\r', &format!("integrar en {}", ready.base), Answer::Command(format!("merge {slug}")), "pedido a AETHER: integrar")],
        Need::Quota(_) => Vec::new(),
    }
}

/// Writes to a hosted terminal only while its screen is the one given (`TerminalClient::write_if_screen`; a fake in
/// the tests).
pub(super) trait ScreenKeys {
    fn write_if_screen(&self, id: &str, data: &[u8], screen: &[String]) -> Result<(), TermError>;
}

impl ScreenKeys for crate::terminal::client::TerminalClient {
    fn write_if_screen(&self, id: &str, data: &[u8], screen: &[String]) -> Result<(), TermError> {
        crate::terminal::client::TerminalClient::write_if_screen(self, id, data, screen)
    }
}

/// What came of a permission's answer key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Sent {
    /// Written: what the list says.
    Answered(&'static str),
    /// Nothing written: the terminal opens instead, and the chat says why.
    Open(&'static str),
}

/// What the chat says when a permission's key opened the terminal instead of answering (S5).
pub(super) const SCREEN_CHANGED: &str = "Su pantalla cambió antes de enviar: no respondí nada. Te abrí su terminal.";
pub(super) const CANNOT_CHECK: &str = "No pude comprobar que la pregunta siguiera en su pantalla: no respondí nada. Te abrí su terminal.";
pub(super) const ANSWER_THERE: &str = "Esa pregunta se responde en su terminal: te la abrí.";

/// Key `key` on a permission item (S5): when `seen` (the hosted terminal's screen the sheet read) draws Claude Code's
/// dialog and `key` is one of its answers, its bytes go to the host, which writes them only while the screen is still
/// exactly `seen`. Anything else writes nothing and says why the terminal opens instead.
pub(super) fn answer_permission(keys: &dyn ScreenKeys, item: &Item, seen: Option<&[String]>, key: char) -> Sent {
    let Some(hosted) = &item.hosted else { return Sent::Open(ANSWER_THERE) };
    let Some(choice) = choices(item, seen).into_iter().find(|c| c.key == key) else { return Sent::Open(ANSWER_THERE) };
    let (Answer::Keys(bytes), Some(seen)) = (&choice.answer, seen) else { return Sent::Open(ANSWER_THERE) };
    match keys.write_if_screen(hosted, bytes, seen) {
        Ok(()) => Sent::Answered(choice.said),
        Err(e) if e.code == "screen_changed" => Sent::Open(SCREEN_CHANGED),
        Err(_) => Sent::Open(CANNOT_CHECK),
    }
}

fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Where the sheet goes on a screen of `area`: centred, as wide and tall as the prototype at most, or the whole screen
/// when that does not leave a sheet of `MIN_W`×`MIN_H` with its margins.
pub(super) fn sheet_area(area: Rect) -> Rect {
    let w = SHEET_W.min(area.width.saturating_sub(2 * MARGIN_X));
    let h = SHEET_H.min(area.height.saturating_sub(2 * MARGIN_Y));
    if w < MIN_W || h < MIN_H {
        return area;
    }
    Rect::new(area.x + (area.width - w) / 2, area.y + (area.height - h) / 2, w, h)
}

/// Where each part of the sheet is drawn, and where a click finds it.
struct Geometry {
    sheet: Rect,
    /// The list's rectangle and the preview's, side by side or stacked on a narrow screen.
    list: Rect,
    preview: Rect,
    /// The row of key hints at the bottom.
    hints: Rect,
}

fn geometry(area: Rect) -> Geometry {
    let sheet = sheet_area(area);
    let inner = Rect::new(sheet.x + 2, sheet.y + 1, sheet.width.saturating_sub(4), sheet.height.saturating_sub(2));
    // A heading row, a row of air, the body, a row of air, the hints.
    let body = Rect::new(inner.x, inner.y + 3, inner.width, inner.height.saturating_sub(5));
    let hints = Rect::new(inner.x + 1, inner.y + inner.height.saturating_sub(1), inner.width.saturating_sub(1), 1);
    let (list, preview) = if body.width >= LIST_W + 30 {
        (Rect::new(body.x, body.y, LIST_W, body.height), Rect::new(body.x + LIST_W + 4, body.y, body.width - LIST_W - 4, body.height))
    } else {
        // Narrow: the list on top (up to three items), the preview under it.
        let list_h = (3 * ITEM_ROWS).min(body.height / 2);
        (Rect::new(body.x, body.y, body.width, list_h), Rect::new(body.x + 1, body.y + list_h + 1, body.width.saturating_sub(1), body.height.saturating_sub(list_h + 1)))
    };
    Geometry { sheet, list, preview, hints }
}

/// The first entry the list shows, so the selected one is always in view.
fn first_shown(list: Rect, selected: Option<usize>) -> usize {
    let room = usize::from((list.height + 1) / ITEM_ROWS).max(1);
    selected.map_or(0, |at| (at + 1).saturating_sub(room))
}

/// The hints drawn at the bottom and the action of each: the keys of S3, `u` only while there is something to undo.
fn hints(pending: bool, undo: bool) -> Vec<(&'static str, &'static str, Option<Tray>)> {
    let mut hints = Vec::new();
    if pending {
        hints.push(("j k", "moverte", None));
        hints.push(("o", "abrir su terminal", Some(Tray::Open)));
        hints.push(("x", "descartar", Some(Tray::Dismiss)));
    }
    if undo {
        hints.push(("u", "deshacer", Some(Tray::Undo)));
    }
    hints
}

/// What a mouse event does on the open sheet, by the geometry the frame was drawn with: a click on a list item selects
/// it, a click on a hint does what its key does, a click outside the sheet closes it, the wheel moves.
pub(super) fn mouse(inbox: &Inbox, area: Rect, entries: &[Entry], event: MouseEvent) -> Option<Tray> {
    let g = geometry(area);
    let at = Position::new(event.column, event.row);
    match event.kind {
        MouseEventKind::ScrollDown => return Some(Tray::Move(1)),
        MouseEventKind::ScrollUp => return Some(Tray::Move(-1)),
        MouseEventKind::Down(crossterm::event::MouseButton::Left) => {}
        _ => return None,
    }
    if !g.sheet.contains(at) {
        return Some(Tray::Close);
    }
    if g.list.contains(at) {
        let first = first_shown(g.list, inbox.selected(entries));
        let i = first + usize::from((at.y - g.list.y) / ITEM_ROWS);
        return ((at.y - g.list.y) % ITEM_ROWS < 2 && i < entries.len()).then_some(Tray::Select(i));
    }
    if at.y == g.hints.y {
        let pending = entries.iter().any(|e| e.done.is_none());
        let undo = inbox.sheet.as_ref().is_some_and(|s| !s.undo.is_empty());
        let mut x = g.hints.x;
        for (key, word, tray) in hints(pending, undo) {
            let w = (key.chars().count() + 1 + word.chars().count()) as u16;
            if (x..x + w).contains(&at.x) {
                return tray;
            }
            x += w + 4;
        }
    }
    None
}

/// What the preview shows of a hosted terminal's screen: its last non-blank lines, at most `SCREEN_LINES`.
pub(super) fn screen_tail(screen: &str) -> Vec<String> {
    let lines: Vec<&str> = screen.lines().map(str::trim_end).collect();
    let end = lines.iter().rposition(|l| !l.trim().is_empty()).map_or(0, |at| at + 1);
    let start = end.saturating_sub(SCREEN_LINES);
    lines[start..end].iter().map(|l| (*l).to_owned()).collect()
}

/// Draws the open sheet over everything already in `frame`: the screen steps back, the sheet takes the light.
/// `screen` is the selected item's terminal screen (the host's rows) as the sheet last read it, when Aether hosts it.
pub(super) fn render(frame: &mut Frame, inbox: &Inbox, entries: &[Entry], screen: Option<&[String]>, now: u64) {
    let area = frame.area();
    let g = geometry(area);
    let buf = frame.buffer_mut();
    super::provider::dim_backdrop(buf, area);
    if g.sheet != area {
        super::provider::cast_shadow(buf, area, g.sheet);
    }
    frame.render_widget(Clear, g.sheet);
    let close = Line::from(vec![Span::raw(" "), Span::styled("Esc", Style::new().fg(theme::NEUTRAL)), Span::styled(" cerrar ", Style::new().fg(theme::MUTED))]).right_aligned();
    let block = Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(theme::FOCUS))
        .title_top(close)
        .style(Style::new().fg(theme::TEXT).bg(theme::SURFACE));
    frame.render_widget(block, g.sheet);
    let pending = entries.iter().filter(|e| e.done.is_none()).count();
    let head = Rect::new(g.sheet.x + 3, g.sheet.y + 2, g.sheet.width.saturating_sub(6), 1);
    let count = match pending {
        0 => theme::pill("nada te espera", theme::NEUTRAL),
        1 => theme::pill("1 te espera", theme::AMBER),
        n => theme::pill(format!("{n} te esperan"), theme::AMBER),
    };
    frame.render_widget(Paragraph::new(Line::from(vec![theme::badge("Bandeja", theme::FOCUS), count])), head);
    let undo = inbox.sheet.as_ref().is_some_and(|s| !s.undo.is_empty());
    if pending == 0 {
        render_empty(frame.buffer_mut(), Rect::new(g.list.x, g.list.y, g.preview.right().saturating_sub(g.list.x), g.list.height.max(g.preview.bottom().saturating_sub(g.list.y))));
    } else {
        let selected = inbox.selected(entries);
        render_list(frame.buffer_mut(), g.list, entries, selected, now);
        if let Some(entry) = selected.and_then(|at| entries.get(at)) {
            render_preview(frame.buffer_mut(), g.preview, entry, screen, now);
        }
    }
    let mut spans = Vec::new();
    for (i, (key, word, _)) in hints(pending > 0, undo).into_iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw("    "));
        }
        spans.push(Span::styled(key, Style::new().fg(theme::CYAN).bg(theme::PILL_BG).add_modifier(Modifier::BOLD)));
        spans.push(Span::styled(format!(" {word}"), Style::new().fg(theme::NEUTRAL)));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), g.hints);
}

/// Writes `spans` from (`x`, `y`) on, clipped at `right`.
fn put(buf: &mut Buffer, x: u16, y: u16, right: u16, spans: &[Span]) -> u16 {
    if y >= buf.area.bottom() || x >= right {
        return x;
    }
    let line = Line::from(spans.to_vec());
    buf.set_line(x, y, &line, right - x).0
}

fn who(item: &Item) -> (String, String, Color) {
    match (&item.agent, &item.need) {
        (_, Need::Quota(low)) => {
            let id = theme::identity(low.agent);
            (id.icon.to_owned(), low.provider.to_owned(), id.color)
        }
        (Some((agent, source)), _) => {
            let id = sprite::portrait(agent, source.as_deref(), item.cloud_profile).who;
            (id.icon.to_owned(), theme::display_name(agent, source.as_deref()).to_owned(), id.color)
        }
        (None, _) => ("✦".into(), "AETHER".into(), theme::LAVENDER),
    }
}

fn age(item: &Item, now: u64) -> Option<String> {
    item.since.map(|since| radar::age_text(now.saturating_sub(since)))
}

/// Two rows an item: the mark, who and how long ago; then what it needs and its one fact. The selected one is lit.
fn render_list(buf: &mut Buffer, list: Rect, entries: &[Entry], selected: Option<usize>, now: u64) {
    let first = first_shown(list, selected);
    for (i, entry) in entries.iter().enumerate().skip(first) {
        let y = list.y + (i - first) as u16 * ITEM_ROWS;
        if y + 1 >= list.bottom() {
            break;
        }
        let right = list.right();
        let (mark, colour) = entry.item.need.mark();
        let (icon, name, brand) = who(&entry.item);
        if selected == Some(i) {
            let selected_bg = theme::mix(theme::CANVAS, colour, 0.14);
            buf.set_style(Rect::new(list.x, y, list.width, 2).intersection(list), Style::new().bg(selected_bg));
            put(buf, list.x, y, right, &[Span::styled("❯", Style::new().fg(if entry.done.is_some() { theme::FAINT } else { colour }).add_modifier(Modifier::BOLD))]);
        }
        if let Some(said) = &entry.done {
            let faint = Style::new().fg(theme::NEUTRAL);
            put(buf, list.x + 2, y, right, &[Span::styled("✓", faint)]);
            put(buf, list.x + 4, y, right, &[Span::styled(format!("{icon} {name}"), faint)]);
            put(buf, list.x + 4, y + 1, right, &[Span::styled(said.clone(), faint)]);
            continue;
        }
        put(buf, list.x + 2, y, right, &[Span::styled(mark, Style::new().fg(colour).add_modifier(Modifier::BOLD))]);
        put(buf, list.x + 4, y, right, &[Span::styled(icon, Style::new().fg(brand))]);
        let age = age(&entry.item, now).unwrap_or_default();
        let room = right.saturating_sub(list.x + 6 + age.chars().count() as u16 + 2);
        put(buf, list.x + 6, y, list.x + 6 + room, &[Span::styled(name, Style::new().fg(brand).add_modifier(Modifier::BOLD))]);
        if !age.is_empty() {
            put(buf, right.saturating_sub(1 + age.chars().count() as u16), y, right, &[Span::styled(age, Style::new().fg(theme::MUTED))]);
        }
        let what = entry.item.need.what();
        let mut second = vec![Span::styled(entry.item.need.line(), Style::new().fg(theme::NEUTRAL))];
        if !what.is_empty() {
            second.push(Span::styled(" · ", Style::new().fg(theme::FAINT)));
            second.push(Span::styled(radar::clean(&what, usize::from(list.width)), Style::new().fg(theme::TEXT)));
        }
        put(buf, list.x + 6, y + 1, right.saturating_sub(1), &second);
    }
}

/// Nothing waits: the planet and three words.
fn render_empty(buf: &mut Buffer, body: Rect) {
    let planet = universe::quiet_planet();
    let w = planet.first().map_or(0, |l| l.width() as u16);
    let x = body.x + body.width.saturating_sub(w) / 2;
    let y = body.y + body.height.saturating_sub(planet.len() as u16 + 3) / 2;
    for (dy, line) in planet.iter().enumerate() {
        put(buf, x, y + dy as u16, body.right(), &line.spans);
    }
    let words = "Nada te espera.";
    put(buf, body.x + body.width.saturating_sub(words.len() as u16) / 2, y + planet.len() as u16 + 1, body.right(), &[Span::styled(words, Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD))]);
}

/// What the user would open a terminal to see (S1): who, then the facts to decide with.
fn render_preview(buf: &mut Buffer, area: Rect, entry: &Entry, screen: Option<&[String]>, now: u64) {
    let item = &entry.item;
    let right = area.right();
    let (icon, name, brand) = who(item);
    let (_, colour) = item.need.mark();
    // The preview is the selected item's confirmation card: its own quiet semantic wash, with all text
    // still drawn from the palette tokens so light themes can recolour the whole card coherently.
    let card = theme::mix(theme::CANVAS, colour, 0.14);
    buf.set_style(area, Style::new().bg(card));
    // The gutter is already reserved in both the stacked and the side-by-side layout.
    if area.x >= buf.area.x + 2 {
        for y in area.y..area.bottom() {
            put(buf, area.x - 2, y, area.x, &[Span::styled("▌ ", Style::new().fg(colour).bg(card))]);
        }
    }
    let muted = Style::new().fg(theme::NEUTRAL);
    let mut y = area.y;
    let when = age(item, now).map(|age| format!(" · hace {age}")).unwrap_or_default();
    match (&item.agent, &item.need) {
        (Some((agent, source)), need) if !matches!(need, Need::Quota(_)) => {
            let portrait = sprite::portrait(agent, source.as_deref(), item.cloud_profile);
            for (dy, line) in portrait.lines().iter().enumerate() {
                put(buf, area.x, y + dy as u16, right, &line.spans);
            }
            let x = area.x + 14;
            put(buf, x, y, right, &[Span::styled(format!("{icon} {name}"), Style::new().fg(brand).add_modifier(Modifier::BOLD))]);
            let project = item.project.as_deref().map(crate::assistant::base_name).unwrap_or("sin proyecto");
            let model = item.model.as_deref().map(|m| format!(" · {}", radar::clean(m, 28))).unwrap_or_default();
            put(buf, x, y + 1, right, &[Span::styled(project.to_owned(), Style::new().fg(theme::NEUTRAL)), Span::styled(model, muted)]);
            put(buf, x, y + 2, right, &[Span::styled(item.need.line(), Style::new().fg(colour)), Span::styled(when, muted)]);
            y += 6;
        }
        (None, _) => {
            for (dy, line) in universe::small_planet().iter().enumerate() {
                put(buf, area.x, y + dy as u16, right, &line.spans);
            }
            let x = area.x + 14;
            put(buf, x, y, right, &[Span::styled(format!("{icon} {name}"), Style::new().fg(brand).add_modifier(Modifier::BOLD))]);
            put(buf, x, y + 1, right, &[Span::styled(item.need.line(), Style::new().fg(colour)), Span::styled(when, muted)]);
            y += 5;
        }
        _ => {
            put(buf, area.x, y, right, &[Span::styled(format!("{icon} {name}"), Style::new().fg(brand).add_modifier(Modifier::BOLD))]);
            put(buf, area.x, y + 1, right, &[Span::styled(item.need.line(), muted)]);
            y += 3;
        }
    }
    if let Some(said) = &entry.done {
        put(buf, area.x, y, right, &[Span::styled("✓ ", Style::new().fg(theme::EMERALD)), Span::styled(said.clone(), Style::new().fg(theme::TEXT))]);
        return;
    }
    let chip = Style::new().fg(theme::CYAN).bg(theme::PILL_BG);
    let width = usize::from(area.width);
    match &item.need {
        Need::Permission { tool, detail } => {
            put(buf, area.x, y, right, &[Span::styled("Quiere ejecutar", muted)]);
            y += 2;
            let what = detail.clone().or_else(|| tool.clone()).unwrap_or_else(|| "una herramienta".into());
            let place = item.project.as_deref().map(|p| format!("  en {}", radar::clean(p, 60))).unwrap_or_default();
            put(buf, area.x, y, right, &[Span::styled(format!(" {} ", radar::clean(&what, width.saturating_sub(4))), chip), Span::styled(place, muted)]);
            y += 2;
            y = render_screen(buf, area, y, item, screen);
            if item.hosted.is_some() && screen.is_some() && choices(item, screen).is_empty() {
                put(buf, area.x, y, right, &[Span::styled("Este formato se responde en su terminal: o la abre.", muted)]);
                y += 1;
            }
        }
        Need::Asks { what } => {
            put(buf, area.x, y, right, &[Span::styled("Te pregunta", muted)]);
            y += 1;
            if let Some(what) = what {
                for line in wrap(what, width) {
                    put(buf, area.x, y, right, &[Span::styled(line, Style::new().fg(theme::TEXT))]);
                    y += 1;
                }
            }
            y += 1;
            y = render_screen(buf, area, y, item, screen);
            if item.hosted.is_some() {
                put(buf, area.x, y, right, &[Span::styled("Se responde en su terminal: o la abre.", muted)]);
                y += 1;
            }
        }
        Need::Failed { why } => {
            put(buf, area.x, y, right, &[Span::styled("Se detuvo", muted)]);
            y += 1;
            if let Some(why) = why {
                for line in wrap(why, width) {
                    put(buf, area.x, y, right, &[Span::styled(line, Style::new().fg(theme::TEXT))]);
                    y += 1;
                }
            }
            y += 1;
            y = render_screen(buf, area, y, item, screen);
        }
        Need::Question(asked) => {
            put(buf, area.x, y, right, &[Span::styled(radar::clean(&asked.title, width), Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD))]);
            y += 2;
            for line in wrap(&asked.what, width) {
                put(buf, area.x, y, right, &[Span::styled(line, Style::new().fg(theme::NEUTRAL))]);
                y += 1;
            }
            y += 1;
            if asked.danger {
                put(buf, area.x, y, right, &[Span::styled("pide la frase de peligro", Style::new().fg(theme::AMBER))]);
                y += 1;
            }
            if asked.expires_at != crate::assistant::actions::NO_DEADLINE {
                let left = asked.expires_at.saturating_sub(now).div_ceil(1000);
                put(buf, area.x, y, right, &[Span::styled(format!("caduca en {left} s"), muted)]);
                y += 1;
            }
        }
        Need::Ready { slug, branch, ready } => {
            put(buf, area.x, y, right, &[Span::styled("Terminó su misión", muted)]);
            put(buf, area.x, y + 1, right, &[Span::styled(radar::clean(slug, width), Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD))]);
            y += 3;
            for file in &ready.files {
                put(buf, area.x, y, right, &[Span::styled(radar::clean(file, width), Style::new().fg(theme::NEUTRAL))]);
                y += 1;
            }
            y += 1;
            put(buf, area.x, y, right, &[Span::styled(radar::clean(branch, 40), Style::new().fg(theme::TEXT)), Span::styled(format!(" · {} sobre {}", plural(ready.ahead, "commit", "commits"), ready.base), muted)]);
            y += 1;
            if ready.behind > 0 {
                put(buf, area.x, y, right, &[Span::styled(format!("{} avanzó {}", ready.base, plural(ready.behind, "commit", "commits")), Style::new().fg(theme::AMBER))]);
                y += 1;
            }
            put(buf, area.x, y, right, &[Span::styled("sus pruebas corren al integrar", muted)]);
            y += 1;
        }
        Need::Quota(low) => {
            const BAR: u16 = 30;
            let filled = (u16::from(low.left) * BAR).div_ceil(100).min(BAR);
            for i in 0..BAR {
                let (symbol, fg) = if i < filled { ("━", colour) } else { ("─", theme::FAINT) };
                put(buf, area.x + i, y, right, &[Span::styled(symbol, Style::new().fg(fg))]);
            }
            put(buf, area.x + BAR + 1, y, right, &[Span::styled(format!("{} %", low.left), Style::new().fg(colour).add_modifier(Modifier::BOLD))]);
            y += 2;
            if let Some(at) = low.resets_at.filter(|at| *at > now) {
                put(buf, area.x, y, right, &[Span::styled("Se renueva en ", muted), Span::styled(super::quota::fmt_in(at - now), Style::new().fg(theme::TEXT))]);
            }
            y += 1;
        }
    }
    render_choices(buf, area, y + 1, &choices(item, screen));
}

/// The answers under the preview, one row each: the key in a cap, the first one lit (S4), and its words. They stay
/// inside the preview: on a short sheet they rise over its last rows.
fn render_choices(buf: &mut Buffer, area: Rect, y: u16, choices: &[Choice]) {
    let rows = choices.len() as u16;
    let y = y.min(area.bottom().saturating_sub(rows));
    for (i, choice) in choices.iter().enumerate() {
        let lit = i == 0;
        let cap = if lit {
            Style::new().fg(theme::SURFACE).bg(theme::FOCUS).add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(theme::TEXT).bg(theme::PILL_BG).add_modifier(Modifier::BOLD)
        };
        let words = Style::new().fg(if lit { theme::TEXT } else { theme::NEUTRAL });
        put(buf, area.x, y + i as u16, area.right(), &[Span::styled(format!(" {} ", choice.cap()), cap), Span::raw(" "), Span::styled(choice.label.clone(), words)]);
    }
}

/// The selected terminal's last lines in a well of the canvas, when Aether hosts it and could read it; otherwise one
/// line saying why there is none. Returns the row after it.
fn render_screen(buf: &mut Buffer, area: Rect, y: u16, item: &Item, screen: Option<&[String]>) -> u16 {
    let muted = Style::new().fg(theme::MUTED);
    let right = area.right();
    match (&item.hosted, screen) {
        (None, _) => {
            put(buf, area.x, y, right, &[Span::styled("Aether solo observa esta sesión: respóndele en su ventana.", muted)]);
            y + 1
        }
        (Some(_), None) => {
            put(buf, area.x, y, right, &[Span::styled("Leyendo su pantalla…", muted)]);
            y + 1
        }
        (Some(_), Some(screen)) => {
            let lines = screen_tail(&screen.join("\n"));
            let rows = lines.len() as u16 + 2;
            let well = Rect::new(area.x, y, area.width, rows).intersection(area);
            buf.set_style(well, Style::new().bg(theme::CANVAS));
            for (dy, line) in lines.iter().enumerate() {
                put(buf, area.x + 2, y + 1 + dy as u16, right.saturating_sub(1), &[Span::styled(radar::clean(line, usize::from(area.width)), Style::new().fg(theme::NEUTRAL))]);
            }
            y + rows + 1
        }
    }
}

/// `text` in lines of at most `width` characters, broken at spaces (a longer word is cut), three lines at most.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(8);
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    if lines.len() > 3 {
        lines.truncate(3);
        lines[2] = radar::clean(&format!("{}…", lines[2]), width);
    }
    lines.into_iter().map(|l| radar::clean(&l, width)).collect()
}

#[cfg(test)]
mod non_claude_tests {
    use super::*;
    use std::cell::RefCell;

    struct CaptureKeys {
        writes: RefCell<Vec<Vec<u8>>>,
    }

    impl ScreenKeys for CaptureKeys {
        fn write_if_screen(&self, _: &str, data: &[u8], _: &[String]) -> Result<(), TermError> {
            self.writes.borrow_mut().push(data.to_vec());
            Ok(())
        }
    }

    fn hosted_perm(agent: &str) -> Item {
        Item {
            id: format!("perm:{agent}"),
            need: Need::Permission { tool: Some("run_command".into()), detail: Some("cargo build".into()) },
            agent: Some((agent.into(), None)),
            cloud_profile: None,
            project: Some("C:\\work\\app".into()),
            model: None,
            since: Some(1_000),
            row: Some(format!("s-{agent}")),
            hosted: Some("h1".into()),
        }
    }

    #[test]
    fn agy_codex_and_opencode_permission_dialogs_expose_strict_inbox_choices() {
        let agy_screen: Vec<String> = include_str!("../../tests/fixtures/pty_wait/agy-approval.txt")
            .lines().map(str::to_owned).collect();
        let agy = hosted_perm("agy");
        let agy_choices = choices(&agy, Some(&agy_screen));
        assert_eq!(
            agy_choices.iter().map(|c| (c.key, c.answer.clone())).collect::<Vec<_>>(),
            [('y', Answer::Keys(b"y\r")), ('n', Answer::Keys(b"n\r"))]
        );
        let keys = CaptureKeys { writes: RefCell::new(vec![]) };
        assert_eq!(key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE)), Some(Tray::Answer('y')));
        assert_eq!(answer_permission(&keys, &agy, Some(&agy_screen), 'y'), Sent::Answered("respondiste: sí"));
        assert_eq!(answer_permission(&keys, &agy, Some(&agy_screen), 'n'), Sent::Answered("respondiste: no"));
        assert_eq!(*keys.writes.borrow(), vec![b"y\r".to_vec(), b"n\r".to_vec()]);
        assert!(choices(&agy, Some(&vec!["Allow this action? (y/n)".into(), "> ".into()])).is_empty());

        let codex_screen: Vec<String> = include_str!("../../tests/fixtures/pty_wait/codex-approval.txt")
            .lines().map(str::to_owned).collect();
        let codex = hosted_perm("codex");
        assert_eq!(
            choices(&codex, Some(&codex_screen)).iter().map(|c| (c.key, c.answer.clone())).collect::<Vec<_>>(),
            [('1', Answer::Keys(b"\r")), ('3', Answer::Keys(b"\x1b"))]
        );

        let opencode_screen = vec![
            "Permission required".into(),
            "  Allow once   Allow always   Deny   enter confirm".into(),
        ];
        let opencode = hosted_perm("opencode");
        assert_eq!(
            choices(&opencode, Some(&opencode_screen)).iter().map(|c| (c.key, c.answer.clone())).collect::<Vec<_>>(),
            [('1', Answer::Keys(b"\r")), ('n', Answer::Keys(b"\x1b"))]
        );
        assert!(
            choices(&opencode, Some(&vec!["Permission required".into(), "Deny".into()])).is_empty(),
            "OpenCode dialog must require explicit enter confirm control"
        );
    }
}
