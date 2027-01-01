//! The agents of an order in the real world: who does each thing and where, how they are launched, what is seen of them and
//! how they are told something. Each one is a mission like any other of AETHER: the same launch in a worktree, the same
//! first task, the same record of what was done. None is ever closed from here.
use super::driver::{Judged, Look, Snag, NOTE_CHARS};
use super::model::{cut, Errand, Land, Order, Phase, Problem, Run, Tree, Wish, Work};
use super::{says, stopped, trees};
use crate::aether::dispatch::tools::{host_waiting, new_shortid, MissionRequest, Motive};
use crate::aether::dispatch::{router, watch, worktree};
use crate::aether::direct::deliver;
use crate::aether::edit::handoff::{Handoff, HandoffBrief, ProjectFacts};
use crate::aether::mission_web::{self, Policy};
use crate::aether::waits::wait_for::{self, News};
use crate::aether::{agents, Aether};
use crate::assistant::actions::{clean_message, launch, targets, Terminals, ACTION_KILL, ACTION_WRITE};
use crate::assistant::policy::{launch_danger, Danger};
use crate::assistant::{clean, norm, waiting_sessions};
use crate::collector::now_ms;
use crate::model::{asks_user, AgentEvent, Kind};
use crate::persistence::AuditEntry;
use crate::terminal::protocol::{LaunchOptions, SessionInfo};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

/// An account that had nothing left is not tried again by the same order for this long.
const DRY_MS: u64 = 60 * 60_000;
/// With more than this between two looks the PC was asleep, and no agent was silent meanwhile.
const ASLEEP_MS: u64 = 60_000;
/// What its terminal asks is told once it stays there: a prompt can be drawn for a moment.
const ASKING_MS: u64 = 4_000;
/// An agent that did nothing this long after its terminal opened never got its task.
const UNTOLD_MS: u64 = if cfg!(test) { 5_000 } else { 120_000 };
/// A terminal can be dated a little before its launch was saved.
const CLOCK_MS: u64 = 5_000;
/// The longest message typed as it is. A longer one is read from a file, as every task is.
const TYPED_CHARS: usize = 600;
const AUDIT_ROWS: usize = 300;
/// The kind of the audit rows of these launches.
const LAUNCH_AUDIT: &str = "aether_order_launch";

pub(super) struct Crew {
    engine: Arc<Aether>,
    repo: PathBuf,
    /// What is being watched of each agent, by its mission.
    watched: HashMap<String, Watched>,
    /// The ones this process typed something to, by their mission.
    told: HashSet<String>,
    /// The comparisons that were asked for and did not come back, by mission and commit.
    judging: HashMap<(String, String), Receiver<Judged>>,
}

struct Watched {
    look: wait_for::Look,
    /// Since when its news count, and when it was last looked at.
    since: u64,
    last: u64,
    /// Since when its terminal shows a question.
    asking: Option<u64>,
}

fn launching(said: impl Into<String>) -> Snag { Snag::new(Problem::Launch, "", said) }

const UNSEEN: &str = "no veo lo que hacen los agentes todavía";

fn blind() -> Snag { Snag::Busy(UNSEEN.to_owned()) }

fn in_folder(terminal: &SessionInfo, tree: &Tree) -> bool { norm(&terminal.cwd) == norm(&tree.path) }

/// Whether nobody works in a folder now.
fn free(list: &[SessionInfo], tree: &Tree) -> bool { !list.iter().any(|terminal| terminal.alive && in_folder(terminal, tree)) }

/// The terminal of an agent. One that is alive in its folder comes before the one that was written down: it may have been
/// opened again by a process that died before saying so, or by the user.
fn terminal_of<'a>(list: &'a [SessionInfo], run: &Run) -> Option<&'a SessionInfo> {
    let same = |terminal: &&SessionInfo| terminal.program == run.program && in_folder(terminal, &run.tree);
    let known = list.iter().filter(same).find(|terminal| run.terminal.as_ref() == Some(&terminal.id));
    let launched = |terminal: &&SessionInfo| run.phase == Phase::Working || terminal.started_ms + CLOCK_MS >= run.since_ms;
    known.filter(|terminal| terminal.alive)
        .or_else(|| list.iter().filter(same).filter(|terminal| terminal.alive).filter(launched).max_by_key(|terminal| terminal.started_ms))
        .or(known)
        .or_else(|| list.iter().filter(same).filter(|_| run.terminal.is_none()).filter(launched).max_by_key(|terminal| terminal.started_ms))
}

/// The commit where the work of whoever is at this began: an agent that takes over goes on from what the one before did.
pub(super) fn start(order: &Order, run: &Run) -> String {
    let runs = order.of_mission(&run.mission).map(|at| &order.steps[at].runs[..]).unwrap_or_default();
    runs.iter().rev().take_while(|other| other.errand == run.errand).last().unwrap_or(run).tree.base.clone()
}

/// What an agent did of its own since a moment. The ones it launched count for themselves.
fn own<'a>(events: &'a [AgentEvent], session: &'a str, since: u64) -> impl DoubleEndedIterator<Item = &'a AgentEvent> {
    events.iter().filter(move |event| event.session_id == session && event.actor_id.is_none() && event.ts >= since)
}

/// Whether its last turn closed by itself. A terminal that goes away later takes nothing of that.
fn turn_closed(events: &[AgentEvent], session: &str, since: u64) -> bool {
    let last = own(events, session, since).filter(|event| matches!(event.kind, Kind::TurnEnd | Kind::Prompt | Kind::ModelCall | Kind::ToolStart | Kind::Error))
        .max_by_key(|event| (event.ts, event.kind == Kind::TurnEnd));
    last.is_some_and(|event| event.kind == Kind::TurnEnd)
}

/// What it is at, for the list: the last thing it did, in a few words.
fn doing(events: &[AgentEvent], run: &Run) -> String {
    let last = run.session.as_deref().and_then(|session| {
        own(events, session, run.since_ms).rev().find_map(|event| Some((event.tool.as_deref()?, agents::activity_detail(event)?)))
    });
    let Some((tool, what)) = last else { return "trabaja".to_owned() };
    let verb = if agents::is_shell(tool) { "ejecuta" } else if agents::is_edit(tool) { "edita" } else { "mira" };
    let what = if agents::is_shell(tool) { what } else { what.rsplit(['/', '\\']).next().unwrap_or_default().to_owned() };
    cut(&format!("{verb} {what}"), NOTE_CHARS)
}

/// What a permission in its terminal is about.
fn permission(events: &[AgentEvent], run: &Run) -> String {
    let asked = run.session.as_deref().and_then(|session| own(events, session, 0).rev().find(|event| event.kind == Kind::PermissionRequest));
    match asked.map(|event| (event.tool.as_deref().unwrap_or_default(), event.detail.as_deref().unwrap_or_default())) {
        Some((tool, what)) if !tool.is_empty() || !what.is_empty() => format!("Pide permiso: {}", cut(&format!("{tool} {what}"), 160)),
        _ => "Hay una pregunta en su pantalla".to_owned(),
    }
}

impl Crew {
    pub(super) fn new(engine: Arc<Aether>, repo: &Path) -> Self { Self { engine, repo: repo.to_owned(), watched: HashMap::new(), told: HashSet::new(), judging: HashMap::new() } }

    fn host(&self) -> Result<Arc<dyn Terminals>, Snag> { self.engine.assistant.terminals().ok_or_else(blind) }

    /// The terminals, with their host started when nobody did it yet: after the PC went off there is none.
    fn terminals(&self) -> Option<Vec<SessionInfo>> {
        wait_for::terminals(&self.engine).or_else(|| {
            self.engine.assistant.terminals()?.programs().ok()?;
            wait_for::terminals(&self.engine)
        })
    }

    /// Whether what the agents do is read here as it happens. Until then one that works looks stuck, and one that ended, gone.
    fn sees(&self) -> bool {
        let progress = self.engine.assistant.mirror_progress();
        (progress.is_some() || !self.engine.works_apart()) && watch::current(progress, now_ms())
    }

    // ---- who and where -----------------------------------------------------------------------------------------------

    pub(super) fn cast(&mut self, order: &Order, at: usize, errand: &Errand, before: Option<&Run>) -> Result<Run, Snag> {
        self.engine.mission_repo_allowed(&self.repo).map_err(Snag::Yours)?;
        let step = &order.steps[at];
        // The user asked for the first ones knowing their limits. The ones that are added to put something right keep to them.
        if *errand != Errand::Task || !step.runs.is_empty() {
            let missions: Vec<String> = step.runs.iter().map(|run| run.mission.clone()).collect();
            if let Some(why) = self.engine.budget_gate_missions(&self.repo, &missions, false).exceeded { return Err(Snag::Yours(why)); }
        }
        let list = self.terminals().filter(|_| self.sees()).ok_or_else(blind)?;
        let mission = new_shortid();
        let (program, chosen) = self.who(order, at, errand, before)?;
        let tree = self.place(order, at, errand, before, &list, &mission)?;
        Ok(Run {
            mission, errand: errand.clone(), program, model: chosen.model, effort: chosen.effort, profile: chosen.profile, tree, phase: Phase::Planned,
            terminal: None, session: None, since_ms: now_ms(), asked: None, spent: false, review: None, closed: false,
        })
    }

    /// What the user named is what they get, also when another one takes over. When it has nothing left, or they named
    /// nobody, it is what AETHER would recommend for the task, and not the one that just failed while there are others.
    fn who(&self, order: &Order, at: usize, errand: &Errand, before: Option<&Run>) -> Result<(String, LaunchOptions), Snag> {
        let step = &order.steps[at];
        let (wish, task) = match &step.work {
            Work::Agent { wish, task, .. } if *errand == Errand::Task => (wish.clone(), task.as_str()),
            _ => (Wish::default(), "resolver conflictos y corregir pruebas que fallan"),
        };
        let now = now_ms();
        let spent: Vec<&Run> = order.steps.iter().flat_map(|step| &step.runs).filter(|run| run.spent && now.saturating_sub(run.since_ms) < DRY_MS).collect();
        let dry = |program: &str| spent.iter().any(|run| run.program == program && run.profile.is_none());
        let mut means = self.engine.means(self.host()?.programs().map_err(|e| Snag::Busy(e.message))?);
        means.profiles.retain(|profile| !spent.iter().any(|run| run.profile.as_ref() == Some(&profile.name)));
        let named = wish.program.as_deref().filter(|program| !dry(program) && !spent.iter().any(|run| run.program == *program && run.profile == wish.profile));
        if named.is_none() {
            let there_was_something = means.programs.iter().any(|program| program.available);
            means.programs.retain(|program| !dry(&program.id));
            if there_was_something && !means.programs.iter().any(|program| program.available) {
                return Err(Snag::Yours("tus agentes se quedaron sin cuota; sigo cuando alguno la recupere".to_owned()));
            }
            let failed = before.map(|run| run.program.as_str());
            if means.programs.iter().any(|program| program.available && Some(program.id.as_str()) != failed) {
                means.programs.retain(|program| Some(program.id.as_str()) != failed);
            }
        }
        let chosen = router::choose(named.unwrap_or_default(), task, &means).map_err(launching)?;
        let valid = |model: Option<&str>, effort: Option<&str>, profile: Option<&str>| {
            launch::validate(&chosen.program, model.unwrap_or_default(), effort.unwrap_or_default(), profile.unwrap_or_default())
                .and_then(|options| self.engine.check_profile(options.profile.as_deref()).map(|()| options))
        };
        if named.is_some() && (wish.model.is_some() || wish.effort.is_some() || wish.profile.is_some()) {
            let options = valid(wish.model.as_deref(), wish.effort.as_deref(), wish.profile.as_deref()).map_err(launching)?;
            return Ok((chosen.program, options));
        }
        let best = chosen.top.iter().find(|pick| pick.program == chosen.program);
        let (model, effort, profile) = best.map_or((None, None, None), |pick| (pick.model.as_deref(), pick.effort.as_deref(), pick.profile.as_deref()));
        // How hard to think is theirs to say, also of one that AETHER chose, when that one knows the level.
        let asked = wish.effort.as_deref().and_then(|asked| valid(model, Some(asked), profile).ok());
        let options = asked.or_else(|| valid(model, effort, profile).ok()).unwrap_or_default();
        Ok((chosen.program, options))
    }

    /// Nobody shares a folder with an agent that is still there, and nobody starts from less than what there is.
    fn place(&self, order: &Order, at: usize, errand: &Errand, before: Option<&Run>, list: &[SessionInfo], mission: &str) -> Result<Tree, Snag> {
        let (runner, repo) = (&*self.engine.runner, self.repo.as_path());
        let named = |from: Option<&str>, title: &str| trees::name(runner, repo, from, title, mission).map(|plan| trees::tree_of(&plan)).map_err(launching);
        let task = *errand == Errand::Task;
        let title = if task { order.steps[at].title.clone() } else { format!("arregla {}", order.title) };
        // It goes on where the one before was, and what repairs the joined work does it where that is.
        let own = if task { before.map(|run| &run.tree) } else { order.tree.as_ref() };
        if let Some((tree, end)) = own.and_then(|tree| Some((tree, trees::tip(runner, repo, &tree.branch).transpose()?))) {
            let end = end?;
            return if free(list, tree) { Ok(Tree { base: end, ..tree.clone() }) } else { named(Some(&tree.branch), &title) };
        }
        if let Some((_, tip)) = order.behind(at).last().filter(|_| task) {
            // Exactly what that agent left, whatever happened to its branch since.
            return named(Some(&tip.branch), &title).map(|tree| Tree { base: tip.sha.clone(), ..tree });
        }
        let target = match &order.grant.land { Land::Into(branch) if trees::tip(runner, repo, branch)?.is_some() => Some(branch.as_str()), _ => None };
        named(target, &title)
    }

    // ---- launching ---------------------------------------------------------------------------------------------------

    pub(super) fn launch(&mut self, order: &Order, at: usize, run: &mut Run, task: &str) -> Result<(), Snag> {
        let (engine, repo) = (self.engine.clone(), self.repo.clone());
        let made = !Path::new(&run.tree.path).exists();
        trees::stand(&*engine.runner, &repo, &run.tree)?;
        let mut task = task.to_owned();
        // The one it takes over from may still be in its folder, with work that no commit holds.
        let before = order.steps[at].runs.iter().rev().nth(1).filter(|before| before.errand == run.errand && before.tree.path != run.tree.path);
        if let Some(before) = before.filter(|before| Path::new(&before.tree.path).exists()) {
            if trees::carry(&*engine.runner, &before.tree, &run.tree).is_err() {
                task.push_str(&format!("\n\nNo pude traer aquí lo que dejó sin commit. Está en `{}`: léelo ahí, sin cambiar nada en esa carpeta.", before.tree.path));
            }
        }
        let launched = self.start_mission(order, at, run, &task);
        if launched.is_err() && made && self.terminals().is_some_and(|list| free(&list, &run.tree)) {
            // Nothing runs there and nobody else knows that folder. One that cannot be removed stays, and harms nobody.
            let _ = worktree::remove(&*engine.runner, &trees::planned(&repo, &run.tree));
        }
        launched
    }

    fn start_mission(&self, order: &Order, at: usize, run: &mut Run, task: &str) -> Result<(), Snag> {
        let (engine, title) = (&self.engine, &order.steps[at].title);
        let web = self.web(order);
        let pointer = self.written(order, run, task, &run.mission, web)?;
        let options = launch::validate(&run.program, run.model.as_deref().unwrap_or_default(), run.effort.as_deref().unwrap_or_default(),
            run.profile.as_deref().unwrap_or_default()).map_err(launching)?;
        let request = MissionRequest {
            id: run.mission.clone(), plan: trees::planned(&self.repo, &run.tree), program: run.program.clone(), label: launch::label(&run.program).to_owned(),
            reason: format!("parte del encargo «{}»", clean(&order.title, 80)), task: pointer, note: None, launch: options, recommended: None, in_words: true,
            motive: Some(Motive { objective: clean(title, 300), why: format!("Encargo «{}»: {}", clean(&order.title, 80), clean(&order.grant.words, 300)) }),
            shared_images: Vec::new(), web_policy: web,
        };
        let memory = engine.assistant.memory().ok_or_else(|| launching("no puedo guardar lo que hago, así que no lancé nada"))?;
        let row = AuditEntry {
            id: uuid::Uuid::new_v4().to_string(), timestamp: now_ms(), action_kind: LAUNCH_AUDIT.to_owned(), target_session: Some(clean(&run.tree.path, 300)),
            payload: serde_json::json!({ "order": order.id, "step": order.steps[at].id, "mission": run.mission, "program": run.program, "branch": run.tree.branch }).to_string(),
            approved_by_user: true, execution_status: "pending".to_owned(),
        };
        memory.audit_insert(&row).map_err(|_| launching("no pude dejar constancia, así que no lancé nada"))?;
        let launched = engine.launch_mission_in_worktree(&request, false);
        let _ = memory.audit_update_status(&row.id, if launched.is_ok() { "ok" } else { "failed" });
        launched.map_err(launching)?;
        run.terminal = engine.missions.lock().unwrap().iter().find(|mission| mission.request.id == run.mission).map(|mission| mission.hosted.clone());
        Ok(())
    }

    /// Nobody is there to say yes to a search, so it is only for orders that ask for it or a user who always allows it.
    fn web(&self, order: &Order) -> Policy {
        if self.engine.cloud_git_only(&self.repo) { return Policy::No; }
        let words: Vec<&str> = std::iter::once(order.grant.words.as_str()).chain(order.grant.later.iter().map(|said| said.words.as_str())).collect();
        match mission_web::current(&words.join("\n"), "").effective(self.engine.read_only_host()) { Policy::Ask => Policy::No, policy => policy }
    }

    /// Writes what an agent has to do where it can read it whole, and gives the line that is typed in its terminal.
    fn written(&self, order: &Order, run: &Run, task: &str, id: &str, web: Policy) -> Result<String, Snag> {
        let (words, git_only) = (&order.grant.words, self.engine.cloud_git_only(&self.repo));
        let task = if git_only && task.contains(says::JOINS) { format!("{task}\n\n{}", says::MAY_JOIN) } else { task.to_owned() };
        let context = if words.chars().count() <= says::WORDS_CHARS { String::new() } else {
            format!("El usuario escribió el encargo completo así. Tu parte es solo la de `objective`.\n\n{words}")
        };
        let brief = HandoffBrief {
            objective: task, context,
            project: Some(ProjectFacts::Worktree {
                name: self.repo.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(), repo: self.repo.to_string_lossy().into_owned(),
                branch: run.tree.branch.clone(), source_branch: None, base: says::short(&run.tree.base).to_owned(), worktree: run.tree.path.clone(),
            }),
            ..HandoffBrief::default()
        };
        let handoff = Handoff::build_unrecorded(brief, &self.repo, None).map_err(launching)?.within_order();
        let handoff = if git_only { handoff.with_git_only() } else { handoff };
        let handoff = handoff.with_web_notice(web.notice(&run.program)).map_err(launching)?;
        if let Danger::Deny(why) = launch_danger(handoff.markdown()) {
            return Err(Snag::Yours(format!("no puedo pasarle ese texto a un agente: {why}")));
        }
        let store = self.engine.handoff_store.lock().unwrap().clone().ok_or_else(|| launching("no tengo dónde dejar la tarea del agente"))?;
        let path = store.write(&self.repo, id, &handoff).map_err(launching)?;
        let pointer = format!("{} {}", agents::HANDOFF_TASK, path.to_string_lossy());
        if clean_message(&pointer) != pointer { return Err(launching("la ruta de la tarea no se puede escribir en una terminal")); }
        Ok(pointer)
    }

    // ---- looking -----------------------------------------------------------------------------------------------------

    pub(super) fn look(&mut self, order: &Order, run: &mut Run) -> Look {
        let Some(list) = self.terminals().filter(|_| self.sees()) else { return Look::Unseen(UNSEEN.to_owned()) };
        let (events, now) = (self.engine.assistant.events_arc(), now_ms());
        let terminal = terminal_of(&list, run);
        if let Some(terminal) = terminal {
            run.terminal = Some(terminal.id.clone());
            if let Some(session) = wait_for::session_in(terminal) { run.session = Some(session); }
        } else if run.terminal.is_none() {
            return Look::Never;
        }
        let Some(terminal) = terminal.filter(|terminal| terminal.alive) else { return self.gone(order, run, terminal, &events) };
        if let Some(look) = self.untold(run, terminal, &events, now) { return look; }
        let asks = self.host().is_ok_and(|host| host_waiting(&*host, terminal, &waiting_sessions(&events)));
        let watched = self.watch(run, &list, now);
        // Told once it stays there, and not while it is only drawn.
        let asking = asks.then(|| *watched.asking.get_or_insert(now));
        if asking.is_none() { watched.asking = None; }
        if let Some(since) = asking {
            let what = permission(&events, run);
            return if now.saturating_sub(since) >= ASKING_MS { Look::Asks { what, here: false } } else { Look::Busy(doing(&events, run)) };
        }
        let news = watched.look.news(run.since_ms, Some(&list), &events, now);
        match news {
            None | Some(News::Late) => Look::Busy(doing(&events, run)),
            Some(News::Rested { left, .. }) if left.any() => Look::Busy("espera algo que dejó en marcha".to_owned()),
            Some(News::Rested { asks, .. }) => {
                let text = run.session.as_deref().and_then(|session| wait_for::said(&events, session, run.since_ms)).unwrap_or_default();
                self.ended(order, run, &text, asks)
            }
            Some(News::Asking) => Look::Asks { what: "Te hace una pregunta con opciones".to_owned(), here: false },
            Some(News::Interrupted) => Look::Asks { what: "Me interrumpieron antes de terminar. ¿Sigo donde iba?".to_owned(), here: true },
            Some(News::Failed) => failed(&events, run),
            Some(News::Silent) => self.silent(order, run, terminal, now),
            Some(News::Ended | News::Exited(_) | News::Gone) => self.gone(order, run, Some(terminal), &events),
        }
    }

    /// What is watched of an agent, from the last thing it was told on.
    fn watch(&mut self, run: &Run, list: &[SessionInfo], now: u64) -> &mut Watched {
        let old = self.watched.get(&run.mission).is_none_or(|watched| watched.since != run.since_ms || now.saturating_sub(watched.last) > ASLEEP_MS);
        if old {
            let agent = run.terminal.as_deref().and_then(|id| wait_for::Agent::in_terminal(list, id)).unwrap_or_default();
            let settle = *self.engine.settle.lock().unwrap();
            self.watched.insert(run.mission.clone(), Watched { look: wait_for::Look::new(agent, settle, now), since: run.since_ms, last: now, asking: None });
        }
        let watched = self.watched.get_mut(&run.mission).expect("it was just put there");
        watched.last = now;
        watched
    }

    /// Whether its task never got to it, or is still on its way. Nothing when it got there.
    fn untold(&self, run: &Run, terminal: &SessionInfo, events: &[AgentEvent], now: u64) -> Option<Look> {
        let opening = || Some(Look::Busy("abre su terminal".to_owned()));
        let track = self.engine.mission_deliveries.lock().unwrap().get(&run.mission).filter(|track| track.hosted == terminal.id).cloned();
        match track.map(|track| track.phase()) {
            Some(deliver::Phase::Sent) => return None,
            Some(deliver::Phase::Waiting) => return opening(),
            Some(deliver::Phase::Retryable) => return Some(Look::Untold { fault: true }),
            Some(deliver::Phase::PossiblyWritten) | None => {}
        }
        // It was launched, or told something, by a process that is not there any more.
        let worked = run.session.as_deref().is_some_and(|session| {
            own(events, session, run.since_ms).any(|event| matches!(event.kind, Kind::Prompt | Kind::ModelCall | Kind::Message | Kind::Reasoning | Kind::ToolStart | Kind::TurnEnd))
        });
        if worked || self.told.contains(&run.mission) || self.audited(run, &[DELIVERY_AUDIT, ACTION_WRITE]) { return None; }
        if now.saturating_sub(run.since_ms) < UNTOLD_MS { opening() } else { Some(Look::Untold { fault: false }) }
    }

    /// Whether AETHER wrote down that it did one of these things, and did it, in the terminal of an agent since it was last
    /// told something.
    fn audited(&self, run: &Run, kinds: &[&str]) -> bool {
        let Some((hosted, memory)) = run.terminal.as_ref().zip(self.engine.assistant.memory()) else { return false };
        // A discarded mission is written down by its branch.
        let (host, reference, branch) = (format!("host={hosted} "), format!("t-{hosted} "), format!("| {} ", run.tree.branch));
        memory.audit_list(AUDIT_ROWS).iter().any(|row| {
            row.timestamp >= run.since_ms && row.execution_status == "ok" && kinds.contains(&row.action_kind.as_str())
                && row.target_session.as_ref().is_some_and(|target| { let target = format!("{target} "); target.contains(&host) || target.contains(&reference) || target.ends_with(&branch) })
        })
    }

    /// An agent whose program is not there any more. What it finished before is finished.
    fn gone(&self, order: &Order, run: &Run, terminal: Option<&SessionInfo>, events: &[AgentEvent]) -> Look {
        if let Some(session) = run.session.as_deref().filter(|session| turn_closed(events, session, run.since_ms)) {
            let text = wait_for::said(events, session, run.since_ms).unwrap_or_default();
            return self.ended(order, run, &text, asks_user(&text));
        }
        // Closed from AETHER, or left with the command of its own program.
        let left = terminal.is_some_and(|terminal| terminal.exit_code == Some(0)) && run.session.is_some();
        if left || self.audited(run, &CLOSING_AUDITS) { return Look::Closed; }
        Look::Gone { fault: terminal.is_some() }
    }

    /// An agent that does nothing more, with the last thing it said.
    fn ended(&self, order: &Order, run: &Run, text: &str, asks: bool) -> Look {
        if stopped::signed_out(text) { return signed_out(run); }
        match trees::left(&*self.engine.runner, &run.tree, &start(order, run)) {
            Ok(left) => stopped::closed(&run.errand, &left, text, asks),
            // Somebody removed its folder. Its branch may still have what it did.
            Err(_) if !Path::new(&run.tree.path).exists() => match trees::tip(&*self.engine.runner, &self.repo, &run.tree.branch) {
                Ok(Some(end)) if end != start(order, run) => Look::Ready(end),
                _ => Look::Gone { fault: true },
            },
            Err(Snag::Busy(why) | Snag::Yours(why)) => Look::Unseen(why),
            Err(Snag::Trouble { said, .. }) => Look::Unread(said),
        }
    }

    /// Nothing is heard of it. Of a program whose words nobody records, its screen can say that it ended.
    fn silent(&self, order: &Order, run: &Run, terminal: &SessionInfo, now: u64) -> Look {
        if run.session.is_none() {
            let screen = wait_for::screen(&self.engine, &terminal.id).unwrap_or_default();
            if let look @ (Look::Ready(_) | Look::Unfinished(_)) = self.ended(order, run, &screen, false) {
                if stopped::says_it_closed(&screen) { return look; }
            }
        }
        let minutes = terminal.idle_ms.unwrap_or_else(|| now.saturating_sub(run.since_ms)) / 60_000;
        Look::Stuck(format!("lleva {} min sin dar señales", minutes.max(1)))
    }

    // ---- telling -----------------------------------------------------------------------------------------------------

    pub(super) fn tell(&mut self, order: &Order, run: &mut Run, text: &str) -> Result<(), Snag> {
        let list = self.terminals().ok_or_else(blind)?;
        let (host, events) = (self.host()?, self.engine.assistant.events_arc());
        let terminal = terminal_of(&list, run).filter(|terminal| terminal.alive);
        if terminal.is_some_and(|terminal| host_waiting(&*host, terminal, &waiting_sessions(&events))) {
            return Err(Snag::Busy("espera a que respondas en su terminal".to_owned()));
        }
        let fell = |said: String| Snag::new(Problem::Fell, "", said);
        let text = self.sendable(order, run, text)?;
        let Some(terminal) = terminal else {
            // Its session is opened again where it was, with all it knew.
            let session = run.session.clone().ok_or_else(|| fell("no sé cuál era su sesión".to_owned()))?;
            let hosted = self.engine.resume_own(&session, &run.tree.path).map_err(fell)?;
            self.engine.mission_deliveries.lock().unwrap().remove(&run.mission);
            run.terminal = Some(hosted.clone());
            self.engine.deliver_first(hosted, text, false, None, None);
            return Ok(());
        };
        let target = targets(std::slice::from_ref(terminal)).pop();
        let (target, owner) = target.and_then(|target| { let owner = target.owner.clone()?; Some((target, owner)) })
            .ok_or_else(|| fell("su terminal no acepta mensajes".to_owned()))?;
        run.terminal = Some(terminal.id.clone());
        self.engine.assistant.execute_approved_global_write(&target, &owner, &text, true).map_err(|e| fell(e.message))?;
        self.told.insert(run.mission.clone());
        if let Some(track) = self.engine.mission_deliveries.lock().unwrap().get(&run.mission) { track.set(deliver::Phase::Sent); }
        Ok(())
    }

    /// What fits in a line is typed. The rest is read from a file, so that nothing of it is lost on the way.
    fn sendable(&self, order: &Order, run: &Run, text: &str) -> Result<String, Snag> {
        let line = text.chars().count() <= TYPED_CHARS && clean_message(text) == text && !text.starts_with(['!', '/', '#', '@']);
        if line { Ok(text.to_owned()) } else { self.written(order, run, text, &new_shortid(), self.web(order)) }
    }

    // ---- judging -----------------------------------------------------------------------------------------------------

    pub(super) fn judge(&mut self, order: &Order, at: usize, run: &Run, sha: &str) -> Judged {
        let key = (run.mission.clone(), sha.to_owned());
        if let Some(answer) = self.judging.get(&key) {
            let judged = match answer.try_recv() {
                Err(TryRecvError::Empty) => return Judged::Going,
                Ok(judged) => judged,
                Err(TryRecvError::Disconnected) => Judged::Nobody("el revisor se cortó".to_owned()),
            };
            self.judging.remove(&key);
            return judged;
        }
        let base = start(order, run);
        if base == sha { return Judged::Nobody("no cambió nada".to_owned()); }
        let (engine, repo, title, asked) = (self.engine.clone(), self.repo.clone(), order.steps[at].title.clone(), says::asked_of(order, at));
        let (program, model, sha) = (run.program.clone(), run.model.clone(), sha.to_owned());
        let (sender, receiver) = channel();
        std::thread::spawn(move || {
            let judged = match engine.compare_work(&title, &asked, (&program, model.as_deref()), &repo, &base, &sha) {
                Ok((0, _)) => Judged::Fine,
                Ok((_, missing)) => Judged::Short(missing),
                Err(why) => Judged::Nobody(why),
            };
            let _ = sender.send(judged);
        });
        self.judging.insert(key, receiver);
        Judged::Going
    }

    pub(super) fn strays(&self, order: &Order, branch: &str) -> Result<usize, Snag> {
        // An agent that waited for another one starts from commits of this order.
        let tips = order.tips();
        let agents = order.steps.iter().filter(|step| matches!(step.work, Work::Agent { .. }));
        let starts: Vec<String> = agents.filter_map(|step| step.runs.first()).map(|run| run.tree.base.clone()).filter(|base| !tips.iter().any(|tip| tip.sha == *base)).collect();
        trees::strays(&*self.engine.runner, &self.repo, branch, &starts)
    }
}

/// The row that says that the first task got to an agent.
const DELIVERY_AUDIT: &str = "aether_task";
/// The rows that say that the user closed a terminal.
const CLOSING_AUDITS: [&str; 3] = [ACTION_KILL, "aether_delete_agent", "aether_discard_mission"];

fn signed_out(run: &Run) -> Look { Look::Asks { what: format!("{} pide iniciar sesión", launch::label(&run.program)), here: false } }

/// Its turn stopped at an error.
fn failed(events: &[AgentEvent], run: &Run) -> Look {
    let last = run.session.as_deref().and_then(|session| own(events, session, run.since_ms).rev().find(|event| event.kind == Kind::Error));
    let said = last.and_then(|event| event.text.as_deref().or(event.detail.as_deref())).map(crate::assistant::redact).unwrap_or_default();
    if stopped::out_of_quota(&said) { return Look::NoQuota(cut(&said, 240)); }
    if stopped::signed_out(&said) { return signed_out(run); }
    Look::Stuck(if said.trim().is_empty() { "se detuvo por un error".to_owned() } else { format!("se detuvo por un error: {}", cut(&said, 200)) })
}
