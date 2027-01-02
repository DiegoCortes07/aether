//! An interactive agent may close a turn without exiting. Only a real exit or
//! a closed, quiet turn is a result. Idle is a provisional notice; TimedOut
//! bounds observation, not the work. Pure: snapshots go in, a verdict comes out.
use crate::assistant::{waits, SessionRow};
use crate::model::{AgentEvent, Kind};
use crate::terminal::protocol::SessionInfo;

/// How many times `Settle::idle_ms` a silence lasts before it is worth reporting (10 min, 30 min and 2 h with the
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
    pub(super) fn of(row: Option<&SessionRow>, events: &[AgentEvent], since: u64, now: u64) -> Self {
        let Some(row) = row else { return Quiet::Unknown };
        if waits::pending(events, &row.id, now).any() { return Quiet::LeftRunning; }
        if !row.open_tools.is_empty() || crate::aether::changes::in_turn(row) || matches!(row.state, "error" | "interrupted") { return Quiet::Unknown; }
        if !events.iter().any(|e| e.session_id == row.id && e.ts >= since && e.kind == Kind::TurnEnd && e.actor_id.is_none()) {
            return Quiet::Unknown;
        }
        Quiet::TurnOver
    }

    /// Same as [`Quiet::of`], promoting an unlinked or `TurnEnd`-less session to `Quiet::TurnOver` when its visible
    /// terminal screen explicitly shows a final closing declaration above an idle composer (and no open tool/error).
    pub(super) fn of_with_screen(
        row: Option<&SessionRow>,
        events: &[AgentEvent],
        since: u64,
        now: u64,
        screen_done: bool,
    ) -> Self {
        let base = Self::of(row, events, since, now);
        if base == Quiet::Unknown
            && screen_done
            && row.is_none_or(|r| r.open_tools.is_empty() && !matches!(r.state, "error" | "interrupted"))
        {
            return Quiet::TurnOver;
        }
        base
    }

    /// Whether a silence of `idle_ms` merits a notice. `calm` (committed work and a clean tree) is asked only when it decides.
    pub(super) fn settles(self, idle_ms: u64, settle: Settle, calm: impl FnOnce() -> bool) -> Option<Settled> {
        let past = |times: u64| idle_ms >= settle.idle_ms.saturating_mul(times);
        match self {
            Quiet::TurnOver => past(1).then_some(Settled::TurnOver),
            Quiet::LeftRunning => past(LEFT_RUNNING).then_some(Settled::Idle),
            Quiet::Unknown => (past(STILL) || past(CALM) && calm()).then_some(Settled::Idle),
        }
    }
}

/// An older closed turn may be visible while the mirror is still catching up
/// with a later prompt. A local event store has no transport to wait for.
pub(in crate::aether) fn current(progress: Option<crate::store::MirrorProgress>, now: u64) -> bool {
    progress.is_none_or(|p| p.live && p.behind == 0
        && p.last_ok_ms.is_some_and(|at| now.saturating_sub(at) <= crate::store::MIRROR_STALE_MS))
}

pub(super) fn resumed(events: &[AgentEvent], linked: &str, after: u64) -> bool {
    events.iter().any(|e| e.session_id == linked && e.ts > after && e.actor_id.is_none()
        && matches!(e.kind, Kind::Prompt | Kind::ToolStart | Kind::ModelCall | Kind::PermissionRequest))
}

/// A clean Git tree cannot override the root agent's own closing declaration.
pub(super) fn declined(events: &[AgentEvent], linked: &str, since: u64) -> bool {
    events.iter().filter(|e| e.session_id == linked && e.ts >= since && e.actor_id.is_none() && e.kind == Kind::Message)
        .max_by_key(|e| e.ts).is_some_and(|e| e.declares_not_ready().is_some())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settled {
    Exited(Option<i64>),
    /// The linked root explicitly aborted its turn after this watch began.
    Interrupted(Option<i64>),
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
            Settled::Interrupted(code) => format!("{INTERRUPTED} (código de salida {})", code.map_or_else(|| "desconocido".to_owned(), |c| c.to_string())),
            Settled::TurnOver => "el agente cerró su turno".to_owned(),
            Settled::Idle => "el agente lleva un buen rato en silencio; aún no puedo confirmar el resultado".to_owned(),
            Settled::TimedOut => "dejé de vigilarla al llegar al tiempo máximo; su agente puede seguir trabajando".to_owned(),
        }
    }
}

pub(in crate::aether) const STOPPED_BY_USER: &str = "la detuviste tú";
pub(in crate::aether) const INTERRUPTED: &str = "el agente interrumpió su turno antes de terminar (turn aborted)";
pub(super) const HALTED: &str = "vigilancia detenida por «parar todo»";
/// How a watch that reached its time was told before: saved missions still say it.
const TIMED_OUT_BEFORE: &str = "se alcanzó el tiempo máximo de vigilancia";
pub(super) const LOST: &str = "vigilancia interrumpida: sin conexión con las terminales";

/// Whether a mission's bad end says nothing of its work: the user stopped its agent, or only its watch ended.
pub(in crate::aether) fn inconclusive(why: &str) -> bool {
    why.starts_with(STOPPED_BY_USER) || why == HALTED || why == LOST || why == TIMED_OUT_BEFORE || why == Settled::TimedOut.describe()
}

/// The latest meaningful, post-start event from a linked root is an explicit aborted turn.
/// Child, metadata and session-close records cannot establish that the root stopped mid-turn.
pub(in crate::aether) fn interrupted_root_turn(events: &[crate::model::AgentEvent], linked: &str, started_ms: u64) -> bool {
    use crate::model::Kind;
    if linked.is_empty() { return false; }
    events.iter().filter(|event| event.session_id == linked && event.ts > started_ms
        && event.parent_session_id.is_none() && event.actor.is_none() && event.actor_id.is_none()
        && !matches!(event.kind, Kind::Observation | Kind::SessionStart | Kind::SessionEnd)
        && !event.id.ends_with(":meta") && !crate::assistant::pi_metadata(event))
        .max_by_key(|event| event.ts)
        .is_some_and(|event| event.kind == Kind::TurnEnd && event.detail.as_deref() == Some(crate::model::TURN_ABORTED))
}

pub(super) fn exit_verdict(events: &[crate::model::AgentEvent], linked: Option<&str>, started_ms: u64, code: Option<i64>) -> Settled {
    if linked.is_some_and(|id| interrupted_root_turn(events, id, started_ms)) { Settled::Interrupted(code) }
    else { Settled::Exited(code) }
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

    /// A linked prompt can arrive between two samples of a quiet terminal.
    pub(super) fn saw_work(&mut self) { self.worked = true; }

    /// A missed host probe can look exactly like a successful empty listing. Even several
    /// misses cannot prove an exit. Preserve the watch (including the deadline) across gaps.
    pub fn observe(&mut self, session: Option<&SessionInfo>, now_ms: u64) -> Option<Settled> {
        if let Some(s) = session.filter(|s| !s.alive) { return Some(Settled::Exited(s.exit_code)); }
        if now_ms.saturating_sub(self.started_ms) > self.settle.max_ms { return Some(Settled::TimedOut); }
        // Quiet means the program said so: a host that does not report idle time never settles by silence.
        let idle = session?.idle_ms?;
        if idle < self.settle.active_ms { self.worked = true; }
        (self.worked && idle >= self.settle.idle_ms).then_some(Settled::Idle)
    }
}
