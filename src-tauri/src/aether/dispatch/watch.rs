//! When a mission's agent has finished, as far as its terminal tells. Missions run the interactive agent in the
//! ConPTY host (odd/tasks/aether-dispatch.md, L3), and an interactive agent usually never exits, so "finished" is:
//! the terminal exited or disappeared, or it went quiet for a while after it was seen working, or the hard lifetime
//! cap passed. Pure: snapshots of the terminal go in, a verdict comes out.
use crate::terminal::protocol::SessionInfo;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settle {
    /// Output this recent arms the inactivity watch, not evidence of agent work.
    pub active_ms: u64,
    /// Quiet this long after output ends observation, not proof of completion.
    pub idle_ms: u64,
    /// Give up watching after this long, whatever the agent does.
    pub max_ms: u64,
}

impl Default for Settle {
    fn default() -> Self { Settle { active_ms: 5_000, idle_ms: 120_000, max_ms: 4 * 60 * 60_000 } }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settled {
    Exited(Option<i64>),
    Gone,
    Idle,
    TimedOut,
}

impl Settled {
    pub fn describe(&self) -> String {
        match self {
            Settled::Exited(Some(code)) => format!("el agente terminó (código {code})"),
            Settled::Exited(None) => "el agente terminó".to_owned(),
            Settled::Gone => "la terminal del agente se cerró".to_owned(),
            Settled::Idle => "la terminal está en silencio tras emitir salida; no confirma trabajo ni tarea completada".to_owned(),
            Settled::TimedOut => "se alcanzó el tiempo máximo de vigilancia".to_owned(),
        }
    }
}

pub(in crate::aether) const STOPPED_BY_USER: &str = "la detuviste tú";
pub(super) const HALTED: &str = "vigilancia detenida por «parar todo»";
pub(super) const LOST: &str = "vigilancia interrumpida: sin conexión con las terminales";

/// Whether a mission's bad end says nothing of its work: the user stopped its agent, or only its watch ended.
pub(in crate::aether) fn inconclusive(why: &str) -> bool {
    why.starts_with(STOPPED_BY_USER) || why == HALTED || why == LOST || why == Settled::TimedOut.describe()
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
