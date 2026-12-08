//! «Mientras no estabas» (bandeja-riel-orbita S15, L18): when the user comes back after `GAP_MS` or more, AETHER's chat
//! says what happened meanwhile, in one local message that is never sent to the model nor stored. Only with
//! «Riel · Órbita»; nothing at all when nothing happened.
//!
//! - **Since when.** The last look is the last key, click or paste, or the moment the terminal lost the focus (when it
//!   reports focus). It is saved in the settings file (`settings::save_last_look`) at most once a minute while the user
//!   works, and at once on focus lost and on quit, so the time with Aether closed counts too.
//! - **When it is said.** On coming back: the focus gained, the first input after the gap, or Aether's start.
//! - **What it says.** The observer's report since the last look (`Request::Away`: errors, loops, quotas nearly spent,
//!   observed closed turns with their files and turns), and who waits for the user right now, from the radar, with how long.
//!   The observer is asked off the loop's thread; no answer in time, or an older observer, says nothing.
use crate::away::{AwayReport, RowKind};
use std::sync::mpsc::{self, Receiver};
use std::sync::OnceLock;
use std::time::Duration;

#[cfg(test)]
mod tests;

/// A gap this long since the last look is «no estabas».
pub(super) const GAP_MS: u64 = 10 * 60_000;
/// How often the last look is written while the user works.
const SAVE_EVERY_MS: u64 = 60_000;
/// How long the observer has to answer.
const ASK_TIMEOUT: Duration = Duration::from_millis(500);

/// The observer's pipe label, set once by `tui::run`; without it (tests, no data root) nobody is asked.
static LABEL: OnceLock<String> = OnceLock::new();

/// Lets the watch ask the observer behind `label`.
pub(super) fn install(label: String) {
    let _ = LABEL.set(label);
}

/// The user's looks at the screen, and the observer's answer on its way.
pub(super) struct Watch {
    /// The last look, epoch ms; `None` when there was never one.
    last: Option<u64>,
    /// The last look written to the settings.
    saved: u64,
    /// The answer asked for on the last return: since when, and where it comes.
    pending: Option<(u64, Receiver<Option<AwayReport>>)>,
}

impl Watch {
    /// Aether starts at `now`: a return when the saved last look is `GAP_MS` or more before it.
    pub(super) fn start(now: u64) -> Watch {
        let mut watch = Watch { last: store::saved(), saved: 0, pending: None };
        watch.look(now);
        watch.save(now);
        watch
    }

    /// The user did something at `now` (a key, a click, a paste, the focus back). After a gap of `GAP_MS` or more the
    /// observer is asked what happened since the last look.
    pub(super) fn look(&mut self, now: u64) {
        if let Some(last) = self.last.filter(|last| now.saturating_sub(*last) >= GAP_MS) {
            if self.pending.is_none() {
                self.pending = ask(last).map(|answer| (last, answer));
            }
        }
        self.last = Some(now);
        if now.saturating_sub(self.saved) >= SAVE_EVERY_MS {
            self.save(now);
        }
    }

    /// The user went away at `now` (the focus lost, or Aether quits): the last look, written at once.
    pub(super) fn leave(&mut self, now: u64) {
        self.last = Some(now);
        self.save(now);
    }

    /// The observer's report once it came, with since when it counts; `None` while it has not, and for good when it
    /// did not answer.
    pub(super) fn take(&mut self) -> Option<(u64, AwayReport)> {
        let (since, answer) = self.pending.as_ref()?;
        match answer.try_recv() {
            Ok(report) => {
                let since = *since;
                self.pending = None;
                report.map(|report| (since, report))
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.pending = None;
                None
            }
        }
    }

    fn save(&mut self, now: u64) {
        self.saved = now;
        store::save(now);
    }
}

/// Asks the observer, on a thread of its own, what happened since `since`.
fn ask(since: u64) -> Option<Receiver<Option<AwayReport>>> {
    #[cfg(test)]
    {
        let report = store::ANSWER.with(|answer| answer.borrow_mut().take())?;
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(Some(report));
        let _ = since;
        Some(rx)
    }
    #[cfg(not(test))]
    {
        use crate::observer::api::Response;
        use crate::observer::mirror::{query, Query};
        let label = LABEL.get()?.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("aether-away".into())
            .spawn(move || {
                let report = match query(&label, Query::Away { since }, ASK_TIMEOUT) {
                    Ok(Response::Away { report }) => Some(report),
                    _ => None,
                };
                let _ = tx.send(report);
            })
            .ok()?;
        Some(rx)
    }
}

/// Who waits for the user right now: as the radar names it, its folder and since when (epoch ms).
pub(super) struct Waiting {
    pub(super) who: String,
    pub(super) folder: String,
    pub(super) since: u64,
}

/// The message: worst first, «✕» what went wrong, «◆» who waits for the user now, «○» observed turns, then how many
/// more; `None` when there is nothing to tell. `name` turns an agent's key («claude») into its name.
pub(super) fn message(report: &AwayReport, waiting: &[Waiting], now: u64, name: impl Fn(&str) -> String) -> Option<String> {
    let who = |agent: &str, folder: &str| if folder.is_empty() { name(agent) } else { format!("{} · {folder}", name(agent)) };
    let mut lines: Vec<String> = Vec::new();
    for row in report.rows.iter().filter(|row| row.kind == RowKind::Red) {
        let what = if row.id.starts_with("error:") {
            "se detuvo con un error".to_owned()
        } else if row.id.starts_with("loop:") {
            match row.count {
                Some(count) => format!("repitió {count} veces un comando que falla"),
                None => "repite un comando que falla".to_owned(),
            }
        } else if row.id.starts_with("quota:") {
            "tiene la cuota casi agotada".to_owned()
        } else {
            continue;
        };
        lines.push(format!("✕ {} {what}", who(&row.agent, &row.folder)));
    }
    for wait in waiting {
        let who = if wait.folder.is_empty() { wait.who.clone() } else { format!("{} · {}", wait.who, wait.folder) };
        lines.push(format!("◆ {who} te espera hace {}", ago(now.saturating_sub(wait.since))));
    }
    for row in report.rows.iter().filter(|row| row.kind == RowKind::Finished) {
        // The observer reports a substantial closed turn here, not a declaration of task completion.
        let mut line = format!("○ {} cerró un turno (observado)", who(&row.agent, &row.folder));
        if let Some(files) = row.files.filter(|files| *files > 0) {
            line.push_str(&format!(" · {files} {}", if files == 1 { "archivo" } else { "archivos" }));
        }
        if let Some(turns) = row.turns.filter(|turns| *turns > 0) {
            line.push_str(&format!(" · {turns} {}", if turns == 1 { "turno" } else { "turnos" }));
        }
        lines.push(line);
    }
    if lines.is_empty() {
        return None;
    }
    if report.more > 0 {
        lines.push(format!("y {} más", report.more));
    }
    Some(lines.join("\n"))
}

/// «3 min», «1 h», «2 h 5 min»; under a minute, «menos de 1 min».
fn ago(ms: u64) -> String {
    let minutes = ms / 60_000;
    match (minutes / 60, minutes % 60) {
        (0, 0) => "menos de 1 min".to_owned(),
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// Where the last look is kept: the settings file, or a slot of the test's thread.
mod store {
    #[cfg(test)]
    thread_local! {
        pub(super) static LAST: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
        pub(super) static ANSWER: std::cell::RefCell<Option<crate::away::AwayReport>> = const { std::cell::RefCell::new(None) };
    }

    pub(super) fn saved() -> Option<u64> {
        #[cfg(test)]
        return LAST.with(std::cell::Cell::get);
        #[cfg(not(test))]
        super::super::settings::saved_last_look()
    }

    pub(super) fn save(now: u64) {
        #[cfg(test)]
        LAST.with(|last| last.set(Some(now)));
        #[cfg(not(test))]
        let _ = super::super::settings::save_last_look(now);
    }
}

/// For tests: the last look as saved, and the report the observer will answer next.
#[cfg(test)]
pub(super) fn set_saved(last: Option<u64>) {
    store::LAST.with(|slot| slot.set(last));
}

#[cfg(test)]
pub(super) fn saved_for_tests() -> Option<u64> {
    store::LAST.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(super) fn answer_next(report: AwayReport) {
    store::ANSWER.with(|answer| *answer.borrow_mut() = Some(report));
}
