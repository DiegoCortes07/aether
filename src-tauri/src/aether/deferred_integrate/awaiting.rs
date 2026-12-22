//! Who still works on what a deferred integration waits for, as far as it can be seen. The watch of a mission ends at
//! its first long silence and dies with the run that launched it, and an agent may be silent through a long command or
//! wait for one it left in the background. So a branch is finished when nothing says otherwise any more: no terminal
//! or session at work in its worktree, nobody waiting for the user, nothing left running and nothing uncommitted.
use super::{DeferredIntegration, Expected};
use crate::aether::changes::{in_turn, working};
use crate::aether::direct::mission::{inside, live_in};
use crate::aether::dispatch::tools::{host_waiting, Mission};
use crate::aether::dispatch::watch;
use crate::aether::Aether;
use crate::assistant::actions::Terminals;
use crate::assistant::waits::{self, Waits};
use crate::assistant::{self, clean, redact, SessionRow, LIVE_WINDOW_MS};
use crate::model::{AgentEvent, Kind};
use crate::terminal::console::PROGRAM_SHELL;
use crate::terminal::protocol::SessionInfo;
use aether_worktrees::status;
use std::sync::Arc;
use std::time::Duration;

/// A terminal host that did not answer is asked again this many times, this far apart.
const RETRIES: usize = 3;
const RETRY_GAP: Duration = Duration::from_millis(500);
/// Silences, each as long as the one that ends a mission's watch, before the user hears what a batch waits for.
const LONG_SILENCES: u64 = 5;

/// Somebody a batch still waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Holding {
    name: String,
    why: Why,
    quiet_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Why {
    Working,
    /// No agent does, but a console that is open there keeps writing.
    Console,
    /// The terminals cannot be read now.
    Unseen,
    /// At a question only the user can answer.
    Asking,
    /// Its turn was cut short since the batch was asked for: `error` (a usage limit, say) or `interrupted` by the user.
    Cut(&'static str),
    /// Its turn ended with sub-agents or background processes still running.
    Left(Waits),
    /// Quiet, with changes it has not committed.
    Uncommitted(usize),
    /// Quiet, in the middle of a merge or the like.
    Halfway(&'static str),
}

fn uncommitted(n: usize) -> String { if n == 1 { "1 cambio sin commitear".into() } else { format!("{n} cambios sin commitear") } }

impl Holding {
    /// `x`, or `x (3 cambios sin commitear)` when it is more than working.
    pub(super) fn label(&self) -> String {
        let why = match &self.why {
            Why::Working => return self.name.clone(),
            Why::Console => "una consola sigue activa ahí".to_owned(),
            Why::Unseen => "no veo su terminal".to_owned(),
            Why::Asking => "te espera en su terminal".to_owned(),
            Why::Cut(_) => "se detuvo sin terminar".to_owned(),
            Why::Left(waits) => waits.words(),
            Why::Uncommitted(n) => uncommitted(*n),
            Why::Halfway(operation) => format!("{operation} a medias"),
        };
        format!("{} ({why})", self.name)
    }

    /// What the user hears without asking, with the key that keeps it from being said twice: a question and an error at
    /// once, the rest after a silence of `long_ms` (a wait, for a console).
    fn notice(&self, long_ms: u64) -> Option<(String, String)> {
        let minutes = self.quiet_ms / 60_000;
        let quiet = format!("su agente lleva {minutes} min en silencio");
        let (kind, said) = match &self.why {
            Why::Working => return None,
            Why::Asking => ("asking", "su agente te hizo una pregunta en su terminal".to_owned()),
            Why::Cut("error") => ("cut", "su agente se detuvo por un error, sin terminar. Dile que siga o cancela la integración".to_owned()),
            _ if self.quiet_ms < long_ms => return None,
            Why::Console => ("console", "una consola abierta en su worktree sigue activa. Ciérrala o cancela la integración".to_owned()),
            // The same for all of them, so it is said once.
            Why::Unseen => return Some(("unseen".into(), format!("llevo {minutes} min sin poder leer las terminales y sigo esperando."))),
            Why::Cut(_) => ("cut", format!("{quiet}, interrumpido sin terminar. Dile que siga o cancela la integración")),
            Why::Left(waits) => ("left", format!("{quiet} y {}", waits.words())),
            Why::Uncommitted(n) => ("uncommitted", format!("{quiet} con {}. Pídele el commit o cancela la integración", uncommitted(*n))),
            Why::Halfway(operation) => ("halfway", format!("{quiet} con un {operation} a medias. Pídele que lo termine o cancela la integración")),
        };
        Some((format!("{} {kind}", self.name), format!("espero a «{}»: {said}.", self.name)))
    }
}

/// Whether the agent of `row` waits for an answer. A question that had closed its turn by `since` does not count: whoever
/// asked for the branch then knew it.
fn at_question(row: &SessionRow, since: u64) -> bool {
    row.state == "waiting-answer" && (!row.open_tools.is_empty() || row.last_ts > since)
}

/// Whether terminal `t` runs `session` now, or ran it.
fn runs(t: &SessionInfo, session: &str) -> bool {
    t.linked_session_id.as_deref() == Some(session) || t.agents.iter().any(|run| run.running() && run.session_id.as_deref() == Some(session))
}
fn ran(t: &SessionInfo, session: &str) -> bool {
    t.linked_session_id.as_deref() == Some(session) || t.agents.iter().any(|run| run.session_id.as_deref() == Some(session))
}

/// The terminals of `host`; `None` when it fails to say. A host that misses its short probe reads as one without
/// terminals, which a loaded machine is enough to cause, so that is believed only when it lasts.
fn terminals(host: &dyn Terminals) -> Option<Vec<SessionInfo>> {
    let mut list = host.list().ok()?;
    for _ in 0..RETRIES {
        if host.connected() != Some(false) { break; }
        std::thread::sleep(RETRY_GAP);
        list = host.list().ok()?;
    }
    Some(list)
}

/// How a worktree looks.
enum Presence {
    /// Nobody works in it and no agent is open in it.
    Nobody,
    Working,
    /// No agent works in it, but a console that is open in it keeps writing.
    Console,
    Asking,
    /// Its agents are open and silent for this long.
    Quiet { ms: u64, left: Option<Waits> },
}

/// What can be seen of the agents at one moment.
pub(super) struct Sight {
    host: Option<Arc<dyn Terminals>>,
    terminals: Vec<SessionInfo>,
    events: Vec<AgentEvent>,
    rows: Vec<SessionRow>,
    asking: Vec<String>,
    /// A terminal silent for this long is quiet.
    quiet_ms: u64,
    now: u64,
}

impl Sight {
    /// How the worktree of `who` looks to somebody who asked for its branch at `since`.
    fn presence(&self, who: &Expected, mission: Option<&Mission>, since: u64) -> Presence {
        let hosted = hosted_of(mission);
        // Work without Git shares its folder with anyone, so only its own terminal tells about it.
        let folder = if who.branch.is_empty() && !hosted.is_empty() { String::new() } else { who.worktree.to_string_lossy().into_owned() };
        let ids = live_in(&self.terminals, hosted, &folder);
        let (consoles, open): (Vec<&SessionInfo>, Vec<&SessionInfo>) = self.terminals.iter().filter(|t| ids.contains(&t.id))
            .partition(|t| t.program == PROGRAM_SHELL && !t.agents.iter().any(|run| run.running()));
        let active = |t: &&SessionInfo| t.idle_ms.is_none_or(|ms| ms < self.quiet_ms);
        if open.iter().any(active) { return Presence::Working; }
        if open.iter().any(|t| self.asks(t, since)) { return Presence::Asking; }
        // What a mission's session said before its terminal ended is over, even when the host has forgotten it.
        let over = mission.filter(|m| !open.iter().any(|t| t.id == m.hosted)).and_then(|m| m.settled_ms).unwrap_or(0);
        // Sessions in a terminal that is not AETHER's count too, while they were heard of lately.
        let sessions: Vec<(&SessionRow, &SessionRow)> = self.rows.iter()
            .filter(|row| row.last_ts > over && self.now.saturating_sub(row.last_ts) <= LIVE_WINDOW_MS)
            .map(|row| (row, self.root(row)))
            .filter(|(row, root)| !row.ended && !root.ended && !self.ended(&root.id))
            .filter(|(row, root)| [*row, *root].into_iter().any(|row| self.belongs(row, &folder, hosted)))
            .collect();
        if sessions.iter().any(|(row, _)| at_question(row, since)) { return Presence::Asking; }
        if sessions.iter().any(|(row, _)| working(row, self.now)) { return Presence::Working; }
        if consoles.iter().any(active) { return Presence::Console; }
        // Of one without a terminal here, what it last did is all that tells how long it has been silent.
        let outside: Vec<&(&SessionRow, &SessionRow)> = sessions.iter().filter(|(_, root)| !open.iter().any(|t| ran(t, &root.id))).collect();
        let silences = open.iter().filter_map(|t| t.idle_ms).chain(outside.iter().map(|(row, _)| self.now.saturating_sub(row.last_ts)));
        let Some(ms) = silences.min() else { return Presence::Nobody };
        if ms < self.quiet_ms { return Presence::Working; }
        let mut quiet = open.iter().filter_map(|t| t.linked_session_id.as_deref()).chain(outside.iter().map(|(_, root)| root.id.as_str()));
        Presence::Quiet { ms, left: quiet.find_map(|session| self.left(session)) }
    }

    /// Whether the agent of `t` waits for the user.
    fn asks(&self, t: &SessionInfo, since: u64) -> bool {
        self.rows.iter().any(|row| at_question(row, since) && runs(t, &row.id))
            || self.host.as_deref().is_some_and(|host| host_waiting(host, t, &self.asking))
    }

    /// The session that launched `row`, or `row` itself.
    fn root<'a>(&'a self, row: &'a SessionRow) -> &'a SessionRow {
        let mut root = row;
        // A bound, not a depth anyone reaches: a cycle of parents must end.
        for _ in 0..8 {
            let Some(parent) = root.parent.as_deref().and_then(|id| self.rows.iter().find(|row| row.id == id)) else { break };
            root = parent;
        }
        root
    }

    /// Whether the host knows a terminal of `session` and none runs it any more.
    fn ended(&self, session: &str) -> bool {
        self.terminals.iter().any(|t| ran(t, session)) && !self.terminals.iter().any(|t| t.alive && runs(t, session))
    }

    /// Whether `row` is of `folder`: it says so, or its terminal is there.
    fn belongs(&self, row: &SessionRow, folder: &str, hosted: &str) -> bool {
        row.project.as_deref().is_some_and(|project| inside(folder, project))
            || self.terminals.iter().any(|t| (t.id == hosted || inside(folder, &t.cwd)) && ran(t, &row.id))
    }

    /// What the closed turn of `session` left running. Nothing records the end of a background process, so it stops
    /// counting once its agent declares the work done, or a good while later.
    fn left(&self, session: &str) -> Option<Waits> {
        let mut left = waits::pending(&self.events, session, self.now);
        let recent = self.rows.iter().any(|row| row.id == session && self.now.saturating_sub(row.last_ts) <= LIVE_WINDOW_MS);
        if !recent || self.closing(session).is_some_and(AgentEvent::declares_task_done) { left.processes = 0; }
        left.any().then_some(left)
    }

    /// The last thing the agent of `session` said.
    fn closing(&self, session: &str) -> Option<&AgentEvent> {
        self.events.iter().filter(|e| e.session_id == session && e.kind == Kind::Message && e.actor_id.is_none()).max_by_key(|e| e.ts)
    }

    /// The agent that worked last in the worktree of `who`.
    fn last(&self, who: &Expected, hosted: &str) -> Option<&SessionRow> {
        let folder = who.worktree.to_string_lossy();
        self.rows.iter().filter(|row| row.parent.is_none() && self.belongs(row, &folder, hosted)).max_by_key(|row| row.last_ts)
    }

    /// The agent whose turn was cut short in the worktree of `who` after `since`, and how.
    fn cut(&self, who: &Expected, hosted: &str, since: u64) -> Option<(&SessionRow, &'static str)> {
        self.last(who, hosted).filter(|row| row.last_ts > since && matches!(row.state, "error" | "interrupted")).map(|row| (row, row.state))
    }

    /// When the agent of `who` closed saying its branch is not ready, and how that is told.
    fn not_ready(&self, who: &Expected, hosted: &str) -> Option<(u64, String)> {
        let closing = self.closing(&self.last(who, hosted)?.id)?;
        let missing = closing.declares_not_ready()?;
        let missing = if missing.is_empty() { String::new() } else { format!(": {}", clean(&redact(missing), 200)) };
        Some((closing.ts, format!("El agente de «{}» dice que su rama no está lista{missing}.", who.slug)))
    }
}

fn mission_of<'a>(who: &Expected, missions: &'a [Mission]) -> Option<&'a Mission> {
    missions.iter().find(|m| m.request.id == who.mission)
}

fn hosted_of(mission: Option<&Mission>) -> &str { mission.map_or("", |m| m.hosted.as_str()) }

/// What the worktree of `who` holds that no commit has yet. The files of a folder without a branch of its own are not
/// its agent's to commit.
fn unfinished(who: &Expected) -> Result<Option<Why>, String> {
    if who.branch.is_empty() || !who.worktree.is_dir() { return Ok(None); }
    if let Some(operation) = status::operation_in(&who.worktree) { return Ok(Some(Why::Halfway(operation.token()))); }
    let changes = status::local_changes(&who.worktree, true)?.total();
    Ok((changes > 0).then_some(Why::Uncommitted(changes)))
}

/// Whether everything done in the worktree of `who` is in its branch.
pub(super) fn settled(who: &Expected) -> bool { matches!(unfinished(who), Ok(None)) }

/// Whether somebody is still on `who`, so that what its branch shows now is not what it will end up with.
pub(super) fn busy(who: &Expected, missions: &[Mission], sight: Option<&Sight>) -> bool {
    let mission = mission_of(who, missions);
    mission.is_some_and(|m| m.settled.is_none() && !m.discarded) || sight.is_none_or(|sight| !matches!(sight.presence(who, mission, 0), Presence::Nobody))
}

/// Who `item` still waits for. Without `sight`, the ms the terminals have been unreadable for, nobody is finished.
pub(super) fn holding(item: &DeferredIntegration, missions: &[Mission], sight: Result<&Sight, u64>) -> Vec<Holding> {
    item.awaited().filter_map(|who| {
        let held = |why: Why, quiet_ms: u64| Some(Holding { name: who.slug.clone(), why, quiet_ms });
        let mission = mission_of(who, missions);
        if mission.is_some_and(|m| m.settled.is_none()) { return held(Why::Working, 0); }
        let sight = match sight { Ok(sight) => sight, Err(unseen_ms) => return held(Why::Unseen, unseen_ms) };
        match sight.presence(who, mission, item.created_ms) {
            Presence::Nobody => None,
            Presence::Working => held(Why::Working, 0),
            Presence::Console => held(Why::Console, sight.now.saturating_sub(item.created_ms)),
            Presence::Asking => held(Why::Asking, sight.quiet_ms),
            Presence::Quiet { ms, left: Some(left) } => held(Why::Left(left), ms),
            Presence::Quiet { ms, left: None } => match sight.cut(who, hosted_of(mission), item.created_ms) {
                Some((row, how)) if !sight.ended(&row.id) => held(Why::Cut(how), ms),
                // What git cannot tell is said when the batch is prepared.
                _ => unfinished(who).ok().flatten().and_then(|why| held(why, ms)),
            },
        }
    }).collect()
}

/// What a batch should not settle without the user: work that was cut short since it was asked for, or that its own
/// agent closed saying is not ready.
pub(super) fn doubts(item: &DeferredIntegration, missions: &[Mission], sight: &Sight) -> Vec<String> {
    let since = |ts: u64| ts > item.created_ms;
    item.missions.iter().filter_map(|who| {
        let mission = mission_of(who, missions);
        let hosted = hosted_of(mission);
        let stopped = mission.is_some_and(|m| m.settled_ms.is_some_and(since) && m.settled.as_deref().is_some_and(|why| why.starts_with(watch::STOPPED_BY_USER)));
        // Nobody works there now, so a turn that was not seen to end is one that was cut off.
        let cut = match sight.last(who, hosted) {
            Some(last) => in_turn(last) && (stopped || since(last.last_ts)) || sight.cut(who, hosted, item.created_ms).is_some(),
            None => stopped,
        };
        if cut { return Some(format!("El agente de «{}» se detuvo a medio trabajo.", who.slug)); }
        sight.not_ready(who, hosted).filter(|(ts, _)| since(*ts)).map(|(_, said)| said)
    }).collect()
}

/// How the agents of a batch had left it when it was asked for, for its card: with a branch they say is not ready, at a
/// question or at an error. None of it is waited for, so whoever asks has to know.
pub(super) fn left_before(item: &DeferredIntegration, missions: &[Mission], sight: &Sight) -> Vec<String> {
    item.missions.iter().filter_map(|who| {
        let mission = mission_of(who, missions);
        let hosted = hosted_of(mission);
        if let Some((_, said)) = sight.not_ready(who, hosted) { return Some(said); }
        let last = sight.last(who, hosted)?;
        let how = match last.state {
            "waiting-answer" if last.open_tools.is_empty() => "cerró su turno con una pregunta",
            // A mission that failed is told with its reason.
            "error" if mission.is_none_or(|m| m.failed.is_none()) => "se detuvo por un error",
            _ => return None,
        };
        let done = sight.closing(&last.id).is_some_and(AgentEvent::declares_task_done);
        (!done).then(|| format!("El agente de «{}» {how}: su rama entra como está.", who.slug))
    }).collect()
}

impl Aether {
    /// What can be seen of the agents now; `None` while the terminals cannot be read.
    pub(super) fn sight(&self) -> Option<Sight> {
        let host = self.assistant.terminals();
        let terminals = match &host { Some(host) => terminals(host.as_ref())?, None => Vec::new() };
        let events = self.assistant.events();
        Some(Sight {
            rows: assistant::session_rows(&events), asking: assistant::waiting_sessions(&events),
            quiet_ms: self.settle.lock().unwrap().idle_ms, now: crate::collector::now_ms(), host, terminals, events,
        })
    }

    /// Says, once each, what `item` waits for that the user can do something about.
    pub(super) fn tell_holding(&self, item: &DeferredIntegration, holding: &[Holding]) {
        let long_ms = self.settle.lock().unwrap().idle_ms.saturating_mul(LONG_SILENCES);
        for (key, said) in holding.iter().filter_map(|held| held.notice(long_ms)) {
            if self.scheduled.first_time(&item.id, key) { self.say_deferred(format!("Integración diferida {}: {said}", item.id)); }
        }
    }
}
