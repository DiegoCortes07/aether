//! What Aether left running, pinned over the composer while it goes on (docs/prototipos/trabajos-en-el-chat.html, version
//! A): what it is, where it runs, for how long and the last thing it wrote. A press on one shows its last lines and how to
//! stop it. It is no part of the log: it does not scroll with the conversation, and what ends leaves it for a card there
//! (`receipts`). Each conversation has its own.
use super::receipts::{self, ends, headed, stands, written, Row, ANSWERS, SEEN};
use super::{barred, base, cells, margin, theme, tool_cell_clip, tool_ui_text, Line, Modifier, Span, Style};
use super::{ACTIVITY_CLOSED, ACTIVITY_OPEN, LAVENDER, MARGIN, MUTED, TEXT};
use crate::aether::activity::{Phase, Update};
use ratatui::layout::{Position, Rect};
use std::cell::RefCell;

/// The jobs that have their own rows; more than these are one line until the user opens it.
const APART: usize = 3;

/// What a press on a row does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press { Job(u64), All }

/// An action that goes on.
#[derive(Debug)]
struct Job {
    /// The conversation it belongs to.
    home: Option<String>,
    job: Update,
    seconds: u64,
    /// The last lines it wrote (`ConsoleMessage::JobLines`).
    lines: Vec<String>,
    open: bool,
}

#[derive(Debug, Default)]
pub(super) struct Dock {
    jobs: Vec<Job>,
    /// Many at once have a row each, because the user asked.
    all: bool,
    /// The rows of the last frame that take a press.
    spots: RefCell<Vec<(Rect, Press)>>,
}

/// The rows of a frame, and what a press on each one does.
#[derive(Default)]
pub(super) struct Rows { pub(super) lines: Vec<Line<'static>>, presses: Vec<Option<Press>> }

impl Rows {
    fn push(&mut self, lines: impl IntoIterator<Item = Line<'static>>, press: Option<Press>) {
        self.lines.extend(lines);
        self.presses.resize(self.lines.len(), press);
    }
}

impl Job {
    /// What only takes a moment is never pinned, unless it leaves a process running or already has a tracked job ID.
    fn shows(&self) -> bool { receipts::pins_immediately(&self.job) || self.job.since.elapsed() >= SEEN }

    /// What it shows when expanded: live output lines if any, otherwise the agent's actions.
    fn inside(&self) -> &[String] {
        if self.lines.is_empty() { &self.job.actions } else { &self.lines }
    }

    /// Whether opening this job reveals output, actions, or a stop command.
    fn expandable(&self) -> bool { !self.inside().is_empty() || self.stop().is_some() }

    /// What its runner says of it besides its place, its name and its process: «compilando», or what a wait is for.
    fn news(&self) -> String {
        let facts = &self.job.facts;
        let known = |part: &&str| !["PC", facts.place.as_str(), facts.job.as_str()].contains(part) && !part.starts_with("PID ") && !part.starts_with("Sesión ");
        self.job.detail.split(" · ").filter(known).collect::<Vec<_>>().join(" · ")
    }

    /// The last thing that is known of it.
    fn says(&self, on: Style, room: usize) -> Vec<Span<'static>> {
        let muted = on.fg(MUTED);
        let plain = |text: &str| vec![Span::styled("  ", on), Span::styled(tool_cell_clip(text, room.saturating_sub(2)), muted)];
        if let Some(address) = self.job.facts.ready.strip_prefix(ANSWERS) {
            let (words, left) = ("responde en ", room.saturating_sub(2));
            return vec![Span::styled("  ", on), Span::styled(tool_cell_clip(words, left), muted),
                Span::styled(tool_cell_clip(address, left.saturating_sub(cells(words))), on.fg(LAVENDER))];
        }
        if !self.job.facts.ready.is_empty() { return plain(&self.job.facts.ready); }
        let news = self.news();
        match (self.job.phase, self.lines.last().or(self.job.actions.last())) {
            (Phase::Running, Some(line)) => plain(line),
            _ if !news.is_empty() => plain(&news),
            _ if self.job.tool == "wait_for" => plain("sigo en cuanto haya novedades"),
            (Phase::Running, None) => plain("en curso"),
            _ => plain("preparándolo"),
        }
    }

    /// How the user stops it, when there is a way to.
    fn stop(&self) -> Option<(&'static str, String)> {
        let facts = &self.job.facts;
        if !facts.job.is_empty() { return Some(("Detener: ", format!("/kill {}", facts.job))); }
        (self.job.tool == "cloud_machine").then(|| ("Detener: ", "pídeselo a Aether".to_owned()))
    }

    /// Its rows in `inner` cells. `tight`: omit the summary line under the header.
    /// `tail_cap`: when `Some(cap)` and `self.open`, include up to the last `cap` lines of `inside` plus `stop`.
    fn rows_capped(&self, inner: usize, tight: bool, tail_cap: Option<usize>) -> Vec<Line<'static>> {
        let (_, word, hue) = stands(&self.job);
        let plate = Style::new().fg(TEXT).bg(theme::SURFACE);
        let bar = Span::styled("▌ ", plate.fg(hue));
        // The bar, and a blank cell at the other end.
        let room = inner.saturating_sub(3);
        let place = self.job.facts.place.as_str();
        let job_id = self.job.facts.job.as_str();
        let where_id = match (place, job_id) {
            ("", "") => String::new(),
            ("", id) | (id, "") => id.to_owned(),
            (place, id) => format!("{place} · {id}"),
        };
        let fold = if !self.expandable() { "" } else if self.open { " ▾" } else { " ▸" };
        let chevron = || Span::styled(fold, plate.fg(LAVENDER));
        let time = || Span::styled(receipts::clock(self.seconds), plate.fg(theme::NEUTRAL).add_modifier(Modifier::BOLD));
        let mut rights: Vec<Vec<Span<'static>>> = Vec::new();
        if tight {
            // Without the row under it, its status word plus ID/clock says how it stands.
            if !job_id.is_empty() {
                rights.push(vec![Span::styled(format!("{word} · {job_id}   "), plate.fg(MUTED)), time(), chevron()]);
            }
            rights.push(vec![Span::styled(format!("{word}   "), plate.fg(MUTED)), time(), chevron()]);
        }
        if !where_id.is_empty() {
            rights.push(vec![Span::styled(format!("{where_id}   "), plate.fg(MUTED)), time(), chevron()]);
        }
        if !job_id.is_empty() && where_id != job_id {
            rights.push(vec![Span::styled(format!("{job_id}   "), plate.fg(MUTED)), time(), chevron()]);
        }
        rights.push(vec![time(), chevron()]);
        let head = headed(&self.job, plate.add_modifier(Modifier::BOLD), plate, rights, room);
        let mut rows = vec![head];
        if !tight { rows.push(self.says(plate, room)); }
        let mut lines: Vec<Line<'static>> = barred(rows, bar.clone(), plate, inner).collect();
        if self.open {
            if let Some(cap) = tail_cap {
                let inside = self.inside();
                let shown = &inside[inside.len().saturating_sub(cap)..];
                lines.extend(written(shown, hue, false, inner));
                if let Some((words, how)) = self.stop() {
                    let row = vec![Span::styled("  ", plate), Span::styled(words, plate.fg(MUTED)),
                        Span::styled(tool_cell_clip(&how, room.saturating_sub(2 + cells(words))), plate.fg(LAVENDER))];
                    lines.extend(barred(vec![row], bar, plate, inner));
                }
            }
        }
        lines
    }
}

impl Dock {
    /// The news of an action of the conversation `home`. Once it is over, what it leaves in the conversation, unless
    /// something else there tells its end.
    pub(super) fn hear(&mut self, home: Option<String>, update: Update) -> Option<Row> {
        let at = self.jobs.iter().position(|job| job.job.id == update.id);
        if update.duration.is_some() {
            if let Some(at) = at { self.jobs.remove(at); }
            if self.jobs.len() <= APART { self.all = false; }
            return (!update.facts.told).then(|| Row::of(update));
        }
        let (job, seconds) = (receipts::cleaned(update), 0);
        match at {
            Some(at) => self.jobs[at].job = job,
            None => self.jobs.push(Job { home, job, seconds, lines: Vec::new(), open: false }),
        }
        self.tick();
        None
    }

    /// The last lines of `job`, of the conversation `home`. True when they are seen.
    pub(super) fn wrote(&mut self, home: &Option<String>, job: &str, lines: &[String]) -> bool {
        let Some(row) = self.jobs.iter_mut().find(|row| row.home == *home && row.job.facts.job == job) else { return false };
        row.lines = lines.iter().map(|line| tool_ui_text(line, 240)).collect();
        true
    }

    /// The clocks go on. True when one of them says something else.
    pub(super) fn tick(&mut self) -> bool {
        let mut changed = false;
        for job in &mut self.jobs {
            let seconds = job.job.since.elapsed().as_secs();
            changed |= std::mem::replace(&mut job.seconds, seconds) != seconds;
        }
        changed
    }

    /// Whether anything of the conversation `home` is pinned.
    pub(super) fn holds(&self, home: &Option<String>) -> bool { self.jobs.iter().any(|job| job.home == *home && job.shows()) }

    /// What goes on in the conversation `home`, in at most `most` rows of `width` cells: whole, bounded live tail on
    /// compact viewports, compact headers with open detail, each on one row, and last all of it on one line.
    pub(super) fn rows(&self, home: &Option<String>, width: usize, most: usize) -> Rows {
        let jobs: Vec<&Job> = self.jobs.iter().filter(|job| job.home == *home && job.shows()).collect();
        let inner = width.saturating_sub(2 * MARGIN);
        if jobs.is_empty() || most == 0 || inner < 16 { return Rows::default(); }
        let many = jobs.len() > APART;
        let any_open = jobs.iter().any(|job| job.open);
        let heading_arrow = many.then_some(ACTIVITY_OPEN);
        let heading_press = many.then_some(Press::All);
        // 1. Full layout with uncapped open tails (up to `APART` jobs).
        if !many {
            let mut rows = Rows::default();
            rows.push([self.heading(&jobs, inner, heading_arrow)], heading_press);
            for job in &jobs { rows.push(job.rows_capped(inner, false, Some(usize::MAX)), Some(Press::Job(job.job.id))); }
            if rows.lines.len() <= most { return rows; }
        }
        // 2. Full headers + summary lines, dynamically capping open tails so expanding stays visible on 24-30 row terminals.
        if !many && any_open {
            let base = 1 + jobs.len() * 2 + jobs.iter().filter(|j| j.open && j.stop().is_some()).count();
            let open_with_lines = jobs.iter().filter(|j| j.open && !j.inside().is_empty()).count();
            let max_inside = jobs.iter().filter(|j| j.open).map(|j| j.inside().len()).max().unwrap_or(0);
            if base <= most {
                let avail = most - base;
                let per_job = if open_with_lines == 0 { 0 } else { avail / open_with_lines };
                if max_inside == 0 || per_job >= max_inside.min(3) {
                    let mut rows = Rows::default();
                    rows.push([self.heading(&jobs, inner, heading_arrow)], heading_press);
                    for job in &jobs { rows.push(job.rows_capped(inner, false, Some(per_job)), Some(Press::Job(job.job.id))); }
                    if rows.lines.len() <= most { return rows; }
                }
            }
        }
        // 3. Compact 1-row headers with bounded tail + stop for open jobs (also allows opening a job when `many && self.all`).
        if (!many || self.all) && any_open {
            let base = 1 + jobs.len() + jobs.iter().filter(|j| j.open && j.stop().is_some()).count();
            let open_with_lines = jobs.iter().filter(|j| j.open && !j.inside().is_empty()).count();
            if base <= most {
                let avail = most - base;
                let per_job = if open_with_lines == 0 { 0 } else { avail / open_with_lines };
                let mut rows = Rows::default();
                rows.push([self.heading(&jobs, inner, heading_arrow)], heading_press);
                for job in &jobs { rows.push(job.rows_capped(inner, true, Some(per_job)), Some(Press::Job(job.job.id))); }
                if rows.lines.len() <= most { return rows; }
            }
        }
        // 4. Compact 1-row headers without detail.
        if !many || self.all {
            let mut rows = Rows::default();
            rows.push([self.heading(&jobs, inner, heading_arrow)], heading_press);
            for job in &jobs { rows.push(job.rows_capped(inner, true, None), Some(Press::Job(job.job.id))); }
            if rows.lines.len() <= most { return rows; }
        }
        // 5-6. Truncated expanded list when `many && self.all`, otherwise single-line summary.
        let mut rows = Rows::default();
        if many && self.all && most > APART {
            // The user asked for all of them, and there are more than rows.
            let (shown, left) = jobs.split_at(most - 2);
            rows.push([self.heading(&jobs, inner, Some(ACTIVITY_OPEN))], Some(Press::All));
            for job in shown { rows.push(job.rows_capped(inner, true, None), Some(Press::Job(job.job.id))); }
            rows.push([Line::from(vec![margin(), Span::styled(format!("  y {} más", left.len()), base().fg(MUTED))])], Some(Press::All));
        } else {
            rows.push([self.summary(&jobs, inner)], Some(Press::All));
        }
        rows
    }

    /// «En marcha  3», with the arrow that closes the rows under it where it can be closed.
    fn heading(&self, jobs: &[&Job], inner: usize, arrow: Option<&'static str>) -> Line<'static> {
        let count = Span::styled(format!("  {}", jobs.len()), base().fg(MUTED));
        let title = Span::styled(tool_cell_clip("En marcha", inner), base().fg(theme::NEUTRAL).add_modifier(Modifier::BOLD));
        let arrow = arrow.map(|arrow| Span::styled(arrow, base().fg(LAVENDER)));
        Line::from([margin()].into_iter().chain(arrow).chain([title, count]).collect::<Vec<_>>())
    }

    /// All of it on one line: how many, what they are and the longest time one has been at it.
    fn summary(&self, jobs: &[&Job], inner: usize) -> Line<'static> {
        let quiet = base().fg(MUTED);
        let ink = if jobs.iter().all(|job| !job.job.facts.ready.is_empty()) { theme::EMERALD } else { LAVENDER };
        let left = vec![Span::styled(ACTIVITY_CLOSED, base().fg(ink)), Span::styled("En marcha", base().fg(theme::NEUTRAL).add_modifier(Modifier::BOLD)),
            Span::styled(format!("  {}  ", jobs.len()), quiet)];
        let time = receipts::clock(jobs.iter().map(|job| job.seconds).max().unwrap_or_default());
        let room = inner.saturating_sub(left.iter().map(Span::width).sum::<usize>() + cells(&time) + 2);
        let names = jobs.iter().map(|job| receipts::title(&job.job)).collect::<Vec<_>>().join(" · ");
        let left = left.into_iter().chain((room > 0).then(|| Span::styled(tool_cell_clip(&names, room), quiet))).collect();
        let row = ends(left, vec![Span::styled(time, base().fg(theme::NEUTRAL))], base(), inner);
        Line::from([margin()].into_iter().chain(row).collect::<Vec<_>>())
    }

    /// Nothing of it is on this frame, yet.
    pub(super) fn unseen(&self) { self.spots.borrow_mut().clear(); }

    /// Where the last frame drew `rows`: from the first row of `area` on.
    pub(super) fn drawn(&self, rows: &Rows, area: Rect) {
        *self.spots.borrow_mut() = rows.presses.iter().zip(area.rows()).filter_map(|(press, row)| press.map(|press| (row, press))).collect();
    }

    fn press_at(&self, at: Position) -> Option<Press> {
        self.spots.borrow().iter().find(|(row, _)| row.contains(at)).map(|(_, press)| *press)
    }

    /// Whether a press at `at` is its own.
    pub(super) fn takes(&self, at: Position) -> bool { self.press_at(at).is_some() }

    /// A press at `at`: opens or closes what is there. False when it is on none of its rows.
    pub(super) fn click(&mut self, at: Position) -> bool {
        let Some(press) = self.press_at(at) else { return false };
        match press {
            Press::All => self.all = !self.all,
            Press::Job(id) => if let Some(job) = self.jobs.iter_mut().find(|job| job.job.id == id) { job.open = !job.open; },
        }
        true
    }

    /// Keyboard toggle (`Ctrl+P`): expands the dock, cycles the open job from newest to oldest, and closes it on the
    /// last press. False when the conversation has no visible job.
    pub(super) fn toggle_open(&mut self, home: &Option<String>) -> bool {
        let visible: Vec<u64> = self.jobs.iter().filter(|job| job.home == *home && job.shows()).map(|job| job.job.id).collect();
        if visible.is_empty() { return false; }
        let many = visible.len() > APART;
        if many && !self.all {
            self.all = true;
            return true;
        }
        let open_ids: Vec<u64> = self.jobs.iter().filter(|job| job.home == *home && job.shows() && job.open).map(|job| job.job.id).collect();
        for job in &mut self.jobs {
            if job.home == *home { job.open = false; }
        }
        let next = match open_ids.as_slice() {
            [] => visible.last().copied(),
            [current] => visible.iter().position(|id| id == current).and_then(|pos| pos.checked_sub(1)).map(|pos| visible[pos]),
            _ => None,
        };
        if let Some(id) = next {
            if let Some(job) = self.jobs.iter_mut().find(|job| job.job.id == id) { job.open = true; }
        } else if many {
            self.all = false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::receipts::tests::{over, runs};
    use crate::aether::activity::{Facts, Outcome};
    use std::time::{Duration, Instant};

    const HERE: Option<String> = None;

    /// `job` when it began that many seconds ago.
    fn since(job: Update, seconds: u64) -> Update { Update { since: Instant::now().checked_sub(Duration::from_secs(seconds)).unwrap(), ..job } }

    /// A server that answers, a build of the cloud and a command, as the approved design has them.
    fn three() -> Dock {
        let mut dock = Dock::default();
        let web = runs(1, "project_process", "npm run dev · sitio", "p1");
        let facts = Facts { ready: "ya responde en http://localhost:5173".into(), ..web.facts.clone() };
        let build = runs(2, "cloud_machine", "Compilación · VM nube", "");
        let place = Facts { place: "VM nube".into(), ..Facts::default() };
        for job in [since(Update { facts, ..web }, 72), since(Update { detail: "Sesión 34fe1a70c292 · compilando".into(), facts: place, ..build }, 71),
            since(runs(3, "run_operation", "cargo test · aether", "p2"), 9)] {
            assert!(dock.hear(HERE, job).is_none(), "it goes on");
        }
        assert!(dock.wrote(&HERE, "p2", &["running 12 tests".into(), "test uno ... ok".into()]));
        dock
    }

    /// Each row with one blank cell wherever there are more.
    fn said(rows: &Rows) -> Vec<String> {
        assert_eq!(rows.lines.len(), rows.presses.len());
        rows.lines.iter().map(|line| line.to_string().split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    }

    /// A press on the row `at` of what fits in `most`.
    fn press(dock: &mut Dock, most: usize, at: u16) -> bool {
        let rows = dock.rows(&HERE, 80, most);
        dock.drawn(&rows, Rect::new(4, 10, 80, rows.lines.len() as u16));
        dock.click(Position::new(20, 10 + at))
    }

    #[test]
    fn each_one_says_what_it_is_how_long_it_has_been_and_the_last_thing_it_wrote() {
        let dock = three();
        assert_eq!(said(&dock.rows(&HERE, 80, 20)), [
            "En marcha 3",
            "▌ ● npm run dev · sitio PC · p1 01:12 ▸", "▌ responde en http://localhost:5173",
            "▌ ◐ Compilación VM nube 01:11 ▸", "▌ compilando",
            "▌ ◐ cargo test · aether PC · p2 00:09 ▸", "▌ test uno ... ok",
        ]);
        // Another conversation does not see them.
        assert!(dock.rows(&Some("otra".into()), 80, 20).lines.is_empty() && !dock.holds(&Some("otra".into())) && dock.holds(&HERE));
    }

    #[test]
    fn a_press_shows_its_last_lines_and_how_to_stop_it() {
        let mut dock = three();
        assert!(!press(&mut dock, 20, 0), "its heading has nothing to open");
        assert!(press(&mut dock, 20, 6), "also on its second row");
        assert_eq!(said(&dock.rows(&HERE, 80, 20))[5..], ["▌ ◐ cargo test · aether PC · p2 00:09 ▾", "▌ test uno ... ok", "▌ running 12 tests", "▌ test uno ... ok", "▌ Detener: /kill p2"]);
        assert!(press(&mut dock, 20, 8), "and on what it opened");
        assert_eq!(dock.rows(&HERE, 80, 20).lines.len(), 7);
        // A frame without it takes no press.
        dock.unseen();
        assert!(!dock.takes(Position::new(20, 11)) && !dock.click(Position::new(20, 11)));
    }

    #[test]
    fn with_little_room_or_with_many_it_says_less() {
        let mut dock = three();
        assert_eq!(said(&dock.rows(&HERE, 80, 6)), [
            "En marcha 3",
            "▌ ● npm run dev · sitio Responde · p1 01:12 ▸",
            "▌ ◐ Compilación En marcha 01:11 ▸",
            "▌ ◐ cargo test · aether En marcha · p2 00:09 ▸",
        ]);
        let line = "▸ En marcha 3 npm run dev · sitio · Compilación · cargo test · aether 01:12";
        assert_eq!(said(&dock.rows(&HERE, 80, 3)), [line]);
        assert!(dock.rows(&HERE, 80, 0).lines.is_empty());
        dock.hear(HERE, runs(4, "project_process", "npm run api", "p3"));
        assert_eq!(said(&dock.rows(&HERE, 100, 30)).len(), 1, "four are one line");
        assert!(press(&mut dock, 30, 0));
        let open = said(&dock.rows(&HERE, 100, 30));
        assert_eq!((open.len(), open[0].as_str()), (5, "▾ En marcha 4"));
        assert_eq!(said(&dock.rows(&HERE, 100, 4))[3..], ["y 2 más"]);
        // One ends, and there is a row for each again.
        assert!(dock.hear(HERE, over(runs(4, "project_process", "npm run api", "p3"), Outcome::Succeeded, 400)).is_some());
        assert_eq!(said(&dock.rows(&HERE, 100, 30)).len(), 7);
    }

    #[test]
    fn what_ends_leaves_a_card_unless_something_else_tells_it() {
        let mut dock = three();
        assert!(dock.hear(HERE, over(runs(3, "run_operation", "cargo test · aether", "p2"), Outcome::Failed, 9_000)).is_some());
        let told = runs(5, "wait_for", "Espera a Claude · t-gs1", "p4");
        let told = Update { detail: "pasarle el error".into(), facts: Facts { told: true, ..told.facts }, ..told };
        assert!(dock.hear(HERE, told.clone()).is_none());
        assert_eq!(said(&dock.rows(&HERE, 80, 20))[5..], ["▌ ◐ Espera a Claude · t-gs1 PC · p4 00:00 ▸", "▌ pasarle el error"]);
        assert!(dock.hear(HERE, over(told, Outcome::Unknown, 9_000)).is_none());
        assert_eq!(dock.rows(&HERE, 80, 20).lines.len(), 5);
        // An end whose start was lost is still told.
        assert!(dock.hear(HERE, over(runs(9, "project_process", "cargo build", "p9"), Outcome::Succeeded, 4_000)).is_some());
    }

    #[test]
    fn what_only_takes_a_moment_is_never_pinned() {
        let mut dock = Dock::default();
        dock.hear(HERE, runs(1, "Codex · shell", "git status --short", ""));
        assert!(!dock.holds(&HERE) && dock.rows(&HERE, 80, 20).lines.is_empty());
        dock.hear(HERE, since(runs(1, "Codex · shell", "git status --short", ""), 4));
        assert_eq!(said(&dock.rows(&HERE, 80, 20)), ["En marcha 1", "▌ ◐ git status --short PC 00:04", "▌ en curso"]);
    }

    #[test]
    fn a_tracked_process_is_pinned_immediately_without_waiting_three_seconds() {
        let mut dock = Dock::default();
        dock.hear(HERE, runs(1, "run_operation", "cargo build --release · Aether", "p36"));
        assert!(dock.holds(&HERE));
        assert_eq!(said(&dock.rows(&HERE, 90, 20)), [
            "En marcha 1",
            "▌ ◐ cargo build --release · Aether PC · p36 00:00 ▸",
            "▌ en curso",
        ]);
    }

    #[test]
    fn an_open_job_with_many_lines_keeps_its_live_tail_on_a_compact_terminal() {
        let mut dock = Dock::default();
        dock.hear(HERE, since(runs(1, "project_process", "cargo build · Aether", "p36"), 14));
        let output: Vec<String> = (1..=10).map(|n| format!("Compiling crate-{n} v0.1.0")).collect();
        assert!(dock.wrote(&HERE, "p36", &output));
        assert!(dock.toggle_open(&HERE));
        // On a compact terminal (most = 9), keep heading + head + says + last 5 tail lines + stop instead of shrinking to tight.
        let compact = said(&dock.rows(&HERE, 90, 9));
        assert_eq!(compact.len(), 9, "{compact:#?}");
        assert!(compact[1].contains("PC · p36") && compact[1].contains("▾"), "{compact:#?}");
        assert!(compact.iter().any(|row| row.contains("Compiling crate-6")), "{compact:#?}");
        assert!(compact.iter().any(|row| row.contains("Compiling crate-10")), "{compact:#?}");
        assert!(compact.last().unwrap().contains("Detener: /kill p36"), "{compact:#?}");
        // On an even tighter budget (most = 6), drop `says` so 3 tail lines + stop still fit.
        let tighter = said(&dock.rows(&HERE, 90, 6));
        assert_eq!(tighter.len(), 6, "{tighter:#?}");
        assert!(tighter.iter().any(|row| row.contains("Compiling crate-8")) && tighter.last().unwrap().contains("Detener: /kill p36"), "{tighter:#?}");
    }

    #[test]
    fn a_job_can_be_opened_even_when_many_are_expanded() {
        let mut dock = three();
        dock.hear(HERE, runs(4, "project_process", "npm run api", "p3"));
        assert!(press(&mut dock, 30, 0), "expand all four jobs");
        // Row 3 is `cargo test · aether` (`p2`), which has live lines.
        assert!(press(&mut dock, 30, 3), "open p2 while four jobs are expanded");
        let opened = said(&dock.rows(&HERE, 100, 30));
        assert!(opened.iter().any(|row| row.contains("running 12 tests")), "{opened:#?}");
        assert!(opened.iter().any(|row| row.contains("Detener: /kill p2")), "{opened:#?}");
    }

    #[test]
    fn toggle_open_opens_cycles_and_closes_jobs_with_the_keyboard() {
        let mut dock = Dock::default();
        assert!(!dock.toggle_open(&HERE));
        // A job in another conversation is untouched.
        dock.hear(Some("other".into()), runs(99, "project_process", "npm run dev", "p99"));
        assert!(!dock.toggle_open(&HERE));
        // Single job: open -> close.
        dock.hear(HERE, runs(1, "project_process", "cargo build", "p1"));
        assert!(dock.toggle_open(&HERE) && dock.jobs.iter().find(|j| j.job.id == 1).unwrap().open);
        assert!(dock.toggle_open(&HERE) && !dock.jobs.iter().find(|j| j.job.id == 1).unwrap().open);
        // Three jobs: cycles newest -> middle -> oldest -> all closed.
        dock.hear(HERE, runs(2, "project_process", "cargo test", "p2"));
        dock.hear(HERE, runs(3, "project_process", "npm run dev", "p3"));
        let open_id = |dock: &Dock| dock.jobs.iter().find(|j| j.home == HERE && j.open).map(|j| j.job.id);
        assert!(dock.toggle_open(&HERE) && open_id(&dock) == Some(3));
        assert!(dock.toggle_open(&HERE) && open_id(&dock) == Some(2));
        assert!(dock.toggle_open(&HERE) && open_id(&dock) == Some(1));
        assert!(dock.toggle_open(&HERE) && open_id(&dock).is_none());
        // Four jobs: expands summary, cycles 4 -> 3 -> 2 -> 1, then folds back to summary.
        dock.hear(HERE, runs(4, "project_process", "npm run api", "p4"));
        assert!(!dock.all && dock.toggle_open(&HERE) && dock.all && open_id(&dock).is_none());
        for expected in [Some(4), Some(3), Some(2), Some(1)] {
            assert!(dock.toggle_open(&HERE) && open_id(&dock) == expected);
        }
        assert!(dock.toggle_open(&HERE) && open_id(&dock).is_none() && !dock.all);
        assert!(!dock.jobs.iter().find(|j| j.job.id == 99).unwrap().open);
    }

    #[test]
    fn no_row_is_wider_than_its_place() {
        let mut dock = three();
        for job in &mut dock.jobs { job.open = true; }
        for (width, most) in (0..=90).flat_map(|width| [1, 4, 8, 30].map(|most| (width, most))) {
            let rows = dock.rows(&HERE, width, most);
            assert!(rows.lines.len() <= most && rows.lines.iter().all(|line| line.width() <= width), "{width} {most}: {:?}", rows.lines);
        }
    }
}
