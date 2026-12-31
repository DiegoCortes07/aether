//! The state of the machines of the person as facts, for the board to draw (`tui::quota::fleet`).
//!
//! Merely opening Aether contacts nobody: `last` only reads what this PC keeps, and `ask` is for when the person is
//! looking at their machines. It only reads: nothing here starts, stops or changes a machine.
use super::{
    machines::{self, Machine, MachineTrust},
    remote::Transport,
    ssh,
    store::Store,
    vitals,
    vm::gcloud::inventory::Seen,
};
use crate::collector::now_ms;
use aether_run::usage::Usage;
use std::path::PathBuf;

#[cfg(test)]
mod tests;

/// Google is slower to ask than a machine and what it says changes less.
const GOOGLE_EVERY: u64 = 5 * 60_000;
/// The soonest it is asked again, when a machine is silent or the person has just come to look.
const GOOGLE_AGAIN: u64 = 60_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Power {
    On,
    /// On for Google, and silent for Aether.
    Deaf,
    /// On, at an address that is not the one Aether has.
    Moved,
    /// Between one state and another, in words.
    Changing(&'static str),
    /// Off, in words.
    Off(&'static str),
    /// Nobody can say it now.
    #[default]
    Unknown,
}

/// Why a machine that answers did not say how much it is using.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unmeasured {
    /// Its program is older than the measurement.
    Old,
    /// The same, in a VM of Google, which Aether can update.
    OldInCloud,
    /// It could not do it this time.
    Failed,
}

/// One machine: a VM, or another computer of the person. What nobody said is absent, never zero.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Gear {
    pub name: String,
    /// Aether uses it. The others are only the rest of the VMs of the same project.
    pub linked: bool,
    pub power: Power,
    /// Since when it is like that or, when that is unknown, the last time it answered.
    pub since_ms: Option<u64>,
    /// The type that was rented: `e2-standard-8`.
    pub kind: Option<String>,
    pub cpus: Option<u64>,
    pub memory_mib: Option<u64>,
    pub disk_mib: Option<u64>,
    /// The last time it measured itself, and when that was.
    pub usage: Option<(Usage, u64)>,
    /// It answered and did not measure itself.
    pub unmeasured: Option<Unmeasured>,
}

/// What was learned in one round.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Round {
    pub gears: Vec<Gear>,
    /// Google was asked and did not say it.
    pub refused: bool,
}

/// Google's last answer, for the machines it was asked about.
struct Heard { hosts: Vec<String>, at: u64, said: Result<Seen, String> }

/// Asks the machines round after round, and remembers what Google said in between.
pub(crate) struct Watcher { data: PathBuf, google: Option<Heard> }

impl Watcher {
    /// `data` is the folder of data of Aether.
    pub(crate) fn new(data: PathBuf) -> Self { Self { data, google: None } }

    /// What this PC keeps of each machine. It asks nobody.
    pub(crate) fn last(&self, now: u64) -> Round {
        let gears = self.registry().map(|(db, known)| vitals::last_gears(&db, &known, now)).unwrap_or_default();
        Round { gears, refused: false }
    }

    /// Asks every machine and, when it is due, Google. `came` is whether the person has just come to look. Takes as long
    /// as the slowest of them.
    pub(crate) fn ask(&mut self, came: bool) -> Round {
        if crate::offline::enabled() { return self.last(now_ms()); }
        self.ask_with(came, &now_ms, &ssh::request)
    }

    fn ask_with(&mut self, came: bool, clock: &dyn Fn() -> u64, request: &Transport<'_>) -> Round {
        let Some((db, known)) = self.registry() else { return Round::default() };
        let hosts: Vec<String> = known.iter().filter(|m| m.trust == MachineTrust::Google).map(|m| format!("{}:{}", m.host, m.port)).collect();
        // What it said of other machines says nothing of these.
        self.google = self.google.take().filter(|heard| heard.hosts == hosts);
        let start = clock();
        let age = self.google.as_ref().map(|heard| start.saturating_sub(heard.at));
        let due = |every: u64| age.is_none_or(|age| age >= every);
        let first = due(if came { GOOGLE_AGAIN } else { GOOGLE_EVERY }).then(|| vitals::ask(&db, &known));
        let answers = vitals::answers(&db, &known, request);
        let answered = |id: &str| answers.iter().find(|(name, _)| name == id).map(|(_, on)| on.is_some());
        let silent = known.iter().any(|m| m.trust == MachineTrust::Google && answered(&m.id) == Some(false));
        let asking = first.or_else(|| (silent && due(GOOGLE_AGAIN)).then(|| vitals::ask(&db, &known)));
        if let Some(said) = asking.and_then(vitals::Asking::answer) { self.google = Some(Heard { hosts, at: start, said }); }
        let google = self.google.as_ref().map(|heard| heard.said.clone());
        let (gears, refused) = vitals::gears(&db, &known, google, &answered, request, clock());
        Round { gears, refused }
    }

    /// The registry of Compute, if this PC has one: to look at the machines never makes it.
    fn registry(&self) -> Option<(Store, Vec<Machine>)> {
        if !self.data.join("compute").join("runs.db").is_file() { return None; }
        let db = Store::open(&self.data).ok()?;
        machines::initialize(&db.conn).ok()?;
        let known = machines::list(&db.conn).ok()?.into_iter().filter(|m| m.state != "removed").collect();
        Some((db, known))
    }
}
