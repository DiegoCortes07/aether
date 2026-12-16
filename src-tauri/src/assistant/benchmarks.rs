//! What public benchmarks say of each model, so that a recommendation follows published results instead of a list written by
//! hand (docs/aether-agent-routing-decisions.md).
//!
//! Sources, both open data under CC BY, read without a key:
//! - Arena's leaderboards (`lmarena-ai/leaderboard-dataset`, CC BY 4.0): web development, work as an agent (with what a task
//!   costs), programming, expert questions and writing.
//! - Epoch AI's capabilities index (`eci_scores.csv`, CC BY): general ability, put together from many benchmarks.
//!
//! The copy in `benchmarks/snapshot.json` ships with AETHER, so a recommendation never waits for the network nor needs it.
//! Asking for one when the copy is over `TTL` old reads the boards again in the background (`fetch`): nothing runs at rest,
//! `AETHER_OFFLINE=1` never asks, and a board that cannot be read or understood keeps its last copy. The requests carry no
//! task, no project and no account: only the name of the board.
//!
//! What is compared is the LOW end of each published confidence interval: a model with few votes is not put on top by luck.
//! On each board the best model has 100 points and the one in place `ZERO_PLACE`, or below, has 0.
use super::model_name::{self, Name};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

mod fetch;

/// One public table of results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Board { Web, Agent, Coding, Expert, Writing, Epoch }

impl Board {
    const ALL: [Board; 6] = [Board::Web, Board::Agent, Board::Coding, Board::Expert, Board::Writing, Board::Epoch];

    /// What a recommendation calls it.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Board::Web => "Arena WebDev",
            Board::Agent => "Arena Agent",
            Board::Coding => "Arena Coding",
            Board::Expert => "Arena Expert",
            Board::Writing => "Arena Writing",
            Board::Epoch => "Epoch AI",
        }
    }
}

/// A model on a board: its name there, the low end of its score, its published place and, where the board says it, what a task
/// costs in dollars.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Row(pub String, pub f64, pub u32, pub Option<f64>);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Table {
    /// The day the board was published (`2026-12-15`).
    pub date: String,
    pub rows: Vec<Row>,
}

pub(crate) type Tables = BTreeMap<Board, Table>;

/// The boards as they ship and as they are saved.
#[derive(Serialize, Deserialize)]
struct Saved {
    /// When they were read, in seconds since 1970.
    read_at: u64,
    boards: Tables,
}

/// How old the copy may be before a recommendation reads the boards again, and how long a failed reading waits.
const TTL: u64 = 24 * 60 * 60;
const RETRY: u64 = 60 * 60;
const MAX_ROWS: usize = 200;
/// A board with fewer rows than this is not the board we know: its last copy stays.
const MIN_ROWS: usize = 20;
/// The place that gives no points.
const ZERO_PLACE: usize = 60;
/// What a task costs at each end of the thrift scale, in dollars (a logarithm: from 2 to 4 is as much as from 4 to 8).
const DEAR: f64 = 12.0;
const CHEAP: f64 = 0.02;

/// What a kind of work is judged by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Measure {
    On(Board),
    /// How little a task costs on Arena's agent board. It also stands for how fast a subscription's quota goes.
    Thrift,
}

/// The measures of a kind of work, each with its share of 100.
pub(crate) type Weights = &'static [(Measure, f64)];

/// What orders a catalogue that has no order of its own: all-round work.
const ALL_ROUND: Weights = &[(Measure::On(Board::Agent), 40.0), (Measure::On(Board::Epoch), 30.0), (Measure::On(Board::Web), 30.0)];
/// The least a model must be measured on (share of 100) for its own results to speak for it.
const ENOUGH: f64 = 40.0;

/// What the boards say of a model for a kind of work.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Score {
    /// 0 to 100.
    pub points: f64,
    /// Where it stands on each board that counted, the one that weighs most first.
    pub places: Vec<(Board, u32)>,
    /// What a task costs on the agent board, in dollars, when that counted.
    pub cost: Option<f64>,
    /// No board has this model yet: the points are those of the model named here, the version before it.
    pub estimated_from: Option<String>,
}

struct Entry {
    name: Name,
    shown: String,
    place: u32,
    points: f64,
    cost: Option<f64>,
}

/// How little `cost` is, from 0 to 100.
fn thrift(cost: f64) -> f64 {
    (100.0 * (DEAR / cost.max(CHEAP)).ln() / (DEAR / CHEAP).ln()).clamp(0.0, 100.0)
}

/// A model's own results for a kind of work: its points, the share of the work they cover, its places and its cost.
struct Measured {
    points: f64,
    share: f64,
    places: Vec<(Board, u32)>,
    cost: Option<f64>,
}

/// The boards, ready to be asked.
pub(crate) struct Boards {
    read_at: u64,
    tables: Tables,
    entries: BTreeMap<Board, Vec<Entry>>,
}

fn is_date(text: &str) -> bool {
    text.len() == 10 && text.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })
}

/// `table` with only what can be trusted of it, best first; `None` when it is not a board. Both what was downloaded and a saved
/// copy go through it.
fn checked(table: Table) -> Option<Table> {
    let Table { date, rows } = table;
    let mut rows: Vec<Row> = rows.into_iter().filter(|Row(name, score, place, _)| {
        score.is_finite() && *place > 0 && !name.is_empty() && name.len() <= 120 && !name.chars().any(char::is_control)
    }).map(|Row(name, score, place, cost)| Row(name, score, place, cost.filter(|c| c.is_finite() && *c > 0.0))).collect();
    rows.sort_by(|a, b| b.1.total_cmp(&a.1));
    rows.truncate(MAX_ROWS);
    (is_date(&date) && rows.len() >= MIN_ROWS).then_some(Table { date, rows })
}

impl Boards {
    pub(crate) fn new(tables: Tables, read_at: u64) -> Self {
        let tables: Tables = tables.into_iter().filter_map(|(board, table)| Some((board, checked(table)?))).collect();
        let entries = tables.iter().map(|(board, table)| {
            let (best, zero) = (table.rows[0].1, table.rows[(ZERO_PLACE - 1).min(table.rows.len() - 1)].1);
            let span = (best - zero).max(f64::EPSILON);
            let rows = table.rows.iter().filter_map(|Row(shown, score, place, cost)| Some(Entry {
                name: model_name::parse(shown)?.0,
                shown: shown.clone(),
                place: *place,
                points: (100.0 * (score - zero) / span).clamp(0.0, 100.0),
                cost: *cost,
            })).collect();
            (*board, rows)
        }).collect();
        Boards { read_at, tables, entries }
    }

    fn on(&self, board: Board) -> &[Entry] {
        self.entries.get(&board).map_or(&[], Vec::as_slice)
    }

    /// The points `name` has of its own, with the share of `weights` it was measured on. Its effort is the one that suits the
    /// work: what a task costs is read from the same row as how well it was done.
    fn measured(&self, name: &Name, weights: Weights) -> Option<Measured> {
        let runs: Vec<&Entry> = self.on(Board::Agent).iter().filter(|e| e.name == *name).collect();
        let runs: Vec<Option<&Entry>> = if runs.is_empty() { vec![None] } else { runs.into_iter().map(Some).collect() };
        let mut best: Option<Measured> = None;
        for run in runs {
            let (mut sum, mut share, mut unpriced, mut places, mut cost) = (0.0, 0.0, 0.0, Vec::new(), None);
            for (measure, weight) in weights {
                let found = match measure {
                    Measure::Thrift => run.and_then(|e| e.cost).map(|dollars| {
                        cost = Some(dollars);
                        (thrift(dollars), None)
                    }),
                    Measure::On(Board::Agent) => run.map(|e| (e.points, Some((Board::Agent, e.place)))),
                    // The rows are sorted: the first one is the model at its best effort.
                    Measure::On(board) => self.on(*board).iter().find(|e| e.name == *name).map(|e| (e.points, Some((*board, e.place)))),
                };
                let Some((points, place)) = found else {
                    // What is not known to be cheap is not taken for cheap.
                    if *measure == Measure::Thrift { unpriced = *weight; }
                    continue;
                };
                sum += points * weight;
                share += weight;
                places.extend(place.map(|place| (*weight, place)));
            }
            if share <= 0.0 { continue; }
            // A model measured on part of what matters is a little less sure than one measured on all of it.
            let points = sum / (share + unpriced) * (0.85 + 0.15 * share / 100.0);
            places.sort_by(|a, b| b.0.total_cmp(&a.0));
            if best.as_ref().is_none_or(|b| points > b.points) {
                best = Some(Measured { points, share, places: places.into_iter().map(|(_, place)| place).collect(), cost });
            }
        }
        best
    }

    /// What the boards say of the model `id` names. One no board has yet takes the points of the version before it in its line,
    /// and a little more: a successor is rarely worse. `None` when nothing is known of its line either: it is never guessed.
    pub(crate) fn score(&self, id: &str, weights: Weights) -> Option<Score> {
        let (name, _) = model_name::parse(id)?;
        let own = self.measured(&name, weights);
        if own.as_ref().is_none_or(|m| m.share < ENOUGH) {
            let before = self.entries.values().flatten().filter(|e| e.name.line == name.line && e.name.version < name.version)
                .filter_map(|e| self.measured(&e.name, weights).filter(|m| m.share >= ENOUGH).map(|m| (e, m.points)))
                .max_by_key(|(e, _)| e.name.version);
            if let Some((older, points)) = before {
                let shown = older.shown.split(" (").next().unwrap_or(&older.shown).to_owned();
                return Some(Score { points: (points + 1.0).min(100.0), places: Vec::new(), cost: None, estimated_from: Some(shown) });
            }
        }
        own.map(|m| Score { points: m.points, places: m.places, cost: m.cost, estimated_from: None })
    }

    /// How high `id` goes in a list that has to be ordered here. A model of a generation newer than any its maker has on the
    /// boards goes before that maker's best; one nothing is known of has no place.
    fn standing(&self, id: &str) -> Option<f64> {
        if let Some(score) = self.score(id, ALL_ROUND) { return Some(score.points); }
        let (name, _) = model_name::parse(id)?;
        let kin: Vec<&Name> = self.entries.values().flatten().map(|e| &e.name).filter(|n| n.maker() == name.maker()).collect();
        let newest = kin.iter().map(|n| n.version).max()?;
        if name.version <= newest { return None; }
        kin.into_iter().filter_map(|n| self.measured(n, ALL_ROUND)).map(|m| m.points + 1.0).max_by(f64::total_cmp)
    }

    /// The day of the newest board among the ones `weights` reads, with the names of who publishes them.
    pub(crate) fn provenance(&self, weights: Weights) -> Option<(String, String)> {
        let read: Vec<Board> = Board::ALL.into_iter().filter(|b| self.tables.contains_key(b) && weights.iter().any(|(m, _)| *m == Measure::On(*b))).collect();
        let date = read.iter().map(|b| self.tables[b].date.as_str()).max()?.to_owned();
        let arena = read.iter().any(|b| *b != Board::Epoch).then_some("Arena");
        let epoch = read.contains(&Board::Epoch).then_some("Epoch AI");
        Some((date, arena.into_iter().chain(epoch).collect::<Vec<_>>().join(" y ")))
    }
}

/// Puts the best models on top of a list whose source gives it in alphabetical order; what the boards do not know keeps its order
/// below them.
pub(crate) fn sort_best_first<T>(rows: &mut [T], id: impl Fn(&T) -> &str) {
    let boards = current();
    rows.sort_by_cached_key(|row| std::cmp::Reverse(boards.standing(id(row)).map(|points| (points * 100.0) as i64)));
}

/// The boards that ship with AETHER.
fn shipped() -> Arc<Boards> {
    static SHIPPED: std::sync::OnceLock<Arc<Boards>> = std::sync::OnceLock::new();
    Arc::clone(SHIPPED.get_or_init(|| {
        let saved = serde_json::from_str(include_str!("benchmarks/snapshot.json")).unwrap_or(Saved { read_at: 0, boards: Tables::new() });
        Arc::new(Boards::new(saved.boards, saved.read_at))
    }))
}

struct State {
    boards: Arc<Boards>,
    tried: u64,
    reading: bool,
}

/// The copy in use and how it is brought up to date.
struct Shelf {
    read: Box<dyn Fn() -> Tables + Send + Sync>,
    file: Option<PathBuf>,
    offline: bool,
    state: Mutex<State>,
}

impl Shelf {
    /// Starts from the newest copy at hand: the saved one, or the one that ships when it is newer (an update of AETHER).
    fn new(read: Box<dyn Fn() -> Tables + Send + Sync>, file: Option<PathBuf>, offline: bool) -> Arc<Self> {
        const MAX_BYTES: u64 = 2 * 1024 * 1024;
        let saved = file.as_ref().filter(|f| std::fs::metadata(f).is_ok_and(|m| m.is_file() && m.len() <= MAX_BYTES))
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok())
            .map(|saved| Arc::new(Boards::new(saved.boards, saved.read_at)))
            .filter(|boards| !boards.tables.is_empty() && boards.read_at >= shipped().read_at);
        let boards = saved.unwrap_or_else(shipped);
        Arc::new(Shelf { read, file, offline, state: Mutex::new(State { boards, tried: 0, reading: false }) })
    }

    /// The boards as they are known now. When they are old, they are read again in the background for whoever asks next.
    fn boards(self: &Arc<Self>, now: u64) -> Arc<Boards> {
        let mut state = self.state.lock().unwrap();
        let due = now.saturating_sub(state.boards.read_at) >= TTL && now.saturating_sub(state.tried) >= RETRY;
        if due && !state.reading && !self.offline {
            state.tried = now;
            let me = Arc::clone(self);
            state.reading = std::thread::Builder::new().name("benchmarks".into()).spawn(move || me.refresh(now)).is_ok();
        }
        Arc::clone(&state.boards)
    }

    fn refresh(&self, now: u64) {
        // A board that did not come, or that is not what it was, keeps its last copy.
        let read: Tables = (self.read)().into_iter().filter_map(|(board, table)| Some((board, checked(table)?))).collect();
        if !read.is_empty() {
            let last = Arc::clone(&self.state.lock().unwrap().boards);
            // With one missing the copy is as old as it was: it is asked for again after `RETRY`, not a day later.
            let read_at = if read.len() == Board::ALL.len() { now } else { last.read_at };
            let mut tables = last.tables.clone();
            tables.extend(read);
            self.state.lock().unwrap().boards = Arc::new(Boards::new(tables.clone(), read_at));
            self.save(Saved { read_at, boards: tables });
        }
        self.state.lock().unwrap().reading = false;
    }

    fn save(&self, boards: Saved) {
        let Some(file) = &self.file else { return };
        let Ok(json) = serde_json::to_vec(&boards) else { return };
        let tmp = file.with_extension(format!("json.{}.tmp", std::process::id()));
        let _ = file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&tmp, json)).and_then(|()| std::fs::rename(&tmp, file));
        let _ = std::fs::remove_file(&tmp);
    }
}

/// The boards a recommendation reads now.
#[cfg(not(test))]
pub(crate) fn current() -> Arc<Boards> {
    static SHELF: std::sync::OnceLock<Arc<Shelf>> = std::sync::OnceLock::new();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    SHELF.get_or_init(|| {
        let file = super::discovery::copy_dir().map(|dir| dir.with_file_name("model-benchmarks.json"));
        Shelf::new(Box::new(fetch::all), file, crate::offline::enabled())
    }).boards(now)
}

#[cfg(test)]
thread_local! {
    static INJECTED: std::cell::RefCell<Option<Arc<Boards>>> = const { std::cell::RefCell::new(None) };
}

/// No test reads the network, the saved copy or what ships (it changes every time it is brought up to date): the boards are
/// `fixture`, or the ones a test injects.
#[cfg(test)]
pub(crate) fn current() -> Arc<Boards> {
    INJECTED.with(|i| i.borrow().clone()).unwrap_or_else(fixture)
}

/// Boards that never change, with made-up results of models the fixed catalogues list.
#[cfg(test)]
fn fixture() -> Arc<Boards> {
    // Model, then its points on the web, agent, coding, expert, writing and Epoch boards, and what a task costs.
    const MODELS: [(&str, [f64; 6], f64); 8] = [
        ("Claude Opus 5.5 (Max)", [100.0, 100.0, 100.0, 100.0, 80.0, 100.0], 4.0),
        ("GPT-6.2 Astra (Max)", [95.0, 90.0, 95.0, 95.0, 70.0, 95.0], 5.0),
        ("Gemini 4 Neon (xHigh)", [70.0, 80.0, 90.0, 90.0, 100.0, 85.0], 2.0),
        ("Claude Sonnet 5.5 (Max)", [75.0, 62.0, 60.0, 55.0, 60.0, 55.0], 1.5),
        ("GPT-6.1 Terra (High)", [60.0, 61.0, 55.0, 50.0, 50.0, 50.0], 0.5),
        ("Gemini 4 Hydrogen (High)", [40.0, 60.0, 50.0, 45.0, 85.0, 45.0], 0.5),
        ("Claude Haiku 5.5 (Low)", [30.0, 45.0, 30.0, 30.0, 40.0, 30.0], 0.1),
        ("GPT-6 Luna (Low)", [20.0, 40.0, 25.0, 25.0, 30.0, 25.0], 0.05),
    ];
    static FIXTURE: std::sync::OnceLock<Arc<Boards>> = std::sync::OnceLock::new();
    Arc::clone(FIXTURE.get_or_init(|| {
        let tables = Board::ALL.into_iter().enumerate().map(|(at, board)| {
            let mut rows: Vec<Row> = MODELS.iter().map(|(name, points, cost)| Row((*name).into(), points[at], 1, (board == Board::Agent).then_some(*cost)))
                .chain((MODELS.len()..ZERO_PLACE).map(|i| Row(format!("Filler Model{} 1", "x".repeat(i)), 0.0, 1, None))).collect();
            rows.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (row, place) in rows.iter_mut().zip(1..) { row.2 = place; }
            (board, Table { date: "2026-12-15".into(), rows })
        }).collect();
        Arc::new(Boards::new(tables, 1))
    }))
}

/// Makes the boards be these on the calling thread until the guard is dropped. Each board is its models, best first; they are
/// given evenly spaced scores (100, 99, …) and the rows a board needs to be one.
#[cfg(test)]
pub(crate) fn inject(boards: &[(Board, &[&str])]) -> impl Drop {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) { INJECTED.with(|i| *i.borrow_mut() = None); }
    }
    let tables = boards.iter().map(|(board, models)| {
        let filler = (models.len()..ZERO_PLACE).map(|i| format!("Filler Model{} 1", "x".repeat(i)));
        let rows = models.iter().map(|m| (*m).to_owned()).chain(filler).enumerate()
            .map(|(i, name)| Row(name, 100.0 - i as f64, i as u32 + 1, (*board == Board::Agent).then_some(1.0))).collect();
        (*board, Table { date: "2026-12-15".into(), rows })
    }).collect();
    INJECTED.with(|i| *i.borrow_mut() = Some(Arc::new(Boards::new(tables, 1))));
    Guard
}

#[cfg(test)]
mod tests;
