//! «Cambios» (docs/aether-changes.md): the files agents modified, by agent or by project, the diff of each one and a line
//! editor, over the whole screen. `c` on the radar or `/changes` opens it.
//!
//! The engine (`crate::aether::changes`) knows what changed and who did it, and is the only one that reads or writes a
//! file. Here is where the user is: the list, the diff, the text being edited and the question that waits for an answer.
//! Git and the disk are asked on threads of their own (`Crew`) and their answers are taken in on the loop's tick, so a
//! slow repository never stops the keys. Nothing is written without Ctrl+S; with an agent at work on the file it takes a
//! second one, and a file that changed on disk is never written over without the user choosing it.
use crate::aether::changes::{self, file, Group, Head, Row, Snapshot, Tree};
use crate::aether::edit::checkpoint::CheckpointStore;
use crate::aether::workspace::{Runner, SystemRunner};
use crate::file_diff::FileDiff;
use crate::model::AgentEvent;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use editor::{Did, Editor};
use ratatui::layout::{Position, Rect};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

mod draw;
mod editor;
#[cfg(test)]
mod editor_tests;
#[cfg(test)]
pub(in crate::tui) mod tests;

pub(super) use draw::render;

/// Git is read again by itself this long after the last time, and only when the agents did something since.
const RESCAN: Duration = Duration::from_secs(15);
/// An open file is compared with the disk this often.
const PEEK: Duration = Duration::from_secs(2);
/// Who is at work is worked out again this often without any new event: a silent session stops being live.
const REBUILD: Duration = Duration::from_secs(20);

const OUTSIDE: &str = "Está fuera de las carpetas que se leen aquí.";

/// The user's working roots, read by the thread that needs them so a save uses the ones of that moment.
pub(super) type Roots = Arc<dyn Fn() -> Vec<String> + Send + Sync>;

/// What the loop hands over on every tick.
pub(super) struct Feed<'a> {
    pub(super) events: &'a Arc<Vec<AgentEvent>>,
    /// The worktrees of this run's missions.
    pub(super) worktrees: Vec<String>,
    pub(super) now: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum By {
    #[default]
    Agent,
    Project,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pane {
    List,
    File,
}

/// What a key or a click on the view asks of the loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Nothing,
    Redraw,
    Close,
}

/// One line of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Head(Head),
    /// The note of a folder (its index in `Snapshot::trees`): what could not be read.
    Note(usize),
    /// A file (its index in `Snapshot::rows`) under the heading before it.
    File(usize),
    Blank,
}

/// A file by its folder and path: the same one after the list is read again.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    root: PathBuf,
    rel: String,
}

/// One row of the diff.
#[derive(Clone, Debug, PartialEq, Eq)]
enum DiffRow {
    /// Lines left out between two changes, with what git says they are in.
    Gap(String),
    /// `hot`: the characters that tell a changed line from the one it took the place of.
    Line { kind: &'static str, old: Option<u32>, new: Option<u32>, text: String, hot: Option<(usize, usize)> },
    Note(String),
}

struct Shown {
    target: Target,
    /// `None` while the first answer is on its way.
    answer: Option<Result<FileDiff, String>>,
    rows: Vec<DiffRow>,
    at: usize,
    top: usize,
    left: usize,
}

/// What waits for an answer, over the editor.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Ask {
    /// An agent is at work on the file: its name, and whether its tool is open on it now.
    Live(String, bool),
    /// The file on disk is not the one that was opened; these are its bytes.
    Conflict(Vec<u8>),
    /// Leaving with changes that were not saved.
    Discard,
}

enum Done {
    Scan { trees: Vec<Tree>, seen: Vec<String>, events: Arc<Vec<AgentEvent>>, snapshot: Snapshot, own: Own },
    Diff(Target, Result<FileDiff, String>),
    Open(Target, Result<file::Document, String>),
    Save(Vec<u8>, Result<(), file::NotSaved>),
    /// What is on disk when it is not what was opened (`Err`: it cannot be read any more).
    Disk(Option<Result<Vec<u8>, String>>),
}

/// The files the chat of AETHER changed: folder, path and when.
type Own = Vec<(String, String, u64)>;

/// The threads of one opening of the view: what they answer after it closed goes nowhere.
struct Crew {
    runner: Arc<dyn Runner>,
    roots: Roots,
    send: Sender<(u64, Done)>,
    answers: Receiver<(u64, Done)>,
    /// What the editor asked before this number changed is not for it any more.
    turn: u64,
}

impl Crew {
    fn new(runner: Arc<dyn Runner>, roots: Roots) -> Self {
        let (send, answers) = channel();
        Self { runner, roots, send, answers, turn: 0 }
    }

    fn run(&self, job: impl FnOnce(&dyn Runner, Vec<String>) -> Done + Send + 'static) {
        let (runner, roots, send, turn) = (self.runner.clone(), self.roots.clone(), self.send.clone(), self.turn);
        std::thread::spawn(move || {
            let done = job(runner.as_ref(), roots());
            let _ = send.send((turn, done));
        });
    }
}

type Stamp = (usize, Option<String>);

fn stamp(events: &[AgentEvent]) -> Stamp {
    (events.len(), events.last().map(|e| e.id.clone()))
}

struct View {
    by: By,
    pane: Pane,
    snapshot: Snapshot,
    /// What git answered last; `None` until it does.
    trees: Option<Vec<Tree>>,
    /// Where the chat notes what it changes, and what the last scan read there.
    checkpoints: Option<CheckpointStore>,
    own: Own,
    items: Vec<Item>,
    /// The selected line of `items`: a file, when there is one.
    at: usize,
    top: usize,
    /// The session whose files are selected first.
    prefer: Option<String>,
    shown: Option<Shown>,
    /// The file being edited and its text.
    editor: Option<(Target, Editor)>,
    ask: Option<Ask>,
    /// A sentence beside the keys, and whether it says something went wrong.
    note: Option<(String, bool)>,
    crew: Crew,
    scanning: bool,
    diffing: bool,
    opening: bool,
    saving: bool,
    peeking: bool,
    scanned: Instant,
    built: Instant,
    peeked: Instant,
    /// Git should be read again as soon as it can.
    again: bool,
    /// The events the last scan and the last build saw.
    scan_stamp: Stamp,
    stamp: Stamp,
    /// The folders of the last scan: the ones that may be looked at.
    seen: Vec<String>,
}

/// The view while it is open, and the grouping it was last left in.
pub(super) struct Changes {
    view: Option<View>,
    by: By,
    runner: Arc<dyn Runner>,
    checkpoints: Option<CheckpointStore>,
}

impl Default for Changes {
    fn default() -> Self {
        // A test never reads the ones of the user.
        let checkpoints = if cfg!(test) { None } else { CheckpointStore::default_system() };
        Self { view: None, by: By::default(), runner: Arc::new(SystemRunner), checkpoints }
    }
}

impl Changes {
    pub(super) fn is_open(&self) -> bool {
        self.view.is_some()
    }

    /// Whether a file is being edited: typed text and pastes are for it. Also under a conflict, which comes up by itself
    /// while the user may be typing.
    pub(super) fn takes_text(&self) -> bool {
        self.view.as_ref().is_some_and(|v| v.editor.is_some() && matches!(v.ask, None | Some(Ask::Conflict(_))))
    }

    /// While a user-visible result is outstanding, don't wait a whole idle tick to display it.
    pub(super) fn waiting(&self) -> bool {
        self.view.as_ref().is_some_and(|v| v.scanning || v.diffing || v.opening || v.saving)
    }

    /// Whether leaving now would lose something the user typed.
    pub(super) fn unsaved(&self) -> bool {
        self.view.as_ref().and_then(|v| v.editor.as_ref()).is_some_and(|(_, editor)| editor.dirty())
    }

    /// Describe a displayed diff structurally. Never copy the full path, source,
    /// unsaved text, terminal output, or the byte buffer of a conflict.
    pub(super) fn surface(&self) -> Option<crate::aether::visible_context::UiSituation> {
        use crate::aether::visible_context::{UiSituation, ViewKind};
        let view = self.view.as_ref()?;
        let selected = view.selected();
        let focus = selected.map(|i| {
            let total = view.snapshot.rows.len();
            if let Some(row) = view.snapshot.rows.get(i) {
                let name = row.rel.rsplit(['/', '\\']).next().unwrap_or(&row.rel);
                let clean_name = crate::assistant::clean(name, 64);
                let delta = match (row.added, row.removed) {
                    (Some(a), Some(r)) => format!(" (+{a}/-{r})"),
                    (Some(a), None) => format!(" (+{a})"),
                    (None, Some(r)) => format!(" (-{r})"),
                    (None, None) => String::new(),
                };
                if clean_name.is_empty() {
                    format!("File {} of {total}{delta}", i + 1)
                } else {
                    format!("File {} of {total}: {clean_name}{delta}", i + 1)
                }
            } else {
                format!("File {} of {total}", i + 1)
            }
        });
        let mut facts = UiSituation {
            view: Some(if view.editor.is_some() { ViewKind::Editor } else { ViewKind::Changes }),
            focus,
            ..Default::default()
        };
        let mut status = Vec::new();
        if self.waiting() { status.push("loading".to_string()); }
        if self.unsaved() { status.push("unsaved edits".to_string()); }
        if let Some(shown) = &view.shown {
            if let Some(DiffRow::Line { kind, old, new, .. }) = shown.rows.get(shown.at) {
                status.push(format!("Diff cursor: {kind}, old line {old:?}, new line {new:?}"));
            }
            if matches!(shown.answer, Some(Err(_))) { facts.blocker = Some("Diff could not be loaded".into()); }
        }
        if let Some(ask) = &view.ask {
            facts.blocker = Some(match ask {
                Ask::Live(..) => "An agent is editing this file",
                Ask::Conflict(_) => "The on-disk version changed after opening",
                Ask::Discard => "Leaving would discard unsaved edits",
            }.into());
            facts.controls.push("Waiting for an explicit choice".into());
        }
        if let Some((note, wrong)) = &view.note {
            let clean_note = crate::assistant::clean(note, 140);
            if *wrong {
                if facts.blocker.is_none() {
                    facts.blocker = Some(if clean_note.is_empty() { "Changes shows a diagnostic".into() } else { clean_note });
                } else if !clean_note.is_empty() {
                    status.push(clean_note);
                }
            } else if !clean_note.is_empty() {
                status.push(clean_note);
            }
        }
        facts.status = (!status.is_empty()).then(|| status.join("; "));
        facts.ambiguous = facts.focus.is_none() && facts.status.is_none() && facts.blocker.is_none();
        Some(facts)
    }

    /// Opens on the files of `session` when it has any, and starts reading git.
    pub(super) fn open(&mut self, feed: &Feed, roots: Roots, session: Option<&str>) {
        let now = Instant::now();
        let mut view = View {
            by: self.by,
            pane: Pane::List,
            snapshot: Snapshot::default(),
            trees: None,
            checkpoints: self.checkpoints.clone(),
            own: Own::new(),
            items: Vec::new(),
            at: 0,
            top: 0,
            prefer: session.map(str::to_owned),
            shown: None,
            editor: None,
            ask: None,
            note: None,
            crew: Crew::new(self.runner.clone(), roots),
            scanning: false,
            diffing: false,
            opening: false,
            saving: false,
            peeking: false,
            scanned: now,
            built: now,
            peeked: now,
            again: false,
            scan_stamp: (0, None),
            stamp: (0, None),
            seen: Vec::new(),
        };
        view.scan(feed);
        self.view = Some(view);
    }

    pub(super) fn close(&mut self) {
        if let Some(view) = self.view.take() {
            self.by = view.by;
        }
    }

    /// Takes in what the threads answered and starts what is due; true when the screen changed.
    pub(super) fn tick(&mut self, feed: &Feed, area: Rect) -> bool {
        let Some(view) = self.view.as_mut() else { return false };
        let changed = view.tick(feed);
        view.fit(area);
        changed
    }

    pub(super) fn key(&mut self, key: KeyEvent, area: Rect) -> Outcome {
        let Some(view) = self.view.as_mut().filter(|_| key.kind != KeyEventKind::Release) else { return Outcome::Nothing };
        let outcome = view.key(key, area);
        view.fit(area);
        outcome
    }

    pub(super) fn paste(&mut self, text: &str, area: Rect) -> Outcome {
        let takes = self.takes_text();
        let Some(view) = self.view.as_mut().filter(|_| takes) else { return Outcome::Nothing };
        let outcome = view.insert(text);
        view.fit(area);
        outcome
    }

    pub(super) fn mouse(&mut self, event: MouseEvent, area: Rect) -> Outcome {
        let Some(view) = self.view.as_mut() else { return Outcome::Nothing };
        let outcome = view.mouse(event, area);
        view.fit(area);
        outcome
    }
}

fn redraw(changed: bool) -> Outcome {
    if changed { Outcome::Redraw } else { Outcome::Nothing }
}

impl View {
    fn say(&mut self, text: impl Into<String>, wrong: bool) -> Outcome {
        self.note = Some((text.into(), wrong));
        Outcome::Redraw
    }

    fn scan(&mut self, feed: &Feed) {
        // Share this immutable event batch. Even deriving the candidate folders from a full
        // radar and attributing changes can take several frames, independently of Git.
        let (events, mut folders, now, checkpoints) = (feed.events.clone(), feed.worktrees.clone(), feed.now, self.checkpoints.clone());
        self.scan_stamp = stamp(feed.events);
        self.scanning = true;
        self.again = false;
        self.crew.run(move |runner, roots| {
            let own = checkpoints.map(|store| store.touched()).unwrap_or_default();
            folders.extend(own.iter().map(|(folder, ..)| folder.clone()));
            let access = file::Access { roots, seen: changes::folders(&events, &folders) };
            let trees = changes::scan(runner, &access.seen, &access);
            let mut snapshot = changes::build(&events, trees.clone(), now);
            changes::sign(&mut snapshot, &own);
            Done::Scan { trees, seen: access.seen, events, snapshot, own }
        });
    }

    fn tick(&mut self, feed: &Feed) -> bool {
        let mut changed = false;
        let mut scanned = false;
        let mut prepared = None;
        while let Ok((turn, done)) = self.crew.answers.try_recv() {
            let current = turn == self.crew.turn;
            changed |= !matches!(done, Done::Disk(None));
            match done {
                Done::Scan { trees, seen, events, snapshot, own } => {
                    self.own = own;
                    self.scanning = false;
                    self.scanned = Instant::now();
                    self.trees = Some(trees);
                    self.seen = seen;
                    // A visibility change can replace events without changing their count or last ID.
                    if Arc::ptr_eq(&events, feed.events) {
                        prepared = Some(snapshot);
                    }
                    scanned = true;
                }
                Done::Diff(target, answer) => {
                    self.diffing = false;
                    self.diffed(target, answer);
                }
                Done::Open(target, answer) if current => self.opened(target, answer),
                Done::Save(bytes, answer) if current => self.saved(bytes, answer),
                Done::Disk(disk) if current => self.disk(disk),
                Done::Open(..) | Done::Save(..) | Done::Disk(..) => {}
            }
        }
        let now = stamp(feed.events);
        if scanned || (self.trees.is_some() && (now != self.stamp || self.built.elapsed() >= REBUILD)) {
            self.stamp = now.clone();
            changed |= self.rebuild(feed, prepared);
        }
        if scanned {
            // The file on screen may be another one now.
            self.reload();
        }
        if !self.scanning && (self.again || (self.scanned.elapsed() >= RESCAN && now != self.scan_stamp)) {
            self.scan(feed);
        }
        self.load();
        self.peek();
        changed
    }

    /// Crosses the events with the folders again, the same file still selected. True when the list changed.
    fn rebuild(&mut self, feed: &Feed, prepared: Option<Snapshot>) -> bool {
        let Some(trees) = self.trees.as_ref() else { return false };
        self.built = Instant::now();
        let snapshot = prepared.unwrap_or_else(|| {
            let mut snapshot = changes::build(feed.events, trees.clone(), feed.now);
            changes::sign(&mut snapshot, &self.own);
            snapshot
        });
        if snapshot == self.snapshot && !self.items.is_empty() {
            return false;
        }
        let was = self.selected().map(|row| (self.head_before(self.at), self.target(row)));
        self.snapshot = snapshot;
        self.relist(was);
        true
    }

    /// The heading line `at` is under, named so it is the same one after another reading.
    fn head_before(&self, at: usize) -> String {
        let head = self.items[..at].iter().rev().find_map(|item| if let Item::Head(head) = item { Some(*head) } else { None });
        match head {
            Some(Head::Author(a)) => format!("a:{}", self.snapshot.authors[a].session),
            Some(Head::Tree { tree, .. }) => format!("t:{}", self.snapshot.trees[tree].root.display()),
            Some(Head::Nobody) => "nobody".into(),
            Some(Head::Outside) | None => "outside".into(),
        }
    }

    /// Lays the groups out as lines and selects `was` (its heading and file), else the same file under another heading,
    /// else the first one of the preferred session, else the first.
    fn relist(&mut self, was: Option<(String, Target)>) {
        let groups: Vec<Group> = match self.by {
            By::Agent => self.snapshot.by_agent(),
            By::Project => self.snapshot.by_project(),
        };
        self.items.clear();
        for group in &groups {
            if !self.items.is_empty() {
                self.items.push(Item::Blank);
            }
            self.items.push(Item::Head(group.head));
            self.items.extend(group.rows.iter().map(|row| Item::File(*row)));
            if let Head::Tree { tree, .. } = group.head {
                self.items.extend(self.snapshot.trees[tree].note.is_some().then_some(Item::Note(tree)));
            }
        }
        if self.by == By::Agent {
            let noted: Vec<Item> = (0..self.snapshot.trees.len()).filter(|t| self.snapshot.trees[*t].note.is_some()).map(Item::Note).collect();
            if !noted.is_empty() && !self.items.is_empty() {
                self.items.push(Item::Blank);
            }
            self.items.extend(noted);
        }
        let files: Vec<(usize, usize)> = self.items.iter().enumerate().filter_map(|(at, item)| if let Item::File(row) = item { Some((at, *row)) } else { None }).collect();
        let same = |target: &Target| files.iter().filter(|(_, row)| self.target(*row) == *target).map(|(at, _)| *at).collect::<Vec<_>>();
        let kept = was.and_then(|(head, target)| {
            let places = same(&target);
            places.iter().copied().find(|at| self.head_before(*at) == head).or(places.first().copied())
        });
        let preferred = || {
            let prefer = self.prefer.as_deref()?;
            let root = crate::assistant::actor_of_row_id(prefer).map_or(prefer, |(session, _)| session);
            files.iter().find(|(_, row)| self.snapshot.rows[*row].who.iter().any(|w| self.snapshot.authors[w.author].session == root)).map(|(at, _)| *at)
        };
        self.at = kept.or_else(preferred).or(files.first().map(|(at, _)| *at)).unwrap_or(0);
    }

    /// The selected file, as its index in `Snapshot::rows`.
    fn selected(&self) -> Option<usize> {
        match self.items.get(self.at) {
            Some(Item::File(row)) => Some(*row),
            _ => None,
        }
    }

    fn target(&self, row: usize) -> Target {
        let row = &self.snapshot.rows[row];
        Target { root: row.tree.map(|t| self.snapshot.trees[t].root.clone()).unwrap_or_default(), rel: row.rel.clone() }
    }

    fn row_of(&self, target: &Target) -> Option<&Row> {
        self.snapshot.rows.iter().find(|row| row.rel == target.rel && row.tree.is_some_and(|t| self.snapshot.trees[t].root == target.root))
    }

    /// Moves the selection by files, over the headings.
    fn step(&mut self, by: isize) -> bool {
        let files: Vec<usize> = (0..self.items.len()).filter(|i| matches!(self.items[*i], Item::File(_))).collect();
        let Some(here) = files.iter().position(|i| *i == self.at) else { return false };
        self.select(files[here.saturating_add_signed(by).min(files.len() - 1)])
    }

    fn select(&mut self, at: usize) -> bool {
        if at == self.at || !matches!(self.items.get(at), Some(Item::File(_))) {
            return false;
        }
        self.at = at;
        self.note = None;
        self.load();
        true
    }

    /// Reads the diff of the selected file when it is not the one on screen, one at a time: a key held down over a long
    /// list asks git only about where it stops.
    fn load(&mut self) {
        let Some(row) = self.selected() else {
            self.shown = None;
            return;
        };
        let target = self.target(row);
        if self.shown.as_ref().is_some_and(|s| s.target == target) {
            return;
        }
        if self.snapshot.rows[row].tree.is_none() {
            let answer = Err(OUTSIDE.to_owned());
            self.shown = Some(Shown { target, rows: diff_rows(&answer), answer: Some(answer), at: 0, top: 0, left: 0 });
        } else if !self.diffing {
            self.shown = Some(Shown { target, answer: None, rows: Vec::new(), at: 0, top: 0, left: 0 });
            self.reload();
        }
    }

    /// Reads the diff on screen again.
    fn reload(&mut self) {
        let Some(target) = self.shown.as_ref().map(|s| s.target.clone()).filter(|_| !self.diffing) else { return };
        let Some(tree) = self.snapshot.trees.iter().find(|t| t.root == target.root).map(|t| Tree { files: Vec::new(), ..t.clone() }) else { return };
        let seen = self.seen.clone();
        self.diffing = true;
        self.crew.run(move |runner, roots| {
            let answer = changes::diff(runner, &tree, &target.rel, &file::Access { roots, seen });
            Done::Diff(target, answer)
        });
    }

    fn diffed(&mut self, target: Target, answer: Result<FileDiff, String>) {
        let Some(shown) = self.shown.as_mut().filter(|s| s.target == target) else { return };
        let first = shown.answer.is_none();
        shown.rows = diff_rows(&answer);
        shown.answer = Some(answer);
        if first {
            shown.at = shown.rows.iter().position(changes_something).unwrap_or(0);
            shown.top = shown.at.saturating_sub(4);
        }
        shown.at = shown.at.min(shown.rows.len().saturating_sub(1));
    }

    /// The line of the file (from 1) the cursor of the diff is on; a removed line is where the next one is.
    fn line_here(&self, target: &Target) -> usize {
        let Some(shown) = self.shown.as_ref().filter(|s| s.target == *target) else { return 1 };
        let new = |row: &DiffRow| if let DiffRow::Line { new, .. } = row { *new } else { None };
        let at = shown.at.min(shown.rows.len());
        shown.rows[at..].iter().find_map(new).or_else(|| shown.rows[..at].iter().rev().find_map(new)).map_or(1, |n| n as usize)
    }

    fn edit(&mut self) -> Outcome {
        let Some(row) = self.selected().filter(|_| !self.opening) else { return Outcome::Nothing };
        let target = self.target(row);
        if self.snapshot.rows[row].tree.is_none() {
            return self.say(OUTSIDE, true);
        }
        if self.snapshot.rows[row].state == changes::State::Deleted {
            return self.say("El archivo está borrado: no hay nada que editar.", true);
        }
        self.opening = true;
        self.note = None;
        self.crew.turn += 1;
        self.crew.run(move |runner, roots| {
            let answer = file::open(runner, &target.root, &target.rel, &roots);
            Done::Open(target, answer)
        });
        Outcome::Redraw
    }

    fn opened(&mut self, target: Target, answer: Result<file::Document, String>) {
        self.opening = false;
        // The selection moved while it was read: the user is elsewhere.
        if self.selected().is_none_or(|row| self.target(row) != target) {
            return;
        }
        match answer {
            Ok(doc) => {
                let line = self.line_here(&target);
                self.editor = Some((target, Editor::new(doc, line)));
                self.pane = Pane::File;
                self.peeked = Instant::now();
                self.peeking = false;
            }
            Err(why) => {
                self.say(why, true);
            }
        }
    }

    /// Compares the open file with the disk now and then, to say early what a save would find.
    fn peek(&mut self) {
        if self.peeking || self.saving || self.ask.is_some() || self.peeked.elapsed() < PEEK {
            return;
        }
        let Some((_, editor)) = &self.editor else { return };
        let (root, rel, base) = (editor.doc.root.clone(), editor.doc.rel.clone(), editor.doc.base.clone());
        self.peeking = true;
        self.crew.run(move |_, _| {
            let disk = file::on_disk(&root, &rel);
            Done::Disk((disk.as_ref() != Ok(&base)).then_some(disk))
        });
    }

    /// The file changed on disk: the new version takes the place of one nobody touched; over typed text it is only said.
    fn disk(&mut self, disk: Option<Result<Vec<u8>, String>>) {
        self.peeking = false;
        self.peeked = Instant::now();
        let Some((_, editor)) = self.editor.as_mut() else { return };
        match disk {
            Some(Ok(bytes)) if !editor.dirty() && editor.reload(bytes.clone()).is_ok() => {
                self.again = true;
                self.say("El archivo cambió en disco: esta es la versión nueva.", false);
            }
            other => editor.stale = other.is_some(),
        }
    }

    /// The agents at work that were seen editing the open file: their names, and whether one has its tool open on it.
    fn at_work(&self) -> Option<(String, bool)> {
        let (target, _) = self.editor.as_ref()?;
        let live = self.snapshot.live_on(self.row_of(target)?);
        let mut names: Vec<&str> = live.iter().map(|(a, _)| super::theme::display_name(&a.agent, a.source.as_deref())).collect();
        names.dedup();
        live.first().map(|(_, editing)| (names.join(" y "), *editing))
    }

    /// Ctrl+S. With an agent at work on the file it asks first; `sure` is the answer to that.
    fn save(&mut self, sure: bool) -> Outcome {
        if self.saving {
            return Outcome::Nothing;
        }
        let live = self.at_work().filter(|_| !sure);
        let Some((_, editor)) = self.editor.as_ref() else { return Outcome::Nothing };
        if !editor.dirty() && !editor.stale {
            return self.say("No hay nada que guardar.", false);
        }
        if let Some((name, editing)) = live {
            self.ask = Some(Ask::Live(name, editing));
            return Outcome::Redraw;
        }
        let (root, rel, base, bytes) = (editor.doc.root.clone(), editor.doc.rel.clone(), editor.doc.base.clone(), editor.bytes());
        self.saving = true;
        self.ask = None;
        self.note = None;
        // What a comparison started before this says about the file is old by the time it arrives.
        self.crew.turn += 1;
        self.peeking = false;
        self.crew.run(move |runner, roots| {
            let answer = file::save(runner, &root, &rel, &base, &bytes, &roots);
            Done::Save(bytes, answer)
        });
        Outcome::Redraw
    }

    fn saved(&mut self, bytes: Vec<u8>, answer: Result<(), file::NotSaved>) {
        self.saving = false;
        self.peeked = Instant::now();
        let Some((_, editor)) = self.editor.as_mut() else { return };
        match answer {
            Ok(()) => {
                editor.saved(bytes);
                self.again = true;
                self.say("Guardado, sin commit.", false);
            }
            Err(file::NotSaved::Conflict(disk)) => {
                editor.stale = true;
                self.ask = Some(Ask::Conflict(disk));
            }
            Err(file::NotSaved::Refused(why)) => {
                self.say(format!("No se guardó. {why}"), true);
            }
        }
    }

    fn leave_editor(&mut self) -> Outcome {
        self.editor = None;
        self.ask = None;
        self.note = None;
        self.crew.turn += 1;
        self.reload();
        Outcome::Redraw
    }

    /// A key while a question waits; `None` when it answers nothing and is for the text. The answers are never plain
    /// letters: a conflict comes up by itself, and what was being typed must not choose which version is lost. Nor is
    /// Ctrl+S the one that writes over the disk's: it may be the second press of an impatient save.
    fn answer(&mut self, ask: Ask, key: KeyEvent) -> Option<Outcome> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT);
        let letter = if let (KeyCode::Char(c), true) = (key.code, ctrl) { Some(c.to_ascii_lowercase()) } else { None };
        let outcome = match (ask, letter) {
            _ if key.code == KeyCode::Esc => {
                self.ask = None;
                Outcome::Redraw
            }
            (Ask::Live(..), Some('s')) => self.save(true),
            (Ask::Conflict(disk), Some('r')) => {
                self.ask = None;
                match self.editor.as_mut().map(|(_, editor)| editor.take(disk)) {
                    Some(Err(why)) => self.say(why, true),
                    _ => self.say("Cargada la versión del disco. Ctrl+Z trae la tuya.", false),
                }
            }
            // Over the version just found, and only while it is still that one.
            (Ask::Conflict(disk), Some('o')) => {
                if let Some((_, editor)) = self.editor.as_mut() {
                    editor.doc.base = disk;
                }
                self.save(true)
            }
            (Ask::Discard, Some('d')) => self.leave_editor(),
            (Ask::Conflict(_), _) => return None,
            _ => Outcome::Nothing,
        };
        Some(outcome)
    }

    fn insert(&mut self, text: &str) -> Outcome {
        let did = self.editor.as_mut().map_or(Did::Nothing, |(_, editor)| editor.insert(text, false));
        if did != Did::Nothing {
            self.note = None;
        }
        redraw(did != Did::Nothing)
    }

    fn editor_key(&mut self, key: KeyEvent, ctrl: bool, page: usize) -> Outcome {
        let Some((_, editor)) = self.editor.as_mut() else { return Outcome::Nothing };
        let letter = if let (KeyCode::Char(c), true) = (key.code, ctrl) { Some(c.to_ascii_lowercase()) } else { None };
        match (key.code, letter) {
            // Ctrl+C comes here only with something unsaved: it must not take it away.
            (KeyCode::Esc, _) | (_, Some('c')) if self.saving => Outcome::Nothing,
            (KeyCode::Esc, _) | (_, Some('c')) if editor.dirty() => {
                self.ask = Some(Ask::Discard);
                Outcome::Redraw
            }
            (KeyCode::Esc, _) | (_, Some('c')) => self.leave_editor(),
            (_, Some('s')) => self.save(false),
            (_, Some('v')) => match super::clipboard::get() {
                Ok(text) => self.insert(&text.unwrap_or_default()),
                Err(_) => self.say(super::clipboard::READ_FAILED, true),
            },
            _ => {
                let did = editor.key(key, page);
                if did == Did::Edited {
                    self.note = None;
                }
                redraw(did != Did::Nothing)
            }
        }
    }

    fn key(&mut self, key: KeyEvent, area: Rect) -> Outcome {
        if let Some(outcome) = self.ask.clone().and_then(|ask| self.answer(ask, key)) {
            return outcome;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT);
        let g = draw::geometry(area, self);
        if self.editor.is_some() {
            return self.editor_key(key, ctrl, usize::from(g.text.height));
        }
        if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            return Outcome::Nothing;
        }
        match key.code {
            KeyCode::Tab | KeyCode::BackTab => return self.group_by(if self.by == By::Agent { By::Project } else { By::Agent }),
            KeyCode::Char('r') => {
                self.again = true;
                return self.say("Leyendo git…", false);
            }
            KeyCode::Char('e') => return self.edit(),
            KeyCode::Char('c') => return Outcome::Close,
            _ => {}
        }
        let page = |rect: Rect| (rect.height as isize - 2).max(1);
        if self.pane == Pane::List {
            return match key.code {
                KeyCode::Esc => Outcome::Close,
                KeyCode::Char('j') | KeyCode::Down => redraw(self.step(1)),
                KeyCode::Char('k') | KeyCode::Up => redraw(self.step(-1)),
                KeyCode::PageDown => redraw(self.step(page(g.list))),
                KeyCode::PageUp => redraw(self.step(-page(g.list))),
                KeyCode::Home => redraw(self.step(isize::MIN)),
                KeyCode::End => redraw(self.step(isize::MAX)),
                KeyCode::Char('l') | KeyCode::Right | KeyCode::Enter if self.shown.is_some() => {
                    self.pane = Pane::File;
                    Outcome::Redraw
                }
                _ => Outcome::Nothing,
            };
        }
        let left = matches!(key.code, KeyCode::Char('h') | KeyCode::Left);
        if key.code == KeyCode::Esc || (left && self.shown.as_ref().is_none_or(|s| s.left == 0)) {
            self.pane = Pane::List;
            return Outcome::Redraw;
        }
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => redraw(self.scroll(1)),
            KeyCode::Char('k') | KeyCode::Up => redraw(self.scroll(-1)),
            KeyCode::PageDown => redraw(self.scroll(page(g.text))),
            KeyCode::PageUp => redraw(self.scroll(-page(g.text))),
            KeyCode::Home => redraw(self.scroll(isize::MIN)),
            KeyCode::End => redraw(self.scroll(isize::MAX)),
            _ if left => redraw(self.aside(-8)),
            KeyCode::Char('l') | KeyCode::Right => redraw(self.aside(8)),
            // Some hosts report Shift+n as a lowercase `n` with Shift.
            KeyCode::Char('n') if !key.modifiers.contains(KeyModifiers::SHIFT) => redraw(self.jump(true)),
            KeyCode::Char('n' | 'N') => redraw(self.jump(false)),
            KeyCode::Enter => self.edit(),
            _ => Outcome::Nothing,
        }
    }

    fn group_by(&mut self, by: By) -> Outcome {
        if by == self.by {
            return Outcome::Nothing;
        }
        let was = self.selected().map(|row| (String::new(), self.target(row)));
        self.by = by;
        self.relist(was);
        self.load();
        Outcome::Redraw
    }

    /// Moves the cursor of the diff.
    fn scroll(&mut self, by: isize) -> bool {
        let Some(shown) = self.shown.as_mut().filter(|s| !s.rows.is_empty()) else { return false };
        let to = shown.at.saturating_add_signed(by).min(shown.rows.len() - 1);
        std::mem::replace(&mut shown.at, to) != to
    }

    /// Moves the diff sideways, as far as its longest line.
    fn aside(&mut self, by: isize) -> bool {
        let Some(shown) = self.shown.as_mut() else { return false };
        let longest = shown.rows.iter().map(|row| if let DiffRow::Line { text, .. } = row { editor::cell_of(text, usize::MAX) } else { 0 }).max().unwrap_or(0);
        let to = shown.left.saturating_add_signed(by).min(longest.saturating_sub(1) / 8 * 8);
        std::mem::replace(&mut shown.left, to) != to
    }

    /// To the first line of the next or the previous run of changed lines.
    fn jump(&mut self, forward: bool) -> bool {
        let Some(shown) = self.shown.as_mut() else { return false };
        let starts = |i: &usize| changes_something(&shown.rows[*i]) && (*i == 0 || !changes_something(&shown.rows[*i - 1]));
        let to = if forward { (shown.at + 1..shown.rows.len()).find(starts) } else { (0..shown.at.min(shown.rows.len())).rev().find(starts) };
        to.is_some_and(|to| std::mem::replace(&mut shown.at, to) != to)
    }

    fn mouse(&mut self, event: MouseEvent, area: Rect) -> Outcome {
        let g = draw::geometry(area, self);
        let at = Position::new(event.column, event.row);
        let wheel = match event.kind {
            MouseEventKind::ScrollDown => 3,
            MouseEventKind::ScrollUp => -3,
            MouseEventKind::Down(MouseButton::Left) => 0,
            _ => return Outcome::Nothing,
        };
        if wheel != 0 {
            return match self.editor.as_mut() {
                _ if self.ask.is_some() => Outcome::Nothing,
                Some((_, editor)) => redraw(editor.rows(wheel) != Did::Nothing),
                None if g.list.contains(at) => redraw(self.step(wheel.signum())),
                None => redraw(self.scroll(wheel)),
            };
        }
        // What the bottom row and the question offer is the key written on it.
        if let Some(key) = draw::hint_at(self, &g, at) {
            return self.key(key, area);
        }
        if self.ask.is_some() {
            return Outcome::Nothing;
        }
        if let Some((_, editor)) = self.editor.as_mut() {
            if !g.text.contains(at) {
                return Outcome::Nothing;
            }
            let line = (editor.top + usize::from(at.y - g.text.y)).min(editor.doc.lines.len() - 1);
            let cell = editor.left + usize::from(at.x - g.text.x).saturating_sub(draw::gutter(editor.doc.lines.len()));
            let col = editor::col_at(&editor.doc.lines[line].text, cell);
            return redraw(editor.go((line, col)) != Did::Nothing);
        }
        if let Some(by) = draw::tab_at(area, at) {
            return self.group_by(by);
        }
        if g.list.contains(at) {
            let was = std::mem::replace(&mut self.pane, Pane::List);
            let moved = self.select(self.top + usize::from(at.y - g.list.y));
            return redraw(moved || was != Pane::List);
        }
        if let Some(shown) = self.shown.as_mut().filter(|_| g.file.contains(at)) {
            self.pane = Pane::File;
            if g.text.contains(at) {
                shown.at = (shown.top + usize::from(at.y - g.text.y)).min(shown.rows.len().saturating_sub(1));
            }
            return Outcome::Redraw;
        }
        Outcome::Nothing
    }

    /// Scrolls the list, the diff and the text so what is selected is on a screen of `area`.
    fn fit(&mut self, area: Rect) {
        let g = draw::geometry(area, self);
        let rows = usize::from(g.list.height).max(1);
        // The first file of a group is shown with its heading.
        let head = if self.at > 0 && matches!(self.items.get(self.at - 1), Some(Item::Head(_))) { self.at - 1 } else { self.at };
        let lowest = (self.at + 1).saturating_sub(rows);
        // No blank rows at the end while there are lines above.
        self.top = self.top.min(self.items.len().saturating_sub(rows)).clamp(lowest, head.max(lowest));
        let rows = usize::from(g.text.height).max(1);
        if let Some(shown) = self.shown.as_mut() {
            shown.top = shown.top.min(shown.rows.len().saturating_sub(rows)).clamp((shown.at + 1).saturating_sub(rows), shown.at);
        }
        if let Some((_, editor)) = self.editor.as_mut() {
            let gutter = draw::gutter(editor.doc.lines.len());
            editor.follow(rows, usize::from(g.text.width).saturating_sub(gutter));
        }
    }
}

fn changes_something(row: &DiffRow) -> bool {
    matches!(row, DiffRow::Line { kind: "add" | "del", .. })
}

/// A line longer than this is not compared with its pair: no one reads them there.
const COMPARED: usize = 2_000;

/// Finds what changed inside the lines of every run of removed lines followed by as many added ones: line by line, one
/// took the place of the other.
fn mark_pairs(rows: &mut [DiffRow]) {
    let kind = |row: Option<&DiffRow>| if let Some(DiffRow::Line { kind, .. }) = row { *kind } else { "" };
    let mut at = 0;
    while at < rows.len() {
        let count = |from: usize, of: &str| rows[from..].iter().take_while(|row| kind(Some(row)) == of).count();
        let (removed, added) = (count(at, "del"), count(at + count(at, "del"), "add"));
        if removed == added {
            for i in at..at + removed {
                let (a, b) = rows.split_at_mut(i + removed);
                if let (DiffRow::Line { text: old, hot: of_old, .. }, DiffRow::Line { text: new, hot: of_new, .. }) = (&mut a[i], &mut b[0]) {
                    if let Some((was, is)) = apart(old, new) {
                        (*of_old, *of_new) = (Some(was), Some(is));
                    }
                }
            }
        }
        at += (removed + added).max(1);
    }
}

/// The run of characters each of two lines has between the start and the end they share; `None` when they share too
/// little for that to say anything.
fn apart(old: &str, new: &str) -> Option<((usize, usize), (usize, usize))> {
    if old.len().max(new.len()) > COMPARED {
        return None;
    }
    let (a, b): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(x, y)| x == y).count();
    let shared = a[..start].iter().chain(&a[a.len() - end..]).filter(|c| !c.is_whitespace()).count();
    let whole = a.iter().filter(|c| !c.is_whitespace()).count().min(b.iter().filter(|c| !c.is_whitespace()).count());
    (shared * 3 >= whole && shared > 0).then_some(((start, a.len() - end), (start, b.len() - end)))
}

/// The rows of an answer: its changes, or a sentence that says why there are none to show.
fn diff_rows(answer: &Result<FileDiff, String>) -> Vec<DiffRow> {
    let diff = match answer {
        Ok(diff) => diff,
        Err(why) => return vec![DiffRow::Note(why.clone())],
    };
    let mut rows = Vec::new();
    if diff.state == "filtered" && !diff.hunks.is_empty() {
        rows.push(DiffRow::Note("Git lo transforma con un filtro (LFS u otro): se ve sin marcar los cambios.".into()));
    }
    for (i, hunk) in diff.hunks.iter().enumerate() {
        let inside = hunk.header.rsplit("@@").next().unwrap_or_default().trim().to_owned();
        if i > 0 || hunk.lines.first().is_some_and(|l| l.old.or(l.new).is_some_and(|n| n > 1)) {
            rows.push(DiffRow::Gap(inside));
        }
        rows.extend(hunk.lines.iter().map(|l| match l.kind {
            "meta" => DiffRow::Note("sin salto de línea al final".into()),
            kind => DiffRow::Line { kind, old: l.old, new: l.new, text: l.text.clone(), hot: None },
        }));
    }
    mark_pairs(&mut rows);
    if diff.truncated {
        rows.push(DiffRow::Note("El archivo sigue: es demasiado largo para mostrarlo entero.".into()));
    }
    if rows.is_empty() {
        let why = match diff.state {
            "binary" => "Es un archivo binario.",
            "notUtf8" => "No es texto UTF-8.",
            "tooLarge" => "Es demasiado grande para mostrarlo.",
            "filtered" => "Git lo transforma con un filtro (LFS u otro): aquí no se muestra.",
            "ignored" => "Git lo ignora: aquí no se muestra.",
            "notRepo" => "Esta carpeta no tiene git: no hay con qué comparar.",
            "missing" => "El archivo ya no existe.",
            "unchanged" => "Git no ve diferencias: se deshizo o ya está confirmado.",
            _ => "Sin líneas que mostrar.",
        };
        rows.push(DiffRow::Note(why.into()));
    }
    rows
}
