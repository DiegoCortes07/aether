//! Who still works on what a deferred integration waits for, as far as it can be seen. The watch of a mission
//! dies with the run that launched it, and an agent may be silent through a long command or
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
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// A terminal host that did not answer is asked again this many times, this far apart.
const RETRIES: usize = 3;
const RETRY_GAP: Duration = Duration::from_millis(500);
/// Silences, each as long as the one that ends a mission's watch, before the user hears what a batch waits for.
const LONG_SILENCES: u64 = 5;
/// What a session does this long after its terminal closed, it does in another one.
const AFTERWARDS_MS: u64 = 10_000;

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
    /// It asked for a permission in a terminal that cannot be read, and gave no sign since.
    Permission,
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
    pub(super) fn who(&self) -> String { self.name.clone() }

    /// `x`, or `x (3 cambios sin commitear)` when it is more than working.
    pub(super) fn label(&self) -> String {
        let why = match &self.why {
            Why::Working => return self.name.clone(),
            Why::Console => "una consola sigue activa ahí".to_owned(),
            Why::Unseen => "no veo su terminal".to_owned(),
            Why::Asking => "te espera en su terminal".to_owned(),
            Why::Permission => "pidió permiso en su terminal".to_owned(),
            Why::Cut(_) => "se detuvo sin terminar".to_owned(),
            Why::Left(waits) => waits.words(),
            Why::Uncommitted(n) => uncommitted(*n),
            Why::Halfway(operation) => format!("{operation} a medias"),
        };
        format!("{} ({why})", self.name)
    }

    /// What the user hears without asking, with the key that keeps it from being said twice: a question and an error at
    /// once, the rest after `long_ms` of it.
    fn notice(&self, long_ms: u64) -> Option<(String, String)> {
        let minutes = self.quiet_ms / 60_000;
        let quiet = format!("su agente lleva {minutes} min en silencio");
        let (kind, said) = match &self.why {
            Why::Working => return None,
            Why::Asking => ("asking", "su agente te hizo una pregunta en su terminal".to_owned()),
            Why::Permission => ("permission", "su agente pidió un permiso en su terminal y no ha dado señales desde entonces".to_owned()),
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

/// A folder as its agent reported it. Git Bash writes `/c/x` for what Windows calls `c:/x`.
fn reported(folder: &str) -> String {
    match folder.as_bytes() {
        [b'/', drive, b'/', ..] if cfg!(windows) && drive.is_ascii_alphabetic() => format!("{}:{}", char::from(*drive), &folder[2..]),
        _ => folder.to_owned(),
    }
}

/// The folder each session was opened in and the one it was last seen in. Events that were read late come out of order.
fn places(events: &[AgentEvent]) -> HashMap<String, [String; 2]> {
    let mut seen: HashMap<&str, [(u64, &str); 2]> = HashMap::new();
    for e in events {
        let Some(at) = e.project.as_deref().filter(|at| !at.trim().is_empty()) else { continue };
        let [first, last] = seen.entry(&e.session_id).or_insert([(e.ts, at); 2]);
        if e.ts < first.0 { *first = (e.ts, at); }
        if e.ts >= last.0 { *last = (e.ts, at); }
    }
    seen.into_iter().map(|(session, at)| (session.to_owned(), at.map(|(_, folder)| reported(folder)))).collect()
}

/// Whether the agent of `row` waits for an answer. A question that had closed its turn by `since` does not count: whoever
/// asked for the branch then knew it.
fn at_question(row: &SessionRow, since: u64) -> bool {
    row.state == "waiting-answer" && (!row.open_tools.is_empty() || row.last_ts > since)
}

/// Whether the turn of `row` was cut short.
fn was_cut(row: &SessionRow) -> bool { matches!(row.state, "error" | "interrupted") }

/// Whether terminal `t` runs `session` now, or ran it.
pub(in crate::aether) fn runs(t: &SessionInfo, session: &str) -> bool {
    t.linked_session_id.as_deref() == Some(session) || t.agents.iter().any(|run| run.running() && run.session_id.as_deref() == Some(session))
}
fn ran(t: &SessionInfo, session: &str) -> bool {
    t.linked_session_id.as_deref() == Some(session) || t.agents.iter().any(|run| run.session_id.as_deref() == Some(session))
}

/// Host evidence shared by integration waits and chat follow-ups. A quiet terminal is not an exit.
pub(in crate::aether) fn ended_by_host(row: &SessionRow, terminals: &[SessionInfo], now: u64) -> bool {
    let known: Vec<&SessionInfo> = terminals.iter().filter(|t| ran(t, &row.id)).collect();
    if known.iter().any(|t| t.alive && runs(t, &row.id)) { return false; }
    // A terminal that closed wrote for the last time then; a console says when each agent left it.
    let closed = |t: &&SessionInfo| t.agents.iter().filter(|run| run.session_id.as_deref() == Some(row.id.as_str())).filter_map(|run| run.ended_ms).max()
        .or(t.idle_ms.map(|ms| now.saturating_sub(ms))).unwrap_or(now);
    known.iter().map(closed).max().is_some_and(|closed| row.last_ts <= closed.saturating_add(AFTERWARDS_MS))
}

/// The terminals of `host`; `None` when it fails to say. A host that misses its short probe reads as one without
/// terminals, which a loaded machine is enough to cause. Exhausting retries is still not a successful probe.
fn terminals(host: &dyn Terminals) -> Option<Vec<SessionInfo>> {
    for attempt in 0..=RETRIES {
        if attempt != 0 { std::thread::sleep(RETRY_GAP); }
        let (list, connected) = host.list_observed().ok()?;
        if connected != Some(false) { return Some(list); }
    }
    None
}

/// How a worktree looks.
enum Presence {
    /// Nobody works in it and no agent is open in it.
    Nobody,
    /// Somebody is at it, for this long.
    Held(Why, u64),
    /// Its agents are open and silent for this long.
    Quiet { ms: u64, left: Option<Waits> },
}

/// What can be seen of the agents at one moment.
pub(super) struct Sight {
    host: Option<Arc<dyn Terminals>>,
    terminals: Vec<SessionInfo>,
    events: Vec<AgentEvent>,
    rows: Vec<SessionRow>,
    /// Where each session works (`places`): agents move around meanwhile.
    places: HashMap<String, [String; 2]>,
    /// The sessions at a permission nobody was seen to answer.
    asking: Vec<String>,
    /// Minimum silence before a confirmed `TurnEnd` or visible final report counts as quiet.
    active_ms: u64,
    /// A terminal silent for this long is quiet.
    quiet_ms: u64,
    now: u64,
}

impl Sight {
    /// Whether open hosted terminal `t` has already finished its turn (confirmed `TurnEnd` with no open tools or
    /// pending waits, or an idle composer below a visible closing declaration) and been quiet for at least `active_ms`.
    fn open_finished(&self, t: &SessionInfo, since: u64) -> bool {
        if !t.idle_ms.is_some_and(|ms| ms >= self.active_ms) || self.asks(t, since) {
            return false;
        }
        let min_turn_ts = t.started_ms.max(since);
        let has_linked_turn_end = self.rows.iter().any(|row| {
            row.parent.is_none()
                && !row.ended
                && runs(t, &row.id)
                && row.open_tools.is_empty()
                && !in_turn(row)
                && !was_cut(row)
                && !at_question(row, since)
                && self.now.saturating_sub(row.last_ts) >= self.active_ms
                && self.left(&row.id).is_none()
                && self.events.iter().any(|e| {
                    e.session_id == row.id
                        && e.kind == Kind::TurnEnd
                        && e.actor_id.is_none()
                        && e.ts >= min_turn_ts
                })
        });
        if has_linked_turn_end {
            return true;
        }
        let any_open_tool_or_cut = self.rows.iter().any(|row| {
            row.parent.is_none()
                && !row.ended
                && runs(t, &row.id)
                && (!row.open_tools.is_empty() || was_cut(row) || self.left(&row.id).is_some())
        });
        !any_open_tool_or_cut
            && self.host.as_deref().is_some_and(|host| crate::aether::screen_prompt::declares_done_now(host, t))
    }

    /// Positive confirmation that an unsettled mission's open agent terminal has already finished its post-start turn.
    fn mission_confirmed_done(&self, who: &Expected, mission: &Mission) -> bool {
        let hosted = mission.hosted.as_str();
        let folder = folder_of(who, hosted);
        let ids = live_in(&self.terminals, hosted, &folder);
        let open: Vec<&SessionInfo> = self.terminals.iter()
            .filter(|t| ids.contains(&t.id) && (t.program != PROGRAM_SHELL || t.agents.iter().any(|run| run.running())))
            .collect();
        !open.is_empty() && open.iter().all(|t| self.open_finished(t, mission.started_ms))
    }

    /// How the worktree of `who` looks to somebody who asked for its branch at `since`.
    fn presence(&self, who: &Expected, mission: Option<&Mission>, since: u64) -> Presence {
        let hosted = hosted_of(mission);
        let folder = folder_of(who, hosted);
        let ids = live_in(&self.terminals, hosted, &folder);
        let (consoles, open): (Vec<&SessionInfo>, Vec<&SessionInfo>) = self.terminals.iter().filter(|t| ids.contains(&t.id))
            .partition(|t| t.program == PROGRAM_SHELL && !t.agents.iter().any(|run| run.running()));
        let console_active = |t: &&SessionInfo| t.idle_ms.is_none_or(|ms| ms < self.quiet_ms);
        let open_active = |t: &&SessionInfo| {
            t.idle_ms.is_none_or(|ms| ms < self.quiet_ms) && !self.open_finished(t, since)
        };
        if open.iter().any(open_active) { return Presence::Held(Why::Working, 0); }
        if open.iter().any(|t| self.asks(t, since)) { return Presence::Held(Why::Asking, 0); }
        // What a mission's session said before its terminal ended is over, even when the host has forgotten it.
        let over = mission.filter(|m| !open.iter().any(|t| t.id == m.hosted)).and_then(|m| m.settled_ms).unwrap_or(0);
        // Sessions in a terminal that is not AETHER's count too, while they were heard of lately.
        let sessions: Vec<(&SessionRow, &SessionRow)> = self.rows.iter()
            .filter(|row| row.last_ts > over && self.now.saturating_sub(row.last_ts) <= LIVE_WINDOW_MS)
            .map(|row| (row, self.root(row)))
            .filter(|(row, root)| !row.ended && !root.ended && !self.ended(root))
            .filter(|(row, root)| [*row, *root].into_iter().any(|row| self.belongs(row, &folder, hosted)))
            .collect();
        if sessions.iter().any(|(row, _)| at_question(row, since)) { return Presence::Held(Why::Asking, 0); }
        let silent = |row: &SessionRow| self.now.saturating_sub(row.last_ts);
        let here = |root: &SessionRow| open.iter().any(|t| ran(t, &root.id));
        // The screen of a terminal of AETHER was read above. In any other one, a permission that was given leaves no trace
        // until what it allowed ends, so it is not taken for unanswered at once.
        let unanswered = |(row, root): &(&SessionRow, &SessionRow)| !here(root) && self.asking.contains(&row.id) && silent(row) >= self.quiet_ms;
        if sessions.iter().any(|session| working(session.0, self.now) && !unanswered(session)) { return Presence::Held(Why::Working, 0); }
        if let Some((row, _)) = sessions.iter().find(|session| unanswered(session)) { return Presence::Held(Why::Permission, silent(row)); }
        if consoles.iter().any(console_active) {
            let left = self.last(who, hosted).map_or(0, |row| row.last_ts);
            return Presence::Held(Why::Console, self.now.saturating_sub(left.max(since)));
        }
        // Of one without a terminal here, what it last did is all that tells how long it has been silent.
        let outside: Vec<&(&SessionRow, &SessionRow)> = sessions.iter().filter(|(_, root)| !here(root)).collect();
        let Some(ms) = open.iter().filter_map(|t| t.idle_ms).chain(outside.iter().map(|(row, _)| silent(row))).min() else { return Presence::Nobody };
        let all_open_finished = !open.is_empty() && outside.is_empty() && open.iter().all(|t| self.open_finished(t, since));
        if ms < self.quiet_ms && !all_open_finished { return Presence::Held(Why::Working, 0); }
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

    /// Whether `row` closed with its terminal: the host knows one of its terminals, none runs it any more and it has done
    /// nothing since.
    fn ended(&self, row: &SessionRow) -> bool {
        ended_by_host(row, &self.terminals, self.now)
    }

    /// Whether `row` is of `folder`: it was opened there or is there now, or its terminal is there.
    fn belongs(&self, row: &SessionRow, folder: &str, hosted: &str) -> bool {
        self.places.get(&row.id).is_some_and(|places| places.iter().any(|at| inside(folder, at)))
            || self.terminals.iter().any(|t| (t.id == hosted || inside(folder, &t.cwd)) && ran(t, &row.id))
    }

    /// What the closed turn of `session` left running.
    fn left(&self, session: &str) -> Option<Waits> {
        let last_ts = self.rows.iter().find(|row| row.id == session).map_or(0, |row| row.last_ts);
        Some(waits::unfinished(&self.events, session, last_ts, self.now)).filter(Waits::any)
    }

    /// The agent that worked last in the worktree of `who`.
    fn last(&self, who: &Expected, hosted: &str) -> Option<&SessionRow> {
        let folder = folder_of(who, hosted);
        self.rows.iter().filter(|row| row.parent.is_none() && self.belongs(row, &folder, hosted)).max_by_key(|row| row.last_ts)
    }

    /// `row` as its agent left it, before its session closed: closing it says nothing of the work it was at.
    fn left_as(&self, row: &SessionRow) -> Option<SessionRow> {
        let events: Vec<AgentEvent> = self.events.iter().filter(|e| e.session_id == row.id && e.kind != Kind::SessionEnd).cloned().collect();
        assistant::session_rows(&events).pop()
    }

    /// The agent whose turn was cut short in the worktree of `who` after `since`, and how.
    fn cut(&self, who: &Expected, hosted: &str, since: u64) -> Option<(&SessionRow, &'static str)> {
        self.last(who, hosted).filter(|row| row.last_ts > since && was_cut(row)).map(|row| (row, row.state))
    }

    /// When the agent of `who` closed saying its branch is not ready, and how that is told.
    fn not_ready(&self, who: &Expected, hosted: &str) -> Option<(u64, String)> {
        let closing = waits::closing(&self.events, &self.last(who, hosted)?.id)?;
        let missing = closing.declares_not_ready()?;
        let missing = if missing.is_empty() { String::new() } else { format!(": {}", clean(&redact(missing), 200)) };
        Some((closing.ts, format!("El agente de «{}» dice que su rama no está lista{missing}.", who.slug)))
    }
}

fn mission_of<'a>(who: &Expected, missions: &'a [Mission]) -> Option<&'a Mission> {
    missions.iter().find(|m| m.request.id == who.mission)
}

fn hosted_of(mission: Option<&Mission>) -> &str { mission.map_or("", |m| m.hosted.as_str()) }

/// The folder whose sessions are those of `who`. Work without Git shares its folder with anyone, so only its own
/// terminal, `hosted`, tells about it.
fn folder_of(who: &Expected, hosted: &str) -> String {
    if who.branch.is_empty() && !hosted.is_empty() { String::new() } else { who.worktree.to_string_lossy().into_owned() }
}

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

/// What the agents of `branches` closed saying is missing, for those whose last word was that their branch is not ready.
pub(super) fn said_not_ready(branches: &[Expected], missions: &[Mission], sight: &Sight) -> Vec<String> {
    branches.iter().filter_map(|who| sight.not_ready(who, hosted_of(mission_of(who, missions))).map(|(_, said)| said)).collect()
}

/// Whether somebody is still on `who`, so that what its branch shows now is not what it will end up with.
pub(super) fn busy(who: &Expected, missions: &[Mission], sight: Option<&Sight>) -> bool {
    let mission = mission_of(who, missions);
    let Some(sight) = sight else { return true };
    let presence = sight.presence(who, mission, 0);
    let quiet_clean = || {
        let cut = sight.cut(who, hosted_of(mission), 0).is_some_and(|(row, _)| !sight.ended(row));
        !cut && matches!(unfinished(who), Ok(None))
    };
    if let Some(m) = mission.filter(|m| m.settled.is_none() && !m.discarded) {
        let confirmed_done = matches!(presence, Presence::Quiet { left: None, .. })
            && quiet_clean()
            && sight.mission_confirmed_done(who, m)
            && sight.not_ready(who, hosted_of(Some(m))).is_none();
        return !confirmed_done;
    }
    match presence {
        Presence::Nobody => false,
        Presence::Quiet { left: None, .. } => !quiet_clean(),
        Presence::Held(_, _) | Presence::Quiet { left: Some(_), .. } => true,
    }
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
            Presence::Held(why, ms) => held(why, ms),
            Presence::Quiet { ms, left: Some(left) } => held(Why::Left(left), ms),
            Presence::Quiet { ms, left: None } => match sight.cut(who, hosted_of(mission), item.created_ms) {
                Some((row, how)) if !sight.ended(row) => held(Why::Cut(how), ms),
                // What git cannot tell is said when the batch is prepared.
                _ => unfinished(who).ok().flatten().and_then(|why| held(why, ms)),
            },
        }
    }).collect()
}

/// What a batch should not settle without the user, in it or only waited for: work that was cut short since it was asked
/// for, that waits for an answer nobody gave, or that its own agent closed saying is not ready.
pub(super) fn doubts(item: &DeferredIntegration, missions: &[Mission], sight: &Sight) -> Vec<String> {
    let since = |ts: u64| ts > item.created_ms;
    item.awaited().filter_map(|who| {
        let mission = mission_of(who, missions);
        let hosted = hosted_of(mission);
        let stopped = mission.is_some_and(|m| m.settled_ms.is_some_and(since) && m.settled.as_deref().is_some_and(|why| why.starts_with(watch::STOPPED_BY_USER)));
        let last = sight.last(who, hosted);
        // Whoever closed an agent that had finished with a question saw it.
        if last.is_some_and(|row| at_question(row, item.created_ms) && !sight.ended(row)) {
            return Some(format!("El agente de «{}» te hizo una pregunta que sigue sin respuesta.", who.slug));
        }
        // Nobody works there now, so a turn that was not seen to end is one that was cut off.
        let cut = match last.and_then(|row| sight.left_as(row)) {
            Some(last) => (in_turn(&last) || !last.open_tools.is_empty()) && (stopped || since(last.last_ts)) || was_cut(&last) && since(last.last_ts),
            None => stopped,
        };
        if cut { return Some(format!("El agente de «{}» se detuvo a medio trabajo.", who.slug)); }
        sight.not_ready(who, hosted).filter(|(ts, _)| since(*ts)).map(|(_, said)| said)
    }).collect()
}

/// How the agents of a batch had left it when it was asked for, for its card: with a branch they say is not ready, or,
/// unless it is waited for (`holding`), at a question or at an error. Nobody waits for that, so whoever asks has to know.
pub(super) fn left_before(item: &DeferredIntegration, missions: &[Mission], sight: &Sight, holding: &[Holding]) -> Vec<String> {
    item.missions.iter().filter_map(|who| {
        let mission = mission_of(who, missions);
        let hosted = hosted_of(mission);
        if let Some((_, said)) = sight.not_ready(who, hosted) { return Some(said); }
        let last = sight.last(who, hosted).filter(|_| !holding.iter().any(|held| held.name == who.slug))?;
        let how = match last.state {
            "waiting-answer" if last.open_tools.is_empty() => "cerró su turno con una pregunta",
            // A mission that failed is told with its reason.
            "error" if mission.is_none_or(|m| m.failed.is_none()) => "se detuvo por un error",
            _ => return None,
        };
        let done = waits::closing(&sight.events, &last.id).is_some_and(AgentEvent::declares_task_done);
        (!done).then(|| format!("El agente de «{}» {how}: su rama entra como está.", who.slug))
    }).collect()
}

impl Aether {
    /// What can be seen of the agents now; `None` while the terminals cannot be read.
    pub(super) fn sight(&self) -> Option<Sight> {
        let host = self.assistant.terminals();
        let terminals = match &host { Some(host) => terminals(host.as_ref())?, None => Vec::new() };
        let events = self.assistant.events();
        let settle = *self.settle.lock().unwrap();
        Some(Sight {
            rows: assistant::session_rows(&events), asking: assistant::waiting_sessions(&events), places: places(&events),
            active_ms: settle.active_ms, quiet_ms: settle.idle_ms, now: crate::collector::now_ms(), host, terminals, events,
        })
    }

    /// Says, once each, what `item` waits for that the user can do something about.
    pub(super) fn tell_holding(&self, item: &DeferredIntegration, holding: &[Holding]) {
        let long_ms = self.settle.lock().unwrap().idle_ms.saturating_mul(LONG_SILENCES);
        for (key, said) in holding.iter().filter_map(|held| held.notice(long_ms)) {
            if self.scheduled.first_time(&item.id, key) { self.say_deferred(item.origin.as_ref(), format!("Integración diferida {}: {said}", item.id)); }
        }
    }
}
