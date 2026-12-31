//! «Equipos»: the other thing the corner of the quotas can show, the state of every machine of the person: this PC, the
//! VMs of Compute and the ones of the same Google project that Aether does not use. Each machine is a card with its
//! state, its processor along time, its memory and its disk; every interface draws it in its own way, as it does with
//! the quotas (`view`, `designs`).
//!
//! It is chosen by hand (F8, a click on its name, `/cuotas equipos`) and never saved: Aether always opens with the
//! quotas, so opening it contacts no machine. Reading the board is what asks (`Watch::fleet`): while nobody looks, the
//! corner is not on the screen or the person has not touched Aether for `REST`, the two threads sleep. They only read:
//! nothing here starts, stops or changes a machine, and asking one does not put off the time at which it stops by itself.
//!
//! A machine is never better than what was heard of it: until it answers in this visit it is «consultando», an old
//! measurement is drawn faint with its age, and what nobody measured has no bar.
use super::{local_clock, theme};
use crate::aether::compute::fleet::{Gear, Power, Round, Unmeasured, Watcher};
use crate::collector::now_ms;
use aether_run::usage::Usage;
use aether_worktrees::resources::{Host, Meter};
use ratatui::style::Color;
use std::path::PathBuf;
#[cfg(not(test))]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

#[cfg(test)]
pub(in crate::tui) mod tests;
mod view;

pub(in crate::tui) use view::{hint, tab_at, tabs};

pub(in crate::tui) const TITLE: &str = "Equipos";

const MINUTE: u64 = 60_000;
/// Without a key or a click for this long, nobody is asked.
const REST: u64 = 30 * MINUTE;
/// A measurement up to this old is of now.
const FRESH: u64 = 2 * MINUTE;
/// A machine that stops by itself this soon says it louder.
const SOON: u64 = 15 * MINUTE;
/// The board is read several times a second: after this long without that, nobody is looking.
const LOOKING: Duration = Duration::from_secs(10);
/// Readings of the processor kept to draw it along time.
const TRACE: usize = 48;
/// Machines Aether does not use that are named one by one.
const OTHERS: usize = 4;

// ---- which of the two the corner shows ------------------------------------------------------------------------------

/// Whether the corner shows the machines, and whether the corner is on the screen at all.
#[cfg(not(test))]
static FLAGS: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(true)];

// Per test thread, so no test sees another one's choice.
#[cfg(test)]
thread_local! {
    static FLAGS: [std::cell::Cell<bool>; 2] = const { [std::cell::Cell::new(false), std::cell::Cell::new(true)] };
}

const SHOWING: usize = 0;
const ON_SCREEN: usize = 1;

fn flag(which: usize) -> bool {
    #[cfg(test)]
    return FLAGS.with(|flags| flags[which].get());
    #[cfg(not(test))]
    return FLAGS[which].load(Ordering::Relaxed);
}

fn set(which: usize, on: bool) {
    #[cfg(test)]
    FLAGS.with(|flags| flags[which].set(on));
    #[cfg(not(test))]
    FLAGS[which].store(on, Ordering::Relaxed);
}

/// Whether the corner shows the machines instead of the quotas.
pub(in crate::tui) fn showing() -> bool { flag(SHOWING) }

pub(in crate::tui) fn show(machines: bool) { set(SHOWING, machines) }

/// Whether the screen has the corner at all. The loop says it before it reads the board.
pub(in crate::tui) fn on_screen(shown: bool) { set(ON_SCREEN, shown) }

pub(super) fn hidden() -> bool { !flag(ON_SCREEN) }

/// When the person last touched Aether. Zero before the first time.
static TOUCHED: AtomicU64 = AtomicU64::new(0);

pub(in crate::tui) fn touch(now: u64) {
    TOUCHED.store(now, Ordering::Relaxed);
}

// ---- who asks -------------------------------------------------------------------------------------------------------

/// Where the machines are asked. Tests put their own.
trait Source: Send + 'static {
    /// What this PC keeps, without asking.
    fn kept(&mut self) -> Round;
    fn ask(&mut self, came: bool) -> Round;
}

impl Source for Watcher {
    fn kept(&mut self) -> Round { self.last(now_ms()) }
    fn ask(&mut self, came: bool) -> Round { Watcher::ask(self, came) }
}

/// How long after one round comes the next.
#[derive(Clone, Copy)]
struct Pace {
    here: Duration,
    machines: Duration,
    /// When no machine is on.
    quiet: Duration,
    /// When the person has just come back to look.
    again: Duration,
}

const PACE: Pace = Pace { here: Duration::from_secs(2), machines: Duration::from_secs(20), quiet: Duration::from_secs(60), again: Duration::from_secs(5) };

/// Reads this PC and asks the machines while somebody looks at them, on two threads that are never joined: they own what
/// they use, write nothing on screen, and end when the `Watch` is dropped, after the question in flight if there is one.
pub(in crate::tui) struct Watch(Arc<Shared>);

#[derive(Default)]
struct Shared { known: Mutex<Known>, wake: Condvar }

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Known> { self.known.lock().unwrap_or_else(PoisonError::into_inner) }

    /// Sleeps until somebody looks and it is time for another round: `every` after the `last` one, or `again` if they
    /// have come since the visit `seen`. Says which visit it is, or `None` when there will be no more.
    fn next(&self, seen: u64, last: Option<Instant>, again: Duration, every: Duration) -> Option<u64> {
        let mut known = self.lock();
        loop {
            if known.ended { return None; }
            let pause = if known.visit == seen { every } else { again };
            let left = last.map_or(Duration::ZERO, |last| pause.saturating_sub(last.elapsed()));
            known = if !known.looking() {
                self.wake.wait(known).unwrap_or_else(PoisonError::into_inner)
            } else if left.is_zero() {
                return Some(known.visit);
            } else {
                self.wake.wait_timeout(known, left).unwrap_or_else(PoisonError::into_inner).0
            };
        }
    }
}

impl Watch {
    /// This PC and the machines of the registry of Compute in `data`, the folder of data of Aether.
    pub(in crate::tui) fn system(data: PathBuf) -> Self {
        let (mut meter, volume) = (Meter::default(), data.clone());
        let read = move |came: bool| {
            // The processor is read between two moments: after a pause the first one is taken anew.
            if came {
                meter.read(&volume);
                std::thread::sleep(Duration::from_millis(300));
            }
            meter.read(&volume)
        };
        Self::start(PACE, read, Watcher::new(data))
    }

    fn start(pace: Pace, mut read: impl FnMut(bool) -> Host + Send + 'static, mut source: impl Source) -> Self {
        let shared = Arc::new(Shared::default());
        let here = shared.clone();
        let _ = std::thread::Builder::new().name("aether-fleet-here".into()).spawn(move || {
            let (mut seen, mut last) = (0, None);
            while let Some(visit) = here.next(seen, last, Duration::ZERO, pace.here) {
                let host = read(visit != seen);
                here.lock().measured(host);
                (seen, last) = (visit, Some(Instant::now()));
            }
        });
        let machines = shared.clone();
        let _ = std::thread::Builder::new().name("aether-fleet".into()).spawn(move || {
            let (mut seen, mut last, mut every) = (0, None, pace.machines);
            while let Some(visit) = machines.next(seen, last, pace.again, every) {
                // What was kept shows at once, while the machines answer.
                if last.is_none() {
                    let kept = source.kept();
                    machines.lock().round = Some(kept);
                }
                let round = source.ask(visit != seen);
                every = if round.gears.iter().any(|gear| gear.linked && gear.power == Power::On) { pace.machines } else { pace.quiet };
                machines.lock().heard(round, visit);
                (seen, last) = (visit, Some(Instant::now()));
            }
        });
        Self(shared)
    }

    /// What the board shows now. To read it is to look at it, and it never waits for anybody.
    pub(in crate::tui) fn fleet(&self) -> Fleet {
        let (now, touched) = (now_ms(), TOUCHED.load(Ordering::Relaxed));
        let gone = touched != 0 && now.saturating_sub(touched) > REST;
        self.look(now, gone || hidden())
    }

    fn look(&self, now: u64, away: bool) -> Fleet {
        let mut known = self.0.lock();
        if !away {
            if !known.looking() {
                // What happened in between is unknown: no line joins the two moments.
                known.visit += 1;
                known.trace.clear();
                known.traces.clear();
                self.0.wake.notify_all();
            }
            known.looked = Some(Instant::now());
        }
        known.fleet(now, away)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.lock().ended = true;
        self.0.wake.notify_all();
    }
}

#[derive(Default)]
struct Known {
    ended: bool,
    /// When the board was last read, and how many times somebody came to look after nobody did.
    looked: Option<Instant>,
    visit: u64,
    here: Option<Host>,
    trace: Vec<u8>,
    round: Option<Round>,
    /// The visit in which `round` was heard.
    heard: u64,
    traces: Vec<(String, Vec<u8>)>,
}

impl Known {
    fn looking(&self) -> bool { self.looked.is_some_and(|at| at.elapsed() < LOOKING) }

    fn measured(&mut self, host: Host) {
        if let Some(cpu) = host.cpu { follow(&mut self.trace, cpu); }
        self.here = Some(host);
    }

    fn heard(&mut self, round: Round, visit: u64) {
        self.traces.retain(|(name, _)| round.gears.iter().any(|gear| gear.name == *name));
        for gear in round.gears.iter().filter(|gear| gear.power == Power::On && gear.unmeasured.is_none()) {
            let Some(cpu) = gear.usage.as_ref().and_then(|(usage, _)| usage.cpu_percent) else { continue };
            match self.traces.iter_mut().find(|(name, _)| *name == gear.name) {
                Some((_, trace)) => follow(trace, cpu),
                None => self.traces.push((gear.name.clone(), vec![percent(cpu)])),
            }
        }
        (self.round, self.heard) = (Some(round), visit);
    }

    fn fleet(&self, now: u64, away: bool) -> Fleet {
        let stage = if away { Stage::Paused } else if self.heard == self.visit { Stage::Told } else { Stage::Asking };
        let gears = self.round.as_ref().map(|round| round.gears.as_slice()).unwrap_or_default();
        let (linked, others): (Vec<&Gear>, Vec<&Gear>) = gears.iter().partition(|gear| gear.linked);
        let trace = |gear: &Gear| self.traces.iter().find(|(name, _)| *name == gear.name).map(|(_, trace)| trace.as_slice()).unwrap_or_default();
        let mut cards = vec![here(self.here.as_ref(), &self.trace)];
        cards.extend(linked.iter().map(|&gear| card(gear, trace(gear), stage, now)));
        let mut notes = Vec::new();
        if away {
            notes.push("En pausa: pulsa una tecla para volver a preguntar".to_owned());
        } else if linked.is_empty() {
            notes.push(if stage == Stage::Told { "Sin máquinas vinculadas. Pide «prepara la máquina de la nube»" } else { "Buscando tus máquinas…" }.to_owned());
        } else if stage == Stage::Told && self.round.as_ref().is_some_and(|round| round.refused) && linked.iter().any(|gear| gear.power == Power::Unknown) {
            // Who answers is on whatever Google says: only the others are left without a state.
            notes.push("Google no respondió: mira /nube".to_owned());
        }
        let more = others.len().saturating_sub(OTHERS);
        if more > 0 { notes.insert(0, format!("y {more} más sin vincular: /nube")); }
        Fleet { cards, others: others.into_iter().take(OTHERS).map(|gear| card(gear, &[], stage, now)).collect(), notes }
    }
}

fn percent(value: u64) -> u8 { value.min(100) as u8 }

fn follow(trace: &mut Vec<u8>, value: u64) {
    if trace.len() >= TRACE { trace.remove(0); }
    trace.push(percent(value));
}

// ---- what the board draws -------------------------------------------------------------------------------------------

/// The machines, ready to be drawn at any size. Plain data that changes only when something on screen does: the tick
/// compares it to decide whether to redraw.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::tui) struct Fleet {
    /// This PC first, then the machines that Aether uses.
    pub(in crate::tui) cards: Vec<Card>,
    /// The other VMs of the same Google project.
    others: Vec<Card>,
    notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) struct Card {
    pub(in crate::tui) icon: &'static str,
    pub(in crate::tui) name: String,
    pub(in crate::tui) sign: Sign,
    /// Its state in a word or two.
    pub(in crate::tui) said: String,
    /// The processor in use, from 0 to 100, and how it was before, the last one at the end.
    pub(in crate::tui) cpu: Option<u8>,
    trace: Vec<u8>,
    pub(in crate::tui) memory: Option<Part>,
    pub(in crate::tui) disk: Option<Part>,
    /// The measurements are of now.
    pub(in crate::tui) live: bool,
    /// What it has, piece by piece, without what the bars already say.
    spec: Vec<String>,
    /// What else there is to know, and whether it asks for something.
    foot: Vec<(String, bool)>,
}

/// How much of something is in use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) struct Part {
    pub(in crate::tui) used: u8,
    /// «6,1/31 GB».
    text: String,
}

/// What a machine is doing, as a mark and a colour. The word always goes with them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::tui) enum Sign { On, Off, Changing, Trouble, Asking, Unknown }

impl Sign {
    pub(in crate::tui) fn mark(self) -> &'static str {
        match self {
            Sign::On => "●",
            Sign::Off => "○",
            Sign::Changing => "◐",
            Sign::Trouble => "◆",
            Sign::Asking => "◌",
            Sign::Unknown => "◇",
        }
    }

    fn colour(self) -> Color {
        match self {
            Sign::On => theme::EMERALD,
            Sign::Changing | Sign::Trouble => theme::AMBER,
            Sign::Asking => theme::CYAN,
            Sign::Off | Sign::Unknown => theme::MUTED,
        }
    }

    /// The same in the theme in use, for a scene.
    pub(in crate::tui) fn fill(self) -> Color {
        let tones = theme::tones();
        match self {
            Sign::On => tones.fills.ok,
            Sign::Changing | Sign::Trouble => tones.fills.warn,
            Sign::Asking => tones.fills.accent,
            Sign::Off | Sign::Unknown => tones.mute,
        }
    }
}

/// How full something is: what is in use, unlike a quota, which says what is left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::tui) enum Load { Calm, High, Full }

pub(in crate::tui) fn load(used: u8) -> Load {
    match used {
        90.. => Load::Full,
        75.. => Load::High,
        _ => Load::Calm,
    }
}

/// Whether the machines answered in this visit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage { Asking, Told, Paused }

/// This PC measures itself: it is on, and nobody has to be asked.
fn here(host: Option<&Host>, trace: &[u8]) -> Card {
    let system = match std::env::consts::OS { "windows" => "Windows", "linux" => "Linux", "macos" => "macOS", other => other };
    // The board is drawn several times a second, and this does not change while Aether is open.
    static CPUS: OnceLock<Option<usize>> = OnceLock::new();
    let threads = CPUS.get_or_init(|| std::thread::available_parallelism().ok().map(usize::from)).map(|n| format!("{n} CPU"));
    let empty = Host::default();
    let host = host.unwrap_or(&empty);
    Card {
        icon: "▣", name: "Este PC".into(), sign: Sign::On, said: "encendido".into(),
        cpu: host.cpu.map(percent), trace: trace.to_vec(),
        memory: part(host.memory_free_mb, host.memory_mb), disk: part(host.disk_free_mb, host.disk_mb), live: true,
        spec: [Some(system.to_owned()), threads].into_iter().flatten().collect(), foot: Vec::new(),
    }
}

fn card(gear: &Gear, trace: &[u8], stage: Stage, now: u64) -> Card {
    let (sign, said) = match (stage, gear.power) {
        (Stage::Asking, _) => (Sign::Asking, "consultando"),
        (Stage::Paused, _) => (Sign::Unknown, "en pausa"),
        (Stage::Told, Power::On) => (Sign::On, "encendida"),
        (Stage::Told, Power::Deaf) => (Sign::Trouble, "no contesta"),
        (Stage::Told, Power::Moved) => (Sign::Trouble, "otra dirección"),
        (Stage::Told, Power::Changing(word)) => (Sign::Changing, word),
        (Stage::Told, Power::Off(word)) => (Sign::Off, word),
        (Stage::Told, Power::Unknown) => (Sign::Unknown, "sin respuesta"),
    };
    // Off, it uses nothing: the last measurement would read as if it did.
    let off = stage == Stage::Told && matches!(gear.power, Power::Off(_));
    let usage: Option<(&Usage, u64)> = gear.usage.as_ref().filter(|_| !off).map(|(usage, at)| (usage, now.saturating_sub(*at)));
    let measured = usage.map(|(usage, _)| usage);
    let live = sign == Sign::On && usage.is_some_and(|(_, age)| age < FRESH);
    let memory = measured.and_then(|usage| part(usage.memory_free_mib, usage.memory_mib));
    let disk = measured.and_then(|usage| part(usage.disk_free_mib, usage.disk_mib));
    let system = gear.usage.as_ref().and_then(|(usage, _)| usage.os.clone());
    let spec = [
        gear.kind.clone(),
        gear.cpus.map(|n| format!("{n} vCPU")),
        gear.memory_mib.filter(|_| memory.is_none()).map(|mib| format!("{} GB de RAM", gb(mib))),
        gear.disk_mib.filter(|_| disk.is_none()).map(|mib| format!("disco de {} GB", gb(mib))),
        system,
    ].into_iter().flatten().collect();
    let mut foot = Vec::new();
    if stage == Stage::Told { foot.extend(told(gear, now)); }
    if let Some((_, age)) = usage.filter(|_| !live && (measured.is_some_and(|usage| usage.cpu_percent.is_some()) || memory.is_some() || disk.is_some())) {
        foot.push((format!("medido hace {}", ago(age)), false));
    }
    Card { icon: "▤", name: gear.name.clone(), sign, said: said.to_owned(), cpu: measured.and_then(|usage| usage.cpu_percent).map(percent),
        trace: if live { trace.to_vec() } else { Vec::new() }, memory, disk, live, spec, foot }
}

/// Since when a machine is like that, when it will stop and what the person can do about it.
fn told(gear: &Gear, now: u64) -> Vec<(String, bool)> {
    let since = |word: &str| gear.since_ms.map(|at| (format!("{word} hace {}", ago(now.saturating_sub(at))), false));
    let mut foot: Vec<(String, bool)> = match gear.power {
        Power::On | Power::Off(_) => since("desde"),
        Power::Deaf => Some(("encendida, pero no contesta a Aether".to_owned(), true)),
        Power::Moved => Some(("pide «prepara la máquina de la nube»".to_owned(), true)),
        Power::Changing(_) => None,
        Power::Unknown => since("contestó").or_else(|| Some(("nunca contestó".to_owned(), false))),
    }.into_iter().collect();
    if gear.power != Power::On { return foot; }
    let stops = gear.usage.as_ref().filter(|_| gear.unmeasured.is_none()).and_then(|(usage, _)| usage.stops_ms).filter(|at| *at > now);
    if let Some((at, (_, hour, minute))) = stops.and_then(|at| Some((at, local_clock(at)?))) {
        foot.push((format!("se apaga a las {hour:02}:{minute:02}"), at - now < SOON));
    }
    foot.extend(gear.unmeasured.map(|why| match why {
        Unmeasured::OldInCloud => ("para ver su uso, pide «actualiza la VM»".to_owned(), true),
        Unmeasured::Old => ("para ver su uso, ejecuta otra vez su instalador".to_owned(), true),
        Unmeasured::Failed => ("no pudo medirse ahora".to_owned(), false),
    }));
    foot
}

fn part(free: Option<u64>, whole: Option<u64>) -> Option<Part> {
    let (free, whole) = (free?, whole.filter(|whole| *whole > 0)?);
    let used = whole.checked_sub(free)?;
    let share = (u128::from(used) * 100 + u128::from(whole) / 2) / u128::from(whole);
    Some(Part { used: percent(share as u64), text: format!("{}/{} GB", gb(used), gb(whole)) })
}

/// «6,1», «31»: a decimal only under ten, where it matters.
fn gb(mib: u64) -> String {
    let tenths = mib.saturating_mul(10).saturating_add(512) / 1024;
    match tenths {
        ..100 if tenths % 10 > 0 => format!("{},{}", tenths / 10, tenths % 10),
        ..100 => (tenths / 10).to_string(),
        _ => (mib.saturating_add(512) / 1024).to_string(),
    }
}

/// An age in its largest unit.
fn ago(ms: u64) -> String {
    let (minutes, hours) = (ms / MINUTE, ms / (60 * MINUTE));
    match hours {
        0 if minutes == 0 => "un momento".into(),
        0 => format!("{minutes} min"),
        1..48 => format!("{hours} h"),
        _ => format!("{} días", hours / 24),
    }
}
