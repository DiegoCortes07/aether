//! Standalone AETHER terminal client (T7a/T7b/T8a): terminal guard, key state machine, panel layout and
//! the observer connection (`observer`: launch-or-join, mirror into local stores, never capture).
//! The HUD line shows the observer status word; the panels (T8c) show the radar, the detail and the AETHER panel of the
//! events the session mirrored, and say «sin lectura» while there is nothing to read. The AETHER panel (T16c, S22) is its own
//! chat view: `universe` (night sky and figure), `chat` (the conversation, the turn thread, cancel and quit rules).
//! Without a chat (`run_loop_with`, the tests of the other panels) it stays the empty «sin lectura» shell.
//!
//! Text of the agents (S22): the detail panel (`detail`: a header and four windows over the selected session) is the only
//! place `text` is drawn, and it draws two things. The last message the session said (`last`, its Mensaje window): from
//! the events already mirrored (no read, no request), found for the selected row alone inside `Board::rebuild`, stripped
//! of escape sequences and control characters before it reaches the terminal. And the task of a sub-agent (its
//! Subagentes window): the brief its parent gave it, exactly what AETHER's `agent_status` reports as its objective
//! (`aether::agents::observed`), one line, capped and with credentials redacted by the engine. For a child session that
//! brief is its first prompt; what the user typed to a session of their own is never shown. `detail` (never prompt
//! text, model.rs) is what every other line carries.

mod assistant;
pub(crate) use assistant::{night_worker, orders_worker};
mod away;
mod balance;
mod changes;
mod chat;
mod answer_actions;
pub(crate) mod attachments;
mod composer;
mod composer_controls;
mod inspector;
mod clipboard;
mod commands;
mod designs;
mod detail;
mod coordinator;
mod finished;
mod guard;
mod handoff;
mod help;
mod inbox;
mod interface;
mod hud;
mod keybar;
mod keys;
mod last;
mod layout;
mod live_test_view;
mod live_terminal;
mod legend;
mod mouse;
mod nick;
mod picker;
mod prompts;
mod provider;
mod secret;
mod select;
mod selection;
mod settings;
mod shortcuts;
mod quota;
mod mention;
mod motion;
mod mission_stages;
mod radar;
pub(crate) mod shell;
mod search;
mod roster;
mod scene;
pub(crate) mod visual_capture;
mod sprite;
mod theme;
mod terminal_view;
mod tree;
mod universe;
mod observer;
mod root;
#[cfg(test)]
mod e2e;
#[cfg(test)]
mod perf;
#[cfg(test)]
mod preview;
#[cfg(test)]
mod tests;

use crate::model::AgentEvent;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, MouseButton, MouseEventKind};
use ratatui::backend::{Backend, CrosstermBackend};
use ratatui::layout::{Alignment, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Wrap};
use ratatui::{Frame, Terminal};
use chat::{Panel, Submit};
use std::collections::{HashSet, VecDeque};
use std::io::{self, IsTerminal};
use std::sync::Arc;
use std::time::Duration;

use guard::{Console, Guard};
use keys::{Action, Focus, Modal, State};
use provider::Picker;
use hud::HudModel;
use quota::Quota;
#[cfg(test)]
use layout::{layout, layout_for};
use layout::Screen;
use radar::{Coverage, Selection};

const NOT_INTERACTIVE: &str = "aether-tui needs an interactive terminal";
/// What a copy or a paste of the terminal says when the system clipboard does not answer (tui-five-adjustments S5).
const COPY_FAILED: &str = "No se pudo copiar al portapapeles.";
const PASTE_FAILED: &str = clipboard::READ_FAILED;
/// A paste where there is no system clipboard at all (a Unix session with no Wayland or X11 tool): not a failure of a read.
const NO_CLIPBOARD: &str = "No hay portapapeles del sistema aquí; pega con el atajo de tu terminal.";
/// Alt+V on a clipboard with neither an image nor text (terminal-manager S3).
const NOTHING_TO_PASTE: &str = "El portapapeles no tiene ninguna imagen ni texto que pegar.";
/// A `/copy` (or `y`, `Y`) of a text with nothing but blanks.
const COPY_EMPTY: &str = "No hay texto que copiar; no se copió nada.";
/// `Ctrl+B y` on a pane that shows no text.
const PANE_EMPTY: &str = "La terminal no muestra texto; no se copió nada.";
const RESTORE_FAILED: &str = "aether-tui could not restore the terminal";
/// How long the loop waits for a key before it checks whether the HUD text changed (status moves without input).
const TICK: Duration = Duration::from_millis(250);

/// `--observer-stop [--data-root <root>]` (dispatched by `dispatch_helper`): without `--data-root` it stops the observer of
/// the shared data root, the one the TUI joins.
/// The radar's rows for `rows` at `now`, as (id, depth): what other modules' tests check the radar draws.
#[cfg(test)]
pub(crate) fn radar_rows_for_test(rows: &[crate::assistant::SessionRow], now: u64) -> Vec<(String, usize)> {
    radar::radar_rows(rows, now, radar::Coverage::Live).rows.into_iter().map(|r| (r.id, r.depth)).collect()
}

pub(crate) fn observer_stop(args: &[std::ffi::OsString]) -> i32 {
    crate::observer::cli::stop_main(args, || root::data_root().ok())
}

/// `aether-tui --setup` (dispatched by `dispatch_helper`): the guided setup on the plain console, then, if the user says so,
/// the TUI.
pub(crate) fn setup(args: &[std::ffi::OsString]) -> i32 {
    commands::setup_console::main(args)
}

/// `aether-tui --agy-quota [status|install|uninstall|refresh]` (dispatched by `dispatch_helper`): the Antigravity quota
/// reading on the plain console.
pub(crate) fn agy_quota(args: &[std::ffi::OsString]) -> i32 {
    commands::setup_console::agy_quota(args)
}

/// Exit codes: 0 quit by the user, 1 terminal/IO failure, unresolved data root or failed terminal restore, 2 not attached to an interactive terminal.
pub(crate) fn run() -> i32 {
    if !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        // Decided before any terminal state is touched (and before any observer is launched), so tests and CI never hang or get escape codes.
        eprintln!("{NOT_INTERACTIVE}");
        return 2;
    }
    // The observer is launched or joined BEFORE the alternate screen (see `observer`), so its notice and any failure land on the normal screen.
    let data_root = match root::data_root() {
        Ok(root) => root,
        Err(e) => {
            eprintln!("aether-tui: {e}");
            return 1;
        }
    };
    let session = observer::with_wait_notice(observer::WAIT_NOTICE_AFTER, || eprintln!("{}", observer::WAIT_NOTICE), || observer::start_real(&data_root));
    // Read `tui-settings.json` once for all startup loaders instead of 5 separate file opens and JSON parses.
    settings::with_read_batch(|| {
        // The theme the user chose last time (terminal-manager S12); the default when none was saved or the file is unreadable.
        theme::load_saved();
        // The planet's heart and name, each only when the settings file turns it on (planet-ornaments).
        universe::load_saved();
        // The interface chosen last time (bandeja-riel-orbita S7): «Riel · Órbita» unless the settings file says «clásica».
        interface::load_saved();
        layout::columns::load_saved();
        // The quotas taken off the board last time (`/cuotas`); every one shows when the settings name none.
        quota::shown::load_saved();
    });
    // «Mientras no estabas» asks the observer of this data root (bandeja-riel-orbita S15).
    away::install(crate::observer::cli::label(&data_root));
    let crash_log = guard::default_crash_log(data_root.as_path());
    // The CLI engines start this executable as their tool relay: a copy outlives a build folder someone deletes meanwhile.
    std::thread::spawn(move || crate::aether::native_turn::keep_bridge_copy(data_root.as_path()));
    let guard = match Guard::enter_logged(Console, crash_log.clone()) {
        Ok(g) => g,
        Err(e) => {
            guard::write_crash_log(&crash_log, "enter-failed", &e.to_string());
            eprintln!("aether-tui: {e}");
            eprintln!("aether-tui: registro del fallo en {}", crash_log.display());
            guard::wait_for_error_ack();
            return 1; // the session drops here and joins its workers
        }
    };
    let body = |session: &mut Session| {
        // Built before the first frame, inside the guard: opening the database and the providers is quick and prints nothing.
        let parts = Stop::chat_parts(&*session);
        let hidden = parts.as_ref().map(|p| p.store.hidden()).unwrap_or_default();
        let terminals = assistant::HostTerminals::system();
        let terminals = match parts { Some(p) => terminals.with_store(p.store), None => terminals };
        let mut panel = chat_panel(&*session).observe_host_with(std::sync::Arc::new(terminals), hidden);
        // First run: one quiet note suggesting `/setup` while no engine can answer; it never blocks the radar or quitting.
        panel.offer_setup_once();
        let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
        coordinator::start();
        // The panel is dropped (a running turn cancelled and joined, bounded) before `shutdown` restores the terminal.
        run_loop_chat(&mut terminal, next_event, || Stop::hud(&*session), |last| Stop::mirror(&*session, last), Some(panel), key_saved, || {})
    };
    // The terminal is restored before anything is printed, so messages land on the normal screen.
    match shutdown(session, guard, body) {
        Exit::Quit => 0,
        Exit::Failed(e) => {
            guard::write_crash_log(&crash_log, "fatal-error", &e.to_string());
            eprintln!("aether-tui: {e}");
            eprintln!("aether-tui: registro del fallo en {}", crash_log.display());
            guard::wait_for_error_ack();
            1
        }
        Exit::RestoreFailed(body_err) => {
            if let Some(e) = &body_err {
                guard::write_crash_log(&crash_log, "fatal-error-and-restore-failed", &format!("{e}; {RESTORE_FAILED}"));
                eprintln!("aether-tui: {e}");
            } else {
                guard::write_crash_log(&crash_log, "restore-failed", RESTORE_FAILED);
            }
            eprintln!("{RESTORE_FAILED}");
            eprintln!("aether-tui: registro del fallo en {}", crash_log.display());
            guard::wait_for_error_ack();
            1
        }
    }
}

pub(crate) fn run_live_test_target() -> i32 {
    live_test_view::run_target()
}

/// What `shutdown` needs from the observer session.
trait Stop {
    /// Ends the session's workers (bounded); true when they ended cleanly.
    fn stop(&mut self) -> bool;
    /// Status word for the HUD tick; `None` reads «sin lectura».
    fn hud(&self) -> Option<HudModel>;
    /// What the panels read; the events come only when `last` is not the current change key (no clone otherwise).
    fn mirror(&self, _last: Option<&FeedKey>) -> Option<Mirror> { None }
    /// What the AETHER chat is built from (the mirrored stores); `None` until the session offers them.
    fn chat_parts(&self) -> Option<assistant::Parts> { None }
    /// The observer's feed coverage for the chat; `None` reads «sin datos».
    fn chat_feed(&self) -> Option<crate::agent_feed::worker::CoverageSnapshot> { None }
}

/// Tells the chat about fresh root declarations and observed pauses, named as the radar names the sessions.
fn say_finished(panel: &mut Panel, news: Vec<finished::News>) {
    for n in news {
        // The list of the orders already shows how the agents of one are doing, and the order says how it ends.
        if n.project.as_deref().is_some_and(|folder| panel.an_order_works_in(folder)) { continue; }
        let who = theme::display_name(&n.agent, n.source.as_deref());
        let project = n.project.as_deref().map(|p| radar::clean(crate::assistant::base_name(p), 40)).unwrap_or_default();
        match n.outcome {
            finished::Outcome::Declared => panel.note_done(who, &project),
            finished::Outcome::Paused(waits) => panel.note_paused(who, &project, &waits.words()),
        }
    }
}

/// Tells the chat what happened while the user was away, once the observer answered (`tui::away`, bandeja-riel-orbita
/// S15): only with «Riel · Órbita», and only when there is something to tell. Who waits now comes from the radar's root
/// rows waiting for a permission. True when the chat got the message.
fn say_away(panel: &mut Panel, watch: &mut away::Watch, board: &Board) -> bool {
    let Some((_, report)) = watch.take() else { return false };
    if !interface::rail() {
        return false;
    }
    let now = crate::collector::now_ms();
    let waiting: Vec<away::Waiting> = board
        .rows
        .iter()
        .filter(|row| row.depth == 0 && matches!(row.state, "waiting-permission" | "waiting-answer"))
        .map(|row| away::Waiting {
            who: theme::display_name(&row.agent, row.source.as_deref()).to_owned(),
            folder: row.project.as_deref().map(|p| radar::clean(crate::assistant::base_name(p), 40)).unwrap_or_default(),
            since: now.saturating_sub(row.age_ms),
        })
        .collect();
    let Some(body) = away::message(&report, &waiting, now, |agent| theme::display_name(agent, None).to_owned()) else { return false };
    panel.note_away(body);
    true
}

/// The chat of the AETHER panel: the real assembly over the shared data root, or the fixed reason it is not there
/// (no database, unreadable database, no session data). The rest of the terminal works either way.
fn chat_panel(session: &impl Stop) -> Panel {
    if let (Ok(root), Some(parts)) = (root::data_root(), session.chat_parts()) {
        return assistant::open_with_feed(&root, parts, session.chat_feed()).map_or_else(Panel::unavailable, |chat| {
            // Open the panel BEFORE spawning CLI prewarm so `enable_launch_selection()`, `set_console_events()`,
            // and `show_current()` have already configured `aether.default_native_system(engine)` to match Turn 1.
            let panel = Panel::open(chat);
            panel.prewarm_active_cli();
            panel
        });
    }
    let _ = session;
    Panel::no_session()
}

impl Stop for observer::Session {
    fn stop(&mut self) -> bool { observer::Session::stop(self) }
    // Only the observer view is read here, never the stores: this runs every 250 ms.
    fn hud(&self) -> Option<HudModel> { Some(observer::Session::hud(self)) }
    fn mirror(&self, last: Option<&FeedKey>) -> Option<Mirror> { Some(observer::Session::mirror(self, last)) }
    fn chat_parts(&self) -> Option<assistant::Parts> { Some(observer::Session::chat_parts(self)) }
    fn chat_feed(&self) -> Option<crate::agent_feed::worker::CoverageSnapshot> { Some(observer::Session::chat_feed(self)) }
}

type Session = observer::Session;

/// Runs `body` with the session, stops the session (joins its workers) and only THEN restores the
/// terminal through `finish`, so no worker thread can write after the terminal is back. The session is
/// taken by value: it cannot outlive this call (no leak through the public path), and if `body`
/// panics the session's `Drop` still stops it during the unwind.
fn shutdown<S: Stop, T: guard::Term + Send + 'static>(
    session: S,
    guard: Guard<T>,
    body: impl FnOnce(&mut S) -> io::Result<()>,
) -> Exit {
    let mut session = session;
    finish(guard, || {
        let result = body(&mut session);
        session.stop();
        result
    })
}

/// How a guarded session ended.
#[derive(Debug)]
pub(crate) enum Exit {
    Quit,
    Failed(io::Error),
    /// The terminal could not be put back; retains the root body error when `body` also failed.
    RestoreFailed(Option<io::Error>),
}

/// Runs `body`, then restores the terminal explicitly so a failed restore is reported instead of
/// swallowed by `Drop` (which stays as the safety net for panics and early returns).
fn finish<T: guard::Term + Send + 'static>(mut guard: Guard<T>, body: impl FnOnce() -> io::Result<()>) -> Exit {
    let result = body();
    if guard.restore().is_err() {
        return Exit::RestoreFailed(result.err());
    }
    match result {
        Ok(()) => Exit::Quit,
        Err(e) => Exit::Failed(e),
    }
}

/// Waits up to `wait` for an event: `None` is an idle tick (or, with a zero wait, an empty queue), not an event.
fn next_event(wait: Duration) -> io::Result<Option<Event>> {
    guard::keep_capture();
    if event::poll(wait)? { event::read().map(Some) } else { Ok(None) }
}

/// Change key of the mirrored events: events applied, store resets and retention losses of the mirror report.
type FeedKey = [u64; 3];

/// What the panels need from the session on one tick.
struct Mirror {
    key: FeedKey,
    coverage: Coverage,
    /// Minutes to add to UTC for the local clock.
    offset_min: i32,
    /// `Some` only when `key` differs from the one the caller already holds.
    events: Option<Vec<AgentEvent>>,
}

/// The text of the panels, ready to draw.
#[derive(Debug, Default, PartialEq, Eq)]
struct Content {
    /// Source identity of the selected terminal, not a title or a project-name guess.
    selected_host: Option<String>,
    header: Option<String>,
    radar: Vec<String>,
    selected: Option<usize>,
    /// The facts of the selected line as text (`radar::detail` for a session, the project summary for a header).
    detail: Vec<String>,
    /// What the render layer styles (S19, S20): the radar tree lines (same order as `radar`).
    tree: Vec<tree::TreeLine>,
    /// How far the mission of each session with one has come, by the id of its row.
    stages: Vec<(String, roster::Stage)>,
    /// What the detail panel shows of the selected session (detail windows): its header, its sub-agents, its activity,
    /// its files and the last thing it said (S22); `None` while a project header is selected, or nothing is.
    session: Option<detail::Model>,
    /// Where the user is inside the detail panel: the open window, its cursor and its scroll. Kept while a project
    /// header is selected (the window is suspended, not closed), although nothing of it is drawn then.
    nav: detail::Nav,
    /// What the telemetry bar says about the radar: every listed row counts, a folded project included.
    stats: hud::Stats,
    /// The radar filter on screen (terminal-manager S8), while there is one.
    filter: Option<FilterView>,
    /// A board built this content: an empty radar then means that no session is active (tui-remodel S5), not that
    /// nothing was read.
    observed: bool,
    /// Stable orbital positions, shared by the drawing and its click targets.
    travel: universe::orbit::Travel,
    /// The current chat frame for live progress and ambient scenery, independent of agent positions.
    phase: Option<u64>,
}

/// What the radar says about its filter (terminal-manager S8): the query, and how many root sessions of the radar's
/// `total` it leaves `shown`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct FilterView {
    query: String,
    shown: usize,
    total: usize,
}

impl Content {
    /// Whether a window of the detail panel is on screen: one is open and there is a session to show it for.
    fn window_open(&self) -> bool {
        self.session.is_some() && self.nav.pane.is_some()
    }

    /// Whether the floating detail of «Riel · Órbita» is on screen: one of its windows is open, or `o` holds its
    /// overview, and there is a session to show it for.
    fn sheet_open(&self) -> bool {
        self.session.is_some() && (self.nav.pane.is_some() || self.nav.overview)
    }

    /// Whether `other` draws the same screen. `tree` also carries the raw ages, which move without the text
    /// moving («<1 min» stays «<1 min»), so they are compared through the text and the identity instead.
    /// A completion mark can change while the radar text still says «en reposo».
    fn same_screen(&self, other: &Content) -> bool {
        let identity = |c: &Content| c.tree.iter().map(|l| match l {
            tree::TreeLine::Session { row, .. } => (row.source.clone(), row.depth, row.role.clone(), row.unread, row.done, row.alias.clone(), row.nick.clone(), row.task.clone()),
            tree::TreeLine::Header { .. } => (None, 0, None, false, false, None, None, None),
        }).collect::<Vec<_>>();
        self.header == other.header
            && self.filter == other.filter
            && self.radar == other.radar
            && self.selected == other.selected
            && self.detail == other.detail
            && self.session == other.session
            && self.nav == other.nav
            && self.stats == other.stats
            && self.stages == other.stages
            && identity(self) == identity(other)
    }
}

/// Ages move without events, so the panels are rebuilt from the cached events at least this often (ms).
const AGE_BUCKET_MS: u64 = 10_000;

struct SessionNick {
    group: String,
    name: String,
    /// A provisional first-prompt name can be replaced when this mission is recorded.
    awaiting_brief: Option<String>,
}

/// Cached per-session detail models and subagent role maps for one `(events Arc, now_sec, coverage, offset_min)` snapshot.
#[derive(Default)]
struct DetailCache {
    events: Option<Arc<Vec<AgentEvent>>>,
    now_sec: u64,
    coverage: Option<Coverage>,
    offset_min: i32,
    models: std::collections::HashMap<String, Option<detail::Model>>,
    roles: std::collections::HashMap<String, Option<std::collections::HashMap<String, String>>>,
}

impl DetailCache {
    fn prepare(&mut self, events: &Arc<Vec<AgentEvent>>, now: u64, coverage: Coverage, offset_min: i32) {
        let now_sec = now / 1_000;
        let same = self.events.as_ref().is_some_and(|e| Arc::ptr_eq(e, events))
            && self.now_sec == now_sec
            && self.coverage == Some(coverage)
            && self.offset_min == offset_min;
        if !same {
            self.models.clear();
            self.roles.clear();
            self.events = Some(Arc::clone(events));
            self.now_sec = now_sec;
            self.coverage = Some(coverage);
            self.offset_min = offset_min;
        }
    }

    fn clear(&mut self) {
        self.events = None;
        self.models.clear();
        self.roles.clear();
    }
}

/// TTL for cached `workspace::worktree_project` disk checks in `Board::rebuild_from`.
const WORKTREE_LINK_TTL: Duration = Duration::from_secs(60);

fn collect_sub_roles(subs: &[detail::Sub], out: &mut std::collections::HashMap<String, String>) {
    for sub in subs {
        out.insert(sub.key.clone(), sub.role.clone());
        collect_sub_roles(&sub.subs, out);
    }
}

/// The panels' state: the cached events, the selection and the text built from them. Rebuilt only when the mirror's
/// change key or coverage moved, a key changed the selection, or the age bucket turned; never clones the store.
#[derive(Default)]
struct Board {
    /// Shared with the file scan so opening Changes never copies the entire radar on a keypress.
    events: Arc<Vec<AgentEvent>>,
    /// The `Arc<Vec<AgentEvent>>` snapshot that `session_rows` was projected from; non-event rebuilds reuse `session_rows`.
    session_rows_events: Option<Arc<Vec<AgentEvent>>>,
    /// Per-session `detail::Model` and subagent role cache for unchanged event snapshots.
    detail_cache: DetailCache,
    /// Cached `workspace::worktree_project` disk lookups keyed by path, avoiding repeated `.git` reads on rebuild.
    worktree_links: std::collections::HashMap<String, (std::time::Instant, Option<String>)>,
    /// Bounded, trusted display associations from this chat engine's remembered missions.
    mission_groups: Vec<(String, String)>,
    /// Mission aliases plus verified local links for this radar snapshot only.
    project_groups: Vec<(String, String)>,
    /// The last unfiltered order, so activity does not move projects or families.
    order: tree::order::Order,
    mission_briefs: Vec<crate::persistence::MissionBrief>,
    mission_comparisons: Vec<crate::persistence::missions::MissionComparison>,
    /// Display-only checkpoints and current cards, keyed by original terminal.
    stages: mission_stages::Sources,
    stage_updates: Option<crate::persistence::missions::StageUpdates>,
    screen_waits: Vec<crate::aether::live_wait::Signal>,
    hosted: Vec<crate::terminal::protocol::SessionInfo>,
    /// The live terminals in radar order, rebuilt only when the radar or host snapshot changes.
    switchable: Vec<crate::terminal::protocol::SessionInfo>,
    host_current: bool,
    host_known: bool,
    host_seen: Option<std::time::Instant>,
    key: Option<FeedKey>,
    coverage: Option<Coverage>,
    offset_min: i32,
    bucket: u64,
    selection: Selection,
    /// Header ids of the folded project groups (S20).
    collapsed: HashSet<String>,
    /// The id of every displayed tree line, in order.
    ids: Vec<String>,
    /// Every row the radar listed at the last rebuild, the ones a folded project hides included: what `!` looks through
    /// (tui-constelacion S8), since a line that needs the user may not be displayed.
    rows: Vec<radar::RadarRow>,
    /// Session rows from the last source rebuild; selection-only updates reuse them without rescanning the event log.
    session_rows: Vec<crate::assistant::SessionRow>,
    /// The windows of the detail panel (S2): which one is open and where the user is in it.
    nav: detail::Nav,
    /// The session `nav`'s cursor and scroll belong to: another one selected makes them start again.
    nav_of: Option<String>,
    content: Option<Content>,
    /// The radar filter (terminal-manager S8): the query the key machine holds; a blank one is no filter.
    filter: String,
    /// The activity of every root session on the radar the last time it was seen (its last event and its state), and
    /// the ones whose activity moved since the user last selected them or had their terminal open (terminal-manager S8).
    seen: std::collections::HashMap<String, (u64, &'static str)>,
    unread: HashSet<String>,
    /// The root sessions that just finished a task: a check on the radar and one line in the chat (`finished`).
    finished: finished::Tracker,
    /// The host id of the terminal attached in a pane: the user is looking at it, so it is never unread.
    watching: Option<String>,
    /// The window `n` opened over the radar (terminal-manager S8), while it is open: it takes every key.
    manage: Option<picker::Manage>,
    /// The Bandeja (`tui::inbox`, bandeja S1–S3): its sheet while it is open, and what was dismissed in this run.
    inbox: inbox::Inbox,
    /// «Cambios» (`tui::changes`): the files agents modified and the line editor, while it is open.
    changes: changes::Changes,
    /// The selected Bandeja item's hosted terminal, read in solo-lectura (`live_terminal::Watch`), and the screen it
    /// showed on the last frame.
    inbox_screen: Option<(String, live_terminal::Watch, String)>,
    /// The programs `n` offers; `None` reads them from the environment the way the host does (`protocol::programs`).
    programs: Option<Vec<crate::terminal::protocol::ProgramInfo>>,
    /// The files `@` offers, listed per folder off the UI thread (terminal-manager S14; a test hands its own lister).
    mention_files: mention::Files,
    /// The names this computer gives the hosted terminals (`/alias`, `r`), by host id, as `tui-settings.json` keeps them.
    aliases: settings::Aliases,
    /// Names stay reserved for the run, even after a root session leaves. Only a handoff still waiting for
    /// its brief can trade its first-prompt fallback for a mission name.
    nicks: std::collections::HashMap<String, SessionNick>,
    /// Where the animations take their time from (`motion.rs`): live for the user, still by default.
    motion: motion::Clock,
    /// The animation frame on screen, carried into every content the board builds.
    phase: Option<u64>,
    /// Keep each visible session in its assigned place across radar updates.
    travel: universe::orbit::Travel,
}

impl Board {
    fn sync_hosted(&mut self, mut hosted: Vec<crate::terminal::protocol::SessionInfo>, now: u64) -> bool {
        // A cloud row belongs to the run, not to an exited SSH process. Match
        // reconcile_hosted so every lookup by row id reaches the live view.
        hosted.retain(|s| s.alive || s.program != crate::terminal::protocol::PROGRAM_CLOUD);
        self.host_seen = Some(std::time::Instant::now());
        self.host_known = true;
        let recovered = !self.host_current;
        self.host_current = true;
        // The host reports time since last output every 250 ms. Keep the fresh sample, but the
        // radar does not display that clock: it must not regroup the entire event feed on its own.
        for (old, new) in self.hosted.iter_mut().zip(&hosted) {
            if old.id == new.id { old.idle_ms = new.idle_ms; }
        }
        if self.hosted == hosted {
            for cached in &mut self.switchable {
                if let Some(fresh) = hosted.iter().find(|h| h.id == cached.id) { cached.idle_ms = fresh.idle_ms; }
            }
            return recovered && self.rebuild(now);
        }
        // A feed link changes the display id, not the terminal the user selected.
        let selected = self.selected_terminal().map(|s| s.id.clone());
        self.hosted = hosted;
        if let Some(s) = selected.and_then(|id| self.hosted.iter().find(|s| s.id == id)) {
            let id = radar::host_row_id(s);
            self.selection.select_id(&id, &[id.clone()]);
        }
        self.rebuild(now)
    }

    fn host_unavailable(&mut self, now: u64) -> bool {
        if !self.host_current && self.host_known { return false; }
        self.host_known = true;
        self.host_current = false;
        self.rebuild(now)
    }

    /// T2 target metadata only: selecting a row does not attach to or alter its terminal.
    /// The first prompt the events of session `id` captured: what it was typed first, when capture kept it.
    fn first_prompt(&self, id: &str) -> Option<&str> {
        self.events.iter().filter(|e| e.session_id == id && e.kind == crate::model::Kind::Prompt)
            .find_map(|e| e.text.as_deref().or(e.detail.as_deref()).filter(|t| !t.trim().is_empty()))
    }

    fn selected_terminal(&self) -> Option<&crate::terminal::protocol::SessionInfo> {
        let id = self.selected_session()?;
        self.hosted.iter().find(|s| radar::host_row_id(s) == id)
    }

    /// A job can be on the radar before it has a hosted view. Use the exact same
    /// identity for its terminal and handoff, even when two agents have the same name.
    fn selected_cloud_tab(&self) -> Option<crate::aether::compute::CloudTab> {
        let id = self.selected_session()?;
        let row = self.rows.iter().find(|row| row.id == id)?;
        let (run, agent, machine) = if let Some(source) = row.source.as_deref() {
            radar::cloud_identity(id, source)?
        } else {
            // Before the first activity event the only identity is the linked host terminal.
            let host = self.selected_terminal()?;
            radar::cloud_host(host)?;
            let (agent, machine) = host.title.split_once(" @")?;
            (id.strip_prefix("cloud-")?, agent, machine)
        };
        Some(crate::aether::compute::CloudTab {
            agent: agent.into(), machine: machine.into(), root: self.row_folder(row)?.into(), run: run.into(),
        })
    }

    fn open_cloud_row(&mut self, panel: &mut Panel) {
        let Some(tab) = self.selected_cloud_tab() else { return panel.tell(no_terminal()); };
        match panel.cloud_picker(Some(tab.clone())) {
            Ok(reply) => self.manage = Some(picker::Manage::New(picker::Launcher::opening(tab, reply))),
            Err(why) => panel.tell(why),
        }
    }

    fn sync_missions(&mut self, panel: Option<&Panel>, now: u64) -> bool {
        self.stage_updates = panel.and_then(Panel::stage_updates);
        let mut hosted = match panel.and_then(Panel::hosted_snapshot) {
            Some((at, Ok(mut sessions))) if at.elapsed() < std::time::Duration::from_secs(2) => {
                // The worker filtered this listing when it took it. A hide or /clear may have happened since then;
                // do not let a queued pre-hide listing reinsert a row the user just removed.
                if let Some(hidden) = panel.and_then(Panel::live_hidden) {
                    sessions.retain(|s| !hidden.flags_terminal(s));
                }
                let changed = self.sync_hosted(sessions, now);
                self.host_seen = Some(at);
                changed
            },
            Some(_) => self.host_unavailable(now),
            None => false,
        };
        // A stalled request is not evidence that the last process is still alive.
        if self.host_seen.is_some_and(|at| at.elapsed() >= std::time::Duration::from_secs(2)) {
            hosted |= self.host_unavailable(now);
        }
        let groups = panel.map_or_else(Vec::new, Panel::mission_project_groups);
        let (briefs, saved) = panel.map_or_else(Default::default, Panel::mission_roster);
        let comparisons = panel.map_or_else(Vec::new, Panel::mission_comparisons);
        let stages = mission_stages::Sources { live: panel.map_or_else(Vec::new, Panel::mission_stages), saved };
        let mut waits = panel.map_or_else(Vec::new, Panel::screen_waits);
        waits.retain(|w| self.host_current && self.hosted.iter().any(|s| w.matches(s)));
        if self.mission_groups == groups && self.mission_briefs == briefs && self.mission_comparisons == comparisons
            && self.stages == stages && self.screen_waits == waits { return hosted; }
        self.screen_waits = waits;
        self.stages = stages;
        self.nicks.retain(|_, nick| !nick.awaiting_brief.as_ref().is_some_and(|id| briefs.iter().any(|b| b.id == *id)));
        self.mission_briefs = briefs;
        self.mission_comparisons = comparisons;
        self.mission_groups = groups;
        self.rebuild(now) || hosted
    }

    /// A comparison is bound only through the recorded mission worktree, never a shared project or matching task text.
    fn comparison_badge(&self, row: &radar::RadarRow) -> Option<String> {
        if row.depth != 0 { return None; }
        fn identity(path: &str) -> String {
            let normalized = crate::assistant::norm(path);
            normalized.strip_prefix("//?/").unwrap_or(&normalized).to_owned()
        }
        let project = identity(row.project.as_deref()?);
        let mission = self.mission_briefs.iter().find(|brief| identity(&brief.worktree) == project)?;
        self.mission_comparisons.iter().find_map(|pair| {
            let side = if pair.ids[0] == mission.id { "A" } else if pair.ids[1] == mission.id { "B" } else { return None };
            let group = radar::clean(&pair.ids[0], 6);
            Some(format!("≋{group} · {side}"))
        })
    }

    fn key(&self) -> Option<&FeedKey> {
        self.key.as_ref()
    }

    /// What clearing the radar (`/clear`, `D`) hides: the id of every root row the radar lists now (`host_row_id`: a
    /// session, or `t-<id>` for a hosted terminal with no session yet), folded projects included; with a filter, the
    /// rows it keeps. A sub-agent leaves with its root.
    fn radar_ids(&self) -> Vec<String> {
        self.rows.iter().filter(|r| r.depth == 0).map(|r| r.id.clone()).collect()
    }

    /// The rows just hidden leave on this frame: their events and terminals are dropped from what the board holds, the
    /// way the mirror and the host observation (both filtered by the same hidden set) leave them out from now on.
    fn drop_hidden(&mut self, ids: &[String], now: u64) -> bool {
        if ids.is_empty() { return false; }
        let ids: HashSet<&str> = ids.iter().map(String::as_str).collect();
        self.session_rows_events = None;
        self.detail_cache.clear();
        Arc::make_mut(&mut self.events).retain(|e| !ids.contains(e.session_id.as_str()) && !e.parent_session_id.as_deref().is_some_and(|p| ids.contains(p)));
        self.hosted.retain(|s| !ids.contains(radar::host_row_id(s).as_str()));
        self.rebuild(now)
    }

    /// The session the user has selected in the radar (a project header is not one), for AETHER to treat as "esta sesión".
    fn selected_session(&self) -> Option<&str> {
        self.selection.selected().filter(|_| !self.selection.selected_is_header())
    }

    /// Small typed facts from the currently selected AETHER view. Never reads terminal,
    /// editor, conversation, or file contents; prompt data is a same-turn description only.
    fn visible_situation(&self, inspector: inspector::View, obscured: bool) -> Option<crate::aether::visible_context::UiSituation> {
        use crate::aether::visible_context::{UiSituation, ViewKind};
        if self.changes.is_open() { return self.changes.surface(); }
        if obscured {
            return Some(UiSituation {
                view: Some(ViewKind::Other), focus: Some("another AETHER panel is selected".into()),
                ambiguous: true, ..Default::default()
            });
        }
        if self.inbox.is_open() {
            return Some(UiSituation {
                view: Some(ViewKind::Inbox), focus: Some("Inbox overlay is open".into()),
                controls: vec!["j/k move".into(), "o open terminal".into(), "x dismiss".into(), "Esc close".into()],
                ..Default::default()
            });
        }
        if self.manage.is_some() {
            return Some(UiSituation {
                view: Some(ViewKind::Modal), focus: Some("Terminal manager overlay is open".into()),
                controls: vec!["Enter confirm".into(), "Esc close".into()],
                ..Default::default()
            });
        }
        if self.window_open() {
            let pane_label = match self.nav.pane {
                Some(keys::Pane::Session) => "Session detail sheet",
                Some(keys::Pane::Subagents) => "Subagents detail window",
                Some(keys::Pane::Activity) => "Activity detail window",
                Some(keys::Pane::Files) => "Files detail window",
                Some(keys::Pane::Message) => "Message detail window",
                None => "Detail sheet",
            };
            return Some(UiSituation {
                view: Some(ViewKind::DetailSheet), focus: Some(pane_label.into()),
                controls: vec!["Esc back".into()],
                ..Default::default()
            });
        }
        if inspector != inspector::View::General {
            let (view, label) = match inspector {
                inspector::View::Agent => (ViewKind::InspectorAgent, "Orbit inspector: Agent"),
                inspector::View::Memory => (ViewKind::InspectorMemory, "Orbit inspector: Memory"),
                inspector::View::General => unreachable!(),
            };
            return Some(UiSituation {
                view: Some(view), focus: Some(label.into()),
                controls: vec!["F4 switch inspector".into()],
                ..Default::default()
            });
        }
        let content = self.content()?;
        let session = content.session.as_ref();
        let header_selected = self.selection.selected_is_header();
        let selected = self.selected_session();
        let status = session.map(|model| {
            let state = if !model.telemetry {
                format!("{}; telemetry may be stale", model.state)
            } else if !model.live {
                format!("{} (ended)", model.state)
            } else {
                model.state.to_owned()
            };
            let mission = selected.and_then(|id| content.stages.iter().find(|(of, _)| of == id)).map(|(_, stage)| {
                format!("; mission progress {} of {} (display-only)", stage.reached, stage.all)
            }).unwrap_or_default();
            format!("{state}{mission}")
        });
        Some(UiSituation {
            view: Some(if selected.is_some_and(|id| content.stages.iter().any(|(of, _)| of == id)) {
                ViewKind::Mission
            } else { ViewKind::Radar }),
            focus: session.map(|model| {
                let project = model.project.rsplit(['/', '\\']).next().unwrap_or_default();
                format!("Selected agent: {}; project: {project}", model.name)
            })
                .or_else(|| header_selected.then(|| "Project group selected".into())),
            status,
            focused_session: selected.map(str::to_owned),
            session_live: session.map(|model| model.live),
            ambiguous: session.is_none() && !header_selected,
            stale: session.is_some_and(|model| !model.telemetry),
            ..Default::default()
        })
    }

    fn changes_feed(&self) -> changes::Feed<'_> {
        changes::Feed { events: &self.events, worktrees: self.mission_groups.iter().map(|(worktree, _)| worktree.clone()).collect(), now: crate::collector::now_ms() }
    }

    fn open_changes(&mut self, panel: Option<&Panel>) {
        let roots = panel.map_or_else(|| std::sync::Arc::new(Vec::new) as changes::Roots, Panel::work_roots);
        let session = self.selected_session().map(str::to_owned);
        let mut changes = std::mem::take(&mut self.changes);
        changes.open(&self.changes_feed(), roots, session.as_deref());
        self.changes = changes;
    }

    /// Takes in what the threads of «Cambios» answered; true when its screen changed.
    fn sync_changes(&mut self, area: Rect) -> bool {
        if !self.changes.is_open() {
            return false;
        }
        let mut changes = std::mem::take(&mut self.changes);
        let changed = changes.tick(&self.changes_feed(), area);
        self.changes = changes;
        changed
    }

    fn content(&self) -> Option<&Content> {
        self.content.as_ref()
    }

    /// Updates the frame shared by the chat and scenery without rebuilding the radar.
    fn set_phase(&mut self, phase: Option<u64>) -> bool {
        if std::mem::replace(&mut self.phase, phase) == phase {
            return false;
        }
        if let Some(content) = self.content.as_mut() {
            content.phase = phase;
        }
        true
    }

    /// Whether a window of the detail panel is on screen, so the navigation keys go to it instead of the radar.
    fn window_open(&self) -> bool {
        self.content.as_ref().is_some_and(Content::window_open)
    }

    /// A key or a click for the windows of the detail panel (S2–S4), `size` being the inside of the panel as the last
    /// frame drew it (`detail_size`): opens one, goes back, moves its cursor or scrolls it. True when the screen
    /// changed. Nothing opens while a project header is selected: there is no session to show; going back there lets go
    /// of the detail «Riel · Órbita» was holding, so it is not back on screen with the next session.
    fn window(&mut self, win: keys::Win, (width, height): (usize, usize)) -> bool {
        let Some(content) = self.content.as_mut() else { return false };
        let Some(session) = content.session.as_ref() else {
            if win == keys::Win::Back && self.nav.overview {
                self.nav = detail::Nav::default();
                content.nav = self.nav.clone();
            }
            return false;
        };
        if !self.nav.apply(win, session, width, height) {
            return false;
        }
        content.nav = self.nav.clone();
        true
    }

    /// Takes what the mirror offered; true when what is on screen changed.
    fn sync(&mut self, mirror: Option<Mirror>, now: u64) -> bool {
        self.apply_mirror(mirror, now, None)
    }

    fn apply_mirror(&mut self, mirror: Option<Mirror>, now: u64, prepared: Option<Vec<crate::assistant::SessionRow>>) -> bool {
        let mut dirty = now / AGE_BUCKET_MS != self.bucket && self.content.is_some();
        if let Some(m) = mirror {
            if let Some(events) = m.events {
                self.events = Arc::new(events);
                dirty = true;
            }
            dirty |= self.coverage != Some(m.coverage) || self.offset_min != m.offset_min || self.content.is_none();
            self.key = Some(m.key);
            self.coverage = Some(m.coverage);
            self.offset_min = m.offset_min;
        }
        dirty && match prepared {
            Some(rows) => self.rebuild_from(now, rows),
            None => self.rebuild(now),
        }
    }

    /// A selection key: Move/Select/ToggleGroup act (the key machine emits them in navigation focus alone).
    /// Space or Tab (ToggleGroup) folds the group of the selected line, and so does Enter on a project header; Enter on
    /// a session changes nothing (the detail already follows the selection).
    fn act(&mut self, action: &Action, now: u64) -> bool {
        if let Action::Pick { line, fold } = action {
            if !self.pick(*line, *fold) { return false; }
            return if *fold { self.rebuild(now) } else { self.rebuild_selection(now) };
        }
        if matches!(action, Action::Jump(_) | Action::CycleTerminal(_)) {
            // reveal() may unfold the target's project; only that changes the tree.
            let folded = self.collapsed.len();
            let moved = match action {
                Action::Jump(n) => self.jump_target(*n).is_some_and(|id| self.reveal(&id)),
                Action::CycleTerminal(dir) => self.cycle_terminal(*dir),
                _ => unreachable!(),
            };
            return moved && if folded == self.collapsed.len() { self.rebuild_selection(now) } else { self.rebuild(now) };
        }
        let fold = match action {
            Action::ToggleGroup => true,
            Action::Select => self.selection.selected_is_header(),
            _ => false,
        };
        if fold {
            return self.toggle_group() && self.rebuild(now);
        }
        self.selection.apply(action, &self.ids) && self.rebuild_selection(now)
    }

    /// Updates selection-dependent content from the last source snapshot, leaving the radar projection untouched.
    fn rebuild_selection(&mut self, now: u64) -> bool {
        let Some(mut content) = self.content.take() else { return self.rebuild(now) };
        let Some(index) = self.selection.index().filter(|at| *at < content.tree.len()) else {
            self.content = Some(content);
            return false;
        };
        let unread_before = self.unread.len();
        if let Some(id) = self.selection.selected() { self.unread.remove(id); }
        if let Some(watched) = self.watching.as_deref().and_then(|id| self.hosted.iter().find(|s| s.id == id)).map(radar::host_row_id) {
            self.unread.remove(&watched);
        }
        content.stats.unread = content.stats.unread.saturating_sub(unread_before - self.unread.len());
        for line in &mut content.tree {
            if let tree::TreeLine::Session { row, .. } = line { row.unread = self.unread.contains(&row.id); }
        }
        (content.detail, content.session) = self.selection_detail(&mut content.tree, now);
        content.selected = Some(index);
        content.selected_host = self.selected_terminal().filter(|_| self.host_current).map(|terminal| terminal.id.clone());
        content.nav = self.nav.clone();
        content.radar = self.radar_text(&content.tree);
        self.content = Some(content);
        true
    }

    fn selection_detail(&mut self, tree: &mut [tree::TreeLine], now: u64) -> (Vec<String>, Option<detail::Model>) {
        let coverage = self.coverage.unwrap_or(Coverage::Incomplete);
        let rows = &self.session_rows;
        // A project header selected shows the project summary; a session its own facts.
        let selected_line = self.selection.index().and_then(|i| tree.get(i));
        let mut detail = match selected_line {
            Some(line) if line.is_header() => line.summary().unwrap_or_default(),
            Some(line) => radar::detail(rows, line.id(), now, coverage, self.offset_min).unwrap_or_default(),
            None => Vec::new(),
        };
        if let Some(s) = self.selected_terminal() {
            let (agent, cwd) = radar::host_agent(s);
            let mut process = vec![
                format!("terminal: t-{}{} · {}", radar::clean(&s.id, 80), self.alias_text(&s.id), radar::clean(agent, 60)),
                format!("cwd: {}", radar::clean(cwd, 240)),
                if !self.host_current { format!("host sin observación actual · último alive={} · último exitCode: {:?}", s.alive, s.exit_code) }
                    else if s.alive { "proceso activo; no implica trabajo observado".into() }
                    else { format!("proceso terminado · exitCode: {:?}", s.exit_code) },
            ];
            process.extend(detail);
            detail = process;
        }
        // The session model of the detail windows, for the selected session alone (its last message and the engine's
        // reading of its sub-agents included), here where the board already rebuilds on change.
        self.detail_cache.prepare(&self.events, now, coverage, self.offset_min);
        let selected_id = self.selected_session()
            .filter(|_| self.selected_terminal().is_none_or(|s| s.alive && self.host_current))
            .map(str::to_owned);
        let built = selected_id.as_deref().and_then(|id| {
            if let Some(cached) = self.detail_cache.models.get(id) {
                return cached.clone();
            }
            let model = detail::Model::build(&self.events, &self.session_rows, id, now, coverage, self.offset_min);
            if let Some(m) = &model {
                let mut roles = std::collections::HashMap::new();
                collect_sub_roles(&m.subs, &mut roles);
                self.detail_cache.roles.insert(id.to_owned(), Some(roles));
            }
            if self.detail_cache.models.len() >= 32 {
                self.detail_cache.models.clear();
            }
            self.detail_cache.models.insert(id.to_owned(), model.clone());
            model
        });
        let session = built
            .or_else(|| self.selected_terminal().map(|s| detail::Model::hosted(s, self.host_current, detail.clone())));
        // The open window stays open across sessions; its cursor and its scroll belong to one and start again with another.
        if let Some(model) = &session {
            let id = self.selection.selected().map(str::to_owned);
            if self.nav_of != id {
                self.nav.restart();
                self.nav_of = id;
            }
            self.nav.reconcile(model);
        }
        self.name_satellites(tree, now);
        (detail, session)
    }

    fn radar_text(&self, tree: &[tree::TreeLine]) -> Vec<String> {
        // A named terminal's line says its name (`/alias`, `r`; terminal-manager S8).
        let named = |line: &tree::TreeLine| {
            let host = self.hosted.iter().find(|s| radar::host_row_id(s) == line.id()).filter(|_| !line.is_header());
            let name = host.map(|s| self.alias_text(&s.id)).filter(|name| !name.is_empty());
            name.map_or_else(|| line.line(), |name| format!("{} ·{name}", line.line()))
        };
        tree.iter().map(named).collect()
    }

    /// A click (T18b): selects tree line `line` (the same as moving there with j/k) and, on a project header's own text,
    /// folds it like Space. False when nothing changed (no such line, already selected and not folding).
    fn pick(&mut self, line: usize, fold: bool) -> bool {
        let Some(id) = self.ids.get(line).cloned() else { return false };
        let moved = self.selection.selected() != Some(id.as_str());
        self.selection.select_id(&id, &self.ids);
        if fold && self.selection.selected_is_header() {
            return self.toggle_group();
        }
        moved
    }

    /// Selects line `id` of the radar, unfolding its project first when it is folded (and no other project). False, and
    /// nothing changes, when it is already selected or the radar does not list it (the filter hides it, or it left).
    fn reveal(&mut self, id: &str) -> bool {
        if self.selection.selected() == Some(id) {
            return false;
        }
        if self.ids.iter().any(|line| line == id) {
            self.selection.select_id(id, &self.ids);
            return true;
        }
        let all = tree::tree_grouped(&self.rows, &HashSet::new(), &self.project_groups, &self.order);
        let Some(target) = all.iter().position(|line| line.id() == id) else { return false };
        let folded = all[..target].iter().rev().find(|line| line.is_header()).is_some_and(|header| self.collapsed.remove(header.id()));
        if folded {
            self.ids = tree::tree_grouped(&self.rows, &self.collapsed, &self.project_groups, &self.order)
                .iter().map(|line| line.id().to_owned()).collect();
        }
        self.selection.select_id(id, &self.ids);
        true
    }

    /// The radar lines of the terminals one can switch to (`switchable`), in the same order: what Ctrl+N and `<` / `>`
    /// walk (terminal-manager S8).
    fn hosted_order(&self) -> Vec<String> {
        self.switchable.iter().map(radar::host_row_id).collect()
    }

    /// The terminals one can switch to (chat-decision-selector S4), in the radar's order with nothing folded: the ones
    /// the host lists (a hidden one never reaches `hosted`, one the host no longer vouches for is not in it), that are
    /// alive, and that the radar lists (what its filter and its active projects keep). An ended terminal keeps its row
    /// on the radar and is none of them. The one list behind every way to switch, so the number on a tab is the digit
    /// of Ctrl+N that reaches it and neither has a gap (S5).
    fn switchable(&self) -> &[crate::terminal::protocol::SessionInfo] { &self.switchable }

    /// Ctrl+N (terminal-manager S8): the line of the n-th hosted terminal of the radar (from 1), when there is one.
    fn jump_target(&self, n: usize) -> Option<String> {
        n.checked_sub(1).and_then(|at| self.switchable.get(at)).map(radar::host_row_id)
    }

    /// `>` / `<` (terminal-manager S8): the hosted terminal after (`Down`) or before (`Up`) the selected line in the
    /// radar's order, wrapping; with no terminal selected, the first (or the last). False when there is no other.
    fn cycle_terminal(&mut self, dir: keys::Dir) -> bool {
        let order = self.hosted_order();
        if order.is_empty() {
            return false;
        }
        let at = self.selection.selected().and_then(|id| order.iter().position(|o| o == id));
        let next = match (at, dir) {
            (Some(at), keys::Dir::Down) => (at + 1) % order.len(),
            (Some(at), keys::Dir::Up) => (at + order.len() - 1) % order.len(),
            (None, keys::Dir::Down) => 0,
            (None, keys::Dir::Up) => order.len() - 1,
        };
        let id = order[next].clone();
        self.reveal(&id)
    }

    /// The radar filter the key machine holds (terminal-manager S8); true when what is on screen changed.
    fn set_filter(&mut self, query: Option<&str>, now: u64) -> bool {
        let query = query.unwrap_or_default();
        if self.filter == query {
            return false;
        }
        self.filter = query.to_owned();
        self.rebuild(now)
    }

    /// The programs `n` offers (terminal-manager S8): the ones the host can start, never a bare shell
    /// (`actions::spawnable`, the rule of every start), in the host's order.
    fn startable_programs(&self) -> Vec<picker::Program> {
        let programs = self.programs.clone().unwrap_or_else(|| crate::terminal::protocol::programs(&|key| std::env::var(key).ok()));
        programs.into_iter().filter(crate::assistant::actions::spawnable).map(|p| picker::Program { id: p.id, label: p.label }).collect()
    }

    /// The folder of a radar row as it was reported (the rows carry it normalised): the project its newest event names,
    /// else a hosted terminal's own folder as the host spells it.
    fn row_folder(&self, row: &radar::RadarRow) -> Option<String> {
        let reported = self.events.iter().rev().filter(|e| e.session_id == row.id).find_map(|e| e.project.clone().filter(|p| !p.trim().is_empty()));
        let hosted = self.hosted.iter().find(|s| radar::host_row_id(s) == row.id).map(|s| radar::host_agent(s).1.to_owned());
        reported.or(hosted).or_else(|| row.project.clone()).filter(|folder| !folder.trim().is_empty())
    }

    /// The folder of the radar's selection (terminal-manager S14: the files `@` offers, where `!` runs), by the rule `n`
    /// starts with: the selected session's project, else the selected hosted terminal's own folder (the first two
    /// folders `new_folders` offers). `None` when nothing is selected or it names no folder; never another project.
    fn selected_folder(&self) -> Option<String> {
        let selected = self.selected_session().and_then(|id| self.rows.iter().find(|r| r.id == id));
        selected
            .and_then(|row| self.row_folder(row))
            .or_else(|| self.selected_terminal().map(|s| radar::host_agent(s).1.to_owned()).filter(|c| !c.trim().is_empty()))
    }

    /// The folders `n` offers (terminal-manager S8), each once: the selected session's project first (Enter twice starts
    /// there), the selected hosted terminal's folder, the other projects of the radar, then the missions' worktrees.
    fn new_folders(&self) -> Vec<picker::Folder> {
        const MOST: usize = 12;
        let mut out: Vec<picker::Folder> = Vec::new();
        let mut push = |path: Option<String>, why: &'static str| {
            if let Some(path) = path.filter(|p| !out.iter().any(|f| crate::assistant::norm(&f.path) == crate::assistant::norm(p))) {
                out.push(picker::Folder { path, why });
            }
        };
        let selected = self.selected_session().and_then(|id| self.rows.iter().find(|r| r.id == id));
        push(selected.and_then(|row| self.row_folder(row)), picker::SESSION_PROJECT);
        push(self.selected_terminal().map(|s| radar::host_agent(s).1.to_owned()).filter(|c| !c.trim().is_empty()), picker::TERMINAL_FOLDER);
        for row in self.rows.iter().filter(|r| r.depth == 0) {
            push(self.row_folder(row), picker::RADAR_PROJECT);
        }
        for (worktree, _) in &self.mission_groups {
            push(Some(worktree.clone()).filter(|w| !w.trim().is_empty()), picker::MISSION_WORKTREE);
        }
        out.truncate(MOST);
        out
    }

    /// ` «name»` for a hosted terminal this computer named (`/alias`, `r`), empty for one it did not.
    fn alias_text(&self, host_id: &str) -> String {
        self.aliases.get(host_id).map(|name| format!(" «{}»", radar::clean(name, settings::ALIAS_CHARS))).unwrap_or_default()
    }

    /// The hosted terminal `/alias` names (terminal-manager S8), over the terminals the radar has now: its exact `t-` ref
    /// or id first (a name never hides another terminal's ref), then the name this computer gave it, then the rules every
    /// typed command follows (`aether::direct::pick_terminal`: the start of its program or title). A name several
    /// terminals share is never a guess: their refs are listed. The exact host id, or why not.
    fn alias_target(&self, word: &str) -> Result<String, String> {
        let word = word.trim();
        if let Some(id) = crate::aether::direct::exact_terminal(&self.hosted, word) {
            return Ok(id);
        }
        let mut named: Vec<&String> = self.aliases.iter()
            .filter(|(id, name)| name.eq_ignore_ascii_case(word) && self.hosted.iter().any(|s| s.id == **id))
            .map(|(id, _)| id)
            .collect();
        named.sort();
        match named.as_slice() {
            [] => crate::aether::direct::pick_terminal(&self.hosted, word),
            [id] => Ok((*id).clone()),
            several => {
                let refs: Vec<String> = several.iter().map(|id| format!("t-{}", radar::clean(id, 80))).collect();
                Err(format!("«{}» es el nombre de varias terminales: {}; usa su ref t-…", radar::clean(word, settings::ALIAS_CHARS), refs.join(", ")))
            }
        }
    }

    /// The terminal attached in a pane (its host id), which the user is looking at: it is never unread.
    fn watch(&mut self, host_id: Option<&str>) {
        self.watching = host_id.map(str::to_owned);
    }

    /// Notes the activity of every root session of `radar` (its last event, from `rows`, and its state): one that moved
    /// since it was last seen is unread until the user selects it or has its terminal open (terminal-manager S8). A
    /// session seen for the first time is read: nothing is unread when the TUI starts. A host that is not current
    /// changes no activity (its rows only read «host sin observación actual»); sessions that left are forgotten.
    fn note_activity(&mut self, radar: &[radar::RadarRow], rows: &[crate::assistant::SessionRow]) {
        let last: std::collections::HashMap<&str, u64> = rows.iter().map(|r| (r.id.as_str(), r.last_ts)).collect();
        let mut present = HashSet::new();
        for row in radar.iter().filter(|r| r.depth == 0) {
            present.insert(row.id.clone());
            if row.state == "host-stale" {
                continue;
            }
            let activity = (last.get(row.id.as_str()).copied().unwrap_or(0), row.state);
            if self.seen.insert(row.id.clone(), activity).is_some_and(|before| before != activity) {
                self.unread.insert(row.id.clone());
            }
        }
        self.seen.retain(|id, _| present.contains(id));
        self.unread.retain(|id| present.contains(id));
    }

    /// The root sessions that finished a task since the last call, ready for the chat to say.
    fn take_finished(&mut self) -> Vec<finished::News> {
        self.finished.take()
    }

    /// Folds or unfolds the group of the selected line and leaves the selection on its header (a session of a group
    /// that just folded is no longer displayed). False when nothing is selected.
    fn toggle_group(&mut self) -> bool {
        let Some(at) = self.selection.index() else { return false };
        let Some(header) = self.content.as_ref().and_then(|c| c.tree.get(..=at)?.iter().rev().find(|l| l.is_header())) else { return false };
        let id = header.id().to_owned();
        if !self.collapsed.remove(&id) {
            self.collapsed.insert(id.clone());
        }
        self.selection.select_id(&id, &self.ids);
        true
    }

    /// Gives the sub-agents listed on the radar (the selected session's, or those of the session the selected sub-agent
    /// belongs to) the role they were launched as, for the list to name them by (tui-constelacion S3, tui-remodel S1).
    /// The roles are the engine's own reading (`aether::agents::observed`), the one the detail panel shows: taken from
    /// `session` when the session itself is selected, read once for it otherwise. Nothing is read for a session without
    /// sub-agents or a project header.
    fn name_satellites(&mut self, tree: &mut [tree::TreeLine], now: u64) {
        let Some(at) = self.selection.index().filter(|at| *at < tree.len()) else { return };
        let depth = |line: &tree::TreeLine| match line {
            tree::TreeLine::Session { row, .. } => Some(row.depth),
            tree::TreeLine::Header { .. } => None,
        };
        // The star above the selection; a project header in between means the selection is that header.
        let Some(star) = (0..=at).rev().take_while(|&i| depth(&tree[i]).is_some()).find(|&i| depth(&tree[i]) == Some(0)) else { return };
        if !tree.get(star + 1).is_some_and(|next| depth(next).is_some_and(|d| d > 0)) {
            return;
        }
        let id = tree[star].id().to_owned();
        if !self.detail_cache.roles.contains_key(&id) {
            let computed = detail::subagent_roles(&self.events, &self.session_rows, &id, now);
            if self.detail_cache.roles.len() >= 32 {
                self.detail_cache.roles.clear();
            }
            self.detail_cache.roles.insert(id.clone(), computed);
        }
        let Some(roles) = self.detail_cache.roles.get(&id).and_then(|r| r.as_ref()) else { return };
        for line in &mut tree[star + 1..] {
            match line {
                // A sub-agent inside its parent's session is named by its own id in the engine's reading.
                tree::TreeLine::Session { row, .. } if row.depth > 0 => {
                    row.role = roles.get(&row.id).or_else(|| crate::assistant::actor_of_row_id(&row.id).and_then(|(_, actor)| roles.get(actor))).cloned()
                }
                _ => break,
            }
        }
    }

    /// A mission may be visible before its first event, or with prompt capture off. Use the same launch binding as
    /// its stage, never just a matching directory. Do not cache a title under a reusable terminal id.
    fn hosted_assignment(&self, row: &radar::RadarRow) -> Option<&crate::persistence::MissionBrief> {
        if self.mission_briefs.is_empty() { return None; }
        let mut hosts = self.hosted.iter().filter(|s| radar::host_row_id(s) == row.id);
        let host = hosts.next()?;
        if host.id.is_empty() || hosts.next().is_some() || self.hosted.iter().filter(|s| s.id == host.id).count() != 1 {
            return None;
        }
        self.stages.bound(host, &self.hosted, &self.mission_briefs, None).map(|(brief, _)| brief)
    }

    /// Keep the session nickname stable and separate from the assignment. A dispatch pointer identifies its
    /// mission even after the terminal is gone. Personal sessions only provide the existing short nickname.
    fn fix_nicknames(&mut self, radar: &mut [radar::RadarRow], rows: &[crate::assistant::SessionRow]) {
        for row in radar.iter_mut().filter(|r| r.depth == 0) {
            let session = rows.iter().find(|s| s.id == row.id);
            if session.is_some_and(|s| s.parent.is_some()) { continue; }
            let prompt = session.and_then(|s| s.first_prompt.as_deref());
            let mission = prompt.and_then(crate::aether::agents::handoff_mission);
            let brief = match mission {
                Some(id) => self.mission_briefs.iter().find(|b| b.id == id),
                None => self.hosted_assignment(row),
            };
            row.task = brief.and_then(nick::task_from_brief);
            if !self.nicks.contains_key(&row.id) {
                let Some(prompt) = prompt else { continue };
                let Some(base) = brief.and_then(nick::from_brief).or_else(|| nick::from_text(prompt)) else { continue };
                let group = format!("{}|{}|{}", row.project.as_deref().unwrap_or_default(), row.agent, row.source.as_deref().unwrap_or_default());
                let name = {
                    let taken: Vec<&str> = self.nicks.values().filter(|n| n.group == group).map(|n| n.name.as_str()).collect();
                    nick::disambiguate(&base, &taken)
                };
                let awaiting_brief = mission.filter(|_| brief.is_none()).map(str::to_owned);
                self.nicks.insert(row.id.clone(), SessionNick { group, name, awaiting_brief });
            }
            row.nick = self.nicks.get(&row.id).filter(|n| n.awaiting_brief.is_none()).map(|n| n.name.clone());
        }
    }

    fn rebuild(&mut self, now: u64) -> bool {
        if self.session_rows_events.as_ref().is_some_and(|e| Arc::ptr_eq(e, &self.events)) {
            let rows = std::mem::take(&mut self.session_rows);
            return self.rebuild_from(now, rows);
        }
        // A sub-agent that lives inside its parent's session (Claude Code) is a row of its own under it, as every other one.
        let rows = crate::assistant::session_rows_with_actors(&self.events);
        self.rebuild_from(now, rows)
    }

    fn rebuild_from(&mut self, now: u64, rows: Vec<crate::assistant::SessionRow>) -> bool {
        let coverage = self.coverage.unwrap_or(Coverage::Incomplete);
        let mut radar = radar::radar_rows(&rows, now, coverage);
        radar::reconcile_hosted(&mut radar, &self.hosted, now);
        if !self.host_current {
            for row in &mut radar.rows {
                if self.hosted.iter().any(|s| radar::host_row_id(s) == row.id) {
                    row.state = "host-stale";
                    row.word = radar::state_word(row.state);
                }
            }
        }
        self.fix_nicknames(&mut radar.rows, &rows);
        // Every root session's activity is noted, the ones about to leave the radar included: one that comes back
        // says it moved.
        self.note_activity(&radar.rows, &rows);
        let events = &self.events;
        self.finished.observe(&radar.rows, now, events, &|id| finished::pending(events, id, now));
        // Overlay only after observing the real events. Clearing a screen
        // guess must not arm a turn-end notification or change the feed.
        if self.host_current { radar::show_waits(&mut radar, &self.hosted, &self.screen_waits); }
        // Only the projects with an active session are listed (tui-remodel S5). A hosted terminal that was alive when
        // the host last answered counts, whatever its session does and although the host is not current.
        let alive: HashSet<String> = self.hosted.iter().filter(|s| s.alive).map(radar::host_row_id).collect();
        let active = |row: &radar::RadarRow| radar::keeps_project(row) || alive.contains(&row.id);
        // A hosted session need not be in the chat engine's recent projects. Augment only the
        // display snapshot, never the engine's mission list, mentions or execution paths.
        self.project_groups.clone_from(&self.mission_groups);
        let mut known: HashSet<_> = self.project_groups.iter()
            .flat_map(|(path, repo)| [tree::project_key(path), tree::project_key(repo)]).collect();
        let paths = radar.rows.iter().filter(|row| row.depth == 0 && active(row))
            .filter_map(|row| row.project.as_deref())
            .filter(|path| known.insert(tree::project_key(path)));
        // Match the existing bounded Git pointer cache. Never guess from "-worktrees" or spawn Git.
        let link_now = std::time::Instant::now();
        if self.worktree_links.len() > 256 {
            self.worktree_links.retain(|_, (at, _)| link_now.saturating_duration_since(*at) < WORKTREE_LINK_TTL);
            if self.worktree_links.len() > 256 {
                self.worktree_links.clear();
            }
        }
        for path in paths.take(64) {
            let parent = match self.worktree_links.get(path) {
                Some((at, cached)) if link_now.saturating_duration_since(*at) < WORKTREE_LINK_TTL => cached.clone(),
                _ => {
                    let resolved = crate::aether::workspace::worktree_project(std::path::Path::new(path))
                        .map(|link| link.parent.to_string_lossy().into_owned());
                    self.worktree_links.insert(path.to_owned(), (link_now, resolved.clone()));
                    resolved
                }
            };
            if let Some(parent) = parent {
                self.project_groups.push((path.to_owned(), parent));
            }
        }
        radar.rows = tree::in_active_projects(&radar.rows, &self.project_groups, active);
        self.order.observe(&radar.rows, &self.project_groups);
        // The radar filter (terminal-manager S8) keeps every family where a row matches; a project header stays with the
        // sessions it keeps. The telemetry bar still counts the whole radar.
        let needle = radar::fold(self.filter.trim());
        let listed = if needle.is_empty() {
            radar.rows.clone()
        } else {
            // What the host knows of a terminal, and the name this computer gives it.
            let titles = |row: &radar::RadarRow| -> Vec<&str> {
                let project_name = row.project.as_deref()
                    .and_then(|path| tree::mapped_project(path, &self.project_groups))
                    .map(crate::assistant::base_name);
                self.hosted.iter().filter(|s| radar::host_row_id(s) == row.id)
                    .flat_map(|s| [Some(s.title.as_str()), Some(s.program.as_str()), self.aliases.get(&s.id).map(String::as_str)].into_iter().flatten())
                    .chain(project_name)
                    .collect()
            };
            radar::filtered(&radar.rows, |row| radar::matches(row, &needle, &titles(row)))
        };
        let mut tree = tree::tree_grouped(&listed, &self.collapsed, &self.project_groups, &self.order);
        self.ids = tree.iter().map(|l| l.id().to_owned()).collect();
        self.selection.reconcile(&self.ids);
        // What the user is on is read: the selected line and the terminal attached in a pane (terminal-manager S8).
        if let Some(id) = self.selection.selected() {
            self.unread.remove(id);
        }
        if let Some(watched) = self.watching.as_deref().and_then(|id| self.hosted.iter().find(|s| s.id == id)).map(radar::host_row_id) {
            self.unread.remove(&watched);
        }
        for line in &mut tree {
            if let tree::TreeLine::Session { row, .. } = line {
                row.unread = self.unread.contains(&row.id);
                row.done = !matches!(row.state, "waiting-answer" | "waiting-permission") && self.finished.marked(&row.id);
                let host = self.hosted.iter().find(|s| radar::host_row_id(s) == row.id);
                row.alias = host.and_then(|s| self.aliases.get(&s.id)).map(|name| radar::clean(name, settings::ALIAS_CHARS)).filter(|name| !name.is_empty());
                if let Some(badge) = self.comparison_badge(row) {
                    if let Some(alias) = row.alias.as_mut() {
                        *alias = format!("{badge} · {alias}");
                    } else if let Some(nick) = row.nick.as_mut() {
                        *nick = format!("{badge} · {nick}");
                    } else {
                        row.nick = Some(badge);
                    }
                }
            }
        }
        self.session_rows = rows;
        self.session_rows_events = Some(Arc::clone(&self.events));
        let (detail, session) = self.selection_detail(&mut tree, now);
        // A sub-agent is part of its session: the bar counts sessions, and what needs the user wherever it is.
        let sessions = || radar.rows.iter().filter(|r| r.depth == 0);
        let stats = hud::Stats {
            sessions: sessions().count(),
            working: sessions().filter(|r| tree::is_working(r.state)).count(),
            alerts: radar.rows.iter().filter(|r| tree::needs_user(r)).count(),
            // Of the sessions on the radar: one whose project left it (S5) is not counted.
            unread: sessions().filter(|r| self.unread.contains(&r.id)).count(),
        };
        let header = if self.host_known && !self.host_current {
            Some(format!("{}host sin observación actual; datos de terminal anteriores", radar.header().map_or(String::new(), |h| format!("{h} · "))))
        } else { radar.header() };
        let filter = (!needle.is_empty()).then(|| FilterView { query: self.filter.clone(), shown: listed.iter().filter(|r| r.depth == 0).count(), total: stats.sessions });
        let radar_text = self.radar_text(&tree);
        self.travel.note(roster::orbit_families(&tree).map(|(row, _)| row.id.as_str()));
        let selected_host = self.selected_terminal().filter(|_| self.host_current).map(|terminal| terminal.id.clone());
        let stages = if self.host_current {
            self.stages.project(&self.hosted, &self.mission_briefs, &self.events, &self.session_rows, self.stage_updates.as_ref().map(|q| (q, now)))
        } else { Vec::new() };
        let content = Content { selected_host, header, radar: radar_text, selected: self.selection.index(), detail, session, nav: self.nav.clone(), stats, tree, stages, filter, observed: true, travel: self.travel.clone(), phase: self.phase };
        self.bucket = now / AGE_BUCKET_MS;
        let changed = !self.content.as_ref().is_some_and(|old| old.same_screen(&content));
        self.rows = listed;
        self.switchable.clear();
        if !alive.is_empty() {
            let mut hosted: std::collections::HashMap<_, _> =
                self.hosted.iter().filter(|s| s.alive).map(|s| (radar::host_row_id(s), s)).collect();
            let unfolded;
            let lines = if self.collapsed.is_empty() { &content.tree } else {
                unfolded = tree::tree_grouped(&self.rows, &HashSet::new(), &self.project_groups, &self.order);
                &unfolded
            };
            self.switchable.extend(lines.iter().filter(|line| !line.is_header())
                .filter_map(|line| hosted.remove(line.id()).cloned()));
        }
        self.content = Some(content);
        changed
    }
}

#[cfg(test)]
mod visible_situation_tests {
    use super::*;

    #[test]
    fn covered_or_non_general_panels_never_masquerade_as_radar() {
        use crate::aether::visible_context::ViewKind;
        let board = Board::default();
        let agent = board.visible_situation(inspector::View::Agent, false).unwrap();
        assert_eq!(agent.view, Some(ViewKind::InspectorAgent));
        assert!(agent.focused_session.is_none());

        let memory = board.visible_situation(inspector::View::Memory, false).unwrap();
        assert_eq!(memory.view, Some(ViewKind::InspectorMemory));
        assert!(memory.focused_session.is_none());

        let obscured = board.visible_situation(inspector::View::General, true).unwrap();
        assert_eq!(obscured.view, Some(ViewKind::Other));
        assert!(obscured.ambiguous);
        assert!(obscured.focused_session.is_none());
    }

    #[test]
    fn finished_radar_agent_with_telemetry_is_not_marked_stale() {
        let now = 200_000;
        let mut ev = AgentEvent::new(crate::model::Agent::Claude, "finished-1", now - 90_000, crate::model::Kind::TurnEnd);
        ev.project = Some("C:/work/aether".into());
        let mut board = Board { coverage: Some(Coverage::Incomplete), ..Board::default() };
        Arc::make_mut(&mut board.events).push(ev);
        board.rebuild(now);
        let sit = board.visible_situation(inspector::View::General, false).unwrap();
        assert_eq!(sit.focused_session.as_deref(), Some("finished-1"));
        assert_eq!(sit.session_live, Some(false), "non-live agent reports session_live=false");
        assert!(!sit.stale, "agent with telemetry must NOT be marked stale merely because !model.live");
        assert!(!sit.ambiguous);

        // Host-only terminal without agent telemetry (`!model.telemetry`) IS marked stale.
        let host = crate::terminal::protocol::SessionInfo {
            id: "h1".into(), program: "claude".into(), title: "task".into(),
            cwd: "C:/work/aether".into(), linked_session_id: None, started_ms: now,
            alive: true, exit_code: None, idle_ms: None, agents: vec![],
        };
        let mut host_board = Board { coverage: Some(Coverage::Live), ..Board::default() };
        host_board.sync_hosted(vec![host], now);
        let host_sit = host_board.visible_situation(inspector::View::General, false).unwrap();
        assert!(host_sit.stale, "missing agent telemetry (`!model.telemetry`) marks ui_stale=true");
        assert_eq!(host_sit.session_live, Some(true));
    }

    #[test]
    fn capture_submit_situation_covers_all_overlays_and_build_ui_snapshot_tracks_panes() {
        use crate::aether::visible_context::{FocusPane, ViewKind};
        let now = 200_000;
        let mut ev = AgentEvent::new(crate::model::Agent::Claude, "live-1", now, crate::model::Kind::Prompt);
        ev.project = Some("C:/work/aether".into());
        let mut board = Board { coverage: Some(Coverage::Live), ..Board::default() };
        Arc::make_mut(&mut board.events).push(ev);
        board.rebuild(now);

        // Detail window open
        board.nav.pane = Some(keys::Pane::Activity);
        board.rebuild(now);
        assert!(board.window_open());
        let win_sit = capture_submit_situation(&State::default(), &board, None, None, false).unwrap();
        assert_eq!(win_sit.view, Some(ViewKind::DetailSheet));
        assert!(win_sit.focused_session.is_none());
        board.nav.pane = None;
        board.rebuild(now);

        // Modal, secret, code_reader, inbox, manage
        let mut modal_state = State::default();
        modal_state.modal = Some(keys::Modal::Provider);
        let s = build_ui_snapshot(Rect::new(0, 0, 120, 40), &modal_state, &board, None, None, false);
        assert_eq!(s.view, ViewKind::Modal);
        assert_eq!(s.focus_pane, FocusPane::Modal);
        assert!(s.focused_session.is_none());

        let mut secret_state = State::default();
        secret_state.secret = Some(secret::Secret::default());
        let s = build_ui_snapshot(Rect::new(0, 0, 120, 40), &secret_state, &board, None, None, false);
        assert_eq!(s.view, ViewKind::Settings);
        assert!(s.secret_active && s.ambiguous && s.focused_session.is_none());

        let s = build_ui_snapshot(Rect::new(0, 0, 120, 40), &State::default(), &board, None, None, true);
        assert_eq!(s.view, ViewKind::CodeViewer);
        assert!(s.focused_session.is_none());

        let mut inbox_board = Board { coverage: Some(Coverage::Live), ..Board::default() };
        inbox_board.inbox.open(Vec::new());
        let s = build_ui_snapshot(Rect::new(0, 0, 120, 40), &State::default(), &inbox_board, None, None, false);
        assert_eq!(s.view, ViewKind::Inbox);
        assert_eq!(s.focus_pane, FocusPane::Modal);
        assert!(s.focused_session.is_none());

        let mut manage_board = Board { coverage: Some(Coverage::Live), ..Board::default() };
        manage_board.manage = Some(picker::Manage::Rename(picker::Rename::new("t1", "claude", None)));
        let s = build_ui_snapshot(Rect::new(0, 0, 120, 40), &State::default(), &manage_board, None, None, false);
        assert_eq!(s.view, ViewKind::Modal);
        assert!(s.focused_session.is_none());
    }
}

#[cfg(test)]
mod tests_hosted {
    use super::*;
    use crate::terminal::protocol::SessionInfo;

    #[test]
    fn remote_tabs_select_the_live_view_after_a_reconnection() {
        let link = format!("cloud-{}", "a".repeat(32));
        let old = SessionInfo {
            id: "old".into(), program: "cloud".into(), title: "Claude @nube".into(),
            cwd: "C:/work/task".into(), linked_session_id: Some(link.clone()), started_ms: 100,
            alive: false, exit_code: Some(0), idle_ms: None, agents: vec![],
        };
        let live = SessionInfo { id: "live".into(), started_ms: 200, alive: true, exit_code: None, ..old.clone() };
        let mut board = Board::default();
        board.sync_hosted(vec![old, live], 300);
        board.selection.select_id(&link, &board.ids);
        assert_eq!(board.switchable()[0].id, "live");
        assert_eq!(board.selected_terminal().unwrap().id, "live");
    }

    #[test]
    fn host_idle_samples_update_the_terminal_without_rebuilding_the_radar() {
        let now = 100_000;
        let mut host = SessionInfo { id: "active".into(), program: "claude".into(), title: "task".into(),
            cwd: "C:/work/task".into(), linked_session_id: None, started_ms: now,
            alive: true, exit_code: None, idle_ms: None, agents: vec![] };
        let mut board = Board::default();
        assert!(board.sync_hosted(vec![host.clone()], now));
        let later = now + AGE_BUCKET_MS;
        host.idle_ms = Some(8_000);
        assert!(!board.sync_hosted(vec![host.clone()], later));
        assert_eq!(board.selected_terminal().unwrap().idle_ms, host.idle_ms);
        assert_eq!(board.switchable()[0].idle_ms, host.idle_ms);
        assert_eq!(board.bucket, now / AGE_BUCKET_MS, "an output clock alone must not rebuild the event feed");
        board.sync(None, later);
        assert_eq!(board.bucket, later / AGE_BUCKET_MS, "the age tick still runs");

        assert!(board.host_unavailable(later));
        host.idle_ms = Some(1);
        assert!(board.sync_hosted(vec![host], later), "recovery must replace the stale state");
        assert_eq!(board.rows[0].state, "host-alive");
        assert_eq!(board.selected_terminal().unwrap().idle_ms, Some(1));
    }

    #[test]
    fn host_only_detail_keeps_windows_sheet_alias_and_truthful_lifecycle() {
        let now = 100_000;
        let mut host = SessionInfo { id: "detail-host".into(), program: "agy".into(), title: "task".into(),
            cwd: "C:/work/detail".into(), linked_session_id: None, started_ms: now,
            alive: true, exit_code: None, idle_ms: None, agents: vec![] };
        let mut board = Board { coverage: Some(Coverage::Live), ..Board::default() };
        board.aliases.insert(host.id.clone(), "mi sesión".into());
        board.sync_hosted(vec![host.clone()], now);
        for state in ["host-alive", "host-stale", "host-exited"] {
            if state == "host-stale" { board.host_unavailable(now); }
            if state == "host-exited" {
                // Existing project visibility rules still apply: a sibling keeps the closed terminal listed.
                let mut sibling = AgentEvent::new(crate::model::Agent::Claude, "sibling", now, crate::model::Kind::Prompt);
                sibling.project = Some(host.cwd.clone());
                Arc::make_mut(&mut board.events).push(sibling);
                host.alive = false;
                host.exit_code = Some(7);
                board.sync_hosted(vec![host.clone()], now);
            }
            board.selection.select_id("t-detail-host", &board.ids);
            board.rebuild(now);
            assert_eq!(board.selected_terminal().unwrap().id, host.id);
            let content = board.content().unwrap();
            let model = content.session.as_ref().expect("host-only sessions have full detail").clone();
            assert_eq!(model.state, state);
            assert!(model.model.is_none() && model.effort.is_none());
            assert!(model.open.is_empty() && model.subs.is_empty() && model.files.is_empty());
            assert!(model.message.placeholder);
            assert!(content.radar.iter().any(|s| s.contains("mi sesión")));
            let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(180, 50)).unwrap();
            terminal.draw(|f| render_board(f, &State::default(), None, board.content())).unwrap();
            let text = terminal.backend().buffer().content.iter().map(|c| c.symbol()).collect::<String>();
            for label in ["Subagentes", "Actividad", "Archivos", "Mensaje", "modelo sin lectura", "sin observación"] {
                assert!(text.contains(label), "missing {label}: {text}");
            }
            for pane in [keys::Pane::Session, keys::Pane::Subagents, keys::Pane::Activity, keys::Pane::Files, keys::Pane::Message] {
                assert!(board.nav.apply(keys::Win::Open(pane), &model, 80, 30));
                board.rebuild(now);
                terminal.draw(|f| render_board(f, &State::default(), None, board.content())).unwrap();
                let text = terminal.backend().buffer().content.iter().map(|c| c.symbol()).collect::<String>();
                if pane == keys::Pane::Session {
                    for fact in ["t-detail-host", "mi sesión", "C:/work/detail"] { assert!(text.contains(fact), "{text}"); }
                    if state == "host-exited" { assert!(text.contains("exitCode: Some(7)"), "{text}"); }
                    if state == "host-stale" { assert!(text.contains("último alive=true"), "{text}"); }
                } else { assert!(text.contains("sin observación"), "{text}"); }
                let model = board.content().unwrap().session.as_ref().unwrap().clone();
                assert!(board.nav.apply(keys::Win::Back, &model, 80, 30));
                board.rebuild(now);
            }
        }
    }

    #[test]
    fn fresh_native_launch_snapshot_keeps_observed_history_and_exact_target() {
        let now = 100_000;
        let dir = std::env::temp_dir().join(format!("aether-native-identity-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let claude = dir.join(if cfg!(windows) { "claude.exe" } else { "claude" });
        std::fs::write(&claude, b"synthetic fixture; never executed").unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&claude, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let env = |key: &str| (key == "PATH").then(|| dir.to_string_lossy().into_owned());
        let launch = crate::terminal::protocol::resolve_program("claude", &env).unwrap();
        // Model the native CLI's own session when the producer fails to seed one.
        let feed = launch.linked_session_id.clone().unwrap_or_else(|| "unseeded-native-session".into());
        let host: SessionInfo = serde_json::from_value(serde_json::json!({
            "id": "native-host", "program": "claude", "title": "task", "cwd": "C:/work/shared",
            "linkedSessionId": launch.linked_session_id, "startedMs": now, "alive": true, "exitCode": null
        })).unwrap();
        let mut board = Board { coverage: Some(Coverage::Live), ..Board::default() };
        board.sync_hosted(vec![host.clone()], now);
        let mut message = AgentEvent::new(crate::model::Agent::Claude, &feed, now, crate::model::Kind::Message);
        message.project = Some(host.cwd.clone());
        message.text = Some("actual native history".into());
        let mut child = AgentEvent::new(crate::model::Agent::Claude, "child-session", now, crate::model::Kind::Prompt);
        child.parent_session_id = Some(feed.clone());
        board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0,
            events: Some(vec![message, child]) }), now);
        assert_eq!(board.rows.iter().filter(|r| r.depth == 0).count(), 1, "public launch snapshot must not duplicate the observed native session");
        assert_eq!(board.selected_session(), Some(feed.as_str()));
        assert_eq!(board.selected_terminal().unwrap().id, "native-host");
        assert!(board.content().unwrap().session.is_some());
        assert_eq!(board.content().unwrap().session.as_ref().unwrap().message.body, "actual native history");
        assert!(board.rows.iter().any(|r| r.id == "child-session" && r.depth == 1));
    }

    #[test]
    fn same_directory_program_and_invalid_native_owner_never_claim_observed_history() {
        let now = 100_000;
        let mut first = SessionInfo { id: "first".into(), program: "claude".into(), title: "task".into(),
            cwd: "C:/work/shared".into(), linked_session_id: None, started_ms: now,
            alive: true, exit_code: None, idle_ms: None, agents: vec![] };
        let mut second = first.clone();
        second.id = "second".into();
        let mut event = AgentEvent::new(crate::model::Agent::Claude, "actual-session", now, crate::model::Kind::Message);
        event.project = Some(first.cwd.clone());
        event.text = Some("must not be hijacked".into());
        // Native agents metadata is an input owner, not a feed identity. Even
        // contradictory records must not be treated as evidence of a feed link.
        first.agents = vec![crate::terminal::console::AgentRun { run_id: Some("wrong-run".into()),
            agent: "claude".into(), cwd: first.cwd.clone(), started_ms: now, ended_ms: None,
            session_id: Some("actual-session".into()) }];
        second.agents = first.agents.clone();
        let mut board = Board { events: vec![event].into(), coverage: Some(Coverage::Live), ..Board::default() };
        board.sync_hosted(vec![first.clone(), second.clone()], now);
        assert_eq!(board.rows.len(), 3, "ambiguous/unproven identity leaves distinct rows");
        board.selection.select_id("actual-session", &board.ids);
        board.rebuild(now);
        assert!(board.selected_terminal().is_none());
        assert_eq!(board.content().unwrap().session.as_ref().unwrap().message.body, "must not be hijacked");
        first.linked_session_id = Some("actual-session".into());
        second.linked_session_id = Some("independent-session".into());
        let mut other = board.events[0].clone();
        other.session_id = "independent-session".into();
        Arc::make_mut(&mut board.events).push(other);
        board.sync_hosted(vec![first, second], now);
        assert_eq!(board.rows.len(), 2, "distinct exact identities stay distinct despite identical program/cwd");
        assert_eq!(board.selected_terminal().unwrap().id, "first");
    }

    #[test]
    fn stale_host_and_active_console_keep_truthful_identity_without_duplicate_link() {
        let now = 100_000;
        let run = crate::terminal::console::AgentRun {
            run_id: Some("run-1".into()), agent: "codex".into(), cwd: "C:/work/repo-worktrees/task".into(),
            started_ms: now, ended_ms: None, session_id: None,
        };
        let mut host = SessionInfo { id: "console".into(), program: "shell".into(),
            title: "shell".into(), cwd: "C:/elsewhere".into(), linked_session_id: None,
            started_ms: now, alive: true, exit_code: None, idle_ms: None, agents: vec![run] };
        let mut source = AgentEvent::new(crate::model::Agent::Claude, "source", now, crate::model::Kind::Prompt);
        source.project = Some("C:/work/repo".into());
        let mut board = Board { events: vec![source].into(), coverage: Some(Coverage::Live),
            mission_groups: vec![(host.agents[0].cwd.clone(), "C:/work/repo".into())], ..Board::default() };
        board.sync_hosted(vec![host.clone()], now);
        let id = "t-console".to_string();
        board.selection.select_id(&id, &board.ids);
        board.rebuild(now);
        let selected = board.rows.iter().find(|r| r.id == id).unwrap();
        assert_eq!(selected.agent, "codex");
        // Windows folds the case of a project path into its key; Linux keeps it.
        assert_eq!(selected.project.as_deref(), Some(if cfg!(windows) { "c:/work/repo-worktrees/task" } else { "C:/work/repo-worktrees/task" }));
        assert_eq!(board.content().unwrap().tree.iter().filter(|l| l.is_header()).count(), 1);
        assert!(board.content().unwrap().detail.iter().any(|s| s.contains("C:/work/repo-worktrees/task")));
        host.agents[0].session_id = Some("feed-console".into());
        let mut event = AgentEvent::new(crate::model::Agent::Codex, "feed-console", now, crate::model::Kind::Prompt);
        event.project = Some(host.agents[0].cwd.clone());
        Arc::make_mut(&mut board.events).push(event);
        board.sync_hosted(vec![host.clone()], now);
        assert_eq!(board.rows.len(), 2, "source and one linked console");
        assert_eq!(board.selected_session(), Some("feed-console"));
        assert_eq!(board.selected_terminal().unwrap().id, "console");
        assert_eq!(board.rows.iter().find(|r| r.id == "source").unwrap().project.as_deref(), Some(if cfg!(windows) { "c:/work/repo" } else { "C:/work/repo" }));
        assert!(board.host_unavailable(now));
        assert_eq!(board.rows.iter().find(|r| r.id == "feed-console").unwrap().state, "host-stale");
        let content = board.content().unwrap();
        assert!(content.header.as_ref().unwrap().contains("host sin observación actual"));
        assert_eq!(content.session.as_ref().unwrap().state, "host-stale");
        assert!(!content.session.as_ref().unwrap().telemetry);
        assert!(content.detail.iter().any(|s| s.contains("último alive=true")));
        assert_eq!(board.rows.len(), 2, "stale evidence retains the target");
        assert!(board.sync_hosted(vec![host], now), "same facts restore current coverage");
        board.host_seen = Some(std::time::Instant::now() - std::time::Duration::from_secs(3));
        board.sync_missions(None, now);
        assert!(!board.host_current, "a stalled observation must expire too");
    }

    #[test]
    fn hosted_without_feed_reconciles_link_exit_and_selection() {
        let now = 100_000;
        let mut board = Board { coverage: Some(Coverage::Live), ..Board::default() };
        let mut hosted = SessionInfo {
            id: "host-1".into(), program: "codex".into(), title: "task".into(),
            cwd: "C:/work/repo".into(), linked_session_id: None, started_ms: now,
            alive: true, exit_code: None, idle_ms: None, agents: vec![],
        };
        board.sync_hosted(vec![hosted.clone()], now);
        assert_eq!(board.rows.len(), 1, "a launch without telemetry must be visible");
        assert_eq!(board.selected_terminal().unwrap().id, "host-1");
        assert_eq!(board.rows[0].state, "host-alive");
        assert!(board.content().unwrap().detail.iter().any(|s| s.contains("C:/work/repo")));
        let mut event = AgentEvent::new(crate::model::Agent::Codex, "feed-1", now, crate::model::Kind::Prompt);
        event.project = Some(hosted.cwd.clone());
        event.kind = crate::model::Kind::Message;
        event.text = Some("history before the delayed link".into());
        board.events = vec![event.clone()].into();
        board.rebuild(now);
        assert_eq!(board.rows.len(), 2, "without any authoritative ID, do not guess a link");
        hosted.linked_session_id = Some("feed-1".into());
        board.events = vec![event].into();
        board.sync_hosted(vec![hosted.clone()], now);
        assert_eq!(board.rows.len(), 1, "linking must not duplicate a terminal");
        assert_eq!(board.selected_session(), Some("feed-1"));
        assert_eq!(board.selected_terminal().unwrap().id, "host-1");
        assert_eq!(board.content().unwrap().session.as_ref().unwrap().message.body, "history before the delayed link");
        hosted.alive = false;
        hosted.exit_code = Some(7);
        // tui-remodel S5: a project where only closed terminals are left leaves the radar…
        board.sync_hosted(vec![hosted.clone()], now);
        assert!(board.rows.is_empty() && board.content().unwrap().tree.is_empty(), "a closed terminal alone keeps no project");
        // …and one with an active session keeps its closed terminal, with what is known of its exit.
        let mut sibling = AgentEvent::new(crate::model::Agent::Claude, "sibling", now, crate::model::Kind::TurnEnd);
        sibling.project = Some(hosted.cwd.clone());
        Arc::make_mut(&mut board.events).push(sibling);
        board.rebuild(now);
        board.selection.select_id("feed-1", &board.ids);
        board.rebuild(now);
        assert_eq!(board.rows.len(), 2);
        assert_eq!(board.rows.iter().find(|r| r.id == "feed-1").unwrap().state, "host-exited");
        assert!(board.content().unwrap().detail.iter().any(|s| s.contains("7")));
        assert_eq!(board.selected_terminal().unwrap().id, "host-1");
        let model = board.content().unwrap().session.as_ref().unwrap().clone();
        assert_eq!(model.state, "host-exited");
        assert!(!model.telemetry && model.open.is_empty(), "a dead process must not render stale working telemetry");
        assert!(board.nav.apply(keys::Win::Open(keys::Pane::Session), &model, 80, 30));
        board.rebuild(now);
        assert_eq!(board.content().unwrap().stats.working, 0);
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(140, 44)).unwrap();
        terminal.draw(|f| render_board(f, &State::default(), None, board.content())).unwrap();
        let text = terminal.backend().buffer().content.iter().map(|c| c.symbol()).collect::<String>();
        assert!(text.contains("t-host-1"), "{text}");
        assert!(text.contains("exitCode: Some(7)"), "{text}");
    }

    #[test]
    fn a_project_without_an_active_session_is_not_on_the_radar_and_an_alive_terminal_keeps_one() {
        // tui-remodel S5: «Si un proyecto no tiene una sesion activa de cualquier agente, no tiene sentido mostrar el proyecto.»
        const MINUTE: u64 = 60_000;
        let now = 100 * MINUTE;
        let event = |id: &str, project: &str, kind: crate::model::Kind, age: u64| {
            let mut e = AgentEvent::new(crate::model::Agent::Claude, id, now - age, kind);
            e.project = Some(project.into());
            e
        };
        let events = vec![
            event("asleep", "C:/work/asleep", crate::model::Kind::TurnEnd, 45 * MINUTE),
            event("hosted", "C:/work/hosted", crate::model::Kind::TurnEnd, 45 * MINUTE),
            event("recent", "C:/work/recent", crate::model::Kind::TurnEnd, 5 * MINUTE),
        ];
        let mut board = Board { events: events.into(), coverage: Some(Coverage::Live), ..Board::default() };
        board.rebuild(now);
        let listed = |board: &Board| board.rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        assert_eq!(listed(&board), ["recent"], "thirty minutes of rest and the project is gone");
        let content = board.content().unwrap();
        assert_eq!(content.tree.iter().filter(|l| l.is_header()).count(), 1);
        assert_eq!((content.stats.sessions, content.stats.unread), (1, 0), "the bar counts what the radar lists");
        // A terminal of the host that is alive keeps its project, although its session rests since long ago; and it
        // still does while the host cannot be asked.
        let host = SessionInfo { id: "h".into(), program: "claude".into(), title: "t".into(), cwd: "C:/work/hosted".into(),
            linked_session_id: Some("hosted".into()), started_ms: now, alive: true, exit_code: None, idle_ms: None, agents: vec![] };
        board.sync_hosted(vec![host.clone()], now);
        assert_eq!(listed(&board), ["recent", "hosted"]);
        board.host_unavailable(now);
        assert_eq!(listed(&board), ["recent", "hosted"], "what the host last said still counts");
        // Closed, it keeps nothing.
        board.sync_hosted(vec![SessionInfo { alive: false, exit_code: Some(0), ..host }], now);
        assert_eq!(listed(&board), ["recent"]);
        // A session that comes back is listed again, and says that it moved.
        Arc::make_mut(&mut board.events).push(event("asleep", "C:/work/asleep", crate::model::Kind::Prompt, 0));
        board.rebuild(now);
        assert_eq!(listed(&board), ["asleep", "recent"]);
        assert_eq!(board.content().unwrap().stats.unread, 1);
    }
}

#[cfg(test)]
mod tests_mission_groups {
    use super::*;
    use std::sync::{Arc, Mutex};

    struct Engine(Mutex<Vec<(String, String)>>);
    impl chat::Engine for Engine {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { Ok(()) }
        fn cancel(&self) {}
        fn mission_project_groups(&self) -> Vec<(String, String)> { self.0.lock().unwrap().clone() }
    }

    #[test]
    fn an_external_worktree_belongs_to_its_project_without_a_mission_or_panel() {
        let temp = std::env::temp_dir();
        // On macOS the temporary directory may itself be a symlink. Use the same real parent as Git.
        #[cfg(unix)]
        let temp = temp.canonicalize().unwrap();
        let root = temp.join(format!("aether-radar-{}", uuid::Uuid::new_v4()));
        let repo = root.join("atlas");
        let admin = repo.join(".git/worktrees/task");
        let checkout = root.join("independent-name");
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::create_dir_all(checkout.join("src")).unwrap();
        std::fs::write(checkout.join(".git"), format!("gitdir: {}", admin.display())).unwrap();
        std::fs::write(admin.join("commondir"), "../..").unwrap();
        std::fs::write(admin.join("gitdir"), checkout.join(".git").to_string_lossy().as_bytes()).unwrap();
        let now = 100_000;
        let event = |id: &str, path: &std::path::Path| {
            let mut e = AgentEvent::new(crate::model::Agent::Claude, id, now, crate::model::Kind::Prompt);
            e.project = Some(path.to_string_lossy().into_owned());
            e
        };
        let events = vec![event("main", &repo), event("task", &checkout.join("src")), event("other", &root)];
        let mut board = Board { events: events.into(), coverage: Some(Coverage::Live), ..Board::default() };
        board.rebuild(now);
        assert_eq!(board.content().unwrap().tree.iter().filter(|l| l.is_header()).count(), 2);
        board.set_filter(Some("atlas"), now);
        let tree = &board.content().unwrap().tree;
        assert_eq!(tree.len(), 3);
        assert!(matches!(&tree[0], tree::TreeLine::Header { name, sessions: 2, .. } if name == "atlas"));
        let task = board.rows.iter().find(|row| row.id == "task").unwrap();
        assert_eq!(task.project.as_deref(), Some(crate::assistant::norm(&checkout.join("src").to_string_lossy()).as_str()));
        let line = tree.iter().position(|line| line.id() == "task").unwrap();
        board.act(&Action::Pick { line, fold: false }, now);
        assert_eq!(board.selected_session(), Some("task"));
        let caption = orbit_caption(board.content().unwrap(), None, 28);
        assert_eq!(caption[0].spans[0].content.as_ref(), "atlas", "use the project, not the checkout subfolder");
        assert!(board.mission_groups.is_empty(), "display metadata is not a mission");
        assert!(!board.sync_missions(None, now), "an unchanged snapshot must not trigger a rebuild");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn first_mission_mapping_preserves_a_folded_selected_source_header() {
        let now = 100_000;
        let repo = "C:/Work/Aether";
        let worktree = "C:/Work/Aether-worktrees/docs";
        let event = |id: &str, project: &str| {
            let mut e = AgentEvent::new(crate::model::Agent::Claude, id, now, crate::model::Kind::Prompt);
            e.project = Some(project.into());
            e
        };
        for worktree_arrives_first in [false, true] {
            let mut board = Board { events: vec![event("source", repo)].into(), coverage: Some(Coverage::Live), ..Board::default() };
            board.rebuild(now);
            let source_rows = board.rows.clone();
            let header = board.content().unwrap().tree[0].id().to_owned();
            assert!(board.act(&Action::Pick { line: 0, fold: true }, now));
            let assert_folded = |board: &Board| {
                let content = board.content().unwrap();
                assert_eq!(content.tree.len(), 1, "only the folded source header should be visible");
                assert_eq!(content.tree[0].id(), header);
                assert!(matches!(content.tree[0], tree::TreeLine::Header { collapsed: true, .. }));
                assert_eq!(board.selection.selected(), Some(header.as_str()));
                assert!(board.selected_session().is_none());
                assert!(content.session.is_none());
            };
            assert_folded(&board);
            let add_worktree = |board: &mut Board| {
                board.sync(Some(Mirror {
                    key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0,
                    events: Some(vec![event("source", repo), event("mission", worktree)]),
                }), now);
            };
            if worktree_arrives_first { add_worktree(&mut board); }
            let engine = Arc::new(Engine(Mutex::new(vec![(worktree.into(), repo.into())])));
            let (_, rx) = std::sync::mpsc::channel();
            let panel = Panel::new(engine, rx);
            board.sync_missions(Some(&panel), now);
            assert_folded(&board);
            assert_eq!(board.rows.iter().find(|r| r.id == "source"), source_rows.first(), "source session and real project must not change");
            if !worktree_arrives_first { add_worktree(&mut board); }
            assert_folded(&board);
            assert_eq!(board.rows.len(), 2);
            assert_eq!(board.rows.iter().find(|r| r.id == "source"), source_rows.first());
            assert_eq!(board.rows.iter().find(|r| r.id == "mission").unwrap().project.as_deref(), Some(crate::assistant::norm(worktree).as_str()));
            assert!(!board.sync_missions(Some(&panel), now), "repeated metadata sync is inert");
            assert_folded(&board);
        }
    }

    #[test]
    fn mission_metadata_refresh_regroups_headers_but_preserves_selection_and_details() {
        let now = 100_000;
        let repo = "C:/work/repo";
        let worktree = "C:/work/repo-worktrees/task";
        let event = |id: &str, project: &str| {
            let mut e = AgentEvent::new(crate::model::Agent::Claude, id, now, crate::model::Kind::Prompt);
            e.project = Some(project.into());
            e
        };
        let mut board = Board { events: vec![event("mission", worktree), event("root", repo)].into(), coverage: Some(Coverage::Live), ..Board::default() };
        board.rebuild(now);
        let selected = board.selected_session().unwrap().to_owned();
        let actual_project = board.rows.iter().find(|r| r.id == "mission").unwrap().project.clone();
        let before = board.content().unwrap();
        let detail = before.detail.clone();
        let model = before.session.clone();
        assert_eq!(before.tree.iter().filter(|l| l.is_header()).count(), 2);
        let engine = Arc::new(Engine(Mutex::new(vec![(worktree.into(), repo.into())])));
        let (_, rx) = std::sync::mpsc::channel();
        let panel = Panel::new(engine.clone(), rx);
        assert!(board.sync_missions(Some(&panel), now));
        let after = board.content().unwrap();
        assert_eq!(after.tree.iter().filter(|l| l.is_header()).count(), 1);
        assert_eq!(board.selected_session(), Some(selected.as_str()));
        assert_eq!(after.detail, detail);
        assert_eq!(after.session, model, "real cwd, branch/diff inputs and session identity stay unchanged");
        assert_eq!(board.rows.iter().find(|r| r.id == "mission").unwrap().project, actual_project);
        assert!(!board.sync_missions(Some(&panel), now));
        engine.0.lock().unwrap().clear();
        assert!(board.sync_missions(Some(&panel), now));
        assert_eq!(board.content().unwrap().tree.iter().filter(|l| l.is_header()).count(), 2);
        assert_eq!(board.content().unwrap().session, model);
    }
}

/// Draws once, then routes every event through the key state machine until `Quit`; any action
/// other than `None` redraws (so ignored keys never do). Resize just redraws. An idle tick
/// (`next_event` returning `None`) redraws only when `hud` now reads differently from what is on
/// screen, so the status moves without input and a quiet terminal never repaints. `after_draw` lets
/// tests count redraws.
#[cfg(test)] // production goes through `run_loop_with`; the tests that only care about the HUD use this form
fn run_loop<B>(
    terminal: &mut Terminal<B>,
    next_event: impl FnMut() -> io::Result<Option<Event>>,
    hud: impl FnMut() -> Option<HudModel>,
    after_draw: impl FnMut(),
) -> io::Result<()>
where
    B: Backend + Ring,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    run_loop_with(terminal, next_event, hud, |_| None, after_draw)
}

/// `run_loop_chat` without a chat: the AETHER panel is the empty shell.
#[cfg(test)]
fn run_loop_with<B>(
    terminal: &mut Terminal<B>,
    next_event: impl FnMut() -> io::Result<Option<Event>>,
    hud: impl FnMut() -> Option<HudModel>,
    mirror: impl FnMut(Option<&FeedKey>) -> Option<Mirror>,
    after_draw: impl FnMut(),
) -> io::Result<()>
where
    B: Backend + Ring,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    run_loop_chat(terminal, one_at_a_time(next_event), hud, mirror, None, || {}, after_draw)
}

/// A test's event source for the loop that never has a second event queued: the loop's zero-wait look ahead always finds
/// the queue empty, so every event is drawn on its own frame (the loop as it was before tui-five-adjustments S4).
/// A Ctrl+C press of the script becomes `scripted_quit`: the scripts end the loop with one Ctrl+C, as they did before the
/// double press of terminal-manager S7. The tests of Ctrl+C itself use sources that hand the key over as it is.
#[cfg(test)]
fn one_at_a_time(mut next_event: impl FnMut() -> io::Result<Option<Event>>) -> impl FnMut(Duration) -> io::Result<Option<Event>> {
    move |wait: Duration| {
        if wait.is_zero() {
            return Ok(None);
        }
        Ok(next_event()?.map(|event| match event {
            Event::Key(key) if key.kind == KeyEventKind::Press && key.modifiers.contains(crossterm::event::KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('c' | 'C')) => scripted_quit(),
            other => other,
        }))
    }
}

/// Tests only: the event the loop takes as a confirmed quit (Ctrl+C twice) and draws nothing for. No terminal sends it.
#[cfg(test)]
fn scripted_quit() -> Event {
    use crossterm::event::{KeyEvent, KeyModifiers};
    Event::Key(KeyEvent::new_with_kind(KeyCode::F(24), KeyModifiers::all(), KeyEventKind::Press))
}

/// Puts the text of a finished selection on the system clipboard (tui-five-adjustments S5) and says what happened, for
/// the chat's note. A selection over blank cells copies nothing.
fn copy_selection(text: &str) -> String {
    copy_text(text, "La selección no tiene texto; no se copió nada.")
}

const COPIED: &str = "Copiado al portapapeles:";

fn tell_copy(panel: &mut Panel, note: String) {
    if note.starts_with(COPIED) {
        panel.tell_transient(note);
    } else {
        panel.tell(note);
    }
}

/// Puts `text` on the clipboard and says what happened, for the chat's note: `empty` when it holds nothing but blanks,
/// else «Copiado al portapapeles: N caracteres.» or why not (`copy_failed`).
fn copy_text(text: &str, empty: &str) -> String {
    if text.trim().is_empty() {
        return empty.to_owned();
    }
    match clipboard::set(text) {
        Ok(()) => format!("{COPIED} {} caracteres.", text.chars().count()),
        Err(error) => copy_failed(&error),
    }
}

/// What a paste the clipboard did not give says: that there is no clipboard (`Unsupported`), else that it could not be read.
fn paste_failed(error: &io::Error) -> &'static str {
    if error.kind() == io::ErrorKind::Unsupported { NO_CLIPBOARD } else { PASTE_FAILED }
}

/// What a copy the clipboard did not take says: the clipboard's own refusal (an OSC 52 copy over its bound,
/// terminal-manager S4: an `InvalidInput` error of its own making, never one of the system's) word for word, else
/// `COPY_FAILED`.
fn copy_failed(error: &io::Error) -> String {
    match error.get_ref() {
        Some(reason) if error.kind() == io::ErrorKind::InvalidInput => reason.to_string(),
        _ => COPY_FAILED.to_owned(),
    }
}

/// A backend the loop rings the terminal's bell through (terminal-manager S13, `/watch`): `\x07` written by the
/// backend's own writer. The loop rings only between two frames, never inside `draw`, so the byte never lands inside a
/// frame; BEL moves no cursor and draws nothing.
trait Ring {
    fn ring(&mut self) -> io::Result<()>;
}

impl<W: io::Write> Ring for CrosstermBackend<W> {
    fn ring(&mut self) -> io::Result<()> {
        io::Write::write_all(self, b"\x07")?;
        io::Write::flush(self)
    }
}

/// Tests only: a ring is counted on the test thread (`rings`); nothing is written.
#[cfg(test)]
impl Ring for ratatui::backend::TestBackend {
    fn ring(&mut self) -> io::Result<()> {
        RINGS.with(|rings| rings.set(rings.get() + 1));
        Ok(())
    }
}

#[cfg(test)]
thread_local! {
    static RINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Tests only: how many times the loops of this test thread rang the bell.
#[cfg(test)]
fn rings() -> usize {
    RINGS.with(std::cell::Cell::get)
}

/// Attaches `target` in a pane (terminal-manager S9) in place of the one attached before, which detaches in the
/// background; the loop keeps running while it is attached. `o` and the chat's `/open` both come here.
fn open_pane<B>(
    terminal: &Terminal<B>,
    target: &crate::terminal::protocol::SessionInfo,
    attached: &mut Option<terminal_view::Attached>,
    leaving: &mut Vec<std::thread::JoinHandle<()>>,
    host: &crate::terminal::client::ClientConfig,
) -> io::Result<()>
where
    B: Backend,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    let size = terminal.size().map_err(io::Error::other)?;
    // «Riel · Órbita» opens it zoomed, full screen (bandeja-riel-orbita S11): the pane it is first sized for.
    let area = layout::attached(Rect::new(0, 0, size.width, size.height), 1, interface::rail()).map_or(Rect::default(), |l| l.pane);
    if let Some(old) = attached.replace(terminal_view::Attached::open(target, area, host.clone())) {
        leaving.extend(old.close());
    }
    Ok(())
}

/// What the chat's commands asked of the loop since the last poll (`chat::Request`, terminal-manager S11–S13), in
/// order. `/open` attaches that exact host terminal in a pane as `o` does, with the keys (a typed `/open` left them in
/// the input). Consult the newest available host snapshot before resolving that id: `/open` after `/new` may name a
/// terminal the radar has not taken yet, and a cached row may have been removed. `/watch` rings the terminal's bell, between two frames:
/// the loop calls this after a poll, never inside `draw`. `/copy` (and `y`, `Y`) puts its text on the clipboard and the
/// note says how that went, as for a drag. True when the screen needs a new frame.
#[allow(clippy::too_many_arguments)]
fn answer_requests<B>(
    terminal: &mut Terminal<B>,
    panel: &mut Panel,
    board: &mut Board,
    state: &mut State,
    attached: &mut Option<terminal_view::Attached>,
    leaving: &mut Vec<std::thread::JoinHandle<()>>,
    selection: &mut Option<selection::Selection>,
    host: &crate::terminal::client::ClientConfig,
) -> io::Result<bool>
where
    B: Backend + Ring,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    let mut changed = false;
    for request in panel.take_requests() {
        match request {
            chat::Request::OpenTerminal(id) => {
                board.sync_missions(Some(&*panel), crate::collector::now_ms());
                match board.hosted.iter().find(|session| session.id == id) {
                    Some(target) => {
                        match open_pane(terminal, target, attached, leaving, host) {
                            Ok(()) => {
                                *selection = None;
                                state.focus = Focus::Navigation;
                            }
                            Err(e) => panel.tell(format!("No se pudo abrir la terminal: {e}")),
                        }
                    }
                    None => panel.tell(format!("La terminal t-{id} ya no está en el radar; no se abrió nada.")),
                }
                changed = true;
            }
            // It was hidden until this very command: the radar lists it from the next host listing on.
            chat::Request::OpenShown(target) => {
                match open_pane(terminal, &target, attached, leaving, host) {
                    Ok(()) => {
                        *selection = None;
                        state.focus = Focus::Navigation;
                    }
                    Err(e) => panel.tell(format!("No se pudo abrir la terminal: {e}")),
                }
                changed = true;
            }
            chat::Request::ObserveTerminal(id) => {
                board.sync_missions(Some(&*panel), crate::collector::now_ms());
                let target = board.host_current.then(|| board.hosted.iter().find(|session| session.id == id)).flatten();
                match (target, panel.live_hidden()) {
                    (Some(target), Some(hidden)) => match live_terminal::Watch::open(target, host.clone(), hidden) {
                        Ok(watch) => {
                            panel.live_test.observe(watch);
                            panel.tell("Pantalla alojada en solo lectura. /live close la oculta.".into());
                        }
                        Err(_) => panel.tell("No se pudo iniciar el visor de terminal.".into()),
                    },
                    _ => panel.tell("No hay una terminal visible con ese t-ID exacto.".into()),
                }
                changed = true;
            }
            chat::Request::OpenIntegratorPrompt(target) => {
                // Only the typed command's observed permission gate can build this request. Never add it to radar.
                match open_pane(terminal, &target, attached, leaving, host) {
                    Ok(()) => {
                        *selection = None;
                        state.focus = Focus::Navigation;
                    }
                    Err(e) => panel.tell(format!("No se pudo abrir la terminal: {e}")),
                }
                changed = true;
            }
            // A bell the terminal does not take is not worth stopping for: the next frame reports a broken terminal.
            chat::Request::Bell => drop(terminal.backend_mut().ring()),
            chat::Request::Copy(text) => {
                tell_copy(panel, copy_text(&text, COPY_EMPTY));
                changed = true;
            }
            // `/prompt <nombre>` (terminal-manager S14): the saved text into the input, to be edited; nothing is sent.
            chat::Request::Fill(text) => {
                state.fill(&text);
                changed = true;
            }
        }
    }
    if let Some(picker::Manage::New(launcher)) = board.manage.as_mut() {
        if let Some(reply) = launcher.poll_cloud() {
            match reply {
                Ok(picker::CloudReply::Tabs(tabs)) => launcher.set_tabs(tabs),
                Ok(picker::CloudReply::Open(target)) => {
                    board.manage = None;
                    // Neither replace a pane opened in the meantime nor wait
                    // for the radar's next snapshot to resolve an ambiguous row.
                    if attached.is_none() {
                        match open_pane(terminal, &target, attached, leaving, host) {
                            Ok(()) => {
                                *selection = None;
                                state.focus = Focus::Navigation;
                            }
                            Err(e) => panel.tell(format!("No se pudo abrir la terminal de la nube: {e}")),
                        }
                    } else {
                        panel.tell("La terminal de la nube está en el radar.".into());
                    }
                }
                Err(why) => { board.manage = None; panel.tell(why); }
            }
            changed = true;
        }
    }
    Ok(changed)
}

/// `x`, `R`, `r` on a row that no terminal of the host runs (an agent Radar only observes), `d` with no session selected,
/// and `n` with nothing to
/// start.
const NOT_HOSTED_CLOSE: &str = "Esa fila no es una terminal que aloje Radar: no puedo cerrar lo que no alojo.";
const NOT_HOSTED_RESTART: &str = "Esa fila no es una terminal que aloje Radar: solo reinicio las que alojo (n abre una nueva).";
const NOTHING_TO_REMOVE: &str = "Selecciona en el radar la sesión o la terminal que quieres quitar (d).";
const NOT_HOSTED_RENAME: &str = "Esa fila no es una terminal que aloje Radar: solo pongo nombre a las que alojo.";

/// `n`, `x`, `R`, `d`, `r` on the radar (terminal-manager S8, tui-remodel S4). `x` runs `/stop` and `R` `/restart` on the
/// selected hosted terminal (its exact `t-` ref), as if typed, so AETHER asks «sí» first; on a row the host does not run,
/// or `x` on an ended terminal, the chat says why and nothing runs. `d` takes the selected row off the radar, whatever it
/// is: a session Radar only observes is hidden (`/hide`: a view flag `/unhide` takes back, nothing erased, no process
/// touched, so nothing is asked), a hosted terminal that ended is forgotten (`/forget`, AETHER asks «sí») and one that is
/// alive is closed first (`/stop`, AETHER asks «sí»); with a project header selected the chat says what to select.
/// `n` opens the new-terminal picker
/// (`picker::Launcher`), whose Enter runs `/new` locally or visits an existing cloud run, and `r` the name prompt (`picker::Rename`), whose Enter runs `/alias`.
/// Without a chat there is nobody to ask, so nothing happens. True when the screen changed.
fn manage_terminal(manage: keys::Manage, board: &mut Board, panel: Option<&mut Panel>) -> bool {
    let Some(panel) = panel else { return false };
    let selected = board.selected_terminal().map(|s| (s.id.clone(), s.alive));
    let session = board.selected_session().map(str::to_owned);
    match (manage, selected) {
        (keys::Manage::New, _) => {
            let launcher = picker::Launcher::new(board.startable_programs(), board.new_folders());
            board.manage = Some(picker::Manage::New(launcher.with_cloud(Vec::new())));
        }
        (keys::Manage::Close, Some((id, true))) => panel.run_command_scoped(&format!("stop t-{id}"), session.as_deref()),
        (keys::Manage::Close, Some((id, false))) => panel.tell(format!("t-{id} ya terminó: no hay nada que cerrar. d la olvida; R la reinicia.")),
        (keys::Manage::Close, None) => panel.tell(NOT_HOSTED_CLOSE.to_owned()),
        (keys::Manage::Restart, Some((id, _))) => panel.run_command_scoped(&format!("restart t-{id}"), session.as_deref()),
        (keys::Manage::Restart, None) => panel.tell(NOT_HOSTED_RESTART.to_owned()),
        (keys::Manage::Remove, Some((id, false))) => panel.run_command_scoped(&format!("forget t-{id}"), session.as_deref()),
        (keys::Manage::Remove, Some((id, true))) => panel.run_command_scoped(&format!("stop t-{id}"), session.as_deref()),
        (keys::Manage::Remove, None) => match &session {
            Some(id) => panel.run_command_scoped(&format!("hide {id}"), Some(id)),
            None => panel.tell(NOTHING_TO_REMOVE.to_owned()),
        },
        (keys::Manage::ClearRadar, _) => {
            let (note, gone) = panel.hide_radar(&board.radar_ids());
            panel.tell(note);
            board.drop_hidden(&gone, crate::collector::now_ms());
        }
        (keys::Manage::Rename, Some((id, _))) => {
            let what = board.selected_terminal().map(|s| {
                let title = Some(radar::clean(&s.title, 30)).filter(|t| !t.is_empty() && *t != s.program);
                title.map_or_else(|| radar::clean(&s.program, 30), |title| format!("{} · {title}", radar::clean(&s.program, 30)))
            });
            let current = board.aliases.get(&id).cloned();
            board.manage = Some(picker::Manage::Rename(picker::Rename::new(&id, &what.unwrap_or_default(), current.as_deref())));
        }
        (keys::Manage::Rename, None) => panel.tell(NOT_HOSTED_RENAME.to_owned()),
        // The loop opens it (`open_handoff`): it needs the key machine.
        (keys::Manage::Handoff, _) => return false,
    }
    true
}

/// `h` on the radar (rule 21): a sheet (`handoff`) shows what AETHER sent the selected agent (`Aether::sent_request`: its
/// mission's handoff, else the task it typed), found by its exact cloud run, host terminal or first prompt;
/// otherwise the chat says why there is nothing to show.
fn open_handoff(state: &mut State, board: &Board, panel: Option<&mut Panel>) -> bool {
    let Some(panel) = panel else { return false };
    let Some(session) = board.selected_session() else {
        panel.tell(NO_SESSION_HANDOFF.to_owned());
        return true;
    };
    let request = if let Some(tab) = board.selected_cloud_tab() {
        panel.cloud_handoff(&tab)
    } else if session.starts_with("cloud-") {
        Err("No se pudo identificar el encargo de esta máquina virtual.".into())
    } else {
        let hosted = board.selected_terminal().map(|s| s.id.as_str());
        panel.sent_request(hosted, board.first_prompt(session))
    };
    match request {
        Ok(sent) => {
            let who = board.rows.iter().find(|row| row.id == session).map(|row| handoff::Who {
                agent: row.agent.clone(),
                source: row.source.clone(),
                model: row.model.clone(),
                project: row.project.as_deref().map(|project| crate::assistant::base_name(project).to_owned()),
            });
            state.open_doc(handoff::Doc::new(sent.title, sent.text, who));
        }
        Err(why) => panel.tell(why),
    }
    true
}

const NO_SESSION_HANDOFF: &str = "Selecciona en el radar el agente cuyo handoff quieres ver.";

/// `/alias <agente> [nombre]` (terminal-manager S8), the terminal client's own command: the loop answers it, since the
/// names are this computer's (`tui-settings.json`), never AETHER's or the host's. The agent is one of the radar's
/// hosted terminals (`Board::alias_target`); its name is kept as `settings::alias_text` says, or taken away when none is
/// given. A name that cannot be saved still applies to this session, and the chat says so. Nothing is asked: a name
/// changes nothing on any terminal.
fn alias_command(arg: &str, board: &mut Board, panel: Option<&mut Panel>) {
    let note = match commands::direct::AliasCommand::parse(arg) {
        Err(usage) => usage,
        Ok(command) => match board.alias_target(&command.agent) {
            Err(why) => commands::direct::refusal(&why, commands::direct::AliasCommand::NAME),
            Ok(id) => {
                let name = command.name.as_deref().map(settings::alias_text).filter(|name| !name.is_empty());
                let saved = settings::save_alias(&id, name.as_deref());
                match &saved {
                    Ok(names) => board.aliases = names.clone(),
                    Err(_) => match &name {
                        Some(name) => drop(board.aliases.insert(id.clone(), name.clone())),
                        None => drop(board.aliases.remove(&id)),
                    },
                }
                board.rebuild(crate::collector::now_ms());
                let only_now = if saved.is_ok() { "" } else { " (solo en esta sesión: no se pudo guardar)" };
                match name {
                    Some(name) => format!("t-{id} se llama ahora «{name}» en este equipo{only_now}."),
                    None => format!("t-{id} ya no tiene nombre propio{only_now}."),
                }
            }
        },
    };
    if let Some(panel) = panel {
        panel.tell(note);
    }
}

/// The word of `/prompt` (terminal-manager S14), which the loop hands the input's history with.
const PROMPT_COMMAND: &str = "prompt";
/// The word of `/clear` (and Ctrl+L), which the loop hands the radar's rows with.
const CLEAR_COMMAND: &str = "clear";
/// How often the user's own commands are read again while a command line is typed (terminal-manager S14).
const OWN_COMMANDS_EVERY: Duration = Duration::from_secs(1);

/// The user's own commands for the `/` preview (terminal-manager S14), read from the chat's data root while a command
/// line is typed, at most once every `OWN_COMMANDS_EVERY` (`read` is when they were last read, and for which command its
/// values were: another one reads its own at once).
fn sync_own_commands(state: &mut State, panel: Option<&Panel>, read: &mut Option<(std::time::Instant, String)>, board: &Board) {
    if !state.wants_own_commands() {
        return;
    }
    let command = state.argument_of().unwrap_or_default();
    if read.as_ref().is_some_and(|(at, of)| at.elapsed() < OWN_COMMANDS_EVERY && *of == command) {
        return;
    }
    let data = if commands::choices::has_selector(&command) { choice_data(board, panel, &command) } else { Default::default() };
    *read = Some((std::time::Instant::now(), command));
    state.set_own_commands(panel.map(Panel::own_commands).unwrap_or_default());
    state.set_completion_context(commands::CompletionContext {
        programs: Some(board.startable_programs().into_iter().map(|p| p.id).collect()),
        folders: board.new_folders().into_iter().map(|f| f.path).collect(),
        profiles: crate::terminal::gentle_profiles::list(&|key| std::env::var(key).ok())
            .into_iter().map(|p| (p.name, p.active)).collect(),
        data,
    });
}

/// Aether's own working folder: where `@` files come from and `!` runs with nothing selected on the radar
/// (terminal-manager S14).
fn aether_folder() -> std::path::PathBuf {
    std::env::current_dir().unwrap_or_default()
}

/// What an `@` word may complete to (terminal-manager S14, keys rule 23), handed to the key machine only while the cursor
/// ends one: the radar's hosted terminals with the names this computer gave them, the missions of this run, and the
/// files of the selected row's folder (or Aether's), which `Board::mention_files` lists off this thread. True when a
/// file listing came in since the last call, so its rows are drawn.
fn sync_mentions(state: &mut State, board: &mut Board) -> bool {
    if !state.wants_mentions() {
        return false;
    }
    let folder = board.selected_folder().map(std::path::PathBuf::from).unwrap_or_else(aether_folder);
    let (files, arrived) = board.mention_files.get(&folder);
    let terminals: Vec<(String, Option<String>, String, String)> = board
        .hosted
        .iter()
        .map(|s| {
            let (program, folder) = radar::host_agent(s);
            (s.id.clone(), board.aliases.get(&s.id).cloned(), program.to_owned(), folder.to_owned())
        })
        .collect();
    state.set_mentions(std::sync::Arc::new(mention::candidates(&terminals, &board.mission_groups, &files)));
    arrived
}

/// The first word of a command line (the command), and what follows it.
fn command_word(line: &str) -> (&str, &str) {
    let line = line.trim();
    line.split_once(char::is_whitespace).unwrap_or((line, ""))
}

/// What the window over the radar handed back (terminal-manager S8): it closes on `Close` and `Run`, and a `Run` line goes
/// to the chat as if it had been typed, with the radar's selection.
fn managed(outcome: picker::Outcome, board: &mut Board, panel: Option<&mut Panel>) -> Action {
    match outcome {
        picker::Outcome::None => Action::None,
        picker::Outcome::Redraw => Action::Redraw,
        picker::Outcome::Close => {
            board.manage = None;
            Action::Redraw
        }
        choice @ (picker::Outcome::BrowseCloud | picker::Outcome::Cloud(_)) => {
            let tab = match choice { picker::Outcome::Cloud(tab) => Some(tab), _ => None };
            if let (Some(panel), Some(picker::Manage::New(launcher))) = (panel, board.manage.as_mut()) {
                match panel.cloud_picker(tab) {
                    Ok(rx) => launcher.wait_for(rx),
                    Err(why) => { board.manage = None; panel.tell(why); }
                }
            }
            Action::Redraw
        }
        picker::Outcome::Run(line) => {
            board.manage = None;
            match command_word(&line) {
                (commands::direct::AliasCommand::NAME, arg) => alias_command(arg, board, panel),
                _ => {
                    if let Some(panel) = panel {
                        panel.run_command_scoped(&line, board.selected_session());
                    }
                }
            }
            Action::Redraw
        }
    }
}

/// `note` in the chat's note, on the next frame.
fn tell(panel: Option<&mut Panel>, note: &str) -> Action {
    panel.map_or(Action::None, |panel| {
        panel.tell(note.to_owned());
        Action::Redraw
    })
}

/// A text paste (`State::paste`), unless it is only the paths of image files (files dragged onto the terminal,
/// `clipboard::image_path`, `attachments::only_images`): then each one is its chip, as Alt+V makes it (keys rule 14). An
/// image file named inside a longer text is attached too, and the text stays as it was.
fn paste_text(state: &mut State, text: &str) -> Action {
    if state.form_open() { return Action::FormPaste(text.to_owned()); }
    // The path a command takes (`/adjuntar`) or a shell line names is an argument: it stays text.
    if state.writes_message() {
        if let Some(paths) = clipboard::image_path(text).map(|path| vec![path]).or_else(|| attachments::only_images(text)) {
            for path in paths { state.paste_image(&path); }
            return Action::Redraw;
        }
    }
    let action = state.paste(text);
    if state.attach_written() { Action::Redraw } else { action }
}

/// The files chosen in the picker of «+ Adjuntar», each as its chip; a dialog that never opened says what else works.
fn attach_chosen(state: &mut State, panel: Option<&mut Panel>, chosen: Result<Vec<String>, ()>) -> Action {
    match chosen {
        Err(()) => tell(panel, attachments::dialog::FAILED),
        Ok(paths) if paths.is_empty() => Action::None,
        Ok(_) if !state.takes_image() => tell(panel, "Cierra la ventana abierta y vuelve a adjuntar."),
        Ok(paths) => {
            state.focus = Focus::Input;
            for path in paths { state.paste_image(&path); }
            Action::Redraw
        }
    }
}

/// `/adjuntar`: alone it opens the picker; with a path, that file is attached (with or without its quotes), or each one of
/// several, as a drag leaves them.
fn attach_command(arg: &str, state: &mut State, panel: Option<&mut Panel>, picking: &mut Option<attachments::dialog::Picking>) {
    let path = arg.trim().trim_matches('"');
    if path.is_empty() {
        if cfg!(any(windows, test)) { picking.get_or_insert_with(attachments::dialog::Picking::open); } else { tell(panel, "Uso: /adjuntar <ruta de la imagen>"); }
    } else if let Some(paths) = attachments::only_images(arg) {
        attach_chosen(state, panel, Ok(paths));
    } else if !std::path::Path::new(path).is_absolute() || !std::path::Path::new(path).is_file() {
        tell(panel, "No encontré esa imagen: escribe su ruta completa.");
    } else {
        attach_chosen(state, panel, Ok(vec![path.to_owned()]));
    }
}

/// Ctrl+V (tui-five-adjustments S5): the clipboard's text into the input or the secret entry, as a paste types it
/// (`State::paste`); with no text, its image as a chip (`paste_image`, terminal-manager S3). A clipboard that cannot be
/// read says so in the chat's note.
fn paste_clipboard(state: &mut State, panel: Option<&mut Panel>) -> Action {
    match clipboard::get() {
        Ok(Some(text)) => paste_text(state, &text),
        Ok(None) => paste_image(state, panel).unwrap_or(Action::None),
        Err(error) => tell(panel, paste_failed(&error)),
    }
}

/// The clipboard's image as an `[Image #N]` chip in the input (terminal-manager S3): saved as a new PNG in the `pastes`
/// folder of the data root, the chip holding its absolute path. `None` when the clipboard holds no image, or when the
/// input cannot take one now (`State::takes_image`: nothing is saved then); a refused or unsaved image is said in the
/// chat's note and nothing is inserted. A chip focuses the input, as a pasted text does.
fn paste_image(state: &mut State, panel: Option<&mut Panel>) -> Option<Action> {
    if !state.takes_image() {
        return None;
    }
    match clipboard::save_image() {
        Ok(Some(path)) => {
            state.focus = Focus::Input;
            Some(state.paste_image(&path.to_string_lossy()))
        }
        Ok(None) => None,
        Err(error) => Some(tell(panel, error.sentence())),
    }
}

/// Alt+V (terminal-manager S3): the image chord, so the clipboard's image comes first; with no image its text is pasted
/// as Ctrl+V pastes it. A clipboard with neither says so.
fn paste_image_first(state: &mut State, mut panel: Option<&mut Panel>) -> Action {
    if let Some(action) = paste_image(state, panel.as_deref_mut()) {
        return action;
    }
    match clipboard::get() {
        Ok(Some(text)) if !text.trim().is_empty() => paste_text(state, &text),
        Ok(_) => tell(panel, NOTHING_TO_PASTE),
        Err(error) => tell(panel, paste_failed(&error)),
    }
}

/// A right click (tui-five-adjustments S5) pastes the clipboard into the input, as in the Windows console. From
/// navigation focus it focuses the input first, like a click on AETHER; under a modal, or with nothing on the clipboard,
/// nothing changes. Text comes first, as it always did (Excel and Word copy a picture of their text too); a clipboard
/// with only an image pastes it as a chip (terminal-manager S3).
fn right_click_paste(state: &mut State, panel: Option<&mut Panel>) -> Action {
    if state.modal.is_some() {
        return Action::None;
    }
    let text = match clipboard::get() {
        Ok(Some(text)) if !text.trim().is_empty() => text,
        Ok(_) => return paste_image(state, panel).unwrap_or(Action::None),
        Err(_) => return paste_clipboard(state, panel),
    };
    state.focus = Focus::Input;
    match paste_text(state, &text) {
        answer @ Action::FormPaste(_) => answer,
        _ => Action::Redraw,
    }
}

/// A paste that arrives as keystrokes (terminal-manager S1, S2). Windows Terminal types a paste as keys (and keeps
/// Ctrl+V to itself), so the keys of a paste are already queued behind `first`, while a key the user types has nothing
/// waiting behind it. Every text key queued right behind `first` (a zero-wait read) joins it into one paste; an Enter or
/// a Tab is a line break or a tab of that paste only when more text follows it, so a trailing Enter still sends and a
/// trailing Tab still completes. Releases are looked past. Windows Terminal types a long paste a line at a time, the
/// queue empty for a moment after each line's Enter (measured: at most 1 ms, over a 10.8 KB paste that took 1.5 s): from
/// the paste's second key on, an empty queue is waited on for `PASTE_GRACE` before it ends the paste, so that moment
/// neither splits it nor sends its line. A key typed alone is never waited on, unless `wait_first` says that `first` may
/// be the empty line a paste begins with. Returns the paste, or `None` when `first` stood alone; every event read that is
/// not part of the paste goes back to the front of `ahead`, in order, for the loop.
fn keystroke_paste(first: crossterm::event::KeyEvent, wait_first: bool, next_event: &mut impl FnMut(Duration) -> io::Result<Option<Event>>, ahead: &mut VecDeque<Event>) -> io::Result<Option<String>> {
    let mut text = String::new();
    // Keys taken into `text`, and the line breaks (with their events, read from the queue) not yet followed by text.
    let mut taken = 0;
    let mut pending = String::new();
    let mut held: Vec<Event> = Vec::new();
    // The paste's keys read so far, `first` included, which counts as two when it is waited on.
    let mut seen = 1 + usize::from(wait_first);
    match keys::paste_key(first) {
        Some(keys::PasteKey::Text(c)) => {
            text.push(c);
            taken = 1;
        }
        Some(keys::PasteKey::Break(c)) => pending.push(c),
        None => return Ok(None),
    }
    // The caller's own key is in `pending` (a break), but never in `held`: it is not put back.
    let mut first_pending = !pending.is_empty();
    let stop = loop {
        let event = match ahead.pop_front() {
            Some(event) => event,
            None => match next_event(Duration::ZERO)? {
                Some(event) => event,
                None if seen >= 2 => match next_event(PASTE_GRACE)? {
                    Some(event) => event,
                    None => break None,
                },
                None => break None,
            },
        };
        let Event::Key(key) = event else { break Some(event) };
        if key.kind == KeyEventKind::Release {
            continue;
        }
        if keys::paste_key(key).is_some() {
            seen += 1;
        }
        match keys::paste_key(key) {
            Some(keys::PasteKey::Text(c)) => {
                taken += held.len() + usize::from(std::mem::take(&mut first_pending)) + 1;
                held.clear();
                text.push_str(&std::mem::take(&mut pending));
                text.push(c);
            }
            Some(keys::PasteKey::Break(c)) => {
                pending.push(c);
                held.push(event);
            }
            None => break Some(event),
        }
    };
    if let Some(event) = stop {
        ahead.push_front(event);
    }
    for event in held.into_iter().rev() {
        ahead.push_front(event);
    }
    Ok((taken > 1).then_some(text))
}

/// `run_loop` plus the panels' data: `mirror` is asked on every tick and after every action, with the change key the
/// board holds, and answers with the events only when that key moved (so a quiet mirror clones nothing). A tick
/// redraws when the HUD or the panels' text changed; a Move/Select key changes the selection only in navigation focus.
///
/// `panel` is AETHER's chat (`None`: the empty shell). Its events are drained and a finished turn noticed on every tick and
/// after every key; Esc leaves input focus, Ctrl+X (or Ctrl+C with an empty input) explicitly cancels the running turn, a
/// first Ctrl+C otherwise only arms the quit (keys rule 2), a plain line (`Action::Submit`) is sent to
/// AETHER on a background thread or, while a turn runs, waits in the chat's queue (terminal-manager S14), and a refused
/// one (no chat) keeps its text in the input. Leaving the loop,
/// by `Quit`, an error or a panic, cancels a running turn and waits for it a bounded time (`Panel::shutdown` and `Drop`).
///
/// Input is handled in bursts (tui-five-adjustments S4). `next_event(wait)` waits up to `wait` for an event; after an
/// action that changes the screen the loop asks with a zero wait, so every key already queued (a fast typist, a paste
/// that arrives as keystrokes) is handled before the one frame that shows them all, and no key waits behind a redraw.
/// A run of text keys already queued in the input is one paste (`keystroke_paste`, terminal-manager S1/S2): an Enter
/// inside it is a line break and sends nothing.
fn run_loop_chat<B>(
    terminal: &mut Terminal<B>,
    next_event: impl FnMut(Duration) -> io::Result<Option<Event>>,
    hud: impl FnMut() -> Option<HudModel>,
    mirror: impl FnMut(Option<&FeedKey>) -> Option<Mirror>,
    panel: Option<Panel>,
    key_saved: impl FnMut(),
    after_draw: impl FnMut(),
) -> io::Result<()>
where
    B: Backend + Ring,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    let host = crate::terminal::client::ClientConfig::for_app();
    // The names this computer gave the hosted terminals (terminal-manager S8), read once.
    // The animations move on the monotonic clock (`motion.rs`). The loop tests that come through here keep a still one,
    // so their frames and waits are the ones they count; the tests of the animations hand `run_loop_hosted` a fake one.
    let motion = if cfg!(test) { motion::Clock::Still } else { motion::Clock::live() };
    let board = Board { aliases: settings::saved_aliases(), motion, ..Board::default() };
    run_loop_hosted(terminal, next_event, hud, mirror, panel, key_saved, after_draw, board, host)
}

/// How often the loop looks for new output of an attached terminal (terminal-manager S9) when no key comes: its frames
/// are drawn as they arrive, not on the `TICK` that keeps the HUD and the radar current.
const PANE_TICK: Duration = Duration::from_millis(30);

/// A running turn can deliver progress or a question between spinner frames. Check just its queue,
/// without advancing the animation, polling the radar or redrawing an unchanged screen.
const TURN_POLL: Duration = Duration::from_millis(10);

/// How often the answer of an open file picker (`attachments::dialog`) is looked for.
const PICKER_POLL: Duration = Duration::from_millis(100);

/// How long a paste typed as keys may leave the queue empty before it is over (`keystroke_paste`): Windows Terminal
/// pauses after each line's Enter, 1 ms at most where it was measured. It stays under Windows' fastest key repeat
/// (about 33 ms, reported as presses): a held key never chains its repeats into one endless paste (final verifier).
const PASTE_GRACE: Duration = Duration::from_millis(20);

/// How long the loop rests from reading the mirror, in times what its last reading took (the copy of the agents' events
/// and the panels rebuilt from them): this caps the share of loop time spent on costly readings. The idle tick samples
/// at or after that rest; a reading under `MIRROR_CHEAP` (nothing new to copy) adds no rest.
const MIRROR_REST: u32 = 4;
const MIRROR_CHEAP: Duration = Duration::from_millis(2);

/// How many nonblocking reads a dirty batch may use before it must draw when the idle work is due.
const DIRTY_DRAIN_LIMIT: usize = 8;

/// Coalesce cheap bursts, but don't let a busy input queue delay a visible edit until the 250 ms idle tick.
const INPUT_BATCH_BUDGET: Duration = Duration::from_millis(8);

/// Give a newly sent key one pane interval for its echo before doing a full radar refresh.
/// Keep the original cadence, cap the deferral even under continuous typing, and never catch
/// up a long pause with a burst of ticks.
fn pane_tick_due(last: &mut std::time::Instant, now: std::time::Instant, just_sent: bool) -> bool {
    let elapsed = now.duration_since(*last);
    if elapsed < TICK || (just_sent && elapsed < TICK + PANE_TICK) {
        return false;
    }
    *last = (*last + TICK).max(now - PANE_TICK);
    true
}

/// When the mirror may be read again (`MIRROR_REST`).
struct MirrorPace {
    after: std::time::Instant,
    // One owned snapshot at a time. Only pure row derivation leaves the UI thread; selection,
    // visibility changes and completion tracking are always applied against current board state.
    pending: Option<std::thread::JoinHandle<(Mirror, Vec<crate::assistant::SessionRow>)>>,
    discard: bool,
}

impl MirrorPace {
    fn new() -> Self {
        Self { after: std::time::Instant::now(), pending: None, discard: false }
    }

    fn ready(&self) -> bool {
        self.pending.as_ref().is_some_and(|job| job.is_finished())
    }

    fn poll_after(&self) -> Option<Duration> {
        // Check queued input first, but don't wait another pane interval after every keystroke
        // when the rows are ready. While the worker is busy, the loop still sleeps between polls.
        self.pending.as_ref().map(|job| if job.is_finished() { Duration::ZERO } else { PANE_TICK })
    }

    fn finish(&mut self, board: &mut Board, mirror: &mut impl FnMut(Option<&FeedKey>) -> Option<Mirror>) -> bool {
        let Some(job) = self.pending.take() else { return false };
        let result = job.join();
        if std::mem::take(&mut self.discard) { return false; }
        match result {
            Ok((snapshot, rows)) => board.apply_mirror(Some(snapshot), crate::collector::now_ms(), Some(rows)),
            Err(_) => board.sync(mirror(None), crate::collector::now_ms()),
        }
    }

    /// Periodic refresh in every view. Large snapshots take several input frames to group.
    /// Keep polling until the rows and the exact snapshot they describe are ready.
    fn sync(&mut self, board: &mut Board, mirror: &mut impl FnMut(Option<&FeedKey>) -> Option<Mirror>) -> bool {
        if self.ready() { return self.finish(board, mirror); }
        if self.pending.is_some() { return false; }
        if std::time::Instant::now() < self.after {
            return board.sync(None, crate::collector::now_ms());
        }
        let started = std::time::Instant::now();
        let Some(snapshot) = mirror(board.key()) else { return board.sync(None, crate::collector::now_ms()) };
        // A visibility-only change can supply new events under the same key. Apply it immediately.
        if board.key() != Some(&snapshot.key) && snapshot.events.as_ref().is_some_and(|events| events.len() >= 1024) {
            let job = std::thread::Builder::new().name("radar-rows".into()).spawn(move || {
                let rows = crate::assistant::session_rows_with_actors(snapshot.events.as_deref().unwrap());
                (snapshot, rows)
            });
            if let Ok(job) = job {
                self.pending = Some(job);
                self.rest(started.elapsed());
                return false;
            }
            // Thread creation failed: force a full read, even if the observer already marked a
            // visibility change as seen in the snapshot that could not be dispatched.
            return board.sync(mirror(None), crate::collector::now_ms());
        }
        let changed = board.sync(Some(snapshot), crate::collector::now_ms());
        self.rest(started.elapsed());
        changed
    }

    /// Read now for an explicit change to the radar; only periodic reads wait for the rest interval.
    fn refresh(&mut self, board: &mut Board, mirror: &mut impl FnMut(Option<&FeedKey>) -> Option<Mirror>) -> bool {
        let started = std::time::Instant::now();
        self.discard = self.pending.is_some();
        let key = if self.discard { None } else { board.key() };
        let changed = board.sync(mirror(key), crate::collector::now_ms());
        self.rest(started.elapsed());
        changed
    }

    fn rest(&mut self, cost: Duration) {
        self.after = std::time::Instant::now() + if cost < MIRROR_CHEAP { Duration::ZERO } else { cost * MIRROR_REST };
    }
}

impl Drop for MirrorPace {
    fn drop(&mut self) {
        if let Some(job) = self.pending.take() { let _ = job.join(); }
    }
}

/// `run_loop_chat` from `board` (the tests start with hosted terminals on it), attaching terminals of `host`.
#[allow(clippy::too_many_arguments)]
fn run_loop_hosted<B>(
    terminal: &mut Terminal<B>,
    mut next_event: impl FnMut(Duration) -> io::Result<Option<Event>>,
    mut hud: impl FnMut() -> Option<HudModel>,
    mut mirror: impl FnMut(Option<&FeedKey>) -> Option<Mirror>,
    mut panel: Option<Panel>,
    mut key_saved: impl FnMut(),
    mut after_draw: impl FnMut(),
    mut board: Board,
    host: crate::terminal::client::ClientConfig,
) -> io::Result<()>
where
    B: Backend + Ring,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    let mut state = State::default();
    if let Some(panel) = &panel { state.remember_messages(&panel.sent_messages()); }
    let mut picker = Picker::default();
    let mut last_model_poll = std::time::Instant::now();
    let mut selector = Selector::default();
    // The mouse selection on screen (tui-five-adjustments S5), and whether its text goes to the clipboard once drawn.
    let mut selection: Option<selection::Selection> = None;
    let mut column_drag = layout::columns::DragState::default();
    let mut sizing = false;
    let mut copy = false;
    // The hosted terminal attached in a pane (terminal-manager S9), and the workers of detached panes still finishing
    // their detach: Aether waits for them only when it quits.
    let mut attached: Option<terminal_view::Attached> = None;
    let mut leaving: Vec<std::thread::JoinHandle<()>> = Vec::new();
    // The user's looks at the screen, for «Mientras no estabas» (bandeja-riel-orbita S15).
    let mut watch = away::Watch::start(crate::collector::now_ms());
    // When the HUD and the radar were last brought up to date: an attached pane makes the loop wake more often than that.
    let mut last_tick = std::time::Instant::now();
    // When the user's own commands were last read for the `/` preview (terminal-manager S14).
    let mut own_read: Option<(std::time::Instant, String)> = None;
    // An isolated view of the selected code snapshot. Nothing typed here enters the chat.
    let code_reader = std::cell::RefCell::new(None::<chat::code_view::Viewer>);
    // The file picker of «+ Adjuntar», while it is open.
    let mut picking: Option<attachments::dialog::Picking> = None;
    // Windows Terminal keeps the press of Ctrl+V to itself and pastes only text, but its release still arrives: a V that
    // is let go without having been pressed here is that Ctrl+V, seen at the source so a paste typed as keys counts too.
    let v_down = std::cell::Cell::new(false);
    let lost_paste = std::cell::Cell::new(false);
    let mut next_event = |wait: Duration| -> io::Result<Option<Event>> {
        let event = next_event(wait)?;
        match &event {
            Some(Event::Key(key)) if matches!(key.code, crossterm::event::KeyCode::Char('v' | 'V')) => {
                let pressed = v_down.replace(key.kind != KeyEventKind::Release);
                if key.kind == KeyEventKind::Release && !pressed { lost_paste.set(true); }
            }
            Some(Event::FocusLost) => v_down.set(false),
            _ => {}
        }
        Ok(event)
    };
    // Draws a frame with the selection painted over it and returns the selection's text, read from that same frame.
    let draw = |terminal: &mut Terminal<B>, state: &State, hud: Option<&HudModel>, board: &Board, picker: &Picker, panel: Option<&Panel>, selection: Option<&mut selection::Selection>, attached: Option<&mut terminal_view::Attached>| {
        #[cfg(all(test, windows))]
        let _draw = perf::hosted_latency::timer("draw");
        coordinator::begin_frame();
        let mut text = String::new();
        let mut attached = attached;
        terminal
            .draw(|frame| {
                let frame_area = frame.area();
                // «Cambios» takes the whole screen: nothing is drawn under it, so no caret of what is there shows through.
                if board.changes.is_open() {
                    changes::render(frame, &board.changes, state.quit_hint());
                    theme::repaint(frame.buffer_mut(), Rect::default());
                    if let Some(bridge) = panel.and_then(Panel::ui_bridge) {
                        let snap = build_ui_snapshot(frame_area, state, board, panel, attached.as_deref(), code_reader.borrow().is_some());
                        let now = std::time::Instant::now();
                        let capture = bridge.should_capture_frame(&snap, now);
                        let conv = snap.conversation.clone();
                        let secret_active = snap.secret_active;
                        bridge.publish_at(snap, now);
                        if capture {
                            let mut masks = Vec::new();
                            if board.changes.takes_text() || board.changes.is_open() {
                                masks.push(crate::aether::visible_context::MaskRect {
                                    x: frame_area.x, y: frame_area.y, width: frame_area.width, height: frame_area.height,
                                    label: "[Editor oculto]",
                                });
                            }
                            bridge.push_frame(visual_capture::snapshot_buffer(
                                frame.buffer_mut(), frame_area, conv, secret_active, masks,
                            ));
                        }
                    }
                    return;
                }
                let _pin = composer::pin_scroll(selection.as_deref().and_then(selection::Selection::composer_scroll));
                let body = attached.as_ref().map(|view| view.zoom);
                match attached.as_deref_mut() {
                    Some(view) => render_attached(frame, state, hud, board, picker, panel, view),
                    None => render_board_chat(frame, state, hud, board.content(), picker, panel),
                }
                // The window `n` opened floats over the radar (terminal-manager S8).
                if let (None, Some(manage), Screen::Panels(p)) = (body, board.manage.as_ref(), screen_for(frame.area(), state)) {
                    picker::render(frame, modal_body(&p), manage);
                }
                // The Bandeja floats over everything, the attached terminal included (bandeja S1).
                if board.inbox.is_open() {
                    let entries = board.inbox.entries(inbox_items(board, panel, hud));
                    let screen = inbox_screen_of(board, &entries);
                    inbox::render(frame, &board.inbox, &entries, screen.as_deref(), crate::collector::now_ms());
                }
                let mut selection = selection;
                if let (Screen::Panels(p), Some(panel)) = (screen_of(frame.area(), state, body), panel) {
                    let area = panel.transcript_area(chat_inside(&p));
                    if let (Some(area), Some(selection)) = (area, selection.as_deref_mut().filter(|selection| selection.logical_bound())) {
                        selection.refresh(panel.rendered_rows());
                        selection.viewport(area, panel.transcript_top(), None);
                        selection.covered(panel.orders_area(chat_inside(&p)));
                    }
                    // What can be done with the passage selected, or with the message chosen.
                    if area.is_some() && answer_actions::free(state) && !board.inbox.is_open() && !board.window_open() {
                        answer_actions::render(frame, actions_row(&p, panel, area), &answer_actions::offered(selection.as_deref_mut(), panel));
                    }
                }
                if let Some(selection) = selection {
                    text = selection.text(frame.buffer_mut());
                    selection.paint(frame.buffer_mut());
                }
                if let Some(viewer) = code_reader.borrow_mut().as_mut() {
                    let area = layout::sheet(frame.area());
                    viewer.render(frame, area);
                }
                // The frame in the active theme (terminal-manager S12), after everything is drawn and before it is sent;
                // an attached terminal's pane keeps the program's own colours.
                let raw = body.and_then(|zoom| layout::attached(frame.area(), input_rows(state, frame.area(), Some(zoom)), zoom)).map_or(Rect::default(), |l| l.pane);
                theme::repaint(frame.buffer_mut(), raw);
                if let Some(bridge) = panel.and_then(Panel::ui_bridge) {
                    let code_open = code_reader.borrow().is_some();
                    let snap = build_ui_snapshot(frame_area, state, board, panel, attached.as_deref(), code_open);
                    let now = std::time::Instant::now();
                    let capture = bridge.should_capture_frame(&snap, now);
                    let conv = snap.conversation.clone();
                    let secret_active = snap.secret_active;
                    bridge.publish_at(snap, now);
                    if capture {
                        let mut masks = Vec::new();
                        if raw.width > 0 && raw.height > 0 {
                            masks.push(crate::aether::visible_context::MaskRect {
                                x: raw.x, y: raw.y, width: raw.width, height: raw.height,
                                label: "[Terminal oculta]",
                            });
                        }
                        if state.secret.is_some() {
                            if let Screen::Panels(p) = screen_of(frame_area, state, body) {
                                let box_area = layout::input_box(p.input);
                                masks.push(crate::aether::visible_context::MaskRect {
                                    x: box_area.x, y: box_area.y, width: box_area.width, height: box_area.height,
                                    label: "[Entrada secreta oculta]",
                                });
                            }
                        }
                        if code_open {
                            let sheet = layout::sheet(frame_area);
                            masks.push(crate::aether::visible_context::MaskRect {
                                x: sheet.x, y: sheet.y, width: sheet.width, height: sheet.height,
                                label: "[Editor oculto]",
                            });
                        }
                        if panel.is_some_and(Panel::chat_excluded) {
                            if let Screen::Panels(p) = screen_of(frame_area, state, body) {
                                let chat_area = chat_pane(&p);
                                masks.push(crate::aether::visible_context::MaskRect {
                                    x: chat_area.x, y: chat_area.y, width: chat_area.width, height: chat_area.height,
                                    label: "[Chat excluido oculto]",
                                });
                            }
                        }
                        bridge.push_frame(visual_capture::snapshot_buffer(
                            frame.buffer_mut(), frame_area, conv, secret_active, masks,
                        ));
                    }
                }
            })
            .map_err(io::Error::other)?;
        Ok::<_, io::Error>(text)
    };
    let mut shown = hud();
    let mut pace = MirrorPace::new();
    board.sync_missions(panel.as_ref(), crate::collector::now_ms());
    pace.refresh(&mut board, &mut mirror);
    let size = terminal.size().map_err(io::Error::other)?;
    sync_fit(&mut state, Rect::new(0, 0, size.width, size.height), board.content(), shown.as_ref().map(|hud| &hud.quota));
    board.set_phase(board.motion.phase());
    draw(terminal, &state, shown.as_ref(), &board, &picker, panel.as_ref(), None, None)?;
    after_draw();
    // Events read while looking past an Enter (`text_follows`); they are handled before anything new is read.
    let mut ahead: VecDeque<Event> = VecDeque::new();
    // The line breaks a keystroke paste ended with, put back at the front of `ahead`: each is handled as the burst's,
    // never as an Enter the user pressed (`keys::State::burst_break`, final verifier B1).
    let mut burst_breaks = 0usize;
    // Coalesce queued input into a frame, without letting a permanently ready queue block the idle work.
    let mut dirty = false;
    let mut welcome_phase = chat::sky_phase();
    let mut local_batch = false;
    let mut drain_reads = 0;
    let mut draining_since = None;
    let mut refresh_radar = false;
    // When the loop last finished the work of an idle moment (the tick, the look at the attached pane's output). That
    // work has a deadline of its own: input frames do not restart the wait for it, so steady input cannot keep the HUD,
    // the radar, the chat and the pane's output off the screen (tui-performance-five-agents S1). The deadline
    // counts from the end of the work (`idled`), never from its start: however long a frame took, the input is waited
    // for before the work is due again, so slow frames cannot keep the keys from being read either.
    let mut idle_at = std::time::Instant::now();
    let mut idled = false;
    let mut checked_input = false;
    loop {
        if std::mem::take(&mut idled) {
            idle_at = std::time::Instant::now();
            checked_input = false;
        }
        // A turn poll or animation frame (`motion.rs`), not the idle work.
        let mut framed = false;
        dirty |= coordinator::changed();
        let is_break = |event: &Event| matches!(event, Event::Key(key) if matches!(keys::paste_key(*key), Some(keys::PasteKey::Break(_))));
        let mut event = match ahead.pop_front() {
            Some(event) => {
                state.burst_break = burst_breaks > 0 && is_break(&event);
                burst_breaks = if state.burst_break { burst_breaks - 1 } else { 0 };
                Some(event)
            }
            None => {
                (state.burst_break, burst_breaks) = (false, 0);
                // Input just sent to an attached terminal: its echo is looked for every `ECHO_TICK`, not `PANE_TICK`.
                let tick = match attached.as_ref() {
                    Some(view) if view.awaiting_echo() => terminal_view::ECHO_TICK,
                    Some(_) => PANE_TICK,
                    None => TICK,
                };
                let until_idle = tick.saturating_sub(idle_at.elapsed());
                // Only while something that moves is on screen does the next frame bound the wait; at rest the loop
                // wakes as it always did.
                let moving = panel.as_ref().is_some_and(Panel::moving);
                let until_frame = if moving { board.motion.until_next() } else { None };
                let until_update = if panel.as_ref().is_some_and(Panel::busy) {
                    Some(until_frame.map_or(TURN_POLL, |wait| wait.min(TURN_POLL)))
                } else {
                    until_frame
                };
                // The file picker answers from its own process: looked at while it is open.
                let until_update = if picking.is_some() { Some(until_update.map_or(PICKER_POLL, |wait| wait.min(PICKER_POLL))) } else { until_update };
                // The radar has no pane tick of its own. While a snapshot is being grouped, check
                // for it at the pane cadence without making the HUD or mirror run more often.
                let radar = if attached.is_none() { pace.poll_after() } else { None };
                let until_update = if let Some(delay) = radar.or_else(|| board.changes.waiting().then_some(PANE_TICK)) {
                    Some(until_update.map_or(delay, |wait| wait.min(delay)))
                } else { until_update };
                let frame_due = moving && board.motion.phase() != board.phase;
                if dirty {
                    let elapsed = draining_since.get_or_insert_with(std::time::Instant::now).elapsed();
                    if copy || elapsed >= INPUT_BATCH_BUDGET || (until_idle.is_zero() && drain_reads == DIRTY_DRAIN_LIMIT) {
                        // Show the pending input now. Unread events stay queued at the source.
                        None
                    } else {
                        drain_reads = (drain_reads + 1).min(DIRTY_DRAIN_LIMIT);
                        next_event(Duration::ZERO)?
                    }
                } else if until_idle.is_zero() {
                    // One nonblocking chance for input already waiting at the deadline. The dirty
                    // drain is bounded too, so neither a typing burst nor mouse motion can starve idle.
                    if std::mem::replace(&mut checked_input, true) { None } else { next_event(Duration::ZERO)? }
                } else if frame_due {
                    // A frame the input kept from being drawn (a steady stream of mouse moves): drawn now.
                    framed = true;
                    None
                } else if let Some(wait) = until_update.filter(|wait| *wait < until_idle) {
                    framed = true;
                    next_event(wait)?
                } else {
                    next_event(until_idle)?
                }
            }
        };
        event = coalesce_mouse_moves(event, &mut ahead, &mut next_event)?;
        // Before the event is handled: what it does next already finds the images in the line.
        if let Some(chosen) = picking.as_ref().and_then(attachments::dialog::Picking::poll) {
            picking = None;
            dirty |= attach_chosen(&mut state, panel.as_mut(), chosen) != Action::None;
        }
        if lost_paste.take() && state.focus == Focus::Input && matches!(clipboard::get(), Ok(None)) {
            dirty |= paste_image(&mut state, panel.as_mut()).is_some();
        }
        // Every key, click, paste or focus regained is a look at the screen; the focus lost is the user leaving
        // (bandeja-riel-orbita S15). A mouse that only moves is not a look.
        match &event {
            Some(Event::FocusLost) => {
                watch.leave(crate::collector::now_ms());
                if let Some(s) = selection.as_mut() { s.release(); }
            }
            Some(Event::Key(key)) if key.kind == KeyEventKind::Release => {}
            Some(Event::Mouse(mouse)) if mouse.kind == MouseEventKind::Moved => {}
            Some(Event::Key(_) | Event::Mouse(_) | Event::Paste(_) | Event::FocusGained) => {
                watch.look(crate::collector::now_ms());
                quota::fleet::touch(crate::collector::now_ms());
            }
            _ => {}
        }
        if matches!(&event, Some(Event::Key(key)) if key.kind != KeyEventKind::Release)
            || matches!(&event, Some(Event::Paste(_)))
            || matches!(&event, Some(Event::Mouse(mouse)) if mouse.kind != MouseEventKind::Moved)
        {
            coordinator::user_activity();
        }
        // Keys typed for an attached terminal go to it one by one, as the child would get them from a terminal (S9). The
        // help window takes them while it is open, and F1 opens it from the terminal too (S10): no program gets an F1
        // from the pane anyway (`terminal_view::input` sends nothing for it).
        // Ctrl+1 … Ctrl+9 jump to another hosted terminal from the pane too (S8): the loop takes them, the child never does.
        let global_key = matches!(&event, Some(Event::Key(key)) if keys::is_help_key(*key) || keys::jump_key(*key).is_some());
        let terminal_keys = !board.changes.is_open() && terminal_keys_allowed(&state, attached.as_ref().is_some_and(|view| view.focus == terminal_view::Focus::Terminal), global_key);
        // The terminal attached in a pane is the one the user looks at: it is never unread (S8).
        board.watch(attached.as_ref().map(|view| view.current().id.as_str()));
        // What the attached pane did with a paste (its keys, a right click), handled as the pane's action below.
        let mut pasted = None;
        // The keys of a paste typed by the terminal are one paste, chips and line breaks included (S1, S2).
        let event = match event {
            // Typed into the editor of «Cambios», they are one paste too, the line breaks it ended with included.
            Some(Event::Key(key)) if board.changes.is_open() => match keys::paste_key(key).filter(|_| board.changes.takes_text()) {
                Some(_) => match keystroke_paste(key, false, &mut next_event, &mut ahead)? {
                    Some(mut text) => {
                        while let Some(Some(keys::PasteKey::Break(c))) = ahead.front().map(|event| if let Event::Key(key) = event { keys::paste_key(*key) } else { None }) {
                            text.push(c);
                            ahead.pop_front();
                        }
                        Some(Event::Paste(text))
                    }
                    None => Some(Event::Key(key)),
                },
                None => Some(Event::Key(key)),
            },
            Some(Event::Key(key)) if !terminal_keys && state.takes_paste_keys() && keys::paste_key(key).is_some() => match keystroke_paste(key, false, &mut next_event, &mut ahead)? {
                // Two or three quick keys answer the form of AETHER's questions (keys rule 27): one by one, as pressed.
                Some(text) if state.form_open() && text.chars().count() <= 3 => {
                    for c in text.chars().skip(1).collect::<Vec<_>>().into_iter().rev() {
                        let code = match c { '\n' => KeyCode::Enter, '\t' => KeyCode::Tab, c => KeyCode::Char(c) };
                        ahead.push_front(Event::Key(event::KeyEvent::new(code, event::KeyModifiers::NONE)));
                    }
                    Some(Event::Key(key))
                }
                Some(text) => {
                    // Its trailing line breaks were put back first in `ahead`, in order.
                    burst_breaks = ahead.iter().take_while(|event| is_break(event)).count();
                    Some(Event::Paste(text))
                }
                None => Some(Event::Key(key)),
            },
            // A launch choice opens by itself and its Enter starts the agent, so a text pasted for the chat must not answer
            // it with its line breaks: a run of keys that holds one, wherever it is, is dropped whole, as a paste is under
            // any window. A run without any is the keys it was, one by one (`ahead` then has the rest, already seen).
            Some(Event::Key(key)) if ahead.is_empty() && state.modal == Some(Modal::Provider) && picker.launch_id().is_some() && keys::paste_key(key).is_some() => match keystroke_paste(key, is_break(&Event::Key(key)), &mut next_event, &mut ahead)? {
                Some(text) => {
                    let breaks = ahead.iter().take_while(|event| is_break(event)).count();
                    if breaks > 0 || text.contains(['\n', '\t']) {
                        ahead.drain(..breaks);
                        // Whoever pasted it is still busy with the chat.
                        picker.takes_key(true, std::time::Instant::now());
                        Some(Event::Paste(text))
                    } else {
                        for c in text.chars().skip(1).collect::<Vec<_>>().into_iter().rev() {
                            ahead.push_front(Event::Key(event::KeyEvent::new(KeyCode::Char(c), event::KeyModifiers::NONE)));
                        }
                        Some(Event::Key(key))
                    }
                }
                None => Some(Event::Key(key)),
            },
            // Typed into an attached pane (S9), they reach its child in one write: one key at a time a long paste
            // overflowed the pane's queue, and each Enter of a multi-line one reached a hosted agent as the user's. A
            // `Ctrl+B` command, the history mode and its search keep their keys.
            Some(Event::Key(key)) if terminal_keys && attached.as_ref().is_some_and(terminal_view::Attached::takes_paste_keys) && keys::paste_key(key).is_some() => {
                if let Some(mut text) = keystroke_paste(key, false, &mut next_event, &mut ahead)? {
                    // A paste of more than one line is pasted whole, as a terminal pastes it: the line breaks it ended
                    // with go inside it, never as Enters of their own.
                    if text.contains('\n') {
                        while let Some(Some(keys::PasteKey::Break(c))) = ahead.front().map(|event| if let Event::Key(key) = event { keys::paste_key(*key) } else { None }) {
                            text.push(c);
                            ahead.pop_front();
                        }
                    }
                    let unselected = selection.take().is_some_and(|s| !s.is_empty());
                    pasted = attached.as_mut().map(|view| match view.typed(&text) {
                        terminal_view::Outcome::None if unselected => terminal_view::Outcome::Redraw,
                        outcome => outcome,
                    });
                }
                Some(Event::Key(key))
            }
            other => other,
        };
        // The attached panes take the mouse events over their cells first (S9): a child that asked for the mouse gets
        // it, the wheel moves the pane's history, a left press anchors a selection bounded to the pane (read from the
        // frame, never bound to the chat's rows) and a right click pastes into the child. A modal, the command preview
        // drawn over the pane, and the drags and the release of a selection in progress stay the loop's.
        let pane_action = match (&event, attached.as_mut()) {
            (Some(Event::Mouse(m)), Some(view)) if state.modal.is_none() && !board.inbox.is_open() && !board.changes.is_open() => {
                let size = terminal.size().map_err(io::Error::other)?;
                let at = Position::new(m.column, m.row);
                let popup = match (state.preview(), screen_of(Rect::new(0, 0, size.width, size.height), &state, Some(view.zoom))) {
                    (Some(preview), Screen::Panels(p)) => layout::preview_area_with_width(&p, preview.rows(), preview.popup_width()),
                    _ => None,
                };
                let selecting = selection.as_ref().is_some_and(selection::Selection::held) && matches!(m.kind, MouseEventKind::Drag(_) | MouseEventKind::Up(_));
                if selecting || popup.is_some_and(|area| area.contains(at)) {
                    None
                } else {
                    let pointer = view.mouse(*m);
                    // A press on a pane gave it the keys; it also ends a selection on screen, as anywhere else.
                    let unselected = pointer != terminal_view::Pointer::Pass && matches!(m.kind, MouseEventKind::Down(_)) && selection.take().is_some_and(|s| !s.is_empty());
                    // A wheel that moved a pane's history put other text under its cells: a selection read from the
                    // screen's cells would highlight and copy that text, so it ends; the chat's reads its own rows, which
                    // did not move, and stays (staff-dsml-tui-selection S10). The `Redraw` below draws it gone.
                    if pointer == terminal_view::Pointer::Redraw && matches!(m.kind, MouseEventKind::ScrollUp | MouseEventKind::ScrollDown) {
                        selection.take_if(|s| !s.logical_bound() && !s.composer_bound());
                    }
                    if view.focus == terminal_view::Focus::Terminal {
                        state.focus = Focus::Navigation;
                    }
                    match pointer {
                        terminal_view::Pointer::Pass => None,
                        terminal_view::Pointer::Taken => Some(if unselected { Action::Redraw } else { Action::None }),
                        terminal_view::Pointer::Redraw => Some(Action::Redraw),
                        terminal_view::Pointer::Select(cells) => {
                            selection = Some(selection::Selection::in_transcript(at, Some(cells)));
                            Some(Action::Redraw)
                        }
                        terminal_view::Pointer::Paste => Some(match clipboard::get() {
                            Ok(Some(text)) => {
                                pasted = Some(view.paste(&text));
                                Action::None
                            }
                            Ok(None) => Action::None,
                            Err(error) => {
                                if let Some(panel) = panel.as_mut() { panel.tell(paste_failed(&error).to_owned()); }
                                Action::Redraw
                            }
                        }),
                    }
                }
            }
            _ => None,
        };
        let pane_action = match pasted {
            Some(outcome) => Some(attached_outcome(outcome, &mut attached, &mut leaving, &mut state, panel.as_mut())),
            None => pane_action,
        };
        let mut local_input = false;
        let action = match event {
            _ if pane_action.is_some() => pane_action.unwrap_or(Action::None),
            // A test script's Ctrl+C (`one_at_a_time`): the confirmed quit, with no frame for the first press.
            #[cfg(test)]
            Some(ref event) if *event == scripted_quit() => Action::Quit,
            None if dirty => {
                dirty = false;
                drain_reads = 0;
                draining_since = None;
                let local_only = std::mem::take(&mut local_batch);
                // Usually use the board and HUD already on screen. Explicit visibility commands may have changed
                // the radar by now, so read it before acknowledging their input. Do not move the idle deadline.
                if std::mem::take(&mut refresh_radar) {
                    board.sync_missions(panel.as_ref(), crate::collector::now_ms());
                    pace.refresh(&mut board, &mut mirror);
                }
                if let Some(panel) = panel.as_mut() {
                    panel.hold_selection(selection.as_ref().is_some_and(|s| s.dragging()));
                    panel.select_session_with_folder(board.selected_session(), board.selected_folder().as_deref());
                    say_finished(panel, board.take_finished());
                    // Paint edits and scrolling against the transcript already on screen. Draining
                    // incoming text here would lay out the entire chat before showing the input.
                    // Turn and idle polls keep their independent deadlines, even under steady input.
                    if !local_only { panel.poll(); }
                    sync_launch_picker(&mut state, &mut picker, panel, board.manage.is_none());
                    state.form = panel.form_keys();
                    panel.animate();
                    answer_requests(terminal, panel, &mut board, &mut state, &mut attached, &mut leaving, &mut selection, &host)?;
                }
                if let Some(view) = attached.as_mut() {
                    view.take_dirty();
                    view.expire_hint();
                }
                sync_model_names(&mut state, panel.as_ref());
                sync_mentions(&mut state, &mut board);
                sync_own_commands(&mut state, panel.as_ref(), &mut own_read, &board);
                // The Bandeja's watch follows the item now selected (bandeja S1).
                sync_inbox_screen(&mut board, panel.as_ref(), shown.as_ref(), &host);
                let size = terminal.size().map_err(io::Error::other)?;
                board.sync_changes(Rect::new(0, 0, size.width, size.height));
                sync_fit(&mut state, Rect::new(0, 0, size.width, size.height), board.content(), shown.as_ref().map(|hud| &hud.quota));
                board.set_phase(board.motion.phase());
                let text = draw(terminal, &state, shown.as_ref(), &board, &picker, panel.as_ref(), selection.as_mut(), attached.as_mut())?;
                after_draw();
                // A finished selection: its text, read from the frame that shows it, goes to the clipboard, and the chat
                // says so on one more frame.
                if std::mem::take(&mut copy) {
                    let note = copy_selection(&text);
                    if let Some(panel) = panel.as_mut() {
                        tell_copy(panel, note);
                        draw(terminal, &state, shown.as_ref(), &board, &picker, Some(&*panel), selection.as_mut(), attached.as_mut())?;
                        after_draw();
                    }
                }
                continue;
            }
            // A turn poll or animation frame. Idle work keeps its own deadline (`idled` stays false);
            // only new content or a new animation phase needs a draw.
            None if framed && (attached.is_some() || !pace.ready()) => {
                let mut streamed = false;
                if let Some(panel) = panel.as_mut() {
                    panel.hold_selection(selection.as_ref().is_some_and(|s| s.dragging()));
                    streamed = panel.poll_turn_events();
                }
                let moved = board.set_phase(board.motion.phase());
                if moved {
                    if let Some(panel) = panel.as_mut() {
                        panel.animate();
                    }
                }
                // Changes covers the board. Paint incoming files promptly, not animations behind them.
                let redraw = if board.changes.is_open() {
                    let size = terminal.size().map_err(io::Error::other)?;
                    board.sync_changes(Rect::new(0, 0, size.width, size.height))
                } else { moved || streamed };
                if redraw {
                    draw(terminal, &state, shown.as_ref(), &board, &picker, panel.as_ref(), selection.as_mut(), attached.as_mut())?;
                    after_draw();
                }
                continue;
            }
            None => {
                // A finished background snapshot can use this frame, not the next idle deadline.
                idled = !framed;
                // An attached terminal's output is drawn as it comes; the HUD, the radar and the chat keep their tick.
                let output = attached.as_ref().is_some_and(terminal_view::Attached::take_dirty);
                let hint_expired = attached.as_mut().is_some_and(terminal_view::Attached::expire_hint);
                let now = std::time::Instant::now();
                let due = match attached.as_ref() {
                    Some(view) => pane_tick_due(&mut last_tick, now, view.current().sent_within(PANE_TICK)),
                    None if framed => false,
                    None => { last_tick = now; true }
                };
                if !due && !pace.ready() {
                    if output || hint_expired {
                        board.set_phase(board.motion.phase());
                        draw(terminal, &state, shown.as_ref(), &board, &picker, panel.as_ref(), selection.as_mut(), attached.as_mut())?;
                        after_draw();
                    }
                    continue;
                }
                #[cfg(all(test, windows))]
                let tick = perf::hosted_latency::timer("periodic");
                let size = terminal.size().map_err(io::Error::other)?;
                let screen = screen_of(Rect::new(0, 0, size.width, size.height), &state, attached.as_ref().map(|view| view.zoom));
                quota::fleet::on_screen(corner_shown(live_screen(screen, panel.as_ref()), &state));
                let now = if due { hud() } else { shown.clone() };
                let groups = board.sync_missions(panel.as_ref(), crate::collector::now_ms());
                let panels = pace.sync(&mut board, &mut mirror) || groups;
                // A running turn also moves its live row (spinner, seconds): that alone is worth a frame.
                let mut chat = false;
                if let Some(panel) = panel.as_mut() {
                    panel.hold_selection(selection.as_ref().is_some_and(|s| s.dragging()));
                    panel.select_session_with_folder(board.selected_session(), board.selected_folder().as_deref());
                    say_finished(panel, board.take_finished());
                    let told = say_away(panel, &mut watch, &board);
                    let polled = panel.poll();
                    chat = panel.animate() || polled || told;
                    // Reuse the idle poll, never wake a resting terminal for a decoration.
                    if panel.log().entries().next().is_none() && panel.activity().is_none() {
                        let phase = chat::sky_phase();
                        chat |= phase != welcome_phase;
                        welcome_phase = phase;
                    }
                    chat |= sync_launch_picker(&mut state, &mut picker, panel, board.manage.is_none());
                    let form = panel.form_keys();
                    chat |= std::mem::replace(&mut state.form, form) != form;
                    if matches!(state.modal, Some(Modal::Provider)) && last_model_poll.elapsed() >= std::time::Duration::from_secs(1) {
                        last_model_poll = std::time::Instant::now();
                        chat |= picker.refresh_models();
                    }
                    chat |= answer_requests(terminal, panel, &mut board, &mut state, &mut attached, &mut leaving, &mut selection, &host)?;
                }
                // An armed quit that got no second Ctrl+C in time takes its hint away (keys rule 2).
                let disarmed = state.expire_quit(crate::collector::now_ms());
                // The files of an `@` word that came in from their listing show on this frame (terminal-manager S14).
                let mentioned = sync_mentions(&mut state, &mut board);
                sync_own_commands(&mut state, panel.as_ref(), &mut own_read, &board);
                // The open Bandeja's preview shows the selected hosted terminal's screen as it changes (bandeja S1).
                let screened = sync_inbox_screen(&mut board, panel.as_ref(), now.as_ref(), &host);
                // New sessions or quota readings resize the radar and the quota panel (chat-libre-segundo-plano S3).
                let size = terminal.size().map_err(io::Error::other)?;
                let changed = board.sync_changes(Rect::new(0, 0, size.width, size.height));
                let fit = state.fit;
                sync_fit(&mut state, Rect::new(0, 0, size.width, size.height), board.content(), now.as_ref().map(|hud| &hud.quota));
                let refit = state.fit != fit;
                #[cfg(all(test, windows))]
                drop(tick);
                if now != shown || panels || chat || disarmed || output || hint_expired || mentioned || refit || screened || changed {
                    shown = now;
                    sync_model_names(&mut state, panel.as_ref());
                    board.set_phase(board.motion.phase());
                    draw(terminal, &state, shown.as_ref(), &board, &picker, panel.as_ref(), selection.as_mut(), attached.as_mut())?;
                    after_draw();
                }
                continue;
            }
            Some(ref input @ (Event::Key(_) | Event::Mouse(_) | Event::Paste(_))) if code_reader.borrow().is_some() => {
                let size = terminal.size().map_err(io::Error::other)?;
                let area = Rect::new(0, 0, size.width, size.height);
                let result = {
                    let mut reader = code_reader.borrow_mut();
                    let viewer = reader.as_mut().expect("open code reader");
                    let area = if viewer.is_fullscreen() { area } else { layout::sheet(area) };
                    match input {
                        Event::Key(key) => viewer.handle_key(*key, area),
                        Event::Mouse(mouse) => viewer.handle_mouse(*mouse, area),
                        _ => chat::code_view::Event::Handled,
                    }
                };
                match result {
                    chat::code_view::Event::Close => { code_reader.take(); }
                    chat::code_view::Event::Copy(text) => {
                        if let Some(p) = panel.as_mut() { tell_copy(p, copy_text(&text, COPY_EMPTY)); }
                    }
                    chat::code_view::Event::Handled => {}
                }
                Action::Redraw
            }
            // «Cambios» takes every key, click and paste while it is open; Ctrl+C too when quitting would lose what was
            // typed in its editor.
            Some(Event::Key(key)) if board.changes.is_open() && (board.changes.unsaved() || !(key.code == KeyCode::Char('c') && key.modifiers.contains(crossterm::event::KeyModifiers::CONTROL))) => {
                let size = terminal.size().map_err(io::Error::other)?;
                let outcome = board.changes.key(key, Rect::new(0, 0, size.width, size.height));
                act_changes(outcome, &mut board, panel.as_mut())
            }
            Some(Event::Mouse(event)) if board.changes.is_open() => {
                let size = terminal.size().map_err(io::Error::other)?;
                let outcome = board.changes.mouse(event, Rect::new(0, 0, size.width, size.height));
                act_changes(outcome, &mut board, panel.as_mut())
            }
            Some(Event::Paste(text)) if board.changes.is_open() => {
                let size = terminal.size().map_err(io::Error::other)?;
                let outcome = board.changes.paste(&text, Rect::new(0, 0, size.width, size.height));
                act_changes(outcome, &mut board, panel.as_mut())
            }
            // The open Bandeja (bandeja S3) takes every key but Ctrl+C, which keeps arming the quit, and every click and
            // wheel notch; a paste does nothing under it.
            Some(Event::Key(key)) if board.inbox.is_open() && !(key.code == KeyCode::Char('c') && key.modifiers.contains(crossterm::event::KeyModifiers::CONTROL)) => {
                if key.kind == KeyEventKind::Release {
                    Action::None
                } else {
                    match inbox::key(key) {
                        Some(tray) => act_inbox(tray, &mut board, panel.as_mut(), shown.as_ref(), &mut state, &host),
                        None => Action::None,
                    }
                }
            }
            Some(Event::Mouse(event)) if board.inbox.is_open() => {
                let size = terminal.size().map_err(io::Error::other)?;
                let entries = board.inbox.entries(inbox_items(&board, panel.as_ref(), shown.as_ref()));
                match inbox::mouse(&board.inbox, Rect::new(0, 0, size.width, size.height), &entries, event) {
                    Some(tray) => act_inbox(tray, &mut board, panel.as_mut(), shown.as_ref(), &mut state, &host),
                    None => Action::None,
                }
            }
            Some(Event::Paste(_)) if board.inbox.is_open() => Action::None,
            // The window `n` opened over the radar (terminal-manager S8) takes every key and paste while it is open; the
            // mouse does nothing under it. It is drawn over the radar only, so while a pane is attached (an `/open` that
            // arrived with the window open) it waits unseen and the keys go to the pane; it is back once the pane closes.
            Some(Event::Key(key)) if board.manage.is_some() && attached.is_none() => {
                let outcome = board.manage.as_mut().map_or(picker::Outcome::None, |manage| manage.key(key));
                managed(outcome, &mut board, panel.as_mut())
            }
            Some(Event::Paste(text)) if board.manage.is_some() && attached.is_none() => {
                let outcome = board.manage.as_mut().map_or(picker::Outcome::None, |manage| manage.paste(&text));
                managed(outcome, &mut board, panel.as_mut())
            }
            Some(Event::Mouse(_)) if board.manage.is_some() && attached.is_none() => Action::None,
            Some(Event::Mouse(m)) if sizing && matches!(m.kind, MouseEventKind::Drag(MouseButton::Left) | MouseEventKind::Up(MouseButton::Left)) => {
                let size = terminal.size().map_err(io::Error::other)?;
                column_drag.move_to(Rect::new(0, 0, size.width, size.height), m.column);
                if matches!(m.kind, MouseEventKind::Up(_)) {
                    sizing = false;
                    if let (Err(err), Some(panel)) = (column_drag.finish(), panel.as_mut()) {
                        panel.tell_transient(format!("No se guardaron las columnas: {err}"));
                    }
                }
                Action::Redraw
            }
            Some(Event::Mouse(m)) if m.kind == MouseEventKind::Down(MouseButton::Left)
                && state.modal.is_none() && state.secret.is_none() && !board.window_open() && attached.is_none()
                && panel.as_ref().is_some_and(|p| !p.live_test.is_open())
                && {
                    let size = terminal.size().map_err(io::Error::other)?;
                    matches!(screen_for(Rect::new(0, 0, size.width, size.height), &state),
                        Screen::Panels(p) if layout::is_rail(&p) && m.row >= p.aether.y && m.row <= layout::input_box(p.input).bottom()
                            && column_drag.begin(&p, m.column))
                } => {
                sizing = true;
                selection = None;
                Action::Redraw
            }
            Some(Event::Key(key)) if key.kind == KeyEventKind::Press && layout::columns::is_key(key) && interface::rail()
                && state.modal.is_none() && state.secret.is_none() && !board.window_open() && attached.is_none() => {
                if let (Some(Err(err)), Some(panel)) = (layout::columns::handle_key(key), panel.as_mut()) {
                    panel.tell_transient(format!("No se guardaron las columnas: {err}"));
                }
                selection = None;
                Action::Redraw
            }
            Some(Event::Key(key)) if key.code == KeyCode::F(4) && key.kind == KeyEventKind::Press
                && state.modal.is_none() && state.secret.is_none() && !board.window_open()
                && panel.is_some() && attached.is_none() => {
                state.inspector = state.inspector.next();
                selection = None;
                Action::Redraw
            }
            // The corner of the quotas shows the machines instead, or the quotas again.
            Some(Event::Key(key)) if key.code == KeyCode::F(8) && key.kind == KeyEventKind::Press && key.modifiers.is_empty()
                && state.modal.is_none() && state.secret.is_none() && !board.window_open() && attached.is_none() => {
                let size = terminal.size().map_err(io::Error::other)?;
                let screen = live_screen(screen_of(Rect::new(0, 0, size.width, size.height), &state, None), panel.as_ref());
                turn_corner(!quota::fleet::showing(), screen, &mut state, panel.as_mut());
                shown = hud();
                selection = None;
                Action::Redraw
            }
            Some(Event::Key(key)) if key.code == KeyCode::F(6) && key.kind == KeyEventKind::Press
                && state.modal.is_none() && state.secret.is_none() && !board.window_open() && attached.is_none() => {
                if let Some(p) = panel.as_mut() {
                    let blocks = chat::code_view::code_blocks(p.log());
                    let selected = blocks.len().saturating_sub(1);
                    *code_reader.borrow_mut() = chat::code_view::Viewer::with_blocks(blocks, selected);
                    if code_reader.borrow().is_none() { p.tell_transient("No hay bloques de código en esta conversación.".into()); }
                }
                selection = None;
                Action::Redraw
            }
            // A launch choice that just opened by itself: what the user was typing was for the chat, and its Enter launches
            // nothing (`Picker::takes_key`).
            Some(Event::Key(key)) if key.kind != KeyEventKind::Release && state.modal == Some(Modal::Provider) && picker.launch_id().is_some()
                && !key.modifiers.contains(crossterm::event::KeyModifiers::CONTROL)
                && !picker.takes_key(matches!(key.code, KeyCode::Char(_)), std::time::Instant::now()) => Action::None,
            // A key for the attached terminal (S9): its bytes go to the child, Ctrl+C included; Ctrl+] detaches.
            Some(Event::Key(key)) if terminal_keys => {
                let unselected = key.kind != KeyEventKind::Release && selection.take().is_some_and(|s| !s.is_empty());
                let outcome = attached.as_mut().map_or(terminal_view::Outcome::None, |view| view.key(key, &board.switchable()));
                let action = attached_outcome(outcome, &mut attached, &mut leaving, &mut state, panel.as_mut());
                if unselected && action == Action::None { Action::Redraw } else { action }
            }
            Some(Event::Paste(text)) if terminal_keys => {
                let outcome = attached.as_mut().map_or(terminal_view::Outcome::None, |view| view.paste(&text));
                attached_outcome(outcome, &mut attached, &mut leaving, &mut state, panel.as_mut())
            }
            // Ctrl+B in the chat gives the keys back to the attached terminal, the draft kept (S9); Esc does too, through
            // the input's own way out below. A modal or the secret entry keeps its keys.
            Some(Event::Key(key)) if attached.is_some() && terminal_view::is_prefix(key) && state.modal.is_none() && state.secret.is_none() => {
                if let Some(view) = attached.as_mut() {
                    view.focus_terminal();
                }
                state.focus = Focus::Navigation;
                Action::Redraw
            }
            // Ctrl+] in the chat detaches too, as the pane's status bar offers it there (S9): no typing uses it. AltGr
            // (reported as Ctrl+Alt) types `]` on many layouts, so with Alt it stays a character. A modal or the secret
            // entry keeps its keys, as for Ctrl+B.
            Some(Event::Key(key)) if attached.is_some() && terminal_view::is_detach(key) && !key.modifiers.contains(event::KeyModifiers::ALT) && state.modal.is_none() && state.secret.is_none() => {
                attached_outcome(terminal_view::Outcome::Detach(terminal_view::DETACHED.into()), &mut attached, &mut leaving, &mut state, panel.as_mut())
            }
            Some(Event::Key(key)) => {
                // Any key ends a selection on screen (tui-five-adjustments S5); it then needs a frame without it.
                let mut previous = if key.kind == KeyEventKind::Release { None } else { selection.take() };
                let unselected = previous.as_ref().is_some_and(|s| !s.is_empty());
                // The key machine is told whether a detail window is on screen: its keys then go to the window (keys rule 9).
                state.window = board.window_open();
                // ...and the clock and whether a turn runs that nobody cancelled yet (keys rule 2): once a Ctrl+C or Ctrl+X
                // has cancelled it, the next Ctrl+C arms the quit even if the turn has not ended. A queued message's turn
                // that starts after it is a new one (terminal-manager S14).
                state.busy = panel.as_ref().is_some_and(Panel::uncancelled);
                state.merge_activity = panel.as_ref().is_some_and(|panel| panel.merges.active());
                // ...and whether the conversation is longer than its panel: after Esc the arrows scroll it (keys rule 6).
                state.chat_scrolls = state.reading && state.focus == Focus::Navigation && panel.as_ref().is_some_and(Panel::can_scroll);
                // ...and whether a `!` line runs, which Ctrl+C stops first (keys rule 24).
                state.shell = panel.as_ref().is_some_and(Panel::shell_running);
                // ...and what the keys of AETHER's open question may answer, read from the engine now, and how many
                // messages wait in the queue (keys rules 18, 19).
                state.question = panel.as_ref().map_or(keys::Question::None, Panel::question_keys);
                // ...and whether the form of its questions takes them (keys rule 27).
                state.form = panel.as_ref().map_or(chat::FormKeys::None, Panel::form_keys);
                // ...and what the digits of the chat's open selector choose (keys rule 25), read the same way: each button
                // the last frame showed, by the screen that frame was drawn with, as a click finds it.
                state.choices = match panel.as_ref() {
                    Some(panel) => {
                        let size = terminal.size().map_err(io::Error::other)?;
                        match screen_of(Rect::new(0, 0, size.width, size.height), &state, attached.as_ref().map(|view| view.zoom)) {
                            Screen::Panels(p) => panel.choices_on_screen(theme::block(AETHER_TITLE).inner(chat_pane(&p))),
                            _ => Vec::new(),
                        }
                    }
                    None => Vec::new(),
                };
                state.queued = panel.as_ref().map_or(0, Panel::queue_len);
                // ...and the reply the chat suggests the user could write next, which Tab copies into an empty input (keys rule 26).
                state.ghost = panel.as_ref().and_then(Panel::ghost);
                state.now_ms = crate::collector::now_ms();
                // ...and how far the help window it draws scrolls (keys rule 10).
                if state.modal == Some(Modal::Legend) {
                    let size = terminal.size().map_err(io::Error::other)?;
                    measure_help(Rect::new(0, 0, size.width, size.height), &mut state, attached.as_ref());
                }
                // Esc never discards a live proposal nor cancels a running response: it only leaves focus, closes
                // modals/search/filter/windows (the key machine owns all of that). Ctrl+X (or Ctrl+C on an empty input)
                // is the explicit cancel (`Action::CancelTurn`), so a proposal the user did not mean to drop survives.
                // ...and what an `@` word may complete to, so Tab and Enter take the list that was drawn (keys rule 23).
                sync_mentions(&mut state, &mut board);
                sync_own_commands(&mut state, panel.as_ref(), &mut own_read, &board);
                // F2 talks and Esc silences the voice (voz-windows D4), before the key machine could give Esc any of its
                // other meanings; Esc is the voice's only while it listens or speaks. A modal or the secret entry keeps its keys.
                let cloud_key = state.modal.is_none() && state.secret.is_none()
                    && panel.as_mut().is_some_and(|p| p.integrations_key(key));
                let voice_key = !cloud_key && match (keys::voice_key(key), panel.as_mut()) {
                    (Some(keys::VoiceKey::Talk), Some(panel)) if state.modal.is_none() && state.secret.is_none() => {
                        panel.voice_talk(board.selected_session());
                        true
                    }
                    (Some(keys::VoiceKey::Stop), Some(panel)) if state.modal.is_none() && state.secret.is_none() => panel.voice_escape(),
                    _ => false,
                };
                let special = if !cloud_key && answer_actions::free(&state) && !state.window && key.kind == KeyEventKind::Press {
                    panel.as_mut().is_some_and(|p| {
                        if let Some(choice) = answer_actions::key(key) {
                            if answer_actions::apply(choice, previous.as_mut().filter(|s| !s.is_empty()), p, &mut state) { return true; }
                        }
                        // Esc only lets go of the message chosen: it has nothing else to leave while there is one.
                        if key.code == crossterm::event::KeyCode::Esc { return p.unpick(); }
                        if key.modifiers != crossterm::event::KeyModifiers::ALT { return false; }
                        match key.code {
                            crossterm::event::KeyCode::Char('m' | 'M') => p.pick_previous(),
                            crossterm::event::KeyCode::Char('u' | 'U') => p.fold_user(None),
                            crossterm::event::KeyCode::Char('g' | 'G') => { p.jump_quote(state.quote.as_deref()); true }
                            _ => false,
                        }
                    })
                } else { false };
                let copy_shortcut = !cloud_key && !voice_key && !special
                    && unselected
                    && state.modal.is_none()
                    && state.secret.is_none()
                    && state.quit_hint().is_none()
                    && key.kind == KeyEventKind::Press
                    && key.modifiers == event::KeyModifiers::CONTROL
                    && matches!(key.code, KeyCode::Char('c' | 'C'));
                if copy_shortcut {
                    if let Some(text) = previous.as_ref().and_then(selection::Selection::logical_text) {
                        let note = copy_selection(&text);
                        if let Some(panel) = panel.as_mut() {
                            tell_copy(panel, note);
                        }
                    }
                }
                let editing = state.takes_paste_keys() && (matches!(keys::paste_key(key), Some(keys::PasteKey::Text(_)))
                    || matches!(key.code, KeyCode::Backspace | KeyCode::Delete));
                let action = if cloud_key || voice_key || special || copy_shortcut { Action::Redraw } else { match state.handle(key) {
                    Action::Redraw if editing => {
                        local_input = true;
                        Action::Redraw
                    }
                    Action::QuoteSelection => {
                        if let Some(s) = previous.as_mut().filter(|s| !s.is_empty()) {
                            if let Some(text) = panel.as_ref().and_then(|p| p.selected_answer(s)) {
                                state.set_quote(&text);
                            }
                        } else {
                            state.quote = None;
                        }
                        Action::Redraw
                    }
                    // Ctrl+V (tui-five-adjustments S5): the system clipboard, pasted where the key was pressed.
                    Action::PasteClipboard => paste_clipboard(&mut state, panel.as_mut()),
                    // Alt+V (terminal-manager S3): the clipboard's image as a chip, else its text.
                    Action::PasteImage => paste_image_first(&mut state, panel.as_mut()),
                    other => other,
                } };
                // Any other key lets go of the message chosen, as it ends a selection: what is typed now is not about it.
                // Only reading on keeps it.
                let unselected = unselected || (!special && key.kind != KeyEventKind::Release && !matches!(action, Action::ChatScroll(_))
                    && panel.as_mut().is_some_and(|panel| panel.unpick()));
                // «Riel · Órbita»: Enter on an agent opens its hosted terminal, by the route `o` takes in the classic
                // interface (with none to open the chat says so, as it does for `o`); on a project it folds it, as before.
                let action = if action == Action::Select && interface::rail() && !board.selection.selected_is_header() { Action::OpenTerminal } else { action };
                // With a terminal attached the input never falls back to the radar (it is not on screen): leaving it
                // gives the keys back to the terminal (S9).
                if let (Some(view), Focus::Navigation) = (attached.as_mut(), state.focus) {
                    view.focus_terminal();
                }
                // A key for the detail windows redraws only when it changed something in them.
                let action = match action {
                    Action::Window(win) => {
                        let size = terminal.size().map_err(io::Error::other)?;
                        if board.window(win, detail_size_with(Rect::new(0, 0, size.width, size.height), chatting(&state), input_rows(&state, Rect::new(0, 0, size.width, size.height), None), state.fit)) { action } else { Action::None }
                    }
                    other => other,
                };
                // Esc (or `q`) in the model step goes back to the providers instead of closing: the key machine closed the modal, so it is reopened.
                let action = if action == Action::ModalClose && picker.back() {
                    state.modal = Some(if picker.choice_command().is_some() { Modal::Choice } else { Modal::Provider });
                    Action::Redraw
                } else {
                    action
                };
                // The search of the open picker the key machine holds (keys rule 3): Enter with nothing left chooses nothing
                // (the search it ends was still applied), then the rows narrow to the search before a move walks them; a
                // picker without a list to search drops it.
                let action = if action == Action::ModalChoose && picker.no_match() { Action::Redraw } else { action };
                if state.modal.is_some() && !picker.set_filter(state.modal_query()) {
                    state.end_modal_search();
                }
                // The radar filter the key machine holds (terminal-manager S8), before a Move walks what it left.
                let filtered = board.set_filter(state.filter_query(), crate::collector::now_ms());
                // The machine emits Move/Select in navigation focus only (S14); the focus check is a second guard. Ctrl+N
                // jumps from the input too (keys rule 17).
                let jump = matches!(action, Action::Jump(_));
                // A held arrow can have queued several identical repeats. Apply every
                // step but build detail only for the row that will actually be drawn.
                if matches!(action, Action::Move(_)) && state.focus == Focus::Navigation && state.modal.is_none()
                    && key.kind == KeyEventKind::Repeat && matches!(key.code, KeyCode::Up | KeyCode::Down)
                {
                    for _ in 0..32 {
                        let next = match ahead.pop_front() { Some(next) => Some(next), None => next_event(Duration::ZERO)? };
                        let Some(next) = next else { break };
                        if next != Event::Key(key) {
                            ahead.push_front(next);
                            break;
                        }
                        board.selection.apply(&action, &board.ids);
                    }
                }
                let moved = (state.focus == Focus::Navigation || jump) && state.modal.is_none() && board.act(&action, crate::collector::now_ms());
                // An attached pane follows Ctrl+N to the terminal it selected, its zoom and its focus kept (S8).
                let switched = match (&action, attached.as_mut(), board.selected_terminal()) {
                    (Action::Jump(n), Some(view), Some(target)) if board.jump_target(*n).is_some() && view.current().id != target.id => {
                        let size = terminal.size().map_err(io::Error::other)?;
                        let (zoom, chat) = (view.zoom, view.focus == terminal_view::Focus::Chat);
                        let area = layout::attached(Rect::new(0, 0, size.width, size.height), 1, zoom && !chat).map_or(Rect::default(), |l| l.pane);
                        view.jump(target, area);
                        selection = None;
                        true
                    }
                    _ => false,
                };
                // `!`, Ctrl+N and `<`/`>` with nowhere to go change nothing, so nothing is redrawn (tui-constelacion S8).
                let action = if matches!(action, Action::Jump(_) | Action::CycleTerminal(_)) && !moved && !switched { Action::None } else { action };
                let action = if filtered && action == Action::None { Action::Redraw } else { action };
                if unselected && action == Action::None { Action::Redraw } else { action }
            }
            // The free end of a selection (tui-five-adjustments S5). Windows Terminal sends no drag events, so the release
            // sets it too; a release on the cell of the press is a click and selects nothing.
            Some(Event::Mouse(event)) if matches!(event.kind, MouseEventKind::Drag(MouseButton::Left)) => {
                local_input = true;
                let moved = selection.as_mut().is_some_and(|selection| selection.extend(Position::new(event.column, event.row)));
                if moved { Action::Redraw } else { Action::None }
            }
            Some(Event::Mouse(event)) if matches!(event.kind, MouseEventKind::Up(MouseButton::Left)) => match selection.as_mut() {
                Some(selection) => {
                    selection.extend(Position::new(event.column, event.row));
                    selection.release();
                    copy = !selection.is_empty();
                    // A click chooses the message under it; a passage takes the place of the one chosen.
                    let clicked = selection.clicked_row().filter(|_| answer_actions::free(&state));
                    let chosen = panel.as_mut().is_some_and(|panel| match clicked { Some(row) => panel.pick(row), None => copy && panel.unpick() });
                    if copy || chosen { Action::Redraw } else { Action::None }
                }
                None => Action::None,
            },
            // A right click pastes the clipboard into the input, as in the Windows console, and ends a selection on screen.
            Some(Event::Mouse(event)) if matches!(event.kind, MouseEventKind::Down(MouseButton::Right)) => {
                let unselected = selection.take().is_some_and(|s| !s.is_empty());
                let action = right_click_paste(&mut state, panel.as_mut());
                if unselected && action == Action::None { Action::Redraw } else { action }
            }
            Some(Event::Mouse(event)) if event.kind == MouseEventKind::Moved && !panel.as_ref().is_some_and(|p| {
                p.has_hover() || (!p.has_action_target() && state.modal.is_none() && answer_actions::free(&state)
                    && !board.window_open() && !board.inbox.is_open() && state.inspector == inspector::View::General
                    && !selection.as_ref().is_some_and(|s| s.held() || !s.is_empty()) && p.has_final_answer())
            }) => Action::None,
            Some(Event::Mouse(event)) => 'mouse: {
                // A left press anchors a new selection and ends the one on screen; the click itself acts as before.
                // A drag from the chat stays in the conversation and one from the input in the input; radar and other
                // terminal selection stay unchanged.
                let size = terminal.size().map_err(io::Error::other)?;
                // The screen the last frame was drawn with: an attached terminal moves the chat (S9).
                let screen = live_screen(screen_of(Rect::new(0, 0, size.width, size.height), &state, attached.as_ref().map(|view| view.zoom)), panel.as_ref());
                // The list of orders takes the pointer, but not the wheel: that one moves the conversation there too.
                let on_orders = matches!(event.kind, MouseEventKind::Moved | MouseEventKind::Down(_)) && match (screen, panel.as_ref()) {
                    (Screen::Panels(p), Some(panel)) => on_orders(&p, &state, board.content(), panel, Position::new(event.column, event.row)),
                    _ => false,
                };
                // And so do the jobs over the composer.
                let on_dock = event.kind == MouseEventKind::Down(MouseButton::Left) && !on_orders && match (screen, panel.as_ref()) {
                    (Screen::Panels(p), Some(panel)) => on_dock(&p, &state, board.content(), panel, Position::new(event.column, event.row)),
                    _ => false,
                };
                let transcript = if state.modal.is_none() && !on_orders {
                    match (screen, panel.as_ref()) {
                        // Under the list of agents that floats over it the conversation takes nothing.
                        (Screen::Panels(p), Some(_)) if layout::floats(&p) && p.radar.contains(Position::new(event.column, event.row)) => None,
                        (Screen::Panels(p), Some(panel)) => panel.transcript_area(chat_inside(&p)),
                        _ => None,
                    }
                } else { None };
                // A press anywhere but on the conversation or on its actions lets go of the message chosen.
                let mut dropped = false;
                if let (Screen::Panels(p), Some(panel)) = (screen, panel.as_mut()) {
                    let at = Position::new(event.column, event.row);
                    let bar = actions_row(&p, panel, transcript);
                    let over_bar = bar.contains(at) && at.y + 1 == bar.bottom();
                    if event.kind == MouseEventKind::Moved && !over_bar {
                        let row = transcript.filter(|area| area.contains(at) && !panel.has_picked() && answer_actions::free(&state)
                            && !board.window_open() && !board.inbox.is_open() && state.inspector == inspector::View::General
                            && !selection.as_ref().is_some_and(|s| s.held() || !s.is_empty()))
                            .map(|area| panel.transcript_top() + usize::from(at.y - area.y));
                        dropped = panel.hover_answer(row);
                    } else if !matches!(event.kind, MouseEventKind::Moved | MouseEventKind::Down(MouseButton::Left)) || !over_bar {
                        dropped = panel.hover_answer(None);
                    }
                }
                if event.kind == MouseEventKind::Moved {
                    break 'mouse if dropped { Action::Redraw } else { Action::None };
                }
                // A press on that list is its own: nothing under it hears it and the keys stay where they were.
                if on_orders && event.kind == MouseEventKind::Down(MouseButton::Left) {
                    if let (Screen::Panels(p), Some(panel)) = (screen, panel.as_mut()) {
                        panel.orders_click(chat_inside(&p), Position::new(event.column, event.row));
                    }
                    selection = None;
                    break 'mouse Action::Redraw;
                }
                if on_dock {
                    if let Some(panel) = panel.as_mut() { panel.dock_click(Position::new(event.column, event.row)); }
                    selection = None;
                    break 'mouse Action::Redraw;
                }
                let mut reply_action = false;
                let control = if matches!(event.kind, MouseEventKind::Down(MouseButton::Left))
                    && state.modal.is_none() && state.secret.is_none() && !board.window_open() {
                    let at = Position::new(event.column, event.row);
                    if let (Screen::Panels(p), Some(panel)) = (screen, panel.as_mut()) {
                        // Before «Enviar» and the rest are read: with a draft written they are about the draft.
                        panel.form_released();
                        state.form = panel.form_keys();
                        let passage = selection.as_mut().filter(|s| !s.held() && !s.is_empty());
                        let bar = actions_row(&p, panel, transcript);
                        reply_action = transcript.is_some() && !board.inbox.is_open()
                            && answer_actions::click(bar, at, passage, panel, &mut state);
                        dropped |= !reply_action && !transcript.is_some_and(|area| area.contains(at)) && panel.unpick();
                        // What floats over the design takes the click before the agent drawn under it.
                        let satellite = board.content().filter(|c| !reply_action && state.inspector == inspector::View::General
                            && !(c.sheet_open() && p.detail.contains(at)))
                            .and_then(|c| agents_drawn(Rect::new(0, 0, size.width, size.height), &p, c)
                                .into_iter().find(|(rect, _)| rect.contains(at)).map(|(_, id)| id));
                        let corner = (!reply_action && corner_shown(screen, &state) && !board.inbox.is_open()
                            && !board.content().is_some_and(|c| c.sheet_open() && p.detail.contains(at)))
                            .then(|| corner_click(Rect::new(0, 0, size.width, size.height), &p, at)).flatten();
                        let question = transcript.filter(|area| area.contains(at) && !reply_action
                            && state.inspector == inspector::View::General && attached.is_none())
                            .and_then(|area| panel.question_host_at(panel.transcript_top() + usize::from(at.y - area.y), usize::from(at.x - area.x)));
                        if let Some(hosted) = question {
                            let items = inbox_items(&board, Some(panel), shown.as_ref());
                            if board.host_current && board.inbox.open_question_for(&items, &hosted) {
                                sync_inbox_screen(&mut board, Some(panel), shown.as_ref(), &host);
                            } else {
                                panel.tell_transient("No hay una pregunta única y vigente para esa misión. Revisa ! Bandeja.".into());
                            }
                            Some(Action::Redraw)
                        } else if let Some(machines) = corner {
                            quota::fleet::show(machines);
                            shown = hud();
                            Some(Action::Redraw)
                        } else if let Some(id) = satellite {
                            if board.reveal(&id) { board.rebuild(crate::collector::now_ms()); }
                            state.focus = Focus::Navigation;
                            let area = Rect::new(0, 0, size.width, size.height);
                            board.window(keys::Win::Open(keys::Pane::Session), detail_size_with(area, chatting(&state), input_rows(&state, area, None), state.fit));
                            Some(Action::Redraw)
                        } else if reply_action { Some(Action::Redraw) }
                        else if let Some(action) = attached_rows(&state, p.input).and_then(|rows| attachments::click(rows, at, &mut state)) { Some(action) }
                        else if layout::is_rail(&p) && !panel.live_test.is_open() {
                            composer_controls::click(layout::input_box(p.input), at, panel, &mut state)
                        } else { None }
                    } else { None }
                } else { None };
                let preview = state.preview();
                // Pre-click composer geometry: mapped before any focus transition so clicking or dragging
                // a draft lands on the exact character drawn under the pointer.
                let composer_before = match screen {
                    Screen::Panels(p)
                        if matches!(event.kind, MouseEventKind::Down(MouseButton::Left))
                            && control.is_none()
                            && state.modal.is_none()
                            && !attached.as_ref().is_some_and(|view| view.focus != terminal_view::Focus::Chat)
                            && !(layout::floats(&p) && p.radar.contains(Position::new(event.column, event.row)))
                            && !(layout::is_rail(&p) && board.content().is_some_and(Content::sheet_open)
                                && p.detail.contains(Position::new(event.column, event.row)))
                            && !preview.as_ref().and_then(|pr| layout::preview_area_with_width(&p, pr.rows(), pr.popup_width()))
                                .is_some_and(|a| a.contains(Position::new(event.column, event.row))) =>
                    {
                        let at = Position::new(event.column, event.row);
                        let pinned = selection.as_ref().and_then(selection::Selection::composer_scroll);
                        composer::Layout::build(&state, p.input, pinned)
                            .filter(|layout| layout.contains_click(at, layout::is_rail(&p)))
                    }
                    _ => None,
                };
                let composer_hit = composer_before.as_ref().map(|layout| layout.byte_offset_at(Position::new(event.column, event.row)));
                let mut unselected = dropped;
                if reply_action {
                    // Opening a source or section may put a different message under the button.
                    // The corresponding release must not select that message or finish a drag.
                    selection = None;
                } else if matches!(event.kind, MouseEventKind::Down(MouseButton::Left)) {
                    let at = Position::new(event.column, event.row);
                    let (chat, input) = match screen {
                        Screen::Panels(p) if state.modal.is_none() => (chat_pane(&p), p.input),
                        _ => Default::default(),
                    };
                    let pressed = if let Some(layout) = composer_before.clone() {
                        selection::Selection::in_composer(at, layout)
                    } else {
                        match (transcript, panel.as_ref()) {
                            (Some(area), Some(panel)) if area.contains(at) || (chat.contains(at) && !input.contains(at)) => {
                                let mut pressed = selection::Selection::beside(at, area);
                                pressed.bind(panel.rendered_rows(), panel.transcript_top());
                                pressed
                            }
                            // Any other cells on screen (radar, detail, HUD): read from the buffer.
                            _ => selection::Selection::in_transcript(at, Some(input)),
                        }
                    };
                    unselected |= selection.replace(pressed).is_some_and(|s| !s.is_empty());
                }
                // The buttons of the chat's open selector, where that frame drew them (chat-decision-selector S2b): a
                // click on one chooses it whatever the focus, read from the engine now like the question's keys.
                let buttons = match (screen, panel.as_ref()) {
                    (Screen::Panels(p), Some(panel)) => panel.buttons(theme::block(AETHER_TITLE).inner(chat_pane(&p))),
                    _ => Vec::new(),
                };
                let view = mouse::View { area: Rect::new(0, 0, size.width, size.height), content: board.content(), modal: state.modal.is_some(), help: state.modal == Some(Modal::Legend), chat: chatting(&state), picker: &picker, preview: preview.as_ref(), input_rows: input_rows(&state, Rect::new(0, 0, size.width, size.height), None), typing: state.focus == Focus::Input };
                let now = crate::collector::now_ms();
                let mut cursor_moved = false;
                let action = match control.or_else(|| document_click(&state, screen, event)).unwrap_or_else(|| mouse::act_choosing(&view, screen, event, &buttons)) {
                    // The form of AETHER's questions, at the foot of the conversation (keys rule 27).
                    Action::FocusInput if match screen {
                        Screen::Panels(p) => panel.as_mut().is_some_and(|panel| panel.form_click(theme::block(AETHER_TITLE).inner(chat_pane(&p)), Position::new(event.column, event.row), board.selected_session())),
                        _ => false,
                    } => {
                        selection = None;
                        state.focus = Focus::Input;
                        if let Some(view) = attached.as_mut() { view.focus_chat(); }
                        Action::Redraw
                    }
                    Action::FocusInput if transcript.is_some_and(|area| area.contains(Position::new(event.column, event.row))
                        && panel.as_mut().is_some_and(|p| {
                            let row = p.transcript_top() + usize::from(event.row - area.y);
                            let at = (usize::from(event.column - area.x), row);
                            p.copy_block(at) || p.fold_user(Some(at)) || p.click_detail(row)
                        })) => {
                        selection = None;
                        Action::Redraw
                    }
                    // The same effect as `i`: only the focus moves, nothing is typed (S14). A click inside the
                    // editable composer moves the cursor to the clicked character. A click on «Otra respuesta»
                    // also says the user will write their answer: the question's keys are text from then on (keys rule 18).
                    Action::FocusInput if state.focus == Focus::Input => {
                        if mouse::on_own_answer(event, &buttons) { state.writes_own_answer(); }
                        if let Some(at) = composer_hit {
                            if state.set_cursor(at) {
                                cursor_moved = true;
                                local_input = true;
                                Action::Redraw
                            } else {
                                Action::None
                            }
                        } else {
                            Action::None
                        }
                    }
                    Action::FocusInput => {
                        state.focus = Focus::Input;
                        if mouse::on_own_answer(event, &buttons) { state.writes_own_answer(); }
                        if let Some(at) = composer_hit {
                            state.set_cursor(at);
                        }
                        // Over an attached terminal the chat takes the keys (S9) the same way `Ctrl+B c` gives them.
                        if let Some(view) = attached.as_mut() {
                            view.focus_chat();
                        }
                        Action::FocusInput
                    }
                    // Redraw only when the radar changed.
                    action @ (Action::Pick { .. } | Action::Move(_)) => {
                        // The radar was pointed at: the arrows are its own again (keys rule 6).
                        state.reading = false;
                        if board.act(&action, now) { action } else { Action::None }
                    }
                    // A click or a wheel notch on the detail panel: redraw only when its windows changed.
                    Action::Window(win) => if board.window(win, detail_size_with(view.area, view.chat, view.input_rows, state.fit)) { Action::Window(win) } else { Action::None },
                    Action::ChatWheel(lines) => match panel.as_mut() {
                        Some(panel) => {
                            local_input = true;
                            let before = panel.scroll_offset();
                            panel.scroll_by(lines);
                            // A held chat selection's free end goes under the pointer where the wheel turned; one that
                            // cannot scroll further still moves it, and that is worth a frame (staff-dsml-tui-selection S8).
                            // Any other selection is read from the screen's cells, which the chat's scroll never moves.
                            let pointer = Position::new(event.column, event.row);
                            let moved = match (selection.as_mut(), transcript) {
                                (Some(selection), Some(area)) if selection.logical_bound() => selection.viewport(area, panel.transcript_top(), Some(pointer)),
                                _ => false,
                            };
                            if panel.scroll_offset() != before || moved { Action::Redraw } else { Action::None }
                        }
                        None => Action::None,
                    },
                    Action::ModalPick(i) => if picker.pick(i) { Action::Redraw } else { Action::None },
                    // A click on a suggestion of the command preview fills the input like Tab (nothing is run).
                    Action::PreviewPick(i) => if state.complete(i) { Action::Redraw } else { Action::None },
                    // A click on a suggested reply under the answer (keys rule 26): it becomes the draft, nothing is sent.
                    Action::Fill(text) => {
                        state.fill(&text);
                        if let Some(view) = attached.as_mut() {
                            view.focus_chat();
                        }
                        Action::Redraw
                    }
                    Action::ModalClose => {
                        state.close_modal();
                        Action::ModalClose
                    }
                    // A click outside the help window closes it, as Esc does, and nothing under it is reached.
                    Action::CloseHelp => {
                        state.close_modal();
                        Action::CloseHelp
                    }
                    // A wheel notch over the open help window scrolls it.
                    Action::HelpWheel(dir) => {
                        measure_help(view.area, &mut state, attached.as_ref());
                        let rows = if dir == keys::Dir::Up { -mouse::WHEEL_LINES } else { mouse::WHEEL_LINES };
                        if state.scroll_help(rows) { Action::Redraw } else { Action::None }
                    }
                    Action::HelpSection(at) => {
                        measure_help(view.area, &mut state, attached.as_ref());
                        if state.go_to_section(at) { Action::Redraw } else { Action::None }
                    }
                    other => other,
                };
                // A press that changed what is on screen (it focused the input and brought the chat layout, opened a
                // window, closed a modal, folded a group...) anchors nothing: the cells under the release would not be
                // the ones it was pressed on. Selecting a radar line moves no text, so it keeps the anchor. A press on
                // the chat's text that only gave the chat the keys (from an attached terminal) keeps it too, as long as
                // AETHER's panel is where the press found it: its rows did not move (staff-dsml-tui-selection S9).
                let next_screen = screen_of(Rect::new(0, 0, size.width, size.height), &state, attached.as_ref().map(|view| view.zoom));
                let aether = |screen: Screen| match screen { Screen::Panels(p) => Some(chat_pane(&p)), _ => None };
                let mut composer_kept = cursor_moved;
                if !composer_kept && action == Action::FocusInput {
                    if let (Some(before), Some(hit), Screen::Panels(p_before), Screen::Panels(p_after)) = (&composer_before, composer_hit, screen, next_screen) {
                        if p_before.input == p_after.input {
                            if let Some(after) = composer::Layout::build(&state, p_after.input, None) {
                                if before.area.y == after.area.y && before.area.height == after.area.height {
                                    if before.area != after.area {
                                        if let Some(sel) = selection.as_mut() {
                                            sel.rebind_composer(after, hit);
                                        }
                                    }
                                    composer_kept = true;
                                }
                            }
                        }
                    }
                }
                let kept = composer_kept || (action == Action::FocusInput
                    && selection.as_ref().is_some_and(selection::Selection::logical_bound)
                    && aether(screen) == aether(next_screen));
                if matches!(event.kind, MouseEventKind::Down(MouseButton::Left)) && !kept
                    && !matches!(action, Action::None | Action::Pick { fold: false, .. }) {
                    selection = None;
                }
                if unselected && action == Action::None { Action::Redraw } else { action }
            }
            Some(Event::Paste(text)) => {
                local_input = state.takes_paste_keys();
                paste_text(&mut state, &text)
            }
            // The cells under a selection move with the layout, so a resize ends it.
            Some(Event::Resize(..)) => {
                selection = None;
                Action::Redraw
            }
            Some(_) => Action::None,
        };
        // With a terminal attached the keys follow the focus the event left (S9): AETHER's input, or the terminal (a right
        // click on the chat focuses its input, as it does on the board).
        if let Some(view) = attached.as_mut() {
            match (state.focus, view.focus) {
                (Focus::Input, terminal_view::Focus::Terminal) => view.focus_chat(),
                (Focus::Navigation, terminal_view::Focus::Chat) => view.focus_terminal(),
                _ => {}
            }
        }
        // The command selectors: opening one, and Enter on one of its rows, become what the row's line typed is, so what
        // follows answers them as it answers the text form.
        let action = choice_action(action, &mut picker, &mut state, panel.as_mut(), &board, &mut selector);
        // `d` and the typed forms use the visibility commands, whose results enter the board through the mirror.
        // `D` and `/clear` already apply their changes to the board directly via `drop_hidden`.
        let visibility_action = matches!(&action, Action::Manage(keys::Manage::Remove))
            || matches!(&action, Action::Command(text) if matches!(command_word(text).0, "hide" | "unhide"));
        // Direct clears do not call pace.refresh. Never let an older snapshot restore hidden rows.
        if matches!(&action, Action::Manage(keys::Manage::ClearRadar))
            || matches!(&action, Action::Command(text) if command_word(text).0 == CLEAR_COMMAND)
        {
            pace.discard = pace.pending.is_some();
        }
        // `n`, `x`, `R` on the radar (terminal-manager S8): the typed commands on the selected terminal, or the picker.
        let action = match action {
            Action::Manage(keys::Manage::Handoff) => if open_handoff(&mut state, &board, panel.as_mut()) { Action::Redraw } else { Action::None },
            Action::Manage(manage) => if manage_terminal(manage, &mut board, panel.as_mut()) { Action::Redraw } else { Action::None },
            other => other,
        };
        // The chat search (terminal-manager S14): the panel finds the query the key machine holds, and Enter, Up,
        // Shift+Enter and Down move between its matches.
        let found = panel.as_mut().is_some_and(|panel| panel.set_find(state.find_query()));
        let action = match action {
            Action::FindStep(dir) => if panel.as_mut().is_some_and(|panel| panel.find_step(dir)) { Action::Redraw } else { Action::None },
            other if found && other == Action::None => Action::Redraw,
            other => other,
        };
        // The picker modal: moving touches only the picker; Enter goes through `choose_in_picker` (T9: provider step, then model step; `Panel` saves).
        match &action {
            // The view uses this host identity, never a path or telemetry approximation.
            // `!` (bandeja S3): the sheet opens over what is on screen, the first pending item selected.
            Action::OpenInbox => {
                let items = inbox_items(&board, panel.as_ref(), shown.as_ref());
                board.inbox.open(items);
                sync_inbox_screen(&mut board, panel.as_ref(), shown.as_ref(), &host);
            }
            // `c` and `/changes`: the files agents modified, the selected session's first.
            Action::OpenChanges => board.open_changes(panel.as_ref()),
            Action::Command(text) if command_word(text).0 == commands::ATTACH => attach_command(command_word(text).1, &mut state, panel.as_mut(), &mut picking),
            Action::Command(text) if command_word(text).0 == commands::CHANGES => match command_word(text).1.trim() {
                "" => board.open_changes(panel.as_ref()),
                _ => {
                    if let Some(panel) = panel.as_mut() { panel.tell(format!("Uso: /{}", commands::CHANGES)); }
                }
            },
            Action::OpenTerminal => match board.selected_terminal() {
                // A pane of the screen (S9): the loop keeps running while it is attached.
                Some(target) => {
                    match open_pane(terminal, target, &mut attached, &mut leaving, &host) {
                        Ok(()) => selection = None,
                        Err(e) => if let Some(panel) = panel.as_mut() { panel.tell(format!("No se pudo abrir la terminal: {e}")); }
                    }
                }
                None => {
                    if let Some(panel) = panel.as_mut() {
                        board.open_cloud_row(panel);
                        if board.manage.is_some() { state.focus = Focus::Navigation; }
                    }
                }
            },
            // The raw fallback (`O`): the native full-screen passthrough, which blocks the loop until Ctrl+].
            Action::OpenRawTerminal => {
                let note = match board.selected_terminal() {
                    Some(target) => match terminal_view::run_raw(&target.id) {
                        Ok(note) => {
                            terminal.clear().map_err(io::Error::other)?;
                            note
                        }
                        Err(e) => {
                            let _ = terminal.clear();
                            format!("No se pudo abrir la terminal en modo directo: {e}")
                        }
                    },
                    None => no_terminal(),
                };
                if let Some(panel) = panel.as_mut() { panel.tell(note); }
            }
            // `y` / `Y` (terminal-manager S5): the chat's own `/copy` and `/copy código`, so the reply and its last code
            // block are taken in one place; the clipboard is the loop's, through the `Request::Copy` it leaves.
            Action::CopyReply | Action::CopyCode => {
                if let Some(panel) = panel.as_mut() {
                    panel.run_command_scoped(if action == Action::CopyCode { "copy código" } else { "copy" }, board.selected_session());
                }
            }
            Action::OpenProviderModal => open_picker(&mut picker, panel.as_ref()),
            Action::ModalMove(dir) => picker.step(*dir),
            // Another agent's tab of a launch choice; no other picker has tabs, so it does nothing there.
            Action::ModalTab(forward) => {
                if picker.switch_tab(*forward) && picker.chosen_location() == provider::Location::VirtualMachine {
                    if let (Some(id), Some(panel)) = (picker.launch_id(), panel.as_ref()) {
                        panel.warm_cloud_launch(id, picker.launch_program());
                    }
                }
            }
            // The filter of a launch choice (its families, its providers): it only narrows the rows, nothing is chosen.
            Action::ModalGroup(forward) => { picker.cycle_group(*forward); }
            Action::ModalChip(chip) => { picker.toggle_group(*chip); }
            Action::ModalMode => { picker.toggle_mode(); }
            // The row under the cursor goes through the audited `/provider` path and the rows are rebuilt for this same
            // redraw; without a chat there is nothing to apply and Enter only shows the footer.
            Action::ModalChoose | Action::ModalClose if picker.launch_id().is_some() => {
                if let Some(panel) = panel.as_mut() { act_launch_picker(&action, &mut picker, panel); }
            }
            Action::ModalChoose => choose_in_picker(&mut picker, &mut state, panel.as_mut()),
            // `/provider` and legacy `/model` without arguments open the same two-step picker.
            Action::Command(text) if matches!(text.trim(), "provider" | "model") => {
                state.modal = Some(Modal::Provider);
                open_picker(&mut picker, panel.as_ref());
            }
            // A bare `/effort` (T6, S6) opens the effort modal over the active model's levels; a model with none, or no chat, answers in the
            // note as the text form does. `/effort <level>` and `/effort default` never come here: the panel answers them below.
            Action::Command(text) if text.trim() == "effort" => match panel.as_ref().and_then(Panel::effort_picker) {
                Some(effort) => {
                    picker = effort;
                    state.modal = Some(Modal::Effort);
                }
                None => {
                    if let Some(panel) = panel.as_mut() {
                        panel.run_command_scoped(text, board.selected_session());
                    }
                }
            },
            // `/codigo` for active guided VM login: only opens when a session is actively awaiting input.
            Action::SecretStart if state.secret_target == Some(keys::SecretTarget::CloudAuth) => {
                if panel.as_ref().is_some_and(Panel::cloud_auth_awaiting_input) {
                    if let Some(panel) = panel.as_mut() {
                        panel.key_prompt(keys::SecretTarget::CloudAuth);
                    }
                } else {
                    state.cancel_secret();
                    if let Some(panel) = panel.as_mut() {
                        panel.tell("No hay ningún inicio de sesión en la VM esperando un código ahora mismo.".into());
                    }
                }
            }
            // `/key deepseek` (T10b): refused up front when nothing can store the key (no chat, no database), so it is never typed.
            Action::SecretStart if !panel.as_ref().is_some_and(Panel::can_set_key) => {
                state.cancel_secret();
                if let Some(panel) = panel.as_mut() {
                    panel.key_unavailable();
                }
            }
            // The secret entry opens with what it asks for and how it ends, in the note of this same redraw.
            Action::SecretStart => {
                if let (Some(target), Some(panel)) = (state.secret_target, panel.as_mut()) {
                    panel.key_prompt(target);
                }
            }
            // The buffer goes straight from the key machine into the panel and is wiped there; it is in no `Action`.
            // Enter on an empty secret entry keeps it open and says what it waits for: nothing is checked or audited.
            Action::SecretSubmit if state.secret_is_empty()
                && !(state.secret_target == Some(keys::SecretTarget::CloudAuth)
                    && panel.as_ref().is_some_and(Panel::cloud_auth_allows_empty_secret)) =>
            {
                if let Some(panel) = panel.as_mut() {
                    if state.secret_target == Some(keys::SecretTarget::CloudAuth) {
                        panel.tell("Pega el código antes de pulsar Enter, o pulsa Esc para cancelar.".into());
                    } else {
                        panel.key_empty();
                    }
                }
            }
            Action::SecretSubmit => {
                if let (Some((target, secret)), Some(panel)) = (state.take_secret_with_target(), panel.as_mut()) {
                    if target == keys::SecretTarget::CloudAuth {
                        panel.submit_cloud_auth_secret(secret);
                    } else if panel.set_api_key(target, secret) {
                        match target {
                            keys::SecretTarget::DeepSeek => key_saved(),
                            // The quota panel reads the new key at once instead of at the next poll.
                            keys::SecretTarget::OpenCodeGo => balance::refresh_opencode_go(),
                            _ => {}
                        }
                    }
                }
            }
            Action::KeyRefused => {
                if let Some(panel) = panel.as_mut() {
                    panel.key_refused();
                }
            }
            // `/clear` hides every row of the radar (the reversible `/hide` flag) and clears the conversation on screen;
            // the loop hands the radar's rows over, since only the board knows them.
            Action::Command(text) if command_word(text).0 == CLEAR_COMMAND => {
                state.quote = None;
                if let Some(panel) = panel.as_mut() {
                    let gone = panel.clear_all(command_word(text).1, &board.radar_ids());
                    board.drop_hidden(&gone, crate::collector::now_ms());
                }
            }
            // `/alias` (terminal-manager S8) is the loop's own: the names are this computer's, kept with the radar.
            Action::Command(text) if command_word(text).0 == commands::direct::AliasCommand::NAME => {
                alias_command(command_word(text).1, &mut board, panel.as_mut());
            }
            // `/prompt guardar <nombre>` (terminal-manager S14) saves the last message of the input's own history, which
            // only the key machine holds.
            Action::Command(text) if command_word(text).0 == PROMPT_COMMAND => {
                let last = state.last_sent();
                if let Some(panel) = panel.as_mut() {
                    panel.prompt_command(command_word(text).1, last.as_deref());
                }
            }
            // `/provider <name>` and every other command are answered by the chat panel's note on this same redraw (T10),
            // with the session selected in the radar (S11–S13: `/new` without a folder, `/project`, `/worktrees`, `/memory`).
            Action::Command(text) => {
                if let Some(panel) = panel.as_mut() {
                    panel.run_command_scoped(text, board.selected_session());
                }
            }
            _ => {}
        }
        preview_choice(&picker, &state);
        // Chat scroll keys (keys rule 6) move the AETHER view; the redraw below shows it.
        if let (Action::ChatScroll(scroll), Some(panel)) = (&action, panel.as_mut()) {
            local_input = true;
            panel.scroll(*scroll);
        }
        if let (Action::ToggleToolDetail, Some(panel)) = (&action, panel.as_mut()) {
            panel.toggle_activity();
        }
        if let Some(panel) = panel.as_mut() {
            match action {
                Action::ToggleMergeActivity => panel.merges.toggle(),
                Action::ToggleOrders => panel.orders.toggle(),
                Action::ToggleDock => { panel.dock_toggle(); }
                Action::NextDetail => panel.detail_key(true),
                Action::ToggleDetail => panel.detail_key(false),
                Action::DraftMergeAction if state.text().is_empty() => {
                    if let Some(draft) = panel.merges.draft() { state.fill(&draft); }
                }
                _ => {}
            }
        }
        // Plain text goes to AETHER, or waits in its queue while a turn runs (S14); a refused line (no chat) stays in the
        // input as a draft. Cancelling a turn keeps the queue.
        if action == Action::CancelTurn {
            if let Some(panel) = panel.as_mut() {
                panel.escape();
            }
        }
        // Up on an empty input takes the newest queued message back to be edited (keys rule 19).
        if action == Action::Unqueue {
            if let Some((text, images)) = panel.as_mut().and_then(Panel::unqueue_last_with_images) {
                state.take_back_with_images(&text, &images);
            }
        }
        if let (Action::Form(_) | Action::FormPaste(_), Some(panel)) = (&action, panel.as_mut()) {
            match &action {
                Action::Form(key) => panel.form_key(*key, board.selected_session()),
                Action::FormPaste(text) => panel.form_paste(text),
                _ => false,
            };
            state.form = panel.form_keys();
        }
        if let Action::Submit(text) | Action::SubmitQuoted(text) = &action {
            // The paths of the message's image chips, in the order of its `[Imagen #N]` markers (keys rule 14).
            let images = state.take_images();
            let quoted = matches!(action, Action::SubmitQuoted(_));
            if !quoted && images.is_empty() && panel.as_mut().is_some_and(|p| p.try_intercept_cloud_auth(text)) {
                state.wipe_submitted();
            } else {
                let written = state.take_written();
                let situation = capture_submit_situation(
                    &state,
                    &board,
                    panel.as_ref(),
                    attached.as_ref(),
                    code_reader.borrow().is_some(),
                );
                let result = panel.as_mut().map(|p| {
                    p.only_wrote(written);
                    if quoted {
                        p.submit_quoted_with_situation(text, images, board.selected_session(), situation)
                    } else if images.is_empty() {
                        p.submit_input_with_situation(text, board.selected_session(), situation)
                    } else {
                        p.submit_input_with_images_and_situation(text, images, board.selected_session(), situation)
                    }
                });
                match result {
                    Some(Submit::Sent | Submit::Queued) => {
                        if quoted { state.quote = None; }
                        state.accepted_message(text);
                    }
                    Some(Submit::Empty) | None => {},
                    // The line comes back as it was typed, chips included.
                    Some(Submit::Unavailable | Submit::TooLong) => state.restore_submitted(text),
                }
            }
        }
        // A typed `!` line (terminal-manager S14, keys rule 24): run now, in the radar-selected row's folder (the rule
        // `n` starts with) or Aether's, never through AETHER. It is the only way a shell line starts. One the panel does
        // not run comes back into the input, as typed.
        if let Action::Shell(line) = &action {
            let folder = board.selected_folder().map(std::path::PathBuf::from).unwrap_or_else(aether_folder);
            if panel.as_mut().is_some_and(|panel| {
                let accepted = panel.run_shell(line, &folder);
                if accepted { panel.accepted_shell_input(); }
                accepted
            }) {
                state.accepted_shell();
            } else {
                state.restore_submitted("");
            }
        }
        if let (Action::ShellRefused(why), Some(panel)) = (&action, panel.as_mut()) {
            panel.tell((*why).to_owned());
        }
        if let (Action::KillShell, Some(panel)) = (&action, panel.as_mut()) {
            panel.kill_shell();
        }
        match action {
            Action::Quit => {
                watch.leave(crate::collector::now_ms());
                if let Some(panel) = panel.as_mut() {
                    panel.shutdown(chat::QUIT_WAIT);
                }
                // Every attached terminal detaches (never stops) before Aether goes; each detach is deadline bounded.
                leaving.extend(attached.take().map(terminal_view::Attached::close).unwrap_or_default());
                for worker in leaving {
                    let _ = worker.join();
                }
                return Ok(());
            }
            Action::None => {}
            // Drawn when the queue drains or the batch reaches its budget (the `None if dirty` arm above).
            _ => {
                // One non-local action (submit, command, focus change, etc.) keeps the normal poll.
                local_batch = local_input && (!dirty || local_batch);
                dirty = true;
                refresh_radar |= visibility_action;
            }
        }
    }
}

/// Keeps the latest contiguous mouse position for hover work, preserving the next non-move event in order.
fn coalesce_mouse_moves(
    mut event: Option<Event>,
    ahead: &mut VecDeque<Event>,
    next_event: &mut impl FnMut(Duration) -> io::Result<Option<Event>>,
) -> io::Result<Option<Event>> {
    if matches!(&event, Some(Event::Mouse(mouse)) if mouse.kind == MouseEventKind::Moved) {
        // Bound the drain so a continuous mouse stream cannot starve input, polls, or idle work.
        for _ in 0..64 {
            let next = match ahead.pop_front() { Some(next) => Some(next), None => next_event(Duration::ZERO)? };
            let Some(next) = next else { break };
            if matches!(&next, Event::Mouse(mouse) if mouse.kind == MouseEventKind::Moved) {
                event = Some(next);
            } else {
                ahead.push_front(next);
                break;
            }
        }
    }
    Ok(event)
}

#[cfg(test)]
#[path = "tui/launch_model/tests.rs"]
mod launch_model_tests;
#[cfg(test)]
pub(crate) use launch_model_tests::{test_busy_launch_handoff, test_gentle_launch_handoff, test_launch_from_a_short_screen, test_launch_from_the_picker, test_launch_handoff, test_launch_picker_outlives_deadline, test_launches_started_with_one_choice};

fn terminal_keys_allowed(state: &State, attached_focused: bool, global_key: bool) -> bool {
    attached_focused && state.modal.is_none() && !global_key
}

fn act_launch_picker(action: &Action, picker: &mut Picker, panel: &mut Panel) {
    let Some(id) = picker.launch_id().map(str::to_owned) else { return };
    let id = id.as_str();
    match action {
        // Only the last Enter can authorize a launch, and only for the facts the picker showed.
        Action::ModalChoose => {
            let was_location = picker.in_location_step();
            if let Some(chosen) = picker.launch_enter() {
                match chosen.location {
                    provider::Location::VirtualMachine => panel.choose_cloud_launch(id, chosen, picker.cloud_launch_shown()),
                    provider::Location::Local => panel.choose_launch(id, chosen, picker.launch_accepts()),
                }
            } else if was_location && picker.chosen_location() == provider::Location::VirtualMachine {
                panel.warm_cloud_launch(id, picker.launch_program());
            }
        }
        Action::ModalClose => {
            panel.cancel_launch_selection(id);
            *picker = Picker::default();
        }
        _ => {}
    }
}

fn sync_launch_picker(state: &mut State, picker: &mut Picker, panel: &Panel, room: bool) -> bool {
    // An open picker keeps its request alive: the 60 s deadline is for a question nobody sees, not for a chooser on screen.
    if let Some(open) = picker.launch_id() { panel.hold_launch_selection(open); }
    let selection = panel.launch_selection();
    if let Some(open) = picker.launch_id() {
        // The worker can store the choice before it finishes: Esc stays with the picker until it has. Once the launch
        // itself starts, the picker goes and the chat shows it.
        if panel.choosing_launch() { return false; }
        if selection.as_ref().is_none_or(|s| s.id != open) || !panel.selection_ready(open) {
            state.close_modal();
            *picker = Picker::default();
            return true;
        }
        if panel.note().is_some() && picker.len() != 0 {
            picker.answered(panel.note());
        }
    } else if room && state.modal.is_none() && state.secret.is_none() && !panel.is_halting() && !panel.choosing_launch() {
        if let Some(selection) = selection.filter(|s| panel.selection_ready(&s.id)) {
            *picker = Picker::for_launch(selection);
            picker.settle(std::time::Instant::now());
            state.modal = Some(Modal::Provider);
            return true;
        }
    }
    false
}

/// Enter in the picker (T9, S17). Step 2: saves the provider AND the model together (one audited change), closes the picker and
/// leaves the panel's note and the refreshed header for this same redraw; a refused save keeps the step open with the panel's answer.
/// Step 1: `auto` is saved at once (it has no models) and closes; any other provider closes step 1 and opens its model step, with
/// the cursor on its saved model. Nothing is saved before a model (or `auto`) is chosen. Without a chat there is nothing to apply:
/// Enter only shows the footer and no model step opens.
fn choose_in_picker(picker: &mut Picker, state: &mut State, panel: Option<&mut Panel>) {
    let Some(panel) = panel.filter(|p| p.has_provider_state()) else { return picker.choose() };
    // The effort modal: the row goes through the typed `/effort <level>` path, the answer is the panel's note, the modal closes.
    if let Some(level) = picker.cursor_effort() {
        panel.apply_effort(level);
        state.close_modal();
        return;
    }
    if let Some((engine, model)) = picker.cursor_model() {
        if panel.set_provider_model(engine, model) {
            state.close_modal();
        } else {
            picker.answered(panel.note());
        }
        return;
    }
    let Some(label) = picker.cursor_label() else { return picker.choose() };
    if label != "auto" && !picker.manual_only() {
        let saved = panel.saved_model(label);
        if picker.open_models(label, saved.as_deref()) {
            return;
        }
    }
    if panel.set_provider(label) {
        state.close_modal();
    } else {
        if let Some((caps, saved)) = panel.provider_state() {
            picker.refresh(&caps, &saved);
        }
        picker.answered(panel.note());
    }
}

/// What the open command selector needs beyond the picker: the lists it was opened with (a `Then::Next` row reads them
/// again one level deeper) and, for `/theme`, the theme in use when it opened, which Esc goes back to.
#[derive(Default)]
struct Selector {
    data: commands::choices::Data,
    theme_before: Option<&'static str>,
}

/// The last folder of `path`, on one line.
fn folder_name(path: &str) -> String {
    let name = path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default();
    radar::clean(name, 40)
}

/// A terminal of the host as the agent commands list it: what the radar says of it, or that it is hidden.
fn agent_row(board: &Board, s: &crate::terminal::protocol::SessionInfo, hidden: bool) -> commands::choices::AgentRow {
    let (program, folder) = radar::host_agent(s);
    let id = radar::host_row_id(s);
    let row = board.rows.iter().find(|r| r.id == id).filter(|_| !hidden);
    let said = match row {
        _ if !s.alive => "terminó",
        Some(row) if !row.state.starts_with("host-") => row.word,
        _ => "activo",
    };
    commands::choices::AgentRow {
        word: format!("t-{}", s.id),
        program: program.to_owned(),
        name: board.aliases.get(&s.id).map(|name| radar::clean(name, settings::ALIAS_CHARS)).unwrap_or_default(),
        project: folder_name(folder),
        title: radar::clean(&s.title, 120),
        state: if hidden { format!("oculto · {said}") } else { said.to_owned() },
        alive: s.alive,
        waiting: s.alive && row.is_some_and(|r| r.state == "waiting-permission"),
        hidden,
        deleted: false,
        hosted: true,
    }
}

/// What `/unhide` lists: every agent the user hid or deleted, with when.
fn hidden_rows(board: &Board, panel: &Panel) -> Vec<commands::choices::AgentRow> {
    let now = crate::collector::now_ms();
    panel.hidden_agents().into_iter().map(|h| commands::choices::AgentRow {
        name: h.terminal.as_ref().and_then(|id| board.aliases.get(id)).map(|name| radar::clean(name, settings::ALIAS_CHARS)).unwrap_or_default(),
        project: h.project.as_deref().map(folder_name).unwrap_or_default(),
        title: radar::clean(&h.title, 120),
        state: format!("{} {}{}", if h.deleted { "borrado" } else { "oculto" }, commands::choices::ago(now.saturating_sub(h.hidden_at)), if h.alive { " · sigue activo" } else { "" }),
        alive: h.alive,
        waiting: false,
        hidden: true,
        deleted: h.deleted,
        hosted: h.terminal.is_some(),
        word: h.terminal.map_or(h.session, |id| format!("t-{id}")),
        program: h.agent,
    }).collect()
}

/// The lists of the selector of `command`: what the chat knows (`Panel::choice_data`) and what the radar holds (its
/// hosted agents and the hidden ones, their missions, the folders `n` offers, the programs it starts). Read once, as a
/// selector opens, and at most every `OWN_COMMANDS_EVERY` while its line is typed.
fn choice_data(board: &Board, panel: Option<&Panel>, command: &str) -> commands::choices::Data {
    let mut data = panel.map(|p| p.choice_data(command)).unwrap_or_default();
    if commands::choices::takes_agent(command) {
        data.agents = board.hosted.iter().map(|s| agent_row(board, s, false)).collect();
        let gone = panel.map(Panel::hidden_terminals).unwrap_or_default();
        data.agents.extend(gone.iter().filter(|s| !board.hosted.iter().any(|h| h.id == s.id)).map(|s| agent_row(board, s, true)));
    }
    if command == "unhide" || commands::choices::takes_agent(command) {
        data.hidden = panel.map(|p| hidden_rows(board, p)).unwrap_or_default();
    }
    if command == "compare" {
        data.comparisons = board.mission_comparisons.iter().filter_map(|pair| {
            let brief = pair.ids.iter().find_map(|id| board.mission_briefs.iter().find(|b| b.id == *id))?;
            Some((brief.id.clone(), commands::clip(&brief.objective, 60), pair.models.join(" / ")))
        }).collect();
    }
    let cmd = command.split_whitespace().next().unwrap_or(command);
    if matches!(cmd, "diff" | "merge" | "resolve" | "discard" | "deliver" | "stop-integrator" | "integrator-prompt") {
        data.missions = board.mission_briefs.iter().map(|m| (m.slug.clone(), commands::clip(&m.objective, 60))).collect();
    }
    if matches!(cmd, "worktrees" | "project" | "mission") {
        data.projects = board.new_folders().into_iter().map(|f| f.path).collect();
    }
    if cmd == "new" {
        data.programs = Some(board.startable_programs().into_iter().map(|p| p.id).collect());
    }
    if cmd == "profile" {
        data.profiles = crate::terminal::gentle_profiles::list(&|key| std::env::var(key).ok()).into_iter().map(|p| (p.name, p.active)).collect();
    }
    data
}

/// The command selectors in the loop, before anything answers the action: a bare `/theme`, `/key`, `/roots`… opens its
/// selector (or, with nothing to list, says why, else goes on as the bare command it always was); Enter on a row becomes what the row's
/// line typed is (`State::run_choice`), opens its next choices, or is put in the input to finish; Esc on the theme
/// selector (or quitting with it open) goes back to the theme in use. `/key` where no key can be stored is refused before anything is listed.
fn choice_action(action: Action, picker: &mut Picker, state: &mut State, panel: Option<&mut Panel>, board: &Board, selector: &mut Selector) -> Action {
    match action {
        Action::OpenChoice(word) => {
            if word == commands::KEY && !panel.as_deref().is_some_and(Panel::can_set_key) {
                return Action::SecretStart;
            }
            selector.data = choice_data(board, panel.as_deref(), &word);
            match commands::choices::choices(&word, &selector.data).filter(|items| !items.is_empty()) {
                Some(items) => {
                    *picker = Picker::for_choices(&word, commands::choices::title(&word), items);
                    state.modal = Some(Modal::Choice);
                    selector.theme_before = (word == "theme").then(theme::active_theme);
                    Action::Redraw
                }
                None => match (commands::choices::nothing(&word, &selector.data), panel) {
                    (Some(why), Some(panel)) => {
                        panel.tell(why);
                        Action::Redraw
                    }
                    _ => Action::Command(word),
                },
            }
        }
        Action::ModalChoose if picker.choice_command().is_some() => {
            let Some(choice) = picker.cursor_choice().cloned() else { return Action::Redraw };
            match choice.then {
                commands::choices::Then::Run => {
                    selector.theme_before = None;
                    state.run_choice(&choice.line)
                }
                commands::choices::Then::Next => {
                    match commands::choices::choices(&choice.line, &selector.data).filter(|items| !items.is_empty()) {
                        Some(items) => picker.open_choices(commands::choices::title(&choice.line), items),
                        None => return state.run_choice(&choice.line),
                    }
                    state.end_modal_search();
                    Action::Redraw
                }
                commands::choices::Then::Type => {
                    if let Some(before) = selector.theme_before.take() {
                        theme::preview_theme(before);
                    }
                    state.type_choice(&choice.line);
                    Action::Redraw
                }
            }
        }
        // Esc, or quitting with the theme selector open: the theme shown is only a preview, so the one in use comes back.
        Action::ModalClose | Action::Quit => {
            if let Some(before) = selector.theme_before.take() {
                theme::preview_theme(before);
            }
            action
        }
        other => other,
    }
}

/// The theme selector shows the theme under its cursor while it moves (as the agents' CLIs preview theirs); nothing is
/// saved until Enter.
fn preview_choice(picker: &Picker, state: &State) {
    if state.modal != Some(Modal::Choice) || picker.choice_command() != Some("theme") {
        return;
    }
    if let Some(name) = picker.cursor_choice().and_then(|c| c.line.strip_prefix("theme ")) {
        theme::preview_theme(name);
    }
}

/// The picker as the modal opens: at the first row, with the real capabilities and the saved engine when there is a chat
/// (T21a), else the unchecked rows.
fn open_picker(picker: &mut Picker, panel: Option<&Panel>) {
    *picker = match panel.and_then(Panel::provider_state) {
        Some((caps, saved)) => Picker::new(&caps, Some(&saved)),
        None => Picker::default(),
    };
}

const SIN_LECTURA: &str = "sin lectura";
const AETHER_TITLE: &str = "✦ AETHER";

/// The AETHER panel with its engine and model in the title (T3, S11): `✦ AETHER · <engine> · <model>`. `AETHER_TITLE` stays the
/// key every match arm uses; only this drawing adds the label. Cut with «…» when the panel is too narrow for it (the two border
/// cells and the one-cell padding on each side are not available to the text), so the title never runs into the corner.
fn aether_block(halo: theme::Halo, label: &str, width: u16) -> Block<'static> {
    let text = commands::clip(&format!("{AETHER_TITLE} · {label}"), usize::from(width).saturating_sub(4));
    let title_color = if halo == theme::Halo::Idle { theme::NEUTRAL } else { halo.color() };
    Block::bordered()
        .border_type(ratatui::widgets::BorderType::Rounded)
        .border_style(Style::new().fg(halo.color()))
        .title(Span::styled(format!(" {text} "), Style::new().fg(title_color).add_modifier(ratatui::style::Modifier::BOLD)))
}

/// Gives the key machine the models of the active provider while a `/model` line is on its way, for the hint row.
fn sync_model_names(state: &mut State, panel: Option<&Panel>) {
    // Who sees the images of the line, for the notice over it.
    state.eyes = panel.and_then(Panel::eyes);
    if state.wants_model_names() {
        state.set_model_names(panel.map(Panel::model_choices).unwrap_or_default());
        state.set_effort_names(panel.map(Panel::effort_choices).unwrap_or_default());
    }
}

#[cfg(test)]
fn render(frame: &mut Frame, state: &State, hud: Option<&HudModel>) {
    render_board(frame, state, hud, None);
}

#[cfg(test)] // the loop draws through `render_board_with`; the panel tests have no picker of their own
fn render_board(frame: &mut Frame, state: &State, hud: Option<&HudModel>, content: Option<&Content>) {
    render_board_with(frame, state, hud, content, &Picker::default());
}

/// `hud` is the observer word and the quota panel data; `None` (no observer connection) reads «sin lectura» on one row, never an invented state.
/// `content` is the radar and detail text (AETHER has none yet); a panel with nothing to show reads «sin lectura» too.
#[cfg(test)] // the loop draws through `render_board_chat`
fn render_board_with(frame: &mut Frame, state: &State, hud: Option<&HudModel>, content: Option<&Content>, picker: &Picker) {
    render_board_chat(frame, state, hud, content, picker, None);
}

/// `render_board_with` plus AETHER's chat: with a `panel` the AETHER block is the universe, the figure and the conversation;
/// without one it is the empty «sin lectura» shell.
fn render_board_chat(frame: &mut Frame, state: &State, hud: Option<&HudModel>, content: Option<&Content>, picker: &Picker, panel: Option<&Panel>) {
    let area = frame.area();
    render_board_chat_in(frame, area, state, hud, content, picker, panel);
}

/// Shared board renderer; the isolated target reserves a single line outside it for its readiness marker.
fn render_board_chat_in(frame: &mut Frame, area: Rect, state: &State, hud: Option<&HudModel>, content: Option<&Content>, picker: &Picker, panel: Option<&Panel>) {
    // One base coat for both layouts: the rail's universe::NIGHT is theme::CANVAS.
    paint_canvas(frame, area);
    if let Some(panel) = panel { panel.integrations_frame(); }
    match screen_for(area, state) {
        Screen::TooSmall(area) => {
            if let Some(panel) = panel { panel.form_unseen(); }
            frame.render_widget(Paragraph::new("terminal demasiado pequeño").style(Style::new().fg(theme::AMBER)).wrap(Wrap { trim: true }), area);
        }
        Screen::Panels(p) => {
            let empty = Content::default();
            let content = content.unwrap_or(&empty);
            // Without an observer connection every provider reads «sin lectura» (S13), never an invented bar.
            let no_quota;
            let quota = match hud {
                Some(model) => &model.quota,
                None => {
                    no_quota = Quota::empty();
                    &no_quota
                }
            };
            // The cached label, taken once per frame: drawing reads no credential and no database.
            let label = panel.and_then(Panel::engine_label);
            // A detail window on screen takes the navigation keys, so it takes the radar's halo too.
            let window = content.window_open();
            let bar = bar_for(state, window, picker.in_models());
            if layout::is_rail(&p) {
                match panel.filter(|panel| panel.live_test.is_open()) {
                    // A live run opened (S13): the whole screen over the input box is the run.
                    Some(live) => {
                        live.form_unseen();
                        let top = layout::input_box(p.input).y;
                        live.live_test.render_full(frame, Rect::new(area.x, area.y, area.width, top.saturating_sub(area.y)));
                        render_input_box(frame, p.input, state.focus == Focus::Input && state.modal.is_none());
                        render_input(frame, state, p.input, &[], panel.and_then(Panel::find_status), panel.and_then(Panel::ghost), universe::NIGHT);
                    }
                    None if designs::drawn(area).is_some() => {
                        designs::render(frame, &designs::View { area, p: &p, state, content, panel, quota, bar });
                        render_sheet(frame, area, p.detail, content);
                    }
                    None => {
                        render_rail(frame, &p, state, content, panel, quota, label.as_deref(), bar);
                        render_input(frame, state, p.input, &[], panel.and_then(Panel::find_status), panel.and_then(Panel::ghost), universe::NIGHT);
                        if let Some(panel) = panel.filter(|_| state.modal.is_none() && state.secret.is_none()
                            && !state.command_mode && state.search_view().is_none() && state.find_query().is_none()) {
                            composer_controls::draw(frame, layout::input_box(p.input), panel);
                        }
                        let pane = p.aether.union(layout::input_box(p.input));
                        chat::finish_chat(frame.buffer_mut(), pane);
                        render_sheet(frame, area, p.detail, content);
                    }
                }
            } else {
                render_hud(frame, hud, content, panel, p.hud);
                render_panels(frame, &p, state, content, panel, quota, label.as_deref(), window);
                if !window { chat::finish_chat(frame.buffer_mut(), p.aether); }
                render_input(frame, state, p.input, bar, panel.and_then(Panel::find_status), panel.and_then(Panel::ghost), theme::SURFACE);
            }
            let beside = layout::is_rail(&p) && p.quota.height > 1;
            // With no room beside the chat the inspector covers it, but never the integrations view, whose keys are live.
            if let Some(panel) = panel.filter(|panel| state.inspector != inspector::View::General && !content.window_open()
                && (beside || !panel.integrations_shown())) {
                if !beside { panel.form_unseen(); }
                let side = if beside { p.quota } else { p.aether };
                frame.render_widget(ratatui::widgets::Clear, side);
                inspector::render(frame, side, state.inspector, content.selected.and_then(|i| content.tree.get(i)), content.session.as_ref(), panel, content.selected_host.as_deref());
            }
            // The command preview floats immediately above the composer.
            if let Some(preview) = state.preview() {
                if let Some(area) = layout::preview_area_with_width(&p, preview.rows(), preview.popup_width()) {
                    commands::render(frame, area, &preview);
                }
            }
            match state.modal {
                Some(Modal::Legend) => render_help(frame, modal_body(&p), state),
                Some(Modal::Provider | Modal::Effort | Modal::Choice) => provider::render(frame, modal_body(&p), picker),
                None => {}
            }
        }
    }
}

/// The classic screen's four panels (radar, quota panel, detail, AETHER), each in its rounded box.
#[allow(clippy::too_many_arguments)]
fn render_panels(frame: &mut Frame, p: &layout::Panels, state: &State, content: &Content, panel: Option<&Panel>, quota: &Quota, label: Option<&str>, window: bool) {
    let chat = chat_pane(p);
    if chat.y > p.aether.y {
        let monitor = Rect::new(chat.x, p.aether.y, chat.width, chat.y - p.aether.y);
        detail::coordinator::render(frame, monitor, &coordinator::latest());
    }
    for (title, area) in [("Radar", p.radar), (quota::TITLE, p.quota), ("Detalle", p.detail), (AETHER_TITLE, chat)] {
        let halo = halo(title, state, window);
        if title == "Radar" {
            render_radar(frame, area, content, halo, true);
            continue;
        }
        // A selected session: its header and its four windows, or the open one (`detail`), in the same rectangle a click
        // is tested against. A project header keeps the summary rows below.
        if let ("Detalle", Some(session)) = (title, &content.session) {
            detail::render(frame, area, session, &content.nav, halo);
            continue;
        }
        let block = match (title, label) {
            (AETHER_TITLE, Some(label)) => aether_block(halo, label, area.width),
            (quota::TITLE, _) => {
                let block = theme::panel(quota.title(), halo);
                match quota::fleet::hint(quota.machines.is_some(), area.width) { Some(other) => block.title_top(other), None => block }
            }
            _ => theme::panel(title, halo),
        };
        let inner = block.inner(area);
        if title == quota::TITLE {
            let lines = quota.lines(usize::from(inner.width), usize::from(inner.height));
            frame.render_widget(Paragraph::new(lines).block(block), area);
            continue;
        }
        if let (AETHER_TITLE, Some(panel)) = (title, panel) {
            let block = if let Some(active) = panel.computer_indicator() {
                block.title_bottom(composer_controls::classic_status(active, area.width.saturating_sub(2)))
            } else { block };
            frame.render_widget(block, area);
            chat::render(frame, inner, panel);
            continue;
        }
        let rows = panel_rows(title, content, usize::from(inner.height));
        let paragraph = if rows.is_empty() {
            Paragraph::new(SIN_LECTURA).style(Style::new().fg(theme::MUTED))
        } else {
            Paragraph::new(rows)
        };
        frame.render_widget(paragraph.block(block), area);
    }
}

/// Keep a compact monitor in the classic layout's right/Aether column only when the chat retains
/// enough rows to remain useful. Smaller screens keep the existing full-height chat.
fn chat_pane(p: &layout::Panels) -> Rect {
    let area = p.aether;
    if p.radar.is_empty() || layout::is_rail(p) || area.x == p.radar.x || area.width < 24 || area.height < 14 || !coordinator::latest().active {
        return area;
    }
    Rect::new(area.x, area.y + 6, area.width, area.height - 6)
}

/// The inside of that pane, which `chat::render` draws and a click is tested against.
fn chat_inside(p: &layout::Panels) -> Rect { theme::block(AETHER_TITLE).inner(chat_pane(p)) }

/// Whether the cell at `at` is of the list of orders: it floats over the conversation, and every window floats over it.
fn on_orders(p: &layout::Panels, state: &State, content: Option<&Content>, panel: &Panel, at: Position) -> bool {
    panel.orders_area(chat_inside(p)).is_some_and(|area| area.contains(at)) && bare(p, state, content, at)
}

/// Whether the cell at `at` is of a job over the composer, which the list of agents and every window float over.
fn on_dock(p: &layout::Panels, state: &State, content: Option<&Content>, panel: &Panel, at: Position) -> bool {
    panel.dock_takes(at) && !(layout::floats(p) && p.radar.contains(at)) && bare(p, state, content, at)
}

/// Whether no window is drawn over the cell of the chat at `at`.
fn bare(p: &layout::Panels, state: &State, content: Option<&Content>, at: Position) -> bool {
    let on = |area: Rect| area.contains(at);
    state.modal.is_none()
        // With no room beside the chat the inspector covers it, but while a window of the detail is open it is not drawn.
        && (state.inspector == inspector::View::General || corner_covered(p, state) || content.is_some_and(Content::window_open))
        && !(layout::is_rail(p) && content.is_some_and(Content::sheet_open) && on(p.detail))
        && !state.preview().and_then(|preview| layout::preview_area_with_width(p, preview.rows(), preview.popup_width())).is_some_and(on)
}

/// The row of the actions: the one of the answer under the pointer or, without it, the one over the composer. The list of
/// orders covers its end.
fn actions_row(p: &layout::Panels, panel: &Panel, transcript: Option<Rect>) -> Rect {
    // The one over the composer is the last of the chat's pane, which the list never reaches.
    let Some(bar) = transcript.and_then(|area| panel.hover_bar(area)) else { return answer_actions::row(p) };
    chat::orders::beside(bar, panel.orders_area(chat_inside(p)))
}

/// «Riel · Órbita» (bandeja-riel-orbita S8): one sheet of night with no boxes but the input's. The rail on the left (the
/// brand and the radar's rows, unboxed), the chat in the centre with the engine over it and, at the right of that row,
/// the edit indicator and autonomy profile; the observer and Engram are not named,
/// the input box and the quiet key hints under it, and the quotas at the right (or one line over the chat). Every part
/// is drawn inside the rects `layout::rail` gives, which every click is tested against.
#[allow(clippy::too_many_arguments)]
fn render_rail(frame: &mut Frame, p: &layout::Panels, state: &State, content: &Content, panel: Option<&Panel>, quota: &Quota, label: Option<&str>, bar: &'static [shortcuts::Hint]) {
    let list = theme::block("Radar").inner(p.radar);
    let chat_area = theme::block(AETHER_TITLE).inner(p.aether);
    let focus = state.focus == Focus::Input && state.modal.is_none();
    let quiet = Style::new().fg(theme::MUTED);
    // AETHER in pixels over the rail (S9), as lit glass, and its reflection on the row of air under it unless the
    // filter is written there.
    let mark = wordmark(content.filter.is_none());
    let mark_area = Rect::new(list.x + 1, p.hud.y + 1, WORDMARK_COLS.min(list.width.saturating_sub(1)), mark.len() as u16);
    if !list.is_empty() {
        let count = if content.observed {
            content.filter.as_ref().map_or(content.stats.sessions, |filter| filter.shown).to_string()
        } else { "sin lectura".to_owned() };
        frame.render_widget(
            Paragraph::new(format!("AGENTES · {count}")).style(quiet.add_modifier(Modifier::BOLD)),
            Rect::new(list.x + 1, p.hud.y, list.width.saturating_sub(1), 1),
        );
        frame.render_widget(Paragraph::new(mark), mark_area);
    }
    let lit = match (state.modal, state.focus) {
        (Some(_), _) => Lit::Nothing,
        (None, Focus::Navigation) => Lit::Rail,
        (None, Focus::Input) => Lit::Chat,
    };
    // Concentration (`layout::columns::focused`) is the conversation and its composer: no line parts them from anything,
    // nothing is named over them, and the only hint is the way out. A mode in force is still said: it is what AETHER may do.
    let alone = layout::columns::focused();
    if !alone {
        render_constellation(frame.buffer_mut(), p, lit);
    }
    render_agents(frame, p, state, content, panel);
    // Over the chat and its rule: the engine at the left and, at the right, the mode in force. Nothing else: AETHER's name
    // is over the rail and signs each answer, and the model and its effort are the composer's, where they are changed.
    let top = Rect::new(chat_area.x, p.aether.y.saturating_sub(1), chat_area.width, 1);
    if let Some(engine) = label.filter(|_| !alone).and_then(|label| label.split(" · ").next()).filter(|name| !name.is_empty()) {
        frame.render_widget(Paragraph::new(format!(" {engine}")).style(quiet), top);
    }
    render_modes(frame, top, panel);
    if let Some(panel) = panel {
        chat::render(frame, chat_area, panel);
    }
    let input_box = render_input_box(frame, p.input, focus);
    // The key hints under it, as every other key bar says them: each key in its cap, its word quiet (chat-mejoras S1).
    let hints_y = input_box.y + input_box.height;
    if hints_y < frame.area().y + frame.area().height {
        let bar = if alone && bar == shortcuts::BAR_ENTRADA { shortcuts::BAR_CONCENTRACION } else { bar };
        render_key_hints(frame, Rect::new(input_box.x + 2, hints_y, input_box.width.saturating_sub(2), 1), panel, bar);
    }
    render_right(frame, p.quota, quota, content, panel);
}

/// The mode in force at the right of the row `area`: EDITA and the autonomy's profile; nothing in any other.
fn render_modes(frame: &mut Frame, area: Rect, panel: Option<&Panel>) {
    let chat = hud::Chat { auto: panel.and_then(Panel::autonomy_badge).map(str::to_owned) };
    let mut modes = Vec::new();
    for pill in hud::modes(&chat, panel.is_some_and(Panel::edits_mode)) {
        if !modes.is_empty() {
            modes.push(Span::raw(" "));
        }
        modes.push(pill);
    }
    if !modes.is_empty() {
        frame.render_widget(Paragraph::new(Line::from(modes).right_aligned()), area);
    }
}

/// The key hints of `bar` in the row `area`, after the key that stops the use of the computer while it is in use.
fn render_key_hints(frame: &mut Frame, area: Rect, panel: Option<&Panel>, bar: &'static [shortcuts::Hint]) {
    let mut hints = if panel.and_then(Panel::computer_indicator).is_some() {
        composer_controls::stop_hint(area.width)
    } else { Vec::new() };
    let used: usize = hints.iter().map(Span::width).sum();
    hints.extend(keybar::spans(bar, usize::from(area.width).saturating_sub(used)));
    if hints.is_empty() { return; }
    // One calm, continuous strip across Riel and all three designs; the keycaps remain individually tinted by `theme::key`.
    frame.render_widget(Paragraph::new(Line::from(hints)).style(Style::new().fg(theme::MUTED).bg(theme::SURFACE)), area);
}

/// The list of agents of `p.radar` without its box and, under its rows, the live run in course (S13) and what one needs
/// to know of the session the cursor stands on (S9), as far as there is room for each.
fn render_agents(frame: &mut Frame, p: &layout::Panels, state: &State, content: &Content, panel: Option<&Panel>) {
    if p.radar.is_empty() { return; }
    let list = theme::block("Radar").inner(p.radar);
    let used = render_radar(frame, p.radar, content, theme::Halo::Idle, false);
    let mut top = list.y + u16::try_from(used).unwrap_or(u16::MAX).saturating_add(1);
    if let Some(progress) = panel.and_then(|panel| panel.live_test.progress()) {
        if top < list.y + list.height {
            frame.render_widget(Paragraph::new(live_row(progress, usize::from(list.width), content.phase)), Rect::new(list.x, top, list.width, 1));
            top += 2;
        }
    }
    if let (Focus::Navigation, None, false, Some(session)) = (state.focus, state.modal, content.sheet_open(), content.session.as_ref()) {
        if top < list.y + list.height {
            render_peek(frame, Rect::new(list.x, top, list.width, list.y + list.height - top), session);
        }
    }
}

/// Which zone of «Riel · Órbita» the keys are in: the lines beside it wear its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lit {
    /// A window floats over the screen: every line is at rest.
    Nothing,
    /// The keys move in the rail: the line between it and the chat is cyan.
    Rail,
    /// The keys write to AETHER: the lines round the chat are a quiet lavender.
    Chat,
}

/// How far into the night a trail is at each of its last cells, and the glyph it thins out to there.
const TRAIL_END: [(&str, f32); 3] = [("╎", 0.35), ("┊", 0.6), ("·", 0.8)];

/// The lines of «Riel · Órbita», which part its zones without boxing them: a constellation round the chat. A rule on
/// the top row of `p.aether` (under the row over the chat) joins two stars, and from each star a trail goes down
/// between the chat and its neighbour, a cell of air away from the chat, to the row of the key hints, where it thins
/// out and fades into the night (`TRAIL_END`). With no right column there is nothing to part the chat from on that side: one star, one trail,
/// and the rule fades out where the chat ends.
///
/// At rest the lines are `theme::FAINT` and the stars `theme::CALM`, the night sky's own dim violet. The lines beside
/// the zone the keys are in (`lit`) wear its colour, well into the night so they never compete with the text. Every
/// colour is one of the theme's or a mix of one with the night, so `/theme` recolours them (`theme::repaint`).
fn render_constellation(buf: &mut ratatui::buffer::Buffer, p: &layout::Panels, lit: Lit) {
    let night = |colour: ratatui::style::Color, t: f32| theme::mix(colour, universe::NIGHT, t);
    let side_inks = |(colour, depth, star): (ratatui::style::Color, f32, ratatui::style::Color)| {
        let ink = |fade: f32| if depth + fade == 0.0 { colour } else { night(colour, depth + (1.0 - depth) * fade) };
        (star, ink(0.0), [ink(TRAIL_END[0].1), ink(TRAIL_END[1].1), ink(TRAIL_END[2].1)])
    };
    // A line's colour, `fade` of the way into the night, and its star's.
    let (calm, cyan, lavender) = ((theme::FAINT, 0.0, theme::CALM), (theme::CYAN, 0.55, theme::CYAN), (theme::FOCUS, 0.7, night(theme::FOCUS, 0.25)));
    let (left_side, right_side, rule) = match lit {
        Lit::Nothing => (side_inks(calm), side_inks(calm), side_inks(calm)),
        Lit::Rail => (side_inks(cyan), side_inks(calm), side_inks(calm)),
        Lit::Chat => (side_inks(lavender), side_inks(lavender), side_inks(lavender)),
    };
    let area = buf.area;
    let stride = usize::from(area.width);
    let mut put = |x: u16, y: u16, symbol: &str, colour: ratatui::style::Color| {
        if x >= area.x && x < area.right() && y >= area.y && y < area.bottom() {
            let idx = usize::from(y - area.y) * stride + usize::from(x - area.x);
            buf.content[idx].set_symbol(symbol).set_fg(colour);
        }
    };
    // The trails are the columns right before and right after `p.aether`, whose own first and last columns are the air
    // between each line and the chat (`layout::rail`).
    let (left, right, top) = (p.aether.x.saturating_sub(1), p.aether.x + p.aether.width, p.aether.y);
    // The trails end on the row of the key hints, right under the input box.
    let bottom = layout::input_box(p.input).bottom();
    let beside_right = p.quota.height > 1;
    let ends = TRAIL_END.len() as u16;
    for (x, (star, body, fades)) in (!p.radar.is_empty()).then_some((left, left_side)).into_iter().chain(beside_right.then_some((right, right_side))) {
        put(x, top, "✦", star);
        for y in top + 1..=bottom {
            let tail = usize::from((y + ends).saturating_sub(bottom + 1));
            if y + ends > bottom && tail < TRAIL_END.len() {
                put(x, y, TRAIL_END[tail].0, fades[tail]);
            } else {
                put(x, y, "│", body);
            }
        }
    }
    // The rule: between the stars, or from the star to the chat's last column, fading out there.
    let last = right.saturating_sub(if beside_right { 1 } else { 2 });
    let (_, rule_body, rule_fades) = rule;
    for x in left + 1..=last {
        if !beside_right && x + ends > last {
            let tail = usize::from((x + ends).saturating_sub(last + 1));
            if tail < TRAIL_END.len() {
                put(x, top, "─", rule_fades[tail]);
                continue;
            }
        }
        put(x, top, "─", rule_body);
    }
}

/// The live run in course as a row of the rail (bandeja-riel-orbita S13), `width` cells wide: a cyan dot that beats
/// with the animations' frame (`phase`, steady without one), `▷ pruebas`, and at the right the step it is on of all of
/// them. It is not one of the rail's sessions: the keys and the clicks do not reach it, and `/live` opens the run.
fn live_row(progress: crate::live_test::Progress, width: usize, phase: Option<u64>) -> Line<'static> {
    let dim = phase.is_some_and(|phase| (phase / 4) % 4 >= 2);
    let cyan = Style::new().fg(theme::CYAN);
    let dot = if dim { theme::mix(theme::CYAN, universe::NIGHT, 0.5) } else { theme::CYAN };
    let count = format!("{}/{}", (progress.done + 1).min(progress.total), progress.total);
    let left = [Span::raw("  "), Span::styled("●", Style::new().fg(dot)), Span::raw(" "), Span::styled("▷", cyan), Span::styled(" pruebas", cyan.add_modifier(Modifier::BOLD))];
    let used: usize = left.iter().map(Span::width).sum::<usize>() + count.chars().count() + 1;
    let mut spans = left.to_vec();
    spans.push(Span::raw(" ".repeat(width.saturating_sub(used).max(1))));
    spans.push(Span::styled(count, Style::new().fg(theme::MUTED)));
    Line::from(spans)
}

/// The box around the input of «Riel · Órbita» (`input` being the text inside it), the only box on the screen: lavender
/// while it takes the text (`focus`). Returns the box.
fn render_input_box(frame: &mut Frame, input: Rect, focus: bool) -> Rect {
    let input_box = layout::input_box(input);
    let border = if focus { theme::FOCUS } else { theme::FAINT };
    frame.render_widget(Block::bordered().border_type(ratatui::widgets::BorderType::Rounded).border_style(Style::new().fg(border)), input_box);
    input_box
}

/// What a click is tested against while «Riel · Órbita» shows a live run full screen (S13): only the input is on
/// screen, so nothing hidden under the run (the rail, the chat, the right column) takes a click. Any other screen as it is.
fn live_screen(screen: Screen, panel: Option<&Panel>) -> Screen {
    match screen {
        Screen::Panels(p) if layout::is_rail(&p) && panel.is_some_and(|panel| panel.live_test.is_open()) => {
            Screen::Panels(layout::Panels { radar: Rect::default(), quota: Rect::default(), detail: Rect::default(), aether: Rect::default(), ..p })
        }
        other => other,
    }
}

/// Rows from the top of the right column to its quotas: the orbit, the row of its ornaments, the two rows of what the
/// selection says (`orbit_caption`), a row of air and the quotas' title.
const RIGHT_QUOTAS_AT: u16 = universe::orbit::ROWS + 5;
/// Cells the quotas keep clear on each side of the right column.
const RIGHT_INSET: u16 = 2;

/// Where the orbit's box is in the right column `area`: its ellipse over the middle of the column, whatever the
/// column's width (the box is one cell wider at the right of the ellipse than at its left). What draws the orbit and
/// what tests a click on a moon both take it from here.
fn orbit_box(area: Rect) -> Rect {
    let width = area.width.min(universe::orbit::COLS);
    let spare = area.width - width;
    Rect::new(area.x + ((spare + 1) / 2).min(spare), area.y, width, area.height.min(universe::orbit::ROWS + 1))
}

/// The row of the right column `area` with the names of what its corner can show, `CUOTAS` and `EQUIPOS`
/// (`quota::fleet::tabs`), over whichever is on screen. Where they are drawn and where a click on them is.
fn corner_names(area: Rect) -> Option<Rect> {
    (area.height > RIGHT_QUOTAS_AT)
        .then(|| Rect::new(area.x + RIGHT_INSET.min(area.width), area.y + RIGHT_QUOTAS_AT - 1, area.width.saturating_sub(2 * RIGHT_INSET), 1))
}

/// Whether the screen shows the corner of the quotas at all: a folded column, concentration, an attached terminal and
/// the inspector (F4) leave it out. While they do, no machine is asked.
fn corner_shown(screen: Screen, state: &State) -> bool {
    matches!(screen, Screen::Panels(p) if !p.quota.is_empty() && !corner_covered(&p, state))
}

/// The inspector takes the right column when there is one.
fn corner_covered(p: &layout::Panels, state: &State) -> bool {
    state.inspector != inspector::View::General && layout::is_rail(p) && p.quota.height > 1
}

/// What a click at `at` asks of the corner, if it is on its names: true for the machines. The title of the classic
/// panel, which has room for one name, changes to the other one.
fn corner_click(area: Rect, p: &layout::Panels, at: Position) -> Option<bool> {
    if !layout::is_rail(p) {
        return Rect { height: p.quota.height.min(1), ..p.quota }.contains(at).then(|| !quota::fleet::showing());
    }
    let names = if designs::drawn(area).is_some() { designs::corner_names(area, p) } else { corner_names(p.quota) }?;
    names.contains(at).then(|| quota::fleet::tab_at(at.x - names.x)).flatten()
}

/// Puts the machines or the quotas in their corner (F8), or says where the corner went.
fn turn_corner(machines: bool, screen: Screen, state: &mut State, panel: Option<&mut Panel>) {
    // Whoever asks for one of them wants to see it, not the inspector over it.
    if matches!(screen, Screen::Panels(p) if corner_covered(&p, state)) { state.inspector = inspector::View::General; }
    if corner_shown(screen, state) {
        quota::fleet::show(machines);
    } else if let Some(panel) = panel {
        panel.tell_transient("Las cuotas y los equipos no se ven ahora: muestra la columna derecha con Alt+], o sal de concentración con F7.".into());
    }
}

/// The right column of «Riel · Órbita» (bandeja-riel-orbita S10): the planet in its orbit at the top, centred
/// (`orbit_box`), the row of its ornaments under it (`/planet`; blank by default), what the selection says
/// (`orbit_caption`) and the quotas as thin bars (`Quota::rail_lines`), or the person's machines in their place (F8). On
/// a screen without that column (`area` one row high, over the chat, S14) either of them is one line of numbers instead.
/// The moons of the orbit (S12) are the rail's sessions. Each has a fixed click target; only its state marker and colour
/// change as it works.
fn render_right(frame: &mut Frame, area: Rect, quota: &Quota, content: &Content, panel: Option<&Panel>) {
    let live = panel.and_then(|p| p.live_test.progress());
    if area.is_empty() {
        return;
    }
    if area.height <= 1 {
        frame.render_widget(Paragraph::new(quota.rail_line(usize::from(area.width))), area);
        return;
    }
    let moons = roster::moons(&content.tree, content.selected, &content.travel);
    let steps = live.map(|progress| (progress.done, progress.total));
    let orbit = universe::orbit::lines(universe::ornaments(), &moons, steps);
    let home = orbit_box(area);
    frame.render_widget(Paragraph::new(orbit), home);
    for (rect, row) in orbit_positions(area, &content.tree, &moons) {
        let (symbol, color) = roster::rail_state(row);
        frame.render_widget(Paragraph::new(symbol).style(Style::new().fg(color).add_modifier(Modifier::BOLD)), rect);
    }
    let caption = orbit_caption(content, panel, usize::from(area.width.saturating_sub(2 * RIGHT_INSET)));
    let caption_rows = area.y + home.height..(area.y + RIGHT_QUOTAS_AT.saturating_sub(2)).min(area.bottom());
    for (y, line) in caption_rows.zip(caption) {
        frame.render_widget(Paragraph::new(line).alignment(Alignment::Center), Rect::new(area.x, y, area.width, 1));
    }
    if let Some(names) = corner_names(area) {
        let (width, height) = (names.width, area.height - RIGHT_QUOTAS_AT);
        frame.render_widget(Paragraph::new(quota::fleet::tabs(quota.machines.is_some(), usize::from(width))), names);
        let lines = match &quota.machines {
            Some(machines) => machines.column(usize::from(width), usize::from(height)),
            None => quota.rail_lines(usize::from(width)),
        };
        let quota_rows = u16::try_from(lines.len()).unwrap_or(u16::MAX);
        frame.render_widget(Paragraph::new(lines), Rect::new(names.x, names.y + 1, width, height));
        // Leave the orbit and quota bars intact, and only occupy unused rows.
        render_monitor(frame, area, height.saturating_sub(quota_rows));
    }
}

/// The coordinator's monitor on the last rows of the column `area`, of which `spare` are free, while it is at work.
fn render_monitor(frame: &mut Frame, area: Rect, spare: u16) {
    if area.width < 22 || spare < 6 { return; }
    let snapshot = coordinator::latest();
    if snapshot.active {
        let height = spare.min(10);
        let monitor = Rect::new(area.x, area.bottom().saturating_sub(height), area.width, height);
        detail::coordinator::render(frame, monitor, &snapshot);
    }
}

/// What the right column says under the planet, at most `width` cells a row: only what was observed, and never a
/// word for what is missing. First the project the selection is in, with the branch of the mission linked to it and
/// whether that branch is clean when the mission says so. Then how many agents work and how many need the user, each
/// with the mark its row of the rail wears, so the marks need no legend. With nothing selected and nobody at work it is
/// empty: the rail already counts the agents and says when there is none.
fn orbit_caption(content: &Content, panel: Option<&Panel>, width: usize) -> Vec<Line<'static>> {
    let quiet = Style::new().fg(theme::MUTED);
    let mut lines = Vec::new();
    if let Some(project) = selected_project(content) {
        let name = commands::clip(project, width);
        let mission = panel.and_then(|p| p.mission_for_host(content.selected_host.as_deref()?));
        let mut spans = Vec::new();
        if let Some(branch) = mission.and_then(|m| m.branch.as_deref()) {
            let state = match mission.and_then(|m| m.clean) {
                Some(true) => " · limpia",
                Some(false) => " · cambios",
                None => "",
            };
            // The branch only where the name leaves it a readable stretch.
            let room = width.saturating_sub(Line::from(name.as_str()).width() + 3 + Line::from(state).width());
            if room >= 8 {
                spans.push(Span::styled(format!(" · {}{state}", commands::clip(branch, room)), quiet));
            }
        }
        spans.insert(0, Span::styled(name, Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD)));
        lines.push(Line::from(spans));
    }
    if content.observed {
        let mut spans = Vec::new();
        for (count, mark, colour, one, many) in [(content.stats.working, "●", theme::CYAN, "activa", "activas"), (content.stats.alerts, "◆", theme::AMBER, "atención", "atención")] {
            if count == 0 {
                continue;
            }
            if !spans.is_empty() {
                spans.push(Span::raw("   "));
            }
            spans.push(Span::styled(format!("{mark} "), Style::new().fg(colour)));
            spans.push(Span::styled(format!("{count} {}", if count == 1 { one } else { many }), quiet));
        }
        if !spans.is_empty() {
            lines.push(Line::from(spans));
        }
    }
    lines
}

/// The enclosing header also names the project of a worktree or a child with a different cwd.
fn selected_project(content: &Content) -> Option<&str> {
    let at = content.selected?;
    let fallback = match content.tree.get(at)? {
        tree::TreeLine::Header { name, .. } => return Some(name),
        tree::TreeLine::Session { row, .. } => row.project.as_deref().map(crate::assistant::base_name),
    };
    content.tree[..at].iter().rev().find_map(|line| match line {
        tree::TreeLine::Header { name, .. } => Some(name.as_str()),
        _ => None,
    }).or(fallback)
}

/// Where the screen shows an agent outside its list, with the id of its row: the moons of the orbit, or what stands for
/// each agent in the design drawn. A click there opens its session.
fn agents_drawn(area: Rect, p: &layout::Panels, content: &Content) -> Vec<(Rect, String)> {
    if layout::is_rail(p) && designs::drawn(area).is_some() { return designs::agents_at(area, p, content); }
    if p.quota.height <= 1 { return Vec::new(); }
    orbit_hit_map(p.quota, &content.tree, content.selected, &content.travel)
}

/// Only mouse input needs owned IDs. Drawing reuses the moons it just painted and the rows they came from.
pub(super) fn orbit_hit_map(area: Rect, tree: &[tree::TreeLine], selected: Option<usize>, travel: &universe::orbit::Travel) -> Vec<(Rect, String)> {
    let moons = roster::moons(tree, selected, travel);
    orbit_positions(area, tree, &moons).map(|(hit, row)| (hit, row.id.clone())).collect()
}

/// The same visible cell for a satellite's state mark and its click target, in `roster::moons` order.
fn orbit_positions<'a>(
    area: Rect,
    tree: &'a [tree::TreeLine],
    moons: &'a [universe::orbit::Moon],
) -> impl Iterator<Item = (Rect, &'a radar::RadarRow)> {
    let home = orbit_box(area);
    roster::orbit_families(tree).zip(moons).filter_map(move |((row, _), moon)| {
        let (x, y) = moon.leg.position();
        let hit = Rect::new(home.x.saturating_add(u16::try_from(x).ok()?), home.y.saturating_add(u16::try_from(y / 2).ok()?), 1, 1);
        (hit.x < home.right() && hit.y < area.bottom().min(home.y.saturating_add(universe::orbit::ROWS))).then_some((hit, row))
    })
}

#[cfg(test)]
fn orbit_session(state: &'static str) -> tree::TreeLine {
    tree::TreeLine::Session {
        row: radar::RadarRow {
            id: "session-1".into(), depth: 0, agent: "codex".into(), source: None, cloud_profile: None,
            project: Some("C:/work/agent-radar".into()), model: None, state, word: "trabajando",
            age_ms: 0, open_tools: 0, role: None, unread: false, alias: None, done: false, tool: None, nick: None, task: None,
        },
        last: true,
    }
}

#[cfg(test)]
#[test]
fn orbit_hit_map_uses_each_observed_root_sessions_satellite_position() {
    let tree = vec![orbit_session("working")];
    let travel = universe::orbit::Travel::default();
    let (x, y) = travel.leg("session-1").position();
    // In a column as wide as the orbit the box starts at the column's first cell; in a wider one it is centred, and
    // the moon is hit where it is drawn.
    for (width, left) in [(universe::orbit::COLS, 0), (44, 8)] {
        let area = Rect::new(40, 5, width, universe::orbit::ROWS);
        let hits = orbit_hit_map(area, &tree, Some(0), &travel);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].1, "session-1");
        assert_eq!(hits[0].0, Rect::new(area.x + left + x as u16, area.y + (y / 2) as u16, 1, 1), "{width} columns");
    }
}

/// The right column as text, one string a row, and the first and last lit cell of the orbit's rows.
#[cfg(test)]
fn right_column(width: u16, content: &Content) -> (Vec<String>, u16, u16) {
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(width, 50)).unwrap();
    terminal.draw(|frame| render_right(frame, Rect::new(0, 0, width, 50), &Quota::empty(), content, None)).unwrap();
    let buffer = terminal.backend().buffer();
    let rows = (0..50).map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect::<String>()).collect();
    let lit = |x: &u16| (0..universe::orbit::ROWS).any(|y| buffer[(*x, y)].symbol() != " ");
    ((rows), (0..width).find(lit).unwrap(), (0..width).rev().find(lit).unwrap())
}

#[cfg(test)]
#[test]
fn the_orbit_is_centred_in_its_column_whatever_the_columns_width() {
    for width in [28, 29, 32, 37, 44, 45] {
        let (_, first, last) = right_column(width, &Content::default());
        let (left, right) = (first, width - 1 - last);
        assert!(left.abs_diff(right) <= 1, "{width} columns: {left} free cells at the left of the orbit, {right} at its right");
    }
}

#[cfg(test)]
#[test]
fn the_orbit_column_says_only_what_was_observed_and_never_a_placeholder() {
    // Nothing selected and nobody at work: the planet and the quotas, and not a word about what is missing.
    let (rows, ..) = right_column(44, &Content { observed: true, ..Content::default() });
    let visible = rows.join("\n");
    for gone in ["ÓRBITA", "PROYECTO", "ACTIVIDAD", "sin proyecto", "sin datos", "activa", "atención", "Aether"] {
        assert!(!visible.contains(gone), "{gone} is on screen:\n{visible}");
    }
    let names = rows[usize::from(RIGHT_QUOTAS_AT) - 1].trim();
    assert!(names.starts_with("CUOTAS  EQUIPOS ") && names.ends_with(" F8"), "{names:?}");
    assert!(rows[usize::from(universe::orbit::ROWS)..usize::from(RIGHT_QUOTAS_AT) - 1].iter().all(|row| row.trim().is_empty()), "{visible}");
    // A session selected, at work, and another that waits: its project, and the counts with the marks of the rail.
    let content = Content { tree: vec![orbit_session("working")], selected: Some(0), observed: true, stats: hud::Stats { sessions: 2, working: 1, alerts: 1, unread: 0 }, ..Content::default() };
    let (rows, ..) = right_column(44, &content);
    let caption = usize::from(universe::orbit::ROWS) + 1;
    assert_eq!(rows[caption].trim(), "agent-radar");
    assert_eq!(rows[caption + 1].trim(), "● 1 activa   ◆ 1 atención");
    let centred = |row: &str| (row.len() - row.trim_start().len()).abs_diff(row.len() - row.trim_end().len());
    assert!(centred(&rows[caption].replace(|c: char| !c.is_ascii(), "x")) <= 1, "{:?}", rows[caption]);
    // Nobody needs the user: that count is left out, not said as a zero.
    let calm = Content { stats: hud::Stats { sessions: 2, working: 2, alerts: 0, unread: 0 }, ..content };
    assert_eq!(right_column(44, &calm).0[caption + 1].trim(), "● 2 activas");
}

/// The pixel letters of the wordmark, three pixels wide and five tall (`#` lit).
const LETTERS: [(char, [&str; 5]); 5] = [
    ('A', ["###", "#.#", "###", "#.#", "#.#"]),
    ('E', ["###", "#..", "##.", "#..", "###"]),
    ('T', ["###", ".#.", ".#.", ".#.", ".#."]),
    ('H', ["#.#", "#.#", "###", "#.#", "#.#"]),
    ('R', ["##.", "#.#", "##.", "#.#", "#.#"]),
];
/// The wordmark's width: six letters of three columns and a column between each two.
const WORDMARK_COLS: u16 = 23;

/// Pixel columns each pixel row of the wordmark's body is shifted by: the light falls across the letters, not straight
/// down them.
const WORDMARK_SLANT: usize = 2;
/// How far towards the ring's pink the wordmark's lit edge gets at its last column.
const WORDMARK_EDGE: f32 = 0.5;
/// How far into the night each half row of the wordmark's reflection is, the nearer one first.
const WORDMARK_REFLECTION: [f32; 2] = [0.45, 0.75];

/// The colour of the wordmark's pixel at (`row`, `col`): glass lit from above. Its top row is the lit edge, from the
/// bright star's white to half way to the ring's pink; under it the body goes from `theme::LAVENDER` to the ring's pink
/// (`universe::RING`) along a slanted light (`WORDMARK_SLANT`). Each is a mix of two of the theme's colours and never of
/// three, which is what lets `/theme` recolour it (`theme::repaint`).
fn wordmark_ink(row: usize, col: usize) -> ratatui::style::Color {
    let last = usize::from(WORDMARK_COLS) - 1;
    if row == 0 {
        return theme::mix(universe::BRIGHT_STAR, universe::RING, WORDMARK_EDGE * col as f32 / last as f32);
    }
    let body_rows = LETTERS[0].1.len() - 1;
    theme::mix(theme::LAVENDER, universe::RING, (col + WORDMARK_SLANT * (row - 1)) as f32 / (last + WORDMARK_SLANT * (body_rows - 1)) as f32)
}

/// «AETHER» in half-block pixels (bandeja-riel-orbita S9), 23 cells by 3 rows, as lit glass (`wordmark_ink`). Two pixel
/// rows per row of cells: `▀` for a lit top pixel (over the lit bottom one's colour when both are), `▄` for a lit
/// bottom one alone; an unlit pixel is the night.
///
/// `reflected` adds a fourth row under it, the word's reflection as on a pane of glass: its two lowest pixel rows
/// mirrored, in the night sky's dim violet (`theme::CALM`), each half row further into the night
/// (`WORDMARK_REFLECTION`). It is the row of air over the rail's list, so it is left out when something is written
/// there (the filter).
fn wordmark(reflected: bool) -> Vec<Line<'static>> {
    static CACHED: std::sync::OnceLock<[Vec<Line<'static>>; 2]> = std::sync::OnceLock::new();
    let pair = CACHED.get_or_init(|| {
        let build = |with_reflection: bool| {
            let width = usize::from(WORDMARK_COLS);
            let rows = LETTERS[0].1.len();
            let lit = |row: usize, col: usize| -> bool {
                let (letter, dx) = (col / 4, col % 4);
                row < rows && dx < 3 && LETTERS.iter().find(|(c, _)| *c == "AETHER".as_bytes()[letter] as char).is_some_and(|(_, rows)| rows[row].as_bytes()[dx] == b'#')
            };
            // The colour of half row `half` at `col`, `None` for the night: the letters' pixel rows, a half row of air, then the
            // reflection, which reads the letters from their last pixel row up.
            let pixel = |half: usize, col: usize| {
                let mirrored = half.checked_sub(rows + 1).filter(|at| *at < WORDMARK_REFLECTION.len());
                match mirrored {
                    Some(at) => lit(rows - 1 - at, col).then(|| theme::mix(theme::CALM, universe::NIGHT, WORDMARK_REFLECTION[at])),
                    None => lit(half, col).then(|| wordmark_ink(half, col)),
                }
            };
            (0..if with_reflection { 4 } else { 3 })
                .map(|line| {
                    Line::from(
                        (0..width)
                            .map(|col| match (pixel(2 * line, col), pixel(2 * line + 1, col)) {
                                (Some(top), Some(bottom)) => Span::styled("▀", Style::new().fg(top).bg(bottom)),
                                (Some(top), None) => Span::styled("▀", Style::new().fg(top)),
                                (None, Some(bottom)) => Span::styled("▄", Style::new().fg(bottom)),
                                (None, None) => Span::raw(" "),
                            })
                            .collect::<Vec<_>>(),
                    )
                })
                .collect()
        };
        [build(false), build(true)]
    });
    pair[usize::from(reflected)].clone()
}

/// What standing on a session of the rail shows under its rows (bandeja-riel-orbita S9, «al pasar se ve lo esencial»):
/// a rule that starts in its agent's colour, its mascot, who it is, the project and the model, what it does and since
/// when, its sub-agents (the failed ones in ruby), the last thing it said, and the keys that go further. All of it
/// from `detail::Model`, the selected session the detail panel draws.
fn render_peek(frame: &mut Frame, area: Rect, session: &detail::Model) {
    let width = usize::from(area.width);
    let quiet = Style::new().fg(theme::MUTED);
    let brand = session.who.color;
    // The rule: its agent's colour, then a hairline that fades into the night like the ones of the rail's projects.
    let mut rule = vec![Span::styled("─".repeat(6.min(width)), Style::new().fg(brand))];
    rule.extend(roster::hairline(width.saturating_sub(6)));
    let mut lines = vec![Line::from(rule)];
    lines.extend(detail::peek_header(session, width, usize::from(area.height.saturating_sub(1))));
    if !session.subs.is_empty() {
        lines.push(Line::raw(""));
        let mut ended = 0;
        for sub in &session.subs {
            let (mark, colour) = match sub.state {
                detail::SubState::Running => ("●", theme::CYAN),
                detail::SubState::Failed => ("✕", theme::RUBY),
                detail::SubState::Done => {
                    ended += 1;
                    continue;
                }
                _ => ("○", theme::MUTED),
            };
            let role = Span::styled(sub.role.clone(), Style::new().fg(if sub.state == detail::SubState::Failed { theme::RUBY } else { theme::NEUTRAL }));
            let mut spans = vec![Span::styled(format!("{mark} "), Style::new().fg(colour)), role];
            if sub.state == detail::SubState::Failed {
                spans.push(Span::styled(" falló", Style::new().fg(theme::RUBY)));
            }
            lines.push(Line::from(spans));
        }
        if ended > 0 {
            lines.push(Line::styled(format!("✓ {ended} {}", if ended == 1 { "terminado" } else { "terminados" }), Style::new().fg(theme::FAINT)));
        }
    }
    if !session.message.placeholder && !session.message.body.trim().is_empty() {
        lines.push(Line::raw(""));
        // Plain words: the marks of its Markdown are not said here.
        let plain = session.message.body.replace("**", "").replace('`', "");
        let said = format!("«{}»", plain.split_whitespace().collect::<Vec<_>>().join(" "));
        let mut rows = peek_wrap(&said, width.max(1));
        if rows.len() > 3 {
            rows.truncate(3);
            if let Some(last) = rows.last_mut() {
                while last.chars().count() + 1 > width {
                    last.pop();
                }
                last.push('…');
            }
        }
        lines.extend(rows.into_iter().map(|row| Line::styled(row, quiet)));
    }
    lines.push(Line::raw(""));
    let key = Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD);
    lines.push(Line::from(vec![Span::styled("Enter", key), Span::styled(" terminal ", quiet), Span::styled("o", key), Span::styled(" detalle", quiet)]));
    frame.render_widget(Paragraph::new(lines), area);
}

/// `text` in rows of at most `width` characters, broken between words (a word longer than a row is cut).
fn peek_wrap(text: &str, width: usize) -> Vec<String> {
    let mut rows: Vec<String> = Vec::new();
    for word in text.split(' ') {
        let mut word: Vec<char> = word.chars().collect();
        loop {
            let last = rows.last().map_or(usize::MAX, |row| row.chars().count());
            if last != usize::MAX && last + 1 + word.len() <= width {
                let row = rows.last_mut().expect("a last row");
                row.push(' ');
                row.extend(word.iter());
                break;
            }
            if word.len() <= width {
                rows.push(word.iter().collect());
                break;
            }
            rows.push(word[..width].iter().collect());
            word.drain(..width);
        }
    }
    rows
}

/// The floating detail of «Riel · Órbita» (bandeja-riel-orbita S9): while `o` holds the detail's overview or one of its
/// windows is open, the screen steps back (`provider::dim_backdrop`) and the detail panel's own drawing
/// (`detail::render`: the overview, or the open window) fills the sheet `layout::sheet` gives, the same rect its clicks
/// and its scroll are measured against. It is the detail of the selected session, so it follows the selection.
fn render_sheet(frame: &mut Frame, area: Rect, sheet: Rect, content: &Content) {
    let (true, Some(session)) = (content.sheet_open(), content.session.as_ref()) else { return };
    provider::dim_backdrop(frame.buffer_mut(), area);
    frame.render_widget(ratatui::widgets::Clear, sheet);
    frame.render_widget(Block::new().style(Style::new().fg(theme::TEXT).bg(theme::CANVAS)), sheet);
    detail::render(frame, sheet, session, &content.nav, theme::Halo::Cyan);
}

/// The telemetry bar: a stale observer (another build) adds its restart hint in amber, so it is noticed. Engram's chip is
/// the chat's cached reading: no chat, no chip. The provider · model · effort is
/// the AETHER panel's title, not said twice).
fn render_hud(frame: &mut Frame, hud: Option<&HudModel>, content: &Content, panel: Option<&Panel>, area: Rect) {
    let chat = hud::Chat { auto: panel.and_then(Panel::autonomy_badge).map(str::to_owned) };
    let process = panel.and_then(Panel::process_indicator);
    let bar = hud::status_bar_with_edits(hud, content.stats, panel.map(Panel::memory_state), &chat, panel.is_some_and(Panel::edits_mode), process.as_deref(), usize::from(area.width));
    frame.render_widget(Paragraph::new(bar).style(Style::new().fg(theme::TEXT).bg(theme::SURFACE)), area);
}

/// What the chat says when the Bandeja's `o` is about a session Aether only observes (bandeja S5).
const ONLY_OBSERVED: &str = "Aether solo observa esa sesión: no tiene una terminal suya que abrir. La dejé seleccionada en Radar.";

/// Everything that waits for the user, read from what the board, the chat and the HUD hold now (bandeja S2).
fn inbox_items(board: &Board, panel: Option<&Panel>, hud: Option<&HudModel>) -> Vec<inbox::Item> {
    let missions = panel.map(Panel::inbox_missions).unwrap_or_default();
    inbox::items(&inbox::Sources {
        rows: &board.rows,
        events: &board.events,
        hosted: &board.hosted,
        question: panel.and_then(Panel::open_question),
        missions: &missions,
        lows: hud.map_or(&[], HudModel::lows),
    })
}

/// The selected Bandeja item's terminal screen, the host's rows as the watch last read them (and the sheet drew them),
/// when the watch is on that terminal and has read it.
fn inbox_screen_of(board: &Board, entries: &[inbox::Entry]) -> Option<Vec<String>> {
    let hosted = board.inbox.selected(entries).and_then(|at| entries.get(at)).and_then(|e| e.item.hosted.as_ref())?;
    let (_, _, screen) = board.inbox_screen.as_ref().filter(|(id, _, _)| id == hosted)?;
    (!screen.trim().is_empty()).then(|| screen.lines().map(str::to_owned).collect())
}

/// Keeps the Bandeja's read-only watch on the selected item's hosted terminal (bandeja S1): opened on the one now
/// selected, dropped when the sheet closes or the item has none. True when the screen it shows changed.
fn sync_inbox_screen(board: &mut Board, panel: Option<&Panel>, hud: Option<&HudModel>, host: &crate::terminal::client::ClientConfig) -> bool {
    if !board.inbox.is_open() {
        return board.inbox_screen.take().is_some();
    }
    let entries = board.inbox.entries(inbox_items(board, panel, hud));
    let wanted = board.inbox.selected(&entries).and_then(|at| entries.get(at)).and_then(|e| e.item.hosted.clone());
    if board.inbox_screen.as_ref().map(|(id, _, _)| id) != wanted.as_ref() {
        let had = board.inbox_screen.take().is_some();
        let target = wanted.as_ref().and_then(|id| board.hosted.iter().find(|s| s.id == *id));
        let watch = match (target, panel.and_then(Panel::live_hidden)) {
            (Some(target), Some(hidden)) => live_terminal::Watch::open(target, host.clone(), hidden).ok(),
            _ => None,
        };
        board.inbox_screen = wanted.zip(watch).map(|(id, watch)| (id, watch, String::new()));
        return had;
    }
    match board.inbox_screen.as_mut() {
        Some((_, watch, seen)) => {
            let now = watch.snapshot().screen;
            if now == *seen { false } else { *seen = now; true }
        }
        None => false,
    }
}

/// A key or a click on the open Bandeja (bandeja S3, S4). `o` closes it and opens the item's terminal the way `o` on
/// the radar does (its row selected first); on AETHER's question it gives the chat the keys, where the card waits; on a
/// session Aether only observes it selects it in Radar and says why nothing opened. An answer's key answers and moves
/// on: a permission through `inbox::answer_permission` (S5: when nothing could be written the terminal opens instead),
/// AETHER's question as its `y`/`n` do, a restart or an integration as `/restart` and `/merge` typed (AETHER asks).
fn act_inbox(tray: inbox::Tray, board: &mut Board, mut panel: Option<&mut Panel>, hud: Option<&HudModel>, state: &mut State, host: &crate::terminal::client::ClientConfig) -> Action {
    let entries = board.inbox.entries(inbox_items(board, panel.as_deref(), hud));
    let selected = board.inbox.selected(&entries).and_then(|at| entries.get(at)).cloned();
    match tray {
        inbox::Tray::Close => {
            board.inbox.close();
            board.inbox_screen = None;
            Action::Redraw
        }
        inbox::Tray::Open => match selected {
            Some(entry) => open_inbox_item(&entry.item, board, panel, None, state),
            None => Action::None,
        },
        inbox::Tray::Answer(key) => {
            let Some(entry) = selected.filter(|e| e.done.is_none()) else { return Action::None };
            let item = entry.item;
            let seen = inbox_screen_of(board, &entries);
            if matches!(item.need, inbox::Need::Permission { .. }) {
                let client = crate::terminal::client::TerminalClient::existing(host.clone(), std::sync::Arc::new(|_| {}));
                return match inbox::answer_permission(&client, &item, seen.as_deref(), key) {
                    inbox::Sent::Answered(said) => {
                        board.inbox.answered(&entries, said);
                        Action::Redraw
                    }
                    inbox::Sent::Open(why) => open_inbox_item(&item, board, panel, Some(why), state),
                };
            }
            let Some(choice) = inbox::choices(&item, seen.as_deref()).into_iter().find(|c| c.key == key) else { return Action::None };
            match choice.answer {
                inbox::Answer::Chat(word) => {
                    board.inbox.answered(&entries, choice.said);
                    Action::Submit(word.to_owned())
                }
                inbox::Answer::Command(command) => {
                    let Some(panel) = panel.as_deref_mut() else { return Action::None };
                    panel.run_command_scoped(&command, None);
                    board.inbox.answered(&entries, choice.said);
                    Action::Redraw
                }
                inbox::Answer::Keys(_) => Action::None,
            }
        }
        other => if board.inbox.apply(other, &entries) { Action::Redraw } else { Action::None },
    }
}

/// What «Cambios» did with a key, a click or a paste, as the loop's action.
fn act_changes(outcome: changes::Outcome, board: &mut Board, panel: Option<&mut Panel>) -> Action {
    match outcome {
        changes::Outcome::Nothing => Action::None,
        changes::Outcome::Redraw => Action::Redraw,
        changes::Outcome::Close => {
            if let (Some(panel), Some(surface)) = (panel, board.changes.surface()) {
                panel.remember_surface(surface);
            }
            board.changes.close();
            Action::Redraw
        }
    }
}

fn capture_submit_situation(
    state: &State,
    board: &Board,
    panel: Option<&Panel>,
    attached: Option<&terminal_view::Attached>,
    code_reader_open: bool,
) -> Option<crate::aether::visible_context::UiSituation> {
    use crate::aether::visible_context::{UiSituation, ViewKind};
    if board.changes.is_open() {
        return board.changes.surface();
    }
    if state.secret.is_some() {
        return Some(UiSituation {
            view: Some(ViewKind::Settings),
            focus: Some("Secret input prompt is open".into()),
            status: Some("Secret entry active; input is hidden.".into()),
            ambiguous: true,
            ..Default::default()
        });
    }
    if code_reader_open {
        return Some(UiSituation {
            view: Some(ViewKind::CodeViewer),
            focus: Some("Code viewer is open".into()),
            controls: vec!["Esc close".into()],
            ..Default::default()
        });
    }
    if board.inbox.is_open() {
        return Some(UiSituation {
            view: Some(ViewKind::Inbox),
            focus: Some("Inbox overlay is open".into()),
            controls: vec!["j/k move".into(), "o open terminal".into(), "x dismiss".into(), "Esc close".into()],
            ..Default::default()
        });
    }
    if let Some(modal) = state.modal {
        let (view, focus) = match modal {
            Modal::Legend if state.doc().is_some() => (ViewKind::Handoff, "Agent handoff viewer"),
            Modal::Legend => (ViewKind::Modal, "Help and shortcuts modal"),
            Modal::Provider => (ViewKind::Modal, "Provider/model selector modal"),
            Modal::Effort => (ViewKind::Modal, "Reasoning effort selector modal"),
            Modal::Choice => (ViewKind::Modal, "Command choice selector modal"),
        };
        return Some(UiSituation {
            view: Some(view),
            focus: Some(focus.into()),
            controls: vec!["Enter select".into(), "Esc close".into()],
            ..Default::default()
        });
    }
    if board.manage.is_some() {
        return Some(UiSituation {
            view: Some(ViewKind::Modal),
            focus: Some("Terminal manager overlay is open".into()),
            controls: vec!["Enter confirm".into(), "Esc close".into()],
            ..Default::default()
        });
    }
    if panel.is_some_and(|p| p.live_test.is_open()) {
        return Some(UiSituation {
            view: Some(ViewKind::LiveTest),
            focus: Some("Live test spectator is open".into()),
            controls: vec!["/live close".into()],
            ..Default::default()
        });
    }
    if let Some(surface) = panel.filter(|p| p.integrations_shown()).and_then(Panel::integrations_surface) {
        return Some(surface);
    }
    if let Some(terminal) = attached {
        return Some(terminal_situation(terminal));
    }
    board.visible_situation(state.inspector, false)
}

/// Build the authoritative `UiSnapshot` published to `UiBridge` at the end of `draw(...)`.
fn build_ui_snapshot(
    area: Rect,
    state: &State,
    board: &Board,
    panel: Option<&Panel>,
    attached: Option<&terminal_view::Attached>,
    code_reader_open: bool,
) -> crate::aether::visible_context::UiSnapshot {
    use crate::aether::visible_context::{FocusPane, UiLayout, UiSnapshot, ViewKind};
    let layout = match interface::current() {
        interface::Interface::Classic => UiLayout::Classic,
        interface::Interface::Rail => UiLayout::Rail,
        interface::Interface::Orbit => UiLayout::Orbit,
        interface::Interface::Horizon => UiLayout::Horizon,
        interface::Interface::Colony => UiLayout::Colony,
    };
    let focus_pane = if board.changes.is_open() {
        FocusPane::Changes
    } else if state.modal.is_some() || board.manage.is_some() || board.inbox.is_open() || code_reader_open || state.secret.is_some() {
        FocusPane::Modal
    } else if attached.is_some_and(|t| t.focus == terminal_view::Focus::Terminal) {
        FocusPane::Terminal
    } else if state.focus == Focus::Input {
        FocusPane::Input
    } else {
        FocusPane::Navigation
    };
    let sit = capture_submit_situation(state, board, panel, attached, code_reader_open);
    let chat = panel.map(Panel::chat_diag).unwrap_or_default();
    let mut clipped = Vec::new();
    if matches!(screen_for(area, state), Screen::TooSmall(_)) {
        clipped.push("terminal too small".into());
    }
    let conversation = panel.and_then(Panel::conversation_key);
    let mut controls = sit.as_ref().map(|s| s.controls.clone()).unwrap_or_default();
    if !chat.open_options.is_empty() {
        controls.extend(chat.open_options.iter().take(4).cloned());
    }
    UiSnapshot {
        conversation,
        view: sit.as_ref().and_then(|s| s.view).unwrap_or(ViewKind::Chat),
        layout,
        cols: area.width,
        rows: area.height,
        focus_pane,
        focus: sit.as_ref().and_then(|s| s.focus.clone()),
        status: sit.as_ref().and_then(|s| s.status.clone()),
        blocker: sit.as_ref().and_then(|s| s.blocker.clone()),
        controls,
        clipped,
        chat,
        focused_session: sit.as_ref().and_then(|s| s.focused_session.clone()),
        session_live: sit.as_ref().and_then(|s| s.session_live),
        ambiguous: sit.as_ref().is_some_and(|s| s.ambiguous),
        ui_stale: sit.as_ref().is_some_and(|s| s.stale),
        secret_active: state.secret.is_some(),
    }
}

fn terminal_situation(view: &terminal_view::Attached) -> crate::aether::visible_context::UiSituation {
    use crate::aether::visible_context::{UiSituation, ViewKind};
    let focus = match view.focus { terminal_view::Focus::Chat => "Chat input", terminal_view::Focus::Terminal => "Terminal input" };
    let history = if view.current().scroll > 0 { "scrolled back" } else { "at bottom" };
    UiSituation {
        view: Some(ViewKind::Terminal), focus: Some(focus.into()),
        status: Some(format!("Attached Aether terminal, {history}. Output and commands are NOT visible to the assistant.")),
        ..Default::default()
    }
}

/// Closes the Bandeja and opens `item`'s terminal, its row selected first, as `o` on the radar does; `why`, when the
/// key meant to answer, is what the chat says. A session Aether only observes stays selected in Radar and the chat
/// says why nothing opened; AETHER's question gives the chat the keys.
fn open_inbox_item(item: &inbox::Item, board: &mut Board, panel: Option<&mut Panel>, why: Option<&str>, state: &mut State) -> Action {
    if matches!(item.need, inbox::Need::Question(_)) {
        board.inbox.close();
        board.inbox_screen = None;
        state.focus = Focus::Input;
        return Action::FocusInput;
    }
    let Some(row) = item.row.clone() else { return Action::None };
    board.inbox.close();
    board.inbox_screen = None;
    let now = crate::collector::now_ms();
    if board.reveal(&row) {
        board.rebuild(now);
    }
    if item.hosted.is_some() {
        if let (Some(panel), Some(why)) = (panel, why) {
            panel.tell(why.to_owned());
        }
        Action::OpenTerminal
    } else {
        if let Some(panel) = panel {
            panel.tell(ONLY_OBSERVED.into());
        }
        Action::Redraw
    }
}

/// What the chat says when the key that opens a terminal (`o` or `O`; Enter with «Riel · Órbita») finds no hosted
/// terminal selected.
fn no_terminal() -> String {
    format!("Selecciona una terminal alojada en Radar para abrirla ({}).", if interface::rail() { "Enter" } else { "o" })
}

/// Only the two base colours change. Keep symbols and modifiers intact, including on embedded boards.
fn paint_canvas(frame: &mut Frame, area: Rect) {
    let buf = frame.buffer_mut();
    theme::begin_frame(buf.area);
    if area == buf.area {
        for cell in &mut buf.content {
            cell.fg = theme::TEXT;
            cell.bg = theme::CANVAS;
        }
    } else {
        buf.set_style(area, Style::new().fg(theme::TEXT).bg(theme::CANVAS));
    }
}

/// The screen with a hosted terminal attached (terminal-manager S9): the HUD, the view (`Attached::render`: tabs, panes,
/// status bar) where the radar and the detail were, AETHER beside it, and the input bar, which says the keys go to the
/// terminal while it has the focus. The command preview and the modals float over it as on the board.
fn render_attached(frame: &mut Frame, state: &State, hud: Option<&HudModel>, board: &Board, picker: &Picker, panel: Option<&Panel>, view: &mut terminal_view::Attached) {
    let area = frame.area();
    paint_canvas(frame, area);
    if let Some(panel) = panel { panel.integrations_frame(); }
    // No room for the layout: the view is not drawn, so its terminal is not resized either (it fits once there is room).
    let Some(l) = layout::attached(area, input_rows(state, area, Some(view.zoom)), view.zoom) else {
        if let Some(panel) = panel { panel.form_unseen(); }
        frame.render_widget(Paragraph::new(terminal_view::TOO_SMALL).style(Style::new().fg(theme::AMBER)).wrap(Wrap { trim: true }), area);
        return;
    };
    let empty = Content::default();
    render_hud(frame, hud, board.content().unwrap_or(&empty), panel, l.hud);
    // The names this computer gives the terminals (terminal-manager S8) go on the tabs and the status bar.
    view.aliases.clone_from(&board.aliases);
    // The tabs number the terminals Ctrl+N reaches (chat-decision-selector S5).
    view.render(frame, l.pane, &board.switchable());
    let chat = view.focus == terminal_view::Focus::Chat;
    if !l.aether.is_empty() {
        let halo = if chat && state.modal.is_none() { theme::Halo::Lavender } else { theme::Halo::Idle };
        let block = match panel.and_then(Panel::engine_label) {
            Some(label) => aether_block(halo, &label, l.aether.width),
            None => theme::panel(AETHER_TITLE, halo),
        };
        let inner = block.inner(l.aether);
        match panel {
            Some(panel) => {
                frame.render_widget(block, l.aether);
                chat::render(frame, inner, panel);
            }
            None => frame.render_widget(Paragraph::new(SIN_LECTURA).style(Style::new().fg(theme::MUTED)).block(block), l.aether),
        }
    }
    if chat || state.modal.is_some() {
        render_input(frame, state, l.input, bar_for(state, false, picker.in_models()), panel.and_then(Panel::find_status), panel.and_then(Panel::ghost), theme::SURFACE);
    } else {
        // The terminal has the keys: the row is the badge and the terminal's key bar (S10).
        frame.render_widget(Block::new().style(Style::new().fg(theme::TEXT).bg(theme::SURFACE)), l.input);
        let badge = theme::badge("TERMINAL", theme::CYAN);
        let room = usize::from(l.input.width).saturating_sub(badge.width() + 1);
        let mut spans = vec![badge, Span::raw(" ")];
        spans.extend(keybar::spans(shortcuts::BAR_TERMINAL, room));
        frame.render_widget(Paragraph::new(Line::from(spans)), l.input);
    }
    let p = l.panels();
    if let Some(preview) = state.preview() {
        if let Some(area) = layout::preview_area_with_width(&p, preview.rows(), preview.popup_width()) {
            commands::render(frame, area, &preview);
        }
    }
    match state.modal {
        Some(Modal::Legend) => render_help(frame, modal_body(&p), state),
        Some(Modal::Provider | Modal::Effort | Modal::Choice) => provider::render(frame, modal_body(&p), picker),
        None => {}
    }
}

/// Applies what a key or a paste did in the attached view (S9) to the loop: a redraw, the chat's input taking the keys
/// (`Ctrl+B c`), or the detach of every pane (their workers finish on their own; the note goes to the chat).
fn attached_outcome(outcome: terminal_view::Outcome, attached: &mut Option<terminal_view::Attached>, leaving: &mut Vec<std::thread::JoinHandle<()>>, state: &mut State, panel: Option<&mut Panel>) -> Action {
    match outcome {
        terminal_view::Outcome::None => Action::None,
        terminal_view::Outcome::Redraw => Action::Redraw,
        terminal_view::Outcome::FocusChat => {
            state.focus = Focus::Input;
            Action::FocusInput
        }
        terminal_view::Outcome::Detach(note) => {
            leaving.extend(attached.take().map(terminal_view::Attached::close).unwrap_or_default());
            // Back on the radar, where the terminal still is.
            state.focus = Focus::Navigation;
            if let Some(panel) = panel {
                panel.tell(note);
            }
            Action::Redraw
        }
        // `Ctrl+B y` (S5): what the pane shows goes to the clipboard; the chat's note says so, as for a drag over the
        // pane, and so does the status bar, which stays in view when the pane is zoomed.
        terminal_view::Outcome::Copy(text) => {
            let note = copy_text(&text, PANE_EMPTY);
            if let Some(view) = attached.as_mut() {
                view.tell(note.clone());
            }
            if let Some(panel) = panel {
                tell_copy(panel, note);
            }
            Action::Redraw
        }
    }
}

/// Whether the chat layout is on screen (T20c, S27): the input has the focus and what is typed goes to AETHER. Command
/// mode keeps the everyday layout, so typing `/provider` does not move the panels. Drawn and hit-tested through this one
/// function (`screen_for`), so a click lands on what the frame showed.
fn chatting(state: &State) -> bool {
    state.focus == Focus::Input && !state.command_mode
}

/// The rows of the input bar (terminal-manager S2): one per line of the draft while it is typed into, bounded by the
/// layout (`layout::INPUT_MAX_ROWS`). Navigation, a modal, the secret entry, the history search and an armed quit keep
/// one row.
fn input_rows(state: &State, area: Rect, attached: Option<bool>) -> u16 {
    if state.focus != Focus::Input || state.modal.is_some() || state.secret.is_some() || state.search_view().is_some() || state.find_query().is_some() || state.quit_hint().is_some() || attached == Some(true) {
        return 1;
    }
    if !wraps_draft(state) { return u16::try_from(state.input_lines()).unwrap_or(u16::MAX); }
    let width = match attached {
        Some(zoom) => layout::attached(area, 1, zoom).map_or(0, |l| l.input.width),
        None => match layout::layout_with(area, chatting(state), 1, state.fit) {
            Screen::Panels(p) => p.input.width,
            Screen::TooSmall(_) => 0,
        },
    };
    let width = width.saturating_sub(mode_cells(state));
    if width == 0 { return 1; }
    let (rows, _, _) = wrapped_draft(state, width, Span::raw(PROMPT), Style::default());
    (rows.len() + usize::from(state.quote.is_some()) + usize::from(attachments::rows(state))).min(usize::from(layout::INPUT_MAX_ROWS)) as u16
}

/// The screen of `area` for what `state` shows: the layout the frame is drawn with and every click is tested against.
fn screen_for(area: Rect, state: &State) -> Screen {
    screen_of(area, state, None)
}

/// `screen_for` with a hosted terminal attached (`attached` is whether it is zoomed, terminal-manager S9): the attached
/// layout as `Panels` (no radar, quota panel or detail on screen), the frame and every click going through it alike.
fn screen_of(area: Rect, state: &State, attached: Option<bool>) -> Screen {
    let rows = input_rows(state, area, attached);
    match attached {
        Some(zoom) => layout::attached(area, rows, zoom).map_or(Screen::TooSmall(area), |l| Screen::Panels(l.panels())),
        None => layout::layout_with(area, chatting(state), rows, state.fit),
    }
}

/// Measures what the radar and the quota panel are about to show (chat-libre-segundo-plano S3): the rows of the radar's
/// list (with its incomplete-data notice, or the one row that says it is empty) and of the quota panel, at the widths
/// the layout gives them (`layout::room`), the quota panel as tall as its full layout when that fits its cap. Called
/// right before each frame, so the frame and the clicks on it use the same sizes.
fn sync_fit(state: &mut State, area: Rect, content: Option<&Content>, quota: Option<&Quota>) {
    // The rail never reads Fit. A resize or interface switch back to classic measures it here again.
    if interface::rail() && layout::rail_fits(area) {
        return;
    }
    let Some(room) = layout::room(area, input_rows(state, area, None)) else { return };
    let radar = content.map_or(1, |content| {
        let list = if content.tree.is_empty() { 1 } else { roster::roster(&content.tree, content.selected, usize::from(room.radar_width)).height };
        usize::from(content.header.is_some()) + list
    });
    let empty;
    let quota = match quota {
        Some(quota) => quota,
        None => {
            empty = Quota::empty();
            &empty
        }
    };
    let quota = quota.lines(usize::from(room.quota_width), usize::from(room.quota_rows)).len();
    let rows = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
    state.fit = layout::Fit { radar: rows(radar), quota: rows(quota) };
}

/// The halo of a panel (S26): the cyan one is where the navigation keys go, the radar or, while a detail `window` is on
/// screen, the detail panel (the radar then rests); AETHER wears the lavender one while it takes the text (input focus).
/// Under a modal, the provider picker or the help window, every panel rests: the modal has the halo.
fn halo(title: &str, state: &State, window: bool) -> theme::Halo {
    match (title, state.focus) {
        _ if state.modal.is_some() => theme::Halo::Idle,
        ("Radar", Focus::Navigation) if !window => theme::Halo::Cyan,
        ("Detalle", Focus::Navigation) if window => theme::Halo::Cyan,
        (AETHER_TITLE, Focus::Input) => theme::Halo::Lavender,
        _ => theme::Halo::Idle,
    }
}

/// The inside of the detail panel (columns, rows) in a terminal of `area`, by the layout the frame is drawn with: what
/// the scroll of an open window is clamped against. Nothing when the terminal is too small for panels.
#[cfg(test)] // the loop asks `detail_size_with`, with the rows its input bar has
fn detail_size(area: Rect, chat: bool) -> (usize, usize) {
    detail_size_with(area, chat, 1, layout::Fit::default())
}

/// `detail_size` with the input bar `input_rows` tall (terminal-manager S2) and the radar and quota panel of `fit`, as
/// `screen_for` draws it.
fn detail_size_with(area: Rect, chat: bool, input_rows: u16, fit: layout::Fit) -> (usize, usize) {
    match layout::layout_with(area, chat, input_rows, fit) {
        Screen::Panels(p) => {
            let inner = detail::inner(p.detail);
            (usize::from(inner.width), usize::from(inner.height))
        }
        Screen::TooSmall(_) => (0, 0),
    }
}

/// The area between the HUD and the input row, where the provider modal and the help window are centred (drawn and
/// hit-tested alike).
fn modal_body(p: &layout::Panels) -> Rect {
    let top = p.hud.y + p.hud.height;
    Rect::new(p.hud.x, top, p.hud.width, p.input.y - top)
}

/// The help window, or the document that takes its place (`h`: what AETHER sent an agent).
fn render_help(frame: &mut Frame, body: Rect, state: &State) {
    match state.doc() {
        Some(doc) => handoff::render(frame, body, doc, state.help_scroll(), state.doc_section()),
        None => help::render(frame, body, state.help_scroll()),
    }
}

/// How far the help window scrolls in a terminal of `area`, how many rows one page is and where the sections of the
/// document in its place start (keys rule 10), by the screen the frame is drawn with (the attached one while a terminal
/// is attached).
fn measure_help(area: Rect, state: &mut State, attached: Option<&terminal_view::Attached>) {
    let measure = match (screen_of(area, state, attached.map(|view| view.zoom)), state.doc()) {
        (Screen::Panels(p), Some(doc)) => handoff::measure(modal_body(&p), doc),
        (Screen::Panels(p), None) => handoff::Measure { bounds: help::bounds(modal_body(&p)), sections: Vec::new() },
        (Screen::TooSmall(_), _) => handoff::Measure { bounds: (0, 1), sections: Vec::new() },
    };
    (state.help_bounds, state.doc_sections) = (measure.bounds, measure.sections);
}

/// A left click on the open document: a section of its index, or nothing. `None` when the click is not on it.
fn document_click(state: &State, screen: Screen, event: crossterm::event::MouseEvent) -> Option<Action> {
    let (Screen::Panels(p), Some(doc)) = (screen, state.doc()) else { return None };
    let at = Position::new(event.column, event.row);
    let body = modal_body(&p);
    if event.kind != MouseEventKind::Down(MouseButton::Left) || !handoff::area(body).contains(at) {
        return None;
    }
    Some(handoff::index_at(body, doc, state.doc_section(), at).map_or(Action::None, Action::HelpSection))
}

/// What the radar shows in an inner `width`×`height`: `header_rows` of the incomplete-data notice, then `room` rows of the
/// list (`roster.rs`), from row `scroll` on so the selection stays in view. Drawn and hit-tested through this one function, so
/// a click lands on what the last frame showed.
struct RadarView {
    header_rows: usize,
    list: roster::Roster,
    scroll: usize,
    room: usize,
}

fn radar_view(content: &Content, width: usize, height: usize, rail: bool) -> RadarView {
    let header_rows = usize::from(content.header.is_some());
    let room = height.saturating_sub(header_rows);
    let list = match (rail, interface::designed()) {
        (false, _) => roster::roster(&content.tree, content.selected, width),
        (true, false) => roster::rail(&content.tree, content.selected, width),
        // With more sessions than rows they give up the air between them before the list scrolls.
        (true, true) => {
            let brief = |airy| roster::brief(&content.tree, content.selected, &content.stages, width, airy);
            Some(brief(true)).filter(|list| list.height <= room).unwrap_or_else(|| brief(false))
        }
    };
    let scroll = roster::scroll(&list, room);
    RadarView { header_rows, list, scroll, room }
}

/// The radar filter (terminal-manager S8): how the radar's border names it, and what the radar says when it leaves nothing.
const FILTER_WORD: &str = "filtro";
const NO_MATCH: &str = "sin coincidencias";
/// What the radar says when the board lists no session (tui-remodel S5: only the projects with an active one are listed).
const NO_SESSIONS: &str = "sin sesiones activas · n inicia un agente";

/// What the bottom border of the radar counts: the projects and the sessions on it (a sub-agent is part of its session).
fn radar_count(content: &Content) -> Option<String> {
    let projects = content.tree.iter().filter(|line| line.is_header()).count();
    let plural = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    // Under a filter it counts what the filter leaves on the radar.
    let sessions = content.filter.as_ref().map_or(content.stats.sessions, |filter| filter.shown);
    (projects > 0).then(|| format!("{} · {}", plural(projects, "proyecto", "proyectos"), plural(sessions, "sesión", "sesiones")))
}

/// The radar panel (tui-remodel S1): the incomplete-data notice on its first row when the mirror is not live, then the
/// list of `roster.rs`, on the canvas like the panels beside it. The bottom border counts what is on the radar and,
/// when the list is taller than the panel, says that there is more above or below. With nothing to show it says so,
/// quietly: «sin lectura» with no board behind it, «sin sesiones activas» when the board lists none (S5).
/// The radar in `area`: in its box (`bordered`), or, for the rail (bandeja-riel-orbita S8), its rows alone inside where
/// the box would be, the filter on the row over them and «más» on the row under them, both at the right.
/// Return the visible height so the rail can place the peek without laying the same list out again.
fn render_radar(frame: &mut Frame, area: Rect, content: &Content, halo: theme::Halo, bordered: bool) -> usize {
    let mut block = theme::panel("Radar", halo);
    let inner = block.inner(area);
    let view = radar_view(content, usize::from(inner.width), usize::from(inner.height), !bordered);
    let used = view.header_rows + view.list.height.saturating_sub(view.scroll).min(view.room);
    let quiet = Style::new().fg(theme::MUTED);
    if let Some(count) = radar_count(content) {
        block = block.title_bottom(Line::from(Span::styled(format!(" {count} "), quiet)));
    }
    let more = match (view.scroll > 0, view.list.height > view.scroll + view.room) {
        (true, true) => Some("↑ ↓ más"),
        (true, false) => Some("↑ más"),
        (false, true) => Some("↓ más"),
        (false, false) => None,
    };
    if let Some(more) = more {
        block = block.title_bottom(Line::from(Span::styled(format!(" {more} "), quiet)).right_aligned());
    }
    // The filter on the radar (terminal-manager S8): the query and how many sessions it leaves, at the right of the top
    // border, in the colour of the keys.
    if let Some(filter) = &content.filter {
        let words = format!(" {FILTER_WORD} «{}» · {} de {} ", radar::clean(&filter.query, 24), filter.shown, filter.total);
        block = block.title(Line::from(Span::styled(words, Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD))).right_aligned());
    }
    if bordered {
        frame.render_widget(block, area);
    } else {
        let quiet = Style::new().fg(theme::MUTED);
        if let Some(filter) = &content.filter {
            let words = format!("{FILTER_WORD} «{}» · {} de {}", radar::clean(&filter.query, 12), filter.shown, filter.total);
            frame.render_widget(Paragraph::new(Line::styled(words, Style::new().fg(theme::CYAN)).right_aligned()), Rect::new(inner.x, area.y, inner.width, 1));
        }
        if let Some(more) = more {
            frame.render_widget(Paragraph::new(Line::styled(more, quiet).right_aligned()), Rect::new(inner.x, area.y + area.height.saturating_sub(1), inner.width, 1));
        }
    }
    let buf = frame.buffer_mut();
    if let Some(header) = &content.header {
        buf.set_line(inner.x, inner.y, &Line::styled(header.clone(), Style::new().fg(theme::AMBER).add_modifier(Modifier::BOLD)), inner.width);
    }
    let top = inner.y + u16::try_from(view.header_rows).unwrap_or(u16::MAX);
    if content.tree.is_empty() {
        let empty = if content.filter.is_some() { NO_MATCH } else if content.observed { NO_SESSIONS } else { SIN_LECTURA };
        // Whole on one row where it fits; in a narrower panel each of its parts on a row of its own, never cut.
        let room = usize::from(inner.width.saturating_sub(1));
        let parts: Vec<&str> = if Line::from(empty).width() <= room { vec![empty] } else { empty.split(" · ").collect() };
        for (y, part) in (top..inner.y + inner.height).zip(parts) {
            buf.set_line(inner.x + 1, y, &Line::styled(part, quiet), inner.width.saturating_sub(1));
        }
        return used;
    }
    for mark in view.list.marks {
        let (Some(row), Ok(x)) = (mark.y.checked_sub(view.scroll).filter(|row| *row < view.room), u16::try_from(mark.x)) else { continue };
        if x >= inner.width {
            continue;
        }
        if view.list.margin_cursor && mark.line == content.selected && inner.x > area.x {
            buf.set_line(inner.x - 1, top + row as u16, &Line::styled("▎", Style::new().fg(theme::CYAN)), 1);
        }
        buf.set_line(inner.x + x, top + row as u16, &Line::from(mark.spans), inner.width - x);
    }
    used
}

/// The visible rows of one panel for `height` rows: the detail shows the facts of the selected line (the project summary;
/// a selected session is drawn by `detail::render` instead) and AETHER has nothing yet (T16c). Empty means «sin lectura».
/// The radar is not rows: it is drawn by `render_radar`.
fn panel_rows(title: &str, content: &Content, height: usize) -> Vec<Line<'static>> {
    match title {
        AETHER_TITLE => Vec::new(),
        _ => content.detail.iter().take(height).map(|text| detail_line(text)).collect(),
    }
}

/// A row of the project summary, `label: value`: the label muted, the value in the text colour. A row without a label
/// (its hint) is muted. The facts of a session are drawn by its «Sesión» sheet (`detail`).
fn detail_line(text: &str) -> Line<'static> {
    let Some((label, value)) = text.split_once(": ") else { return Line::styled(text.to_owned(), Style::new().fg(theme::MUTED)) };
    Line::from(vec![Span::styled(format!("{label}: "), Style::new().fg(theme::MUTED)), Span::styled(value.to_owned(), Style::new().fg(theme::TEXT))])
}

/// The key bar of the input row for what `state` shows (terminal-manager S10): the help window, the picker (its model step,
/// `models_step`, goes back on Esc), the history search, a command with its suggestions, the plain input, a detail
/// `window` on screen, or the radar. The secret entry offers nothing: every key there is the key's own.
fn bar_for(state: &State, window: bool, models_step: bool) -> &'static [shortcuts::Hint] {
    match state.modal {
        Some(Modal::Legend) if state.doc().is_some() => shortcuts::BAR_HANDOFF,
        Some(Modal::Legend) => shortcuts::BAR_AYUDA,
        Some(Modal::Provider | Modal::Effort | Modal::Choice) if models_step => shortcuts::BAR_MODELOS,
        Some(Modal::Provider | Modal::Effort | Modal::Choice) => shortcuts::BAR_SELECTOR,
        None if state.secret.is_some() => &[],
        None if state.find_query().is_some() => shortcuts::BAR_BUSCAR_CHAT,
        None if state.search_view().is_some() => shortcuts::BAR_BUSQUEDA,
        None if state.focus == Focus::Input && matches!(state.preview(), Some(commands::Preview::Mentions { .. })) => shortcuts::BAR_MENCION,
        None if state.focus == Focus::Input && state.preview().is_some() => shortcuts::BAR_COMANDO,
        None if state.form_open() => shortcuts::BAR_CUESTIONARIO,
        None if state.focus == Focus::Input => shortcuts::BAR_ENTRADA,
        None if state.filter_typing() => shortcuts::BAR_FILTRO,
        None if window => shortcuts::BAR_VENTANA,
        None if state.filter_query().is_some() => shortcuts::BAR_FILTRADO,
        None if state.reads_chat() => shortcuts::BAR_LECTURA,
        None if interface::rail() => shortcuts::BAR_RIEL,
        None => shortcuts::BAR_RADAR,
    }
}

/// Cells kept free between what the input row shows and the key bar at its right (the cursor sits in the first one).
const BAR_GAP: u16 = 3;

/// The key bar at the right end of a one-row input bar `area`, as many of its hints as fit beside the `used` cells of the
/// row (S10): a draft long enough to need the room takes it, and a draft of several lines, which grew the bar, is left
/// alone with its lines.
fn render_bar_right(frame: &mut Frame, area: Rect, used: u16, bar: &'static [shortcuts::Hint]) {
    if area.height != 1 {
        return;
    }
    let free = area.width.saturating_sub(used.saturating_add(BAR_GAP));
    let spans = keybar::spans(bar, usize::from(free));
    let width = u16::try_from(keybar::width(&spans)).unwrap_or(u16::MAX);
    if width == 0 {
        return;
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), Rect::new(area.x + area.width - width, area.y, width, 1));
}

/// Shown in the empty input while it has the focus; the key bar says how to send and leave beside it.
const PLACEHOLDER: &str = "Pregúntale a Aether…";
/// The same while the form of AETHER's questions has the keys (keys rule 27).
const ANSWER_ABOVE: &str = "Responde arriba, o Esc para escribir aquí";
#[cfg(test)]
#[test]
fn composer_placeholder_uses_the_requested_spanish_copy() {
    assert_eq!(PLACEHOLDER, "Pregúntale a Aether…");
}
/// After the suggested reply shown in an empty input (keys rule 26): the key that copies it; nothing sends it.
const GHOST_HINT: &str = "  · Tab la copia";
const PROMPT: &str = "❯ ";
/// The Ctrl+R history search (terminal-manager S6): its prompt, and what it says when nothing matches the query.
const SEARCH_PROMPT: &str = "historial ❯ ";
/// The radar filter (terminal-manager S8) while it is typed.
const FILTER_PROMPT: &str = "filtro ❯ ";
/// The chat search (terminal-manager S14, Ctrl+F) while it is open.
const FIND_PROMPT: &str = "buscar en el chat ❯ ";
const SEARCH_NONE: &str = "sin coincidencias";
/// Cells a tab of the draft is drawn with.
const TAB_CELLS: usize = 4;

/// The mode badge of the input row (S26), like a modal editor's: what the keys do right now. In «Riel · Órbita» plain
/// typing has none (an empty span): the lit box, the prompt and the cursor say it, and a badge only speaks when the keys
/// do something else.
fn mode(state: &State) -> Span<'static> {
    match state.modal {
        // The help window wears the halo of a floating window, like the picker.
        Some(Modal::Legend) if state.doc().is_some() => return theme::badge("HANDOFF", theme::FOCUS),
        Some(Modal::Legend) => return theme::badge("AYUDA", theme::FOCUS),
        // One word for every list where something is chosen: the models, a command's values, what to launch.
        Some(Modal::Provider | Modal::Effort | Modal::Choice) => return theme::badge("SELECTOR", theme::FOCUS),
        None => {}
    }
    if state.secret.is_some() {
        return theme::badge("CLAVE", theme::AMBER);
    }
    if state.search_view().is_some() || state.find_query().is_some() {
        return theme::badge("BUSCAR", theme::AMBER);
    }
    if state.filter_typing() {
        return theme::badge("FILTRO", theme::CYAN);
    }
    match state.focus {
        Focus::Navigation => theme::badge("NORMAL", theme::CYAN),
        // A plain line that starts with `/` is a command too (keys rule 5).
        Focus::Input if state.command_mode || state.input.starts_with('/') => theme::badge("CMD", theme::AMBER),
        // A typed `!` (terminal-manager S14, keys rule 24): Enter runs the line as a shell command.
        Focus::Input if state.input.starts_with(keys::SHELL_BANG) => theme::badge("SHELL", theme::RUBY),
        Focus::Input if interface::rail() => Span::raw(""),
        Focus::Input => theme::badge("INPUT", theme::LAVENDER),
    }
}

/// The cells `mode` takes at the left of the input row: its badge and a blank, or none at all.
fn mode_cells(state: &State) -> u16 {
    match u16::try_from(mode(state).width()).unwrap_or(u16::MAX) { 0 => 0, width => width.saturating_add(1) }
}

/// Whether the rows over the draft are drawn: the quote of a question and the images that go with it. They belong to a
/// message being written, so nothing else the input is used for shows them.
fn over_the_draft(state: &State) -> bool {
    wraps_draft(state) && state.secret.is_none() && state.modal.is_none() && state.search_view().is_none() && state.find_query().is_none()
}

/// Where `render_input` drew the images of the draft in `area`, the input's rows.
fn attached_rows(state: &State, area: Rect) -> Option<Rect> {
    let quote = u16::from(state.quote.is_some() && area.height > 1);
    over_the_draft(state).then(|| attachments::split(state, Rect { y: area.y + quote, height: area.height - quote, ..area }).0)
}

/// Interactive composer region on the text rows: in Rail/Órbita includes the 1-cell horizontal
/// air padding inside `input_box` so clicks/drags near the inner edge stay in the composer.
fn composer_hit_rect(p: &layout::Panels) -> Rect {
    if layout::is_rail(p) && !p.input.is_empty() {
        Rect::new(p.input.x.saturating_sub(1), p.input.y, p.input.width.saturating_add(2), p.input.height)
    } else {
        p.input
    }
}

/// Input row: the mode badge, then the key bar of the context (`bar`, terminal-manager S10) or the prompt. With nothing
/// to type into (navigation with nothing typed, a modal, the help window) the key bar takes the whole row; while a line
/// is typed, or a draft is parked, it takes the free cells at the right of the row's bottom line (`render_bar_right`).
/// The prompt is `❯ ` while typing and the command prefix (`/`, or the `:` alias) in command mode. The terminal cursor is
/// shown only while the input has focus, and the line scrolls so it stays visible.
fn render_input(frame: &mut Frame, state: &State, area: Rect, bar: &'static [shortcuts::Hint], found: Option<(usize, usize)>, ghost: Option<String>, bg: ratatui::style::Color) {
    frame.render_widget(Block::new().style(Style::new().fg(theme::TEXT).bg(bg)), area);
    let mut area = area;
    if let Some(quote) = state.quote.as_deref().filter(|_| area.height > 1 && over_the_draft(state)) {
        let hint = if area.width >= 46 { "  Alt+G original · Ctrl+C quitar" } else if area.width >= 30 { "  Ctrl+C quitar" } else { "" };
        let preview = commands::clip(&quote.replace('\n', " "), usize::from(area.width).saturating_sub(5 + hint.len()));
        let line = Line::from(vec![
            Span::styled("▎ ", Style::new().fg(theme::LAVENDER)),
            Span::styled(format!("«{preview}»"), Style::new().fg(theme::TEXT)),
            Span::styled(hint, Style::new().fg(theme::NEUTRAL)),
        ]);
        frame.render_widget(Paragraph::new(line), Rect::new(area.x, area.y, area.width, 1));
        area.y += 1;
        area.height -= 1;
    }
    if over_the_draft(state) {
        let (images, rest) = attachments::split(state, area);
        attachments::draw(frame, images, state);
        area = rest;
    }
    let badge = mode(state);
    let badge_width = mode_cells(state).min(area.width);
    frame.render_widget(Paragraph::new(Line::from(badge)), Rect::new(area.x, area.y, badge_width, area.height));
    let area = Rect::new(area.x + badge_width, area.y, area.width - badge_width, area.height);
    // An armed quit (keys rule 2) says so in every mode, over whatever the bar showed.
    if let Some(hint) = state.quit_hint() {
        frame.render_widget(Paragraph::new(Span::styled(hint, Style::new().fg(theme::AMBER).add_modifier(Modifier::BOLD))), area);
        return;
    }
    // The radar filter being typed (terminal-manager S8): its prompt and query, the cursor after it, its keys at the right.
    if let Some(query) = state.filter_query().filter(|_| state.modal.is_none() && state.filter_typing()) {
        let line = Line::from(vec![Span::styled(FILTER_PROMPT, Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)), Span::styled(query.to_owned(), Style::new().fg(theme::TEXT))]);
        let before = spans_width(&line.spans);
        let scroll = (before + 1).saturating_sub(area.width);
        frame.render_widget(Paragraph::new(line).scroll((0, scroll)), area);
        render_bar_right(frame, area, if scroll > 0 { area.width } else { before }, bar);
        if area.width > 0 {
            frame.set_cursor_position((area.x + before - scroll, area.y));
        }
        return;
    }
    // The chat search (terminal-manager S14): its prompt and query, then «N de M» (the panel's count) or that nothing
    // matches; the draft waits, untouched, until Esc.
    if let Some(query) = state.find_query().filter(|_| state.modal.is_none()) {
        // The key machine keeps control characters out of the query.
        let query = query.to_owned();
        let before = spans_width(&[Span::raw(FIND_PROMPT), Span::raw(query.as_str())]);
        let scroll = (before + 1).saturating_sub(area.width);
        let count = match found {
            Some((_, 0)) | None if !query.is_empty() => format!("  {SEARCH_NONE}"),
            Some((at, total)) if total > 0 => format!("  {at} de {total}"),
            _ => String::new(),
        };
        let line = Line::from(vec![
            Span::styled(FIND_PROMPT, Style::new().fg(theme::AMBER).add_modifier(Modifier::BOLD)),
            Span::styled(query, Style::new().fg(theme::TEXT)),
            Span::styled(count, Style::new().fg(theme::MUTED)),
        ]);
        let used = if scroll > 0 { area.width } else { spans_width(&line.spans) };
        frame.render_widget(Paragraph::new(line).scroll((0, scroll)), area);
        render_bar_right(frame, area, used, bar);
        if area.width > 0 {
            frame.set_cursor_position((area.x + before - scroll, area.y));
        }
        return;
    }
    if state.modal.is_some() || (state.focus == Focus::Navigation && state.input.is_empty()) {
        frame.render_widget(Paragraph::new(Line::from(keybar::spans(bar, usize::from(area.width)))), area);
        return;
    }    if let Some(secret) = &state.secret {
        // The secret entry (T10b): what the bar asks for, then one bullet per character, never the characters.
        let width = |s: &str| u16::try_from(Line::from(s).width()).unwrap_or(u16::MAX);
        let prompt = if state.secret_target == Some(keys::SecretTarget::CloudAuth) {
            "código para la VM (oculto) ❯ ".to_owned()
        } else {
            let target_label = state.secret_target.map_or("DeepSeek", keys::SecretTarget::label);
            format!("clave de {target_label} (oculta) ❯ ")
        };
        let bullets = secret.bullets();
        let before = width(&prompt).saturating_add(width(&bullets));
        let scroll = (before + 1).saturating_sub(area.width);
        let line = Line::from(vec![Span::styled(prompt, Style::new().fg(theme::AMBER).add_modifier(Modifier::BOLD)), Span::styled(bullets, Style::new().fg(theme::TEXT))]);
        frame.render_widget(Paragraph::new(line).scroll((0, scroll)), area);
        if area.width > 0 {
            frame.set_cursor_position((area.x + before - scroll, area.y));
        }
        return;
    }
    if let Some((query, found)) = state.search_view() {
        // Ctrl+R (keys rule 13): the query, then the first line of the entry it matched.
        let before = spans_width(&[Span::raw(SEARCH_PROMPT), Span::raw(query)]);
        let scroll = (before + 1).saturating_sub(area.width);
        let (shown, style) = match found {
            Some(text) => (format!("  {}", keys::shown(text.lines().next().unwrap_or_default())), Style::new().fg(theme::MUTED)),
            None if !query.is_empty() => (format!("  {SEARCH_NONE}"), Style::new().fg(theme::MUTED).add_modifier(Modifier::ITALIC)),
            None => (String::new(), Style::new()),
        };
        let line = Line::from(vec![Span::styled(SEARCH_PROMPT, Style::new().fg(theme::AMBER).add_modifier(Modifier::BOLD)), Span::styled(query.to_owned(), Style::new().fg(theme::TEXT)), Span::styled(shown, style)]);
        let used = if scroll > 0 { area.width } else { spans_width(&line.spans) };
        frame.render_widget(Paragraph::new(line).scroll((0, scroll)), area);
        render_bar_right(frame, area, used, bar);
        if area.width > 0 {
            frame.set_cursor_position((area.x + before - scroll, area.y));
        }
        return;
    }
    let typing = state.focus == Focus::Input;
    let command = typing && state.command_mode;
    let prefix = if command { state.command_prefix.to_string() } else { PROMPT.to_owned() };
    let answering = state.form_open();
    let accent = if command { theme::AMBER } else if typing && !answering { theme::LAVENDER } else { theme::MUTED };
    let prompt = Span::styled(prefix, Style::new().fg(accent).add_modifier(Modifier::BOLD));
    if typing && state.input.is_empty() && !command {
        let before = spans_width(std::slice::from_ref(&prompt));
        // The reply the chat suggests (keys rule 26) stands where the placeholder was, dimmed, with the key that copies it.
        // A long one is cut with «…» so the key's hint stays in view.
        let line = match ghost {
            _ if answering => Line::from(vec![prompt, Span::styled(ANSWER_ABOVE, Style::new().fg(theme::MUTED))]),
            Some(ghost) => {
                let room = usize::from(area.width.saturating_sub(before)).saturating_sub(GHOST_HINT.chars().count()).max(1);
                Line::from(vec![prompt, Span::styled(commands::clip(&ghost, room), Style::new().fg(theme::MUTED).add_modifier(Modifier::ITALIC)), Span::styled(GHOST_HINT, Style::new().fg(theme::MUTED))])
            }
            None => {
                let hint = if interface::rail() { PLACEHOLDER } else { "escribe a AETHER" };
                Line::from(vec![prompt, Span::styled(hint, Style::new().fg(theme::MUTED))])
            }
        };
        let used = spans_width(&line.spans).min(area.width);
        frame.render_widget(Paragraph::new(line), area);
        render_bar_right(frame, area, used, bar);
        if area.width > 0 && area.height > 0 && !answering {
            frame.set_cursor_position((area.x + before.min(area.width - 1), area.y));
        }
        return;
    }
    let text_style = Style::new().fg(if typing { theme::TEXT } else { theme::MUTED });
    let pinned_scroll = composer::pinned_scroll();
    if wraps_draft(state) && area.width > 0 && area.height > 0 {
        let (lines, row, col) = wrapped_draft(state, area.width, prompt, text_style);
        let height = usize::from(area.height);
        let max_top = lines.len().saturating_sub(height);
        let top = pinned_scroll.map_or((row + 1).saturating_sub(height), |(y, _)| y.min(max_top));
        let visible: Vec<_> = lines.into_iter().skip(top).take(height).collect();
        let used = visible.first().map_or(0, |line| spans_width(&line.spans));
        frame.render_widget(Paragraph::new(visible), area);
        render_bar_right(frame, area, used, bar);
        if row >= top && row < top + height {
            frame.set_cursor_position((area.x + col.min(area.width - 1), area.y + (row - top) as u16));
        }
        return;
    }
    // Commands and parked drafts keep their existing viewport and key behavior.
    let indent = Span::raw(" ".repeat(usize::from(spans_width(std::slice::from_ref(&prompt)))));
    let row = state.input[..state.cursor].matches('\n').count();
    let line_start = state.input[..state.cursor].rfind('\n').map_or(0, |i| i + 1);
    let before = spans_width(std::slice::from_ref(&prompt)).saturating_add(spans_width(&input_spans(state, &state.input[line_start..state.cursor], text_style)));
    let default_x = (before + 1).saturating_sub(area.width);
    let default_y = u16::try_from((row + 1).saturating_sub(usize::from(area.height.max(1)))).unwrap_or(u16::MAX);
    let (scroll_y, scroll_x) = match pinned_scroll {
        Some((py, px)) => (u16::try_from(py).unwrap_or(u16::MAX), px),
        None => (default_y, default_x),
    };
    let lines: Vec<Line> = state
        .input
        .split('\n')
        .enumerate()
        .map(|(i, text)| {
            let mut spans = vec![if i == 0 { prompt.clone() } else { indent.clone() }];
            spans.extend(input_spans(state, text, text_style));
            Line::from(spans)
        })
        .collect();
    // The key bar sits beside a one-line draft that leaves it room; a line scrolled sideways fills the row.
    let used = if scroll_x > 0 { area.width } else { lines.get(usize::from(scroll_y)).map_or(0, |line| spans_width(&line.spans)) };
    frame.render_widget(Paragraph::new(lines).scroll((scroll_y, scroll_x)), area);
    render_bar_right(frame, area, used, bar);
    if typing && area.width > 0 {
        let row_u16 = u16::try_from(row).unwrap_or(u16::MAX);
        if row_u16 >= scroll_y && row_u16 < scroll_y.saturating_add(area.height)
            && before >= scroll_x && before < scroll_x.saturating_add(area.width)
        {
            frame.set_cursor_position((area.x + before - scroll_x, area.y + (row_u16 - scroll_y)));
        }
    }
}

/// Chat prose wraps; a slash or shell command keeps the command editor's existing viewport.
fn wraps_draft(state: &State) -> bool {
    chatting(state) && !state.input.starts_with(['/', keys::SHELL_BANG])
}

/// Shared by the height calculation and the renderer. Reserve a cell for the caret, including at
/// the end of an exactly full row. The same styled runs account for chip labels and expanded tabs.
fn wrapped_draft(state: &State, width: u16, prompt: Span<'static>, style: Style) -> (Vec<Line<'static>>, usize, u16) {
    let inset = prompt.width();
    let room = usize::from(width).saturating_sub(inset + 1);
    let indent = Span::raw(" ".repeat(inset));
    let mut cursor = (0, 0);
    let mut at = 0;
    let mut lines = Vec::new();
    for text in state.input.split('\n') {
        let caret = (at..=at + text.len()).contains(&state.cursor).then(|| {
            usize::from(spans_width(&input_spans(state, &text[..state.cursor - at], style)))
        });
        let line = Line::from(input_spans(state, text, style));
        for (offset, mut line) in layout::wrap_editable(&line, room) {
            if let Some(caret) = caret.filter(|&caret| caret >= offset) {
                cursor = (lines.len(), (inset + caret - offset).min(usize::from(width.saturating_sub(1))) as u16);
            }
            line.spans.insert(0, if lines.is_empty() { prompt.clone() } else { indent.clone() });
            lines.push(line);
        }
        at += text.len() + 1;
    }
    (lines, cursor.0, cursor.1)
}

/// Cells a run of spans takes.
fn spans_width(spans: &[Span]) -> u16 {
    u16::try_from(spans.iter().map(Span::width).sum::<usize>()).unwrap_or(u16::MAX)
}

/// One line of the draft as it is drawn (terminal-manager S1): its text, every chip as its highlighted label, every tab
/// as `TAB_CELLS` spaces.
fn input_spans(state: &State, line: &str, style: Style) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut run = String::new();
    for c in line.chars() {
        if let Some(label) = state.chip_label(c) {
            if !run.is_empty() {
                spans.push(Span::styled(std::mem::take(&mut run), style));
            }
            spans.push(Span::styled(label, Style::new().fg(theme::LAVENDER).bg(theme::PILL_BG).add_modifier(Modifier::BOLD)));
        } else if c == '\t' {
            run.push_str(&" ".repeat(TAB_CELLS));
        } else if c == keys::SHELL_BANG {
            // The typed `!` of a shell line (terminal-manager S14) reads as one.
            run.push('!');
        } else if keys::chip_index(c).is_none() {
            run.push(c);
        }
    }
    if !run.is_empty() {
        spans.push(Span::styled(run, style));
    }
    spans
}

/// A key was saved by `/key deepseek` (T10b, S11): the quota panel's balance is read again at once, cache bypassed.
fn key_saved() {
    balance::refresh_system();
}
