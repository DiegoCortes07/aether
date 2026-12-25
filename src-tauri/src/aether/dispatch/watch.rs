//! When a mission's agent has finished, as far as its terminal tells. Missions run the interactive agent in the
//! ConPTY host (odd/tasks/aether-dispatch.md, L3), and an interactive agent usually never exits, so "finished" is:
//! the terminal exited or disappeared, or its session closed its turn and it stayed quiet, or it was quiet for so long
//! that waiting for more says nothing, or the hard lifetime cap passed. A first silence alone is a pause: an agent that
//! waits for a build or for its sub-agents is quiet too. Pure: snapshots go in, a verdict comes out.
use crate::assistant::{waits, SessionRow};
use crate::model::AgentEvent;
use crate::terminal::protocol::SessionInfo;

/// How many times `Settle::idle_ms` a silence lasts before it ends the watch by itself (10 min, 30 min and 2 h with the
/// default two minutes): with committed work and a clean tree, with nothing known, and with work left running.
const CALM: u64 = 5;
const STILL: u64 = 15;
const LEFT_RUNNING: u64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settle {
    /// Output this recent arms the inactivity watch, not evidence of agent work.
    pub active_ms: u64,
    /// Quiet this long after output is worth a look at why (`Quiet`), not proof of completion.
    pub idle_ms: u64,
    /// Give up watching after this long, whatever the agent does.
    pub max_ms: u64,
}

impl Default for Settle {
    fn default() -> Self { Settle { active_ms: 5_000, idle_ms: 120_000, max_ms: 24 * 60 * 60_000 } }
}

/// Why a terminal is quiet, as far as the events of its own session tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Quiet {
    /// Its session closed its turn and left nothing running.
    TurnOver,
    /// It closed its turn, but its sub-agents or background processes still work.
    LeftRunning,
    /// Its turn is open, or nothing is known of its session.
    Unknown,
}

impl Quiet {
    pub(super) fn of(row: Option<&SessionRow>, events: &[AgentEvent], now: u64) -> Self {
        let Some(row) = row else { return Quiet::Unknown };
        if waits::pending(events, &row.id, now).any() { return Quiet::LeftRunning; }
        if !row.open_tools.is_empty() || crate::aether::changes::in_turn(row) || matches!(row.state, "error" | "interrupted") { return Quiet::Unknown; }
        Quiet::TurnOver
    }

    /// Whether a silence of `idle_ms` ends the watch. `calm` (committed work and a clean tree) is asked only when it decides.
    pub(super) fn settles(self, idle_ms: u64, settle: Settle, calm: impl FnOnce() -> bool) -> Option<Settled> {
        let past = |times: u64| idle_ms >= settle.idle_ms.saturating_mul(times);
        match self {
            Quiet::TurnOver => past(1).then_some(Settled::TurnOver),
            Quiet::LeftRunning => past(LEFT_RUNNING).then_some(Settled::Idle),
            Quiet::Unknown => (past(STILL) || past(CALM) && calm()).then_some(Settled::Idle),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settled {
    Exited(Option<i64>),
    Gone,
    /// Its session closed its turn and it stayed quiet: what it was asked for is not proved by it.
    TurnOver,
    Idle,
    TimedOut,
}

impl Settled {
    pub fn describe(&self) -> String {
        match self {
            Settled::Exited(Some(code)) => format!("el agente terminó (código {code})"),
            Settled::Exited(None) => "el agente terminó".to_owned(),
            Settled::Gone => "la terminal del agente se cerró".to_owned(),
            Settled::TurnOver => "el agente cerró su turno".to_owned(),
            Settled::Idle => "el agente lleva un buen rato en silencio sin cerrar su turno".to_owned(),
            Settled::TimedOut => "dejé de vigilarla al llegar al tiempo máximo; su agente puede seguir trabajando".to_owned(),
        }
    }
}

pub(in crate::aether) const STOPPED_BY_USER: &str = "la detuviste tú";
pub(super) const HALTED: &str = "vigilancia detenida por «parar todo»";
/// How a watch that reached its time was told before: saved missions still say it.
const TIMED_OUT_BEFORE: &str = "se alcanzó el tiempo máximo de vigilancia";
pub(super) const LOST: &str = "vigilancia interrumpida: sin conexión con las terminales";

/// Whether a mission's bad end says nothing of its work: the user stopped its agent, or only its watch ended.
pub(in crate::aether) fn inconclusive(why: &str) -> bool {
    why.starts_with(STOPPED_BY_USER) || why == HALTED || why == LOST || why == TIMED_OUT_BEFORE || why == Settled::TimedOut.describe()
}

pub(super) fn describe_user_stop(verdict: Option<&Settled>) -> String {
    match verdict {
        Some(Settled::Exited(Some(code))) => format!("{STOPPED_BY_USER} (la terminal terminó con código {code})"),
        _ => STOPPED_BY_USER.to_owned(),
    }
}

#[derive(Debug, Clone)]
pub struct Watch { started_ms: u64, settle: Settle, worked: bool }

impl Watch {
    pub fn new(started_ms: u64, settle: Settle) -> Self { Watch { started_ms, settle, worked: false } }

    /// Forget the work seen so far: quiet counts again only after new output (the agent was waiting at a question).
    pub fn rearm(&mut self) { self.worked = false; }

    /// One look at the terminal (`None` = it is no longer listed). `Some` once the mission has settled.
    pub fn observe(&mut self, session: Option<&SessionInfo>, now_ms: u64) -> Option<Settled> {
        let Some(s) = session else { return Some(Settled::Gone) };
        if !s.alive { return Some(Settled::Exited(s.exit_code)); }
        if now_ms.saturating_sub(self.started_ms) > self.settle.max_ms { return Some(Settled::TimedOut); }
        // Quiet means the program said so: a host that does not report idle time never settles by silence.
        let idle = s.idle_ms?;
        if idle < self.settle.active_ms { self.worked = true; }
        (self.worked && idle >= self.settle.idle_ms).then_some(Settled::Idle)
    }
}
