//! The dispatch tools AETHER's model can call: `recommend_agent` (read-only), `dispatch_mission` (one confirmation
//! for worktree + agent + first instruction) and `mission_status` (read-only mission history and current diff).
//!
//! A mission reuses what already exists: `worktree` for the isolated folder, the `term_spawn` gate and audit of
//! `assistant::actions` for the agent (ConPTY host, Job Object, allowlist), `deliver_later` for the first
//! instruction (it never types into a question the agent asks the user), and `verify::git` for the diff.
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use super::{diff, effective, models, router, watch, worktree};
use crate::aether::edit::handoff::HandoffBrief;
use crate::aether::protocol::Call;
use crate::aether::stages::Stage;
use crate::aether::{agents, workspace, Aether, AetherEvent, ConsoleMessage, ConfirmPart, Op, ToolOutcome};
use crate::assistant::actions::{launch, RawProposal};
use crate::assistant::clean;
use crate::terminal::protocol::LaunchOptions;
use crate::aether::direct::deliver::{Phase as DeliveryPhase, Track as DeliveryTrack};
use crate::terminal::protocol::SessionInfo;

mod history;
pub(crate) mod comparison;

/// Missions remembered by this run (settled ones go first).
const MAX_KEPT: usize = 16;
/// Paths named in one diff summary.
const SUMMARY_FILES: usize = 8;
/// The words when the terminal host cannot be reached, and what to do.
const NO_HOST: &str = "no hay conexión con las terminales de Radar: el host de terminales no está activo; abre Radar (o reinicíalo) e inténtalo de nuevo";
const NO_PROGRAMS: &str = "no se pudo consultar los programas disponibles del host de terminales; reinicia Radar e inténtalo de nuevo";

/// What a folder mission's card and status say about it: nothing isolates it from the folder's contents.
pub(crate) const FOLDER_NOTICE: &str = "Sin worktree Git: el agente trabaja directamente sobre esta carpeta (sin rama aislada)";
/// What a folder mission says when the folder is a Git repository whose `HEAD` has no commits yet.
pub(crate) const NO_COMMITS_NOTICE: &str = "Repositorio Git sin commits todavía: no se puede crear worktree ni rama; el agente trabaja directamente sobre esta carpeta";

/// Honest notice explaining why a launch works directly in a folder without an isolated Git worktree.
pub(crate) fn folder_notice(reason: worktree::FolderReason) -> &'static str {
    match reason {
        worktree::FolderReason::NoGit => FOLDER_NOTICE,
        worktree::FolderReason::NoCommits => NO_COMMITS_NOTICE,
    }
}

/// Where an agent with no branch of its own works, as its launch screen says it.
pub(in crate::aether) fn folder_place(path: &str) -> String { folder_place_for(path, None) }

/// Where an agent working directly in a folder runs, distinguishing normal Git repos from `NoGit` / `NoCommits`.
pub(crate) fn folder_place_for(folder: &str, reason: Option<worktree::FolderReason>) -> String {
    let path = clean(folder, 200);
    match reason {
        None => format!("directo en {path}, sin rama aparte"),
        Some(worktree::FolderReason::NoGit) => format!("directo en {path} (carpeta sin Git, sin rama aislada)"),
        Some(worktree::FolderReason::NoCommits) => format!("directo en {path} (repositorio Git sin commits todavía; trabaja directo en la carpeta sin rama aislada)"),
    }
}

pub(in crate::aether) struct PlannedMission {
    pub request: MissionRequest,
    pub danger: Vec<String>,
    brief: Option<HandoffBrief>,
    explicit: bool,
    means: super::ranking::Means,
}

/// Programs whose missions carry a CLI web policy (`missionWeb`) in every launch, with or without explicit web access.
pub(in crate::aether) fn mission_web_required(program: &str) -> bool {
    use crate::terminal::protocol::{PROGRAM_CLAUDE, PROGRAM_CODEX, PROGRAM_OPENCODE};
    matches!(program, PROGRAM_CLAUDE | PROGRAM_CODEX | PROGRAM_OPENCODE)
}

/// Placeholder web policy for compatibility probes: both preflight and the model selector only need to know whether the
/// launch will carry `missionWeb`; the real bridge or native config is built just before the approved launch.
pub(in crate::aether) fn mission_web_preview(program: &str) -> Option<crate::terminal::protocol::MissionWeb> {
    mission_web_required(program).then_some(crate::terminal::protocol::MissionWeb(
        crate::aether::mission_web::LaunchConfig::Blocked,
    ))
}

/// Everything the user is asked to approve, decided before anything exists.
#[derive(Debug, Clone)]
pub(crate) struct MissionRequest {
    pub id: String,
    pub plan: worktree::Plan,
    pub program: String,
    pub label: String,
    pub reason: String,
    pub task: String,
    /// Why what the request chose (model, effort, profile) was dropped and is asked again in the launch choice.
    pub note: Option<String>,
    /// The model, effort and profile the user chose for the agent; empty when none was chosen.
    pub launch: LaunchOptions,
    /// Gentle Shell only: what `recommend_agent` advises for this task. The launch choice and the card show it beside
    /// what will launch; it never changes what launches by itself.
    pub recommended: Option<launch::Recommended>,
    /// No launch choice is shown for this request (a client without a launch picker): its card is the only place the recommendation is
    /// seen, so it also says that the answer may name another model, effort or profile.
    pub in_words: bool,
    /// A mission with a handoff: what it is asked and why, from the handoff's brief. Its `task` only points to the file.
    pub motive: Option<Motive>,
    /// Temporary image copies created by AETHER (`shared_images`) for this mission, listed on the card.
    pub shared_images: Vec<crate::aether::shared_images::Shared>,
    /// Saved web mode resolved against the trusted original user turn, never model-authored task text.
    pub web_policy: crate::aether::mission_web::Policy,
}

/// What a mission with a handoff is asked (the handoff's objective) and why (its context).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Motive {
    pub objective: String,
    pub why: String,
}

/// Characters kept of a mission's objective and of its reason: what a handoff section keeps.
const MOTIVE_CHARS: usize = 480;
/// `now` of a mission whose agent no session observed.
const NO_SESSION: &str = "sin datos: no se observó ninguna sesión de su agente";

/// The mission as AETHER records it at the launch and explains it later: what it was asked (the handoff's objective,
/// else the task typed to the agent without AETHER's closing line) and why (the handoff's context; a typed task has none).
fn brief_of(m: &MissionRequest, created_ms: u64) -> crate::persistence::MissionBrief {
    let typed = task_without_closing_instruction(&m.task);
    let (objective, why) = match &m.motive {
        Some(motive) => (motive.objective.as_str(), Some(motive.why.as_str())),
        None => (typed, None),
    };
    crate::persistence::MissionBrief {
        id: m.id.clone(), created_ms, slug: m.plan.slug.clone(), branch: m.plan.branch.clone(),
        worktree: m.plan.path.to_string_lossy().into_owned(),
        objective: clean(objective, MOTIVE_CHARS), why: why.map(|w| clean(w, MOTIVE_CHARS)).filter(|w| !w.is_empty()),
    }
}

/// How far a mission got, from what was observed and nothing else: what the user did to it (`/discard`, `/merge`),
/// the state of its agent's session (`agents::mission_session`; `None`: none observed), and its Git read now.
pub(super) fn phase(m: &Mission, session: Option<&str>, git: &Result<diff::MissionDiff, String>) -> String {
    if m.discarded { return "descartada con /discard".to_owned(); }
    if m.merged.is_some() { return "integrada con /merge".to_owned(); }
    let agent = match session {
        None => "sin sesión observada de su agente",
        Some("working") => "trabajando",
        Some("ended_ok") => "su sesión terminó sin error observado; no acredita la entrega",
        Some("ended_failed") => "su sesión terminó con error",
        Some("ended_result_unobserved") => "su sesión terminó; resultado no observado",
        Some(_) => "sin eventos recientes de su sesión; no se sabe si terminó",
    };
    if let Some(reason) = m.request.plan.resolved_folder_reason() {
        return match reason {
            worktree::FolderReason::NoGit => format!("{agent}; sin worktree Git: trabaja directamente sobre la carpeta, no hay rama ni diff que leer"),
            worktree::FolderReason::NoCommits => format!("{agent}; repositorio Git sin commits todavía: trabaja directamente sobre la carpeta, no hay rama ni diff que leer"),
        };
    }
    let git = match git {
        Err(_) => "Git: sin datos",
        Ok(d) if d.is_empty() => "Git: sin commits ni cambios todavía",
        Ok(d) => match (d.head.as_deref().is_some_and(|h| h != m.request.plan.commit_base), d.uncommitted.is_empty()) {
            (true, true) => "Git: con commits, árbol limpio",
            (true, false) => "Git: con commits y cambios sin commitear",
            (false, _) => "Git: cambios sin commitear, ningún commit todavía",
        },
    };
    format!("{agent}; {git}")
}

impl MissionRequest {
    /// The options a host compatibility check needs before the approved launch attaches the actual web policy and shared
    /// Cargo flag: the model, effort and profile of this request, whether the worktree asks for shared Cargo, and whether
    /// the launch will carry `missionWeb`. `keep_choices` is false when another agent tab would drop this request's model.
    pub(in crate::aether) fn host_check_options_for(&self, program: &str, keep_choices: bool) -> LaunchOptions {
        let mut options = if keep_choices && program == self.program { self.launch.clone() } else { LaunchOptions::default() };
        options.shared_cargo_target = !self.plan.is_folder();
        options.mission_web = mission_web_preview(program);
        options
    }

    /// `host_check_options_for` for this request's own program.
    pub(in crate::aether) fn host_check_options(&self) -> LaunchOptions {
        self.host_check_options_for(&self.program, true)
    }

    /// What the agent is for: the objective AETHER recorded for a delegation (whose task only points to its handoff),
    /// else its task without the closing line every mission gets.
    pub fn purpose(&self) -> &str {
        if let Some(objective) = self.motive.as_ref().map(|m| m.objective.trim()).filter(|o| !o.is_empty()) { return objective; }
        task_without_closing_instruction(&self.task)
    }

    /// What the confirmation says it will do.
    pub fn summary(&self) -> String {
        let task = if self.task.is_empty() { crate::aether::NO_TASK.to_owned() } else { format!("con la tarea «{}»", clean(&self.task, crate::aether::FIRST_TASK_CHARS)) };
        let said = format!("{} {task}", self.plan_text());
        match self.plan.folder_notice() {
            Some(notice) => format!("{said}. {notice}"),
            None => said,
        }
    }

    /// The plan for the card: the decision on its first line, then one line for each fact, as `Name: value`: what was
    /// chosen for the agent and why (`launch::card_lines`), then where it will work.
    fn card_text(&self) -> String {
        let (label, path) = (clean(&self.label, 40), clean(&self.plan.path.to_string_lossy(), 200));
        let folder = self.plan.is_folder();
        let mut lines = vec![if folder { format!("Lanzar {label} directamente en la carpeta") } else { format!("Crear un worktree aislado y lanzar {label}") }];
        lines.extend(launch::card_lines(&self.launch, &label, &self.reason, self.recommended.as_ref(), self.in_words));
        lines.push(format!("Carpeta: {path}"));
        lines.push(self.web_policy.notice(&self.program).to_owned());
        if let Some(notice) = self.plan.folder_notice() {
            lines.push(notice.to_owned());
        } else {
            lines.push(format!("Rama: {}", self.plan.branch));
            lines.push(format!("Base: commit {} de {}; los cambios sin commitear de tu árbol no entran", short(&self.plan.commit_base), clean(&self.plan.repo.to_string_lossy(), 200)));
        }
        lines.join("\n")
    }

    /// Where the agent will work, in the one line its launch screen has for it (`launch_selection::Facts`).
    pub fn place_text(&self) -> String {
        if let Some(reason) = self.plan.resolved_folder_reason() {
            return folder_place_for(&self.plan.path.to_string_lossy(), Some(reason));
        }
        format!(
            "rama y carpeta propias ({}) desde {} de {}; tus cambios sin commitear no entran",
            self.plan.branch, short(&self.plan.commit_base), clean(&self.plan.repo.to_string_lossy(), 200),
        )
    }

    /// What was chosen for the agent, and why this one: the words both forms of the plan share.
    fn launch_words(&self) -> (String, String) {
        match &self.recommended {
            Some(rec) => (launch::describe_gentle(&self.launch, rec), match launch::recommendation_note(rec, self.in_words) {
                note if note.is_empty() => clean(&self.reason, 160),
                note => format!("{}; {note}", clean(&self.reason, 160)),
            }),
            None => (launch::describe(&self.launch), clean(&self.reason, 160)),
        }
    }

    /// The worktree and the agent started in it, without the task. A Gentle Shell launch always says its model, effort
    /// and profile against the recommended ones; every other program says only what was chosen, as before.
    fn plan_text(&self) -> String {
        let (launch, why) = self.launch_words();
        if self.plan.is_folder() {
            return format!("lanzar {}{launch} directamente en la carpeta {} ({why})", clean(&self.label, 40), clean(&self.plan.path.to_string_lossy(), 200));
        }
        format!(
            "crear un worktree aislado en {} (rama {}, desde el commit {} de {}; los cambios sin commitear de tu árbol no entran) y lanzar {}{launch} allí ({why})",
            clean(&self.plan.path.to_string_lossy(), 200), self.plan.branch, short(&self.plan.commit_base),
            clean(&self.plan.repo.to_string_lossy(), 200), clean(&self.label, 40),
        )
    }

    /// The same said apart for the card (chat-prompts-y-estado S1a): the plan, then the task under who receives it.
    pub fn parts(&self) -> Vec<ConfirmPart> {
        let mut parts = if self.task.is_empty() {
            vec![ConfirmPart::action(format!("{}\nTarea: {}", self.card_text(), crate::aether::NO_TASK))]
        } else {
            vec![ConfirmPart::action(self.card_text()), ConfirmPart::prompt(format!("Tarea para {}", clean(&self.label, 40)), clean(task_without_closing_instruction(&self.task), crate::aether::FIRST_TASK_CHARS))]
        };
        if !self.shared_images.is_empty() {
            parts.push(ConfirmPart::data(crate::aether::SHARED_LABEL, crate::aether::shared_images::card_lines(&self.shared_images)));
        }
        parts
    }
}

/// A worktree refusal with what to do about it.
/// Gentle Shell, when it can be started and its launch catalog has `model` (a `provider/model` name, in either spelling
/// of the Antigravity bridge).
pub(in crate::aether) fn gentle_shell_serves(model: &str, programs: &[crate::terminal::protocol::ProgramInfo]) -> Option<String> {
    let program = crate::terminal::protocol::PROGRAM_GENTLE_SHELL;
    let canonical = crate::terminal::gentle_profiles::canonical_model(model);
    (programs.iter().any(|p| p.id == program && p.available) && crate::terminal::launch_models::gentle_shell_names().contains(&canonical.as_str())).then(|| program.to_owned())
}

pub(in crate::aether) fn task_without_closing_instruction(task: &str) -> &str {
    use crate::aether::edit::handoff::{FINISH_LINE, SHORT_FINISH_LINE, TASK_DONE_INSTRUCTION};
    let body = [FINISH_LINE, SHORT_FINISH_LINE, TASK_DONE_INSTRUCTION].into_iter()
        .find_map(|instruction| task.strip_suffix(instruction)).map_or(task, str::trim_end);
    use crate::aether::mission_web::Policy;
    [crate::aether::edit::handoff::WEB_RESEARCH_GUIDANCE, Policy::No.notice(""), Policy::Ask.notice(""),
        Policy::Yes.notice("codex"), Policy::Yes.notice("claude"), Policy::Yes.notice("")]
        .into_iter().find_map(|notice| body.strip_suffix(notice)).map_or(body, str::trim_end)
}

/// `task` followed by AETHER's closing line, when there is a task and the two fit in what a terminal is sent at once.
pub(in crate::aether) fn with_finish(task: String) -> String {
    use crate::aether::edit::handoff::{with_closing_instruction, FINISH_LINE, SHORT_FINISH_LINE};
    if [FINISH_LINE, SHORT_FINISH_LINE].iter().any(|line| task.contains(line) && !task.ends_with(line)) { return task; }
    with_closing_instruction(task, &[FINISH_LINE, SHORT_FINISH_LINE])
}

fn plan_refusal(why: &str, named_slug: bool) -> String {
    if why.contains("ningún commit") { return format!("{why}: haz un commit inicial (git commit) y vuelve a pedirlo"); }
    if named_slug && why.starts_with("ya existe la carpeta de la misión «") {
        return format!("{why}; el usuario pidió ese nombre: pregúntale qué hacer y no elijas otro slug por tu cuenta");
    }
    format!("{why}; revisa la carpeta del repositorio o usa otro nombre corto (slug) e inténtalo de nuevo")
}

#[derive(Debug, Clone)]
pub(crate) struct Mission {
    pub request: MissionRequest,
    /// The host terminal its agent runs in: the one the dispatch started, then the new one a typed `/restart` of it
    /// started (`Aether::mission_restarted`).
    pub hosted: String,
    pub started_ms: u64,
    /// Why it settled, once it has.
    pub settled: Option<String>,
    /// Failure reason when the watch settled with an error, timeout, or early stop.
    pub failed: Option<String>,
    /// The merge commit, once the user's typed `/merge` integrated its branch into the source repository.
    pub merged: Option<String>,
    /// The user's typed `/discard` removed its worktree and its branch.
    pub discarded: bool,
    /// When it settled (ms since the epoch), once it has.
    pub settled_ms: Option<u64>,
    /// What the settle read of its branch when the branch could be integrated as it stood (`readiness`): `None` for a
    /// mission still running, one without changes, one already merged, or one whose branch was not ready.
    pub ready: Option<Ready>,
}

impl Mission {
    /// Whether the user stopped its agent, also when that came after its result.
    pub(in crate::aether) fn stopped_by_user(&self) -> bool {
        self.settled.as_deref().is_some_and(|why| why.starts_with(watch::STOPPED_BY_USER))
    }
}

/// A settled mission's branch that can be integrated as it stands, read with the generic tool's facts when it settled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ready {
    /// The branch it would be integrated into.
    pub base: String,
    pub ahead: u64,
    pub behind: u64,
    /// The files its commits and its worktree changed, as `diff` reads them (at most `SUMMARY_FILES`).
    pub files: Vec<String>,
}

/// What the Bandeja lists of a mission of this run that waits for the user (bandeja S2): it settled, it was neither
/// merged nor discarded, and it either failed or left a branch ready to integrate. Read from memory: no git, no terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MissionNote {
    pub id: String,
    pub slug: String,
    /// The agent it ran with, as its launch names it («Claude Code»).
    pub label: String,
    pub branch: String,
    pub folder: String,
    /// The host terminal its agent runs in (empty when none was started).
    pub hosted: String,
    pub settled_ms: u64,
    pub outcome: MissionOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MissionOutcome {
    /// Why it settled with an error, a timeout or an early stop.
    Failed(String),
    Ready(Ready),
}

fn short(id: &str) -> &str { &id[..id.len().min(7)] }

fn now_ms() -> u64 { crate::collector::now_ms() }

/// Six hex digits that tell missions with the same slug apart.
pub(in crate::aether) fn new_shortid() -> String { uuid::Uuid::new_v4().simple().to_string()[..6].to_owned() }

/// A mission may use a repository that is itself a configured project root.
/// This does not change ordinary start_agent or filesystem-tool authorization.
impl Aether {
    /// Worktree/source pairs for display grouping only: remembered missions plus at most 64
    /// observed project paths. External Git metadata uses a bounded cache; no authorization changes.
    pub(crate) fn mission_project_groups(&self) -> Vec<(String, String)> {
        let mut groups: Vec<_> = self.missions.lock().unwrap().iter().rev().take(MAX_KEPT).rev().map(|m| (
            m.request.plan.path.to_string_lossy().into_owned(),
            m.request.plan.repo.to_string_lossy().into_owned(),
        )).collect();
        for path in self.assistant.recent_visible_projects(64) {
            if groups.iter().any(|(p, _)| crate::assistant::norm(p) == crate::assistant::norm(&path)) { continue; }
            if let Some(tree) = workspace::worktree_project(Path::new(&path)) {
                groups.push((path, tree.parent.to_string_lossy().into_owned()));
            }
        }
        groups
    }

    pub(in crate::aether) fn mission_repo_allowed(&self, repo: &Path) -> Result<(), String> {
        let real = workspace::real_path(repo)?;
        if self.roots().iter().any(|r| workspace::real_path(Path::new(r)).is_ok_and(|root| real.starts_with(root))) {
            Ok(())
        } else {
            Err("esa carpeta no está dentro de tus raíces de trabajo".into())
        }
    }

    /// `isolation: "folder"` (or automatic folder resolution for non-Git / 0-commit repos): the folder the agent will
    /// work in directly. It passes the rules every local folder tool uses (guarded, inside a saved root) and is either
    /// not a Git repository (zero git commands) or a non-bare Git repository without commits yet.
    fn folder_mission_folder(&self, folder: &str) -> Result<(std::path::PathBuf, worktree::FolderReason), String> {
        if !self.guarded_root_folder(folder) {
            return Err("esa carpeta no está dentro de tus raíces de trabajo o no es una carpeta local permitida; añádela con add_root o elige otra".into());
        }
        let real = workspace::real_path(Path::new(folder.trim()))?;
        if let Some(reason) = worktree::folder_reason(self.runner.as_ref(), &real) {
            return Ok((real, reason));
        }
        let repo = worktree::git_ancestor(&real).unwrap_or_else(|| real.clone());
        Err(format!(
            "esa carpeta es un repositorio Git o está dentro de uno ({}): isolation «folder» es solo para carpetas sin Git o repositorios sin commits todavía; usa el modo normal (sin isolation) para trabajar en un worktree aislado",
            clean(&repo.to_string_lossy(), 200),
        ))
    }

    /// The commit a mission of this run is unchanged from: `folder` is its worktree and it holds no commit and no diff
    /// since it was created. `None` for any other folder, a mission with changes, or one whose changes cannot be read
    /// (unknown is never said as "no changes").
    pub(crate) fn mission_unchanged(&self, folder: &str) -> Option<String> {
        let wanted = crate::assistant::norm(folder);
        let plan = self.missions.lock().unwrap().iter().rev()
            .find(|m| crate::assistant::norm(&m.request.plan.path.to_string_lossy()) == wanted).map(|m| m.request.plan.clone())?;
        if plan.is_folder() { return None; }
        let (_, unchanged) = mission_changes(&plan);
        unchanged.then(|| short(&plan.commit_base).to_owned())
    }

    /// The missions of this run that wait for the user (bandeja S2), newest first: settled, neither merged nor
    /// discarded, and failed or left with a branch ready to integrate. Read from memory only: no git, no terminal.
    pub(crate) fn inbox_missions(&self) -> Vec<MissionNote> {
        self.missions.lock().unwrap().iter().rev().filter(|m| m.merged.is_none() && !m.discarded).filter_map(|m| {
            let outcome = match (&m.failed, &m.ready) {
                (Some(why), _) => MissionOutcome::Failed(why.clone()),
                (None, Some(ready)) => MissionOutcome::Ready(ready.clone()),
                (None, None) => return None,
            };
            Some(MissionNote {
                id: m.request.id.clone(), slug: m.request.plan.slug.clone(), label: m.request.label.clone(),
                branch: m.request.plan.branch.clone(), folder: m.request.plan.path.to_string_lossy().into_owned(), hosted: m.hosted.clone(),
                settled_ms: m.settled_ms?, outcome,
            })
        }).collect()
    }
}

/// The mission's changes now, read inside its worktree. Untracked files under a folder the project lists in
/// `integrate.regenerable` are a tool's or a build's, never the mission's work, so they are left out (as `/merge` does).
fn read_changes(plan: &worktree::Plan) -> Result<diff::MissionDiff, String> {
    worktree::registered(&workspace::SystemRunner, plan).map_err(|_| "el worktree ya no está asociado a la rama de la misión".to_owned())?;
    let stop = AtomicBool::new(false);
    let mut read = diff::read(&crate::verify::SystemGit, &plan.path, &plan.commit_base, &stop)?;
    let extra = super::integrate::project_regenerable(&plan.repo);
    read.uncommitted.retain(|(path, status)| !(status == "?" && super::integrate::listed_regenerable(path, &extra)));
    Ok(read)
}

/// The mission's changes now as one sentence, and whether it has none at all (no commit and no diff since its base).
/// Changes that cannot be read are not "none".
fn mission_changes(plan: &worktree::Plan) -> (String, bool) { changes_said(plan, &read_changes(plan)) }

fn changes_said(plan: &worktree::Plan, read: &Result<diff::MissionDiff, String>) -> (String, bool) {
    match read {
        Ok(d) => (diff::summary(d, &plan.commit_base, SUMMARY_FILES), d.is_empty()),
        Err(why) => (format!("No pude leer los cambios de la misión: {}.", clean(why, 160)), false),
    }
}

/// Whether the mission's branch can be integrated as it stands, read with the generic tool's own facts (the crate
/// `aether-worktrees`: what `aether-worktrees status` shows), against the branch the mission started from. AETHER does
/// not run the project's verification here: `aether-worktrees integrate` runs it before integrating.
/// Whether a mission's branch can be integrated as it stands (`readiness_of`): ready, with its base and how far apart
/// they are, or why not.
enum Readiness {
    Ready { base: String, ahead: u64, behind: u64 },
    Not(String),
}

impl Readiness {
    /// `files`: how many files the mission touched, when that is known.
    fn sentence(&self, files: Option<usize>) -> String {
        match self {
            Readiness::Not(why) => why.clone(),
            Readiness::Ready { base, ahead, behind } => {
                let commits = |n: u64| format!("{n} {}", if n == 1 { "commit" } else { "commits" });
                let files = files.map(|n| format!(", {n} {}", if n == 1 { "archivo" } else { "archivos" })).unwrap_or_default();
                let behind = if *behind > 0 { format!(" ({0} avanzó {1} desde entonces)", clean(base, 60), commits(*behind)) } else { String::new() };
                format!("Lista para integrar en {}: {}{files}{behind}.", clean(base, 60), commits(*ahead))
            }
        }
    }
}

fn readiness_of(plan: &worktree::Plan, observed_commits: &mut Option<usize>) -> Readiness {
    use aether_worktrees::{base, status};
    let facts = base::resolve(&plan.repo, plan.source_branch.as_deref(), None)
        .and_then(|base| status::of_branch(&plan.repo, &base, &plan.branch).map(|entry| (base, entry)));
    let (base, entry) = match facts {
        Ok((base, Some(entry))) => (base, entry),
        Ok((_, None)) => return Readiness::Not("No pude leer el estado de la rama: ya no existe.".to_owned()),
        Err(why) => return Readiness::Not(format!("No pude leer si la rama está lista para integrar: {}.", clean(&why, 160))),
    };
    // Even a branch that is not ready can have a known number of commits.
    *observed_commits = usize::try_from(entry.ahead).ok();
    let pending = entry.uncommitted.unwrap_or(0);
    if entry.operation.is_some() {
        Readiness::Not("No está lista para integrar: tiene una operación de git a medias en su worktree.".to_owned())
    } else if pending > 0 {
        Readiness::Not(format!("No está lista para integrar: tiene {pending} {} sin commitear; falta hacer commit.", if pending == 1 { "cambio" } else { "cambios" }))
    } else if entry.ahead == 0 {
        Readiness::Not(format!("No hay nada que integrar: la rama no tiene commits que {} no tenga.", clean(&base.branch, 60)))
    } else if let Some(why) = failed_verify_on_head(&plan.path) {
        Readiness::Not(why)
    } else {
        Readiness::Ready { base: base.branch, ahead: entry.ahead, behind: entry.behind }
    }
}

fn failed_verify_on_head(worktree: &Path) -> Option<String> {
    let receipt = aether_worktrees::verify::read_receipt(worktree)?;
    if receipt.dirty || receipt.passed {
        return None;
    }
    let head = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(worktree)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())?;
    if receipt.commit != head {
        return None;
    }
    let tests = if receipt.failed_tests.is_empty() {
        String::new()
    } else {
        format!(" ({})", clean(&receipt.failed_tests.join(", "), 240))
    };
    Some(format!(
        "No está lista para integrar: la última verificación ({}) falló en este commit{tests}.",
        clean(&receipt.level, 20)
    ))
}

/// Keep routine launch-only chat on its existing route. A user-authored scope, prohibition, or acceptance
/// qualifier needs the exact-request route even if the model only supplied a short task summary.
pub(in crate::aether) fn request_needs_handoff(text: &str, task: &str) -> bool {
    let text = text.trim();
    let lower = text.to_lowercase();
    let proposed = task.to_lowercase();
    // Even without a constraint keyword, a shorter tool argument cannot replace the user's
    // authored brief. Keep routing-only turns and separately queued agent tasks on their own paths.
    let single = crate::aether::backlog::split_chained_request(text).len() == 1
        && ![" agentes", " agents", " y otro ", " y otra ", " and another "].iter().any(|p| lower.contains(p));
    if single && !proposed.is_empty() {
        let brief = ["encarga a un agente ", "pide a un agente ", "agente para ", "agent to ", "delegate the task "]
            .iter().find_map(|prefix| lower.split_once(prefix).map(|(_, brief)| brief));
        if brief.is_some_and(|b| !b.trim().is_empty() && !proposed.contains(b.trim())) { return true; }
        // A second deliverable omitted from the proposed task must be shown on the card.
        if [" y ", " and ", ", "].iter().filter_map(|sep| lower.split_once(sep).map(|(_, tail)| tail.trim()))
            .any(|tail| tail.split_whitespace().count() >= 3 && !proposed.contains(tail)) { return true; }
    }
    text.contains(['\n', '\r', ';', '`']) || text.split(|c: char| !c.is_alphabetic())
        .map(str::to_lowercase)
        .any(|word| matches!(word.as_str(), "solo" | "solamente" | "únicamente" | "exclusivamente" | "excepto"
            | "sin" | "no" | "mantén" | "conserva" | "aceptación" | "criterio" | "criterios" | "requisito" | "requisitos"
            | "only" | "except" | "without" | "never" | "not" | "preserve" | "acceptance" | "criteria" | "must" | "unless"))
}

/// Use the same current screen as first-task delivery. A transcript can retain an
/// answered question or omit a dialog that is still on screen.
pub(in crate::aether) fn host_waiting(term: &dyn crate::assistant::actions::Terminals, host: &SessionInfo, waiting: &[String]) -> bool {
    if !host.alive { return false; }
    crate::assistant::actions::targets(std::slice::from_ref(host)).into_iter().any(|t| t.owner.is_some_and(|o| waiting.contains(&o.session_id)))
        || match term.screen(&host.id) {
            Ok(rows) => crate::aether::first_task::asks_now(&host.program, crate::assistant::actions::echo::drawn_end(&rows)),
            Err(_) => term.tail(&host.id, crate::aether::first_task::SCREEN_LINES)
                .is_ok_and(|rows| crate::aether::first_task::asks_now(&host.program, &rows)),
        }
}

/// When the session `linked` asked for the user's permission, while whoever asked for it did nothing after that: the
/// sub-agents of a session go on meanwhile.
fn asked_ms(events: &[crate::model::AgentEvent], linked: &str) -> Option<u64> {
    let own: Vec<_> = events.iter().filter(|e| e.session_id == linked).collect();
    let asked = own.iter().filter(|e| e.kind == crate::model::Kind::PermissionRequest).max_by_key(|e| e.ts)?;
    (!own.iter().any(|e| e.actor_id == asked.actor_id && e.ts > asked.ts)).then_some(asked.ts)
}

/// A receipt describes a verification run, not acceptance of the user's requirements.
fn completion_evidence(plan: &worktree::Plan, git: Option<&diff::MissionDiff>, waiting: bool) -> serde_json::Value {
    use serde_json::json;
    let (deliverables, verification, next, receipt) = match git {
        None => ("unobserved", "unobserved", "Comprueba el entregable y su verificación en la fuente autorizada; no hay un diff verificable de este worktree.", None),
        Some(d) if d.truncated => ("partial_view", "unobserved", "Revisa la lista completa de cambios en el worktree antes de evaluar la entrega.", None),
        Some(d) if !d.uncommitted.is_empty() => ("uncommitted", "unobserved", "Revisa los cambios pendientes; verifica la versión final en el worktree de la misión.", None),
        Some(d) if d.committed.is_empty() => ("none_observed", "unobserved", "Identifica el entregable solicitado y comprueba si existe; un mensaje del agente no lo acredita.", None),
        Some(d) => {
            let receipt = aether_worktrees::verify::read_receipt(&plan.path)
                .filter(|r| !r.dirty && d.head.as_deref() == Some(r.commit.as_str()));
            let (verification, next) = match &receipt {
                Some(r) if matches!(r.level.as_str(), "quick" | "full") && !r.passed =>
                    ("failed", "Revisa el fallo registrado en este commit antes de dar la tarea por terminada."),
                Some(r) if r.level == "full" && r.complete_run =>
                    ("full_passed", "Contrasta el contenido del entregable con los criterios originales; la verificación del proyecto no acredita por sí sola que se cumplieron."),
                Some(r) if r.level == "full" =>
                    ("full_incomplete", "El recibo no acredita una ejecución completa; falta observar la verificación completa de este commit."),
                Some(r) if r.level == "quick" =>
                    ("quick_only", "Falta observar la verificación completa de este commit."),
                _ => ("unobserved", "Falta observar un resultado de verificación en este commit; el historial puede mostrar comandos individuales, no la suite completa."),
            };
            ("committed_diff", verification, next, receipt)
        }
    };
    json!({"deliverables": deliverables, "verification": verification, "acceptance": "not_assessed",
        "waitingForUser": waiting,
        "next": if waiting { "El agente espera una respuesta o permiso: revisa la solicitud en su terminal; no se envió nada automáticamente." } else { next },
        "receipt": receipt.filter(|r| matches!(r.level.as_str(), "quick" | "full")).map(|r| json!({
            "source": "aether-worktrees receipt", "commit": r.commit, "level": r.level, "passed": r.passed, "completeRun": r.complete_run,
            "failedTests": r.failed_tests.iter().take(8).map(|name| clean(name, 120)).collect::<Vec<_>>(),
        }))})
}

const NO_USAGE: &str = "sin datos de uso";

/// The compact usage line of a mission from the ledger (tokens, cache hit, estimated cost). Unknown is said, never 0.
fn mission_usage(memory: Option<&crate::persistence::Memory>, id: &str) -> Option<String> {
    use crate::persistence::usage_ledger::LedgerScope;
    Some(memory?.usage_totals(&LedgerScope::Mission(id.to_owned()), 0).map_or_else(|_| NO_USAGE.to_owned(), |t| t.mission_line()))
}

/// The mission's closing notice: what became of it, and one line with what is left for the user to do. The files, the
/// branch and the usage are in its card and in `mission_status`. A mission with no commit and no diff is never announced
/// as finished work, however its terminal ended: it says «sin cambios» first.
fn settle_notice(slug: &str, why: &str, read: &Result<diff::MissionDiff, String>, facts: Option<&Readiness>, merged: Option<&str>, verified: bool) -> String {
    if let Some(commit) = merged { return format!("{why}. Su rama ya se integró en tu árbol con tu /merge (commit {}).", short(commit)); }
    let changes = match read {
        Ok(d) if d.is_empty() => return format!("sin cambios: {why}. No hay nada que revisar ni integrar."),
        Ok(d) => d,
        Err(unread) => return format!("{why}. No pude leer sus cambios: {}.", clean(unread, 160)),
    };
    let Some(facts) = facts else { return format!("{why}.") };
    let said = format!("{why}. {}", facts.sentence((!changes.truncated).then(|| changes.file_count())));
    if !matches!(facts, Readiness::Ready { .. }) { return said; }
    let checked = if verified { "La verificación completa pasó en este commit." } else { "Falta la verificación completa de este commit." };
    format!("{said}\n{checked} Para integrarla escribe /merge {slug}.")
}

/// What tells one result of a mission from the next: its commit and what is not committed.
fn result_mark(read: &Result<diff::MissionDiff, String>) -> Option<(Option<String>, Vec<(String, String)>)> {
    read.as_ref().ok().map(|d| (d.head.clone(), d.uncommitted.clone()))
}

/// Whether what is there `now` is nothing new for a user who was told of `told`: the same, no longer there to read, or
/// all of it in the base already, by whatever way it was integrated. Uncommitted work that is gone is news.
fn nothing_new(plan: &worktree::Plan, told: &Option<(Option<String>, Vec<(String, String)>)>, now: &Option<(Option<String>, Vec<(String, String)>)>) -> bool {
    if now.is_none() || now == told { return true; }
    let (Some((Some(told), unsaved)), Some((Some(now), dirty))) = (told, now) else { return false };
    unsaved.is_empty() && dirty.is_empty() && aether_worktrees::base::resolve(&plan.repo, plan.source_branch.as_deref(), None)
        .is_ok_and(|base| [told, now].iter().all(|commit| crate::aether::deferred_integrate::targets::in_base(&plan.repo, &base.branch, commit)))
}

/// What suits a task once the program is chosen: the one advice `recommend_agent` answers with and a Gentle Shell
/// launch carries.
struct Advised {
    advice: models::Advice,
    /// The saved Gentle Shell profiles the advice chose among.
    profiles: Vec<crate::terminal::gentle_profiles::ProfileInfo>,
    /// Gentle Shell is started with a profile: the model and effort at stake are its orchestrator's (the recommended
    /// profile's, or the active one's when none is recommended). `None` for any other program.
    leading: Option<crate::terminal::gentle_profiles::ProfileInfo>,
    /// The effort suggested: the default of the suggested model, or the leading profile's thinking.
    effort: Option<String>,
}

impl Aether {
    fn advise_launch_with(&self, program: &str, task: &str, kind: router::Kind, profiles: Vec<crate::terminal::gentle_profiles::ProfileInfo>, quota: &crate::aether::quota::QuotaRemaining) -> Advised {
        let advice = models::advise_with_quota(program, models::role(task, kind), &profiles, quota);
        let leading = if program == crate::terminal::protocol::PROGRAM_GENTLE_SHELL {
            advice.profile.as_deref().and_then(|name| profiles.iter().find(|p| p.name == name)).or_else(|| profiles.iter().find(|p| p.active)).cloned()
        } else { None };
        let effort: Option<String> = match (launch::engine_for(program), &advice.model) {
            (Some(e), Some(m)) => crate::assistant::models::default_effort(e, m).map(str::to_owned),
            _ => leading.as_ref().and_then(|p| p.orchestrator_thinking.clone()),
        };
        Advised { advice, profiles, leading, effort }
    }

    /// What a Gentle Shell launch for `task` carries to its choice and its card: the recommended profile, its
    /// orchestrator's model and effort, and why. `None` for every other program: nothing is recommended at launch.
    pub(in crate::aether) fn recommended_launch(&self, program: &str, task: &str, kind: router::Kind) -> Option<launch::Recommended> {
        if program != crate::terminal::protocol::PROGRAM_GENTLE_SHELL { return None; }
        let profiles = self.profiles();
        let quota = self.quota_remaining();
        self.recommended_launch_with(program, task, kind, &profiles, &quota)
    }

    pub(in crate::aether) fn recommended_launch_with(&self, program: &str, task: &str, kind: router::Kind, profiles: &[crate::terminal::gentle_profiles::ProfileInfo], quota: &crate::aether::quota::QuotaRemaining) -> Option<launch::Recommended> {
        if program != crate::terminal::protocol::PROGRAM_GENTLE_SHELL { return None; }
        let Advised { advice, leading, effort, .. } = self.advise_launch_with(program, task, kind, profiles.to_vec(), quota);
        Some(launch::Recommended {
            model: leading.and_then(|p| p.orchestrator_model).map(|m| crate::terminal::gentle_profiles::canonical_model(&m)),
            effort, profile: advice.profile, reason: advice.reason,
        })
    }

    /// What the launch choice marks for `program` and `task`: the model suggested (for every program but Gentle Shell,
    /// whose recommendation travels as `launch::Recommended`; `None` when the catalog suggests none) and what the
    /// recommendation is for in a few words (`Advice::brief`; empty when nothing is recommended).
    pub(in crate::aether) fn model_advice_with(&self, program: &str, task: &str, profiles: &[crate::terminal::gentle_profiles::ProfileInfo], quota: &crate::aether::quota::QuotaRemaining) -> (Option<String>, String) {
        let advice = self.advise_launch_with(program, task, router::classify(task), profiles.to_vec(), quota).advice;
        (advice.model, advice.brief)
    }

    /// `recommend_agent`: which agent fits a task, among the ones the host can start, and which model (or Gentle Shell
    /// profile) suits it. Read-only. A `program` the user named is kept; the model is only ever a suggestion.
    pub(in crate::aether) fn recommend_agent(&self, call: &Call) -> ToolOutcome {
        const TOOL: &str = "recommend_agent";
        let task = crate::assistant::actions::clean_message(&call.text("task"));
        if task.is_empty() { return self.refuse(TOOL, "falta el encargo a evaluar: dime qué quiere hacer el usuario"); }
        let Some(term) = self.assistant.terminals() else { return self.refuse(TOOL, NO_HOST) };
        let Ok(programs) = term.programs() else { return self.refuse(TOOL, NO_PROGRAMS) };
        let named = call.text("program");
        let means = self.means(programs);
        let r = match router::choose(&named, &task, &means) { Ok(r) => r, Err(why) => return self.refuse(TOOL, &why) };
        let Advised { advice, profiles, leading, effort } = self.advise_launch_with(&r.program, &task, r.kind, means.profiles, &means.quota);
        let leading = leading.as_ref();
        let gentle = r.program == crate::terminal::protocol::PROGRAM_GENTLE_SHELL;
        let engine = launch::engine_for(&r.program);
        // What the user may choose: every model the launch accepts, each with its own efforts.
        let choices = models::choices(&r.program);
        let valid_models: Vec<&str> = choices.iter().map(|(model, _)| *model).collect();
        let model_efforts: serde_json::Map<String, serde_json::Value> = choices.iter().map(|(model, efforts)| ((*model).to_owned(), serde_json::json!(efforts))).collect();
        let orchestrator = leading.map(|p| serde_json::json!({ "profile": p.name, "model": p.orchestrator_model, "effort": p.orchestrator_thinking }));
        let efforts: Vec<&str> = match (engine, &advice.model) {
            (Some(e), Some(m)) => launch::efforts_for(e, m),
            _ if gentle => choices.first().map(|(_, efforts)| efforts.clone()).unwrap_or_default(),
            _ => Vec::new(),
        };
        let top: Vec<serde_json::Value> = r.top.iter().enumerate().map(|(i, pick)| serde_json::json!({
            "rank": i + 1, "program": pick.program, "label": pick.label, "name": pick.name, "model": pick.model, "effort": pick.effort, "profile": pick.profile,
            "why": pick.why, "estimated": pick.estimated,
        })).collect();
        let profile_reason = advice.profile.as_ref().map(|_| advice.why.clone());
        // Which request it answers first: several recommendations in one turn each say what their agent would be for.
        let purpose = format!("para «{}»", router::brief(&task, 60));
        let summary = format!("{purpose} → {} · {}", clean(&r.reason, 100), clean(&advice.reason, 100));
        // The terminal chat's row says the same beside the tool's name: which request this recommendation answers.
        self.emit_console(AetherEvent::Tool { tool: TOOL.into(), ok: true, summary: clean(&summary, 200) }, Some(purpose), None);
        ToolOutcome::Result(serde_json::json!({
            "state": "recommendation", "program": r.program, "label": r.label, "kind": format!("{:?}", r.kind).to_lowercase(),
            // Which request this answers (several may be evaluated at once) and what a launch would send the agent.
            "task": router::brief(&task, router::TITLE_CHARS), "promptSummary": router::brief(&task, router::SUMMARY_CHARS),
            "reason": r.reason, "fallback": r.fallback,
            // The three best answers, the first one being the program and the model below, and where their results come from.
            "top": top, "sources": models::sources(models::role(&task, r.kind)),
            "model": advice.model, "effort": effort, "profile": advice.profile, "profileReason": profile_reason, "modelReason": advice.reason, "efforts": efforts,
            "validModels": valid_models, "modelEfforts": model_efforts,
            "orchestrator": orchestrator,
            "profiles": if gentle { profiles.iter().map(|p| {
                let recommended = advice.profile.as_deref() == Some(p.name.as_str());
                serde_json::json!({
                    "name": p.name, "orchestrator": p.orchestrator_model, "thinking": p.orchestrator_thinking, "worker": p.worker_model, "active": p.active,
                    "recommended": recommended, "reason": recommended.then(|| advice.why.clone()),
                })
            }).collect::<Vec<_>>() } else { Vec::new() },
            "note": "sugerencia por lo que pide el encargo, los resultados públicos de cada modelo para ese trabajo (sources) y la cuota restante; presenta las mejores opciones (top), cada una con su agente, su modelo y su motivo (why), y di cuándo un resultado es estimado; el usuario elige: si pide otro programa, modelo, esfuerzo o perfil, se usa el suyo (start_agent y dispatch_mission aceptan model, effort y profile). Al presentarla di a qué tarea corresponde (task) y resume el prompt que se enviará (promptSummary); ofrece elegir modelo y esfuerzo entre validModels y modelEfforts; con Gentle Shell muestra el modelo y esfuerzo del orquestador (orchestrator) y la lista completa de perfiles (profiles), marcando el recomendado con su motivo (profileReason). Con varios encargos a la vez, una recomendación por tarea, cada una con su nombre. Esto solo recomienda: no lanza nada ni muestra la tarjeta de lanzamiento; para lanzar hay que llamar a start_agent o dispatch_mission. Un lanzamiento de Gentle Shell lleva esta misma recomendación: al confirmar, el usuario ve el modelo, el esfuerzo y el perfil recomendados, marcados, y puede elegir otros; lo que elige es lo que se lanza",
        }).to_string())
    }

    /// `dispatch_mission`: checks source and destination scope before routine local authorization; unknown scope
    /// or a risky/nonplain task retains the existing confirmation. Model calls additionally need saved autonomy.
    pub(in crate::aether) fn dispatch_mission_with(&self, call: &Call, authorization: crate::aether::LaunchAuthorization) -> ToolOutcome {
        self.dispatch_mission_impl(call, authorization, None, None)
    }

    pub(in crate::aether) fn dispatch_mission_with_origin(&self, call: &Call, original: Option<&str>) -> ToolOutcome {
        self.dispatch_mission_impl(call, crate::aether::LaunchAuthorization::Proposal, None, original)
    }

    /// The normal chat engine supplies the original turn out of band, after mediation. Route through the same planning
    /// checks as any mission, but always use a confirmed handoff for this isolated request.
    pub(in crate::aether) fn dispatch_chat_handoff(&self, call: &Call, user_request: &str) -> ToolOutcome {
        self.dispatch_mission_impl(call, crate::aether::LaunchAuthorization::Proposal, Some(user_request), Some(user_request))
    }

    /// Plan only: no pending approval, worktree or terminal. A comparison validates both candidates here.
    pub(in crate::aether) fn prepare_mission(&self, call: &Call, authorization: crate::aether::LaunchAuthorization,
        user_request: Option<&str>) -> Result<PlannedMission, ToolOutcome> {
        const TOOL: &str = "dispatch_mission";
        // An explicit "no task" leaves the task empty: nothing is invented, nothing is typed, and it is always asked.
        let explicit = match self.explicit_no_task(TOOL, call) { Ok(explicit) => explicit, Err(refused) => return Err(refused) };
        // Whatever shape the model sent, each part it wrote gets its own section. The `task` of an `instruction` is that
        // same instruction on one line («Objetivo: … | Contexto: …»), meant for a terminal and never for the handoff.
        let brief = if !explicit && authorization == crate::aether::LaunchAuthorization::Proposal && (user_request.is_some() || self.turn_edits_frozen()) {
            match HandoffBrief::from_args(&call.args) {
                Ok(brief) => Some(brief),
                // A chat request with no task yet is not a mistake to refuse: the user is asked for it below.
                Err(_) if user_request.is_some() && !self.turn_edits_frozen() && call.args.get("handoff").is_none() => Some(HandoffBrief::default()),
                Err(why) => return Err(self.refuse(TOOL, &why)),
            }
        } else { None };
        let isolation = call.text("isolation");
        let raw_first = if explicit {
            String::new()
        } else {
            // With a handoff the agent is told to read it and the task is never typed: it only names the mission (its
            // agent, its slug). So it is the objective when the model sent none, and it is cut, never refused, when long.
            match &brief {
                Some(brief) => {
                    let task = crate::assistant::actions::clean_message(&call.text("task"));
                    let task = if task.is_empty() { crate::assistant::actions::clean_message(&brief.objective) } else { task };
                    task.chars().take(crate::aether::FIRST_TASK_CHARS).collect::<String>()
                }
                None => call.text("task"),
            }
        };
        let (task, danger) = if explicit {
            (String::new(), Vec::new())
        } else {
            // Only a mission with a branch of its own: one that works on a folder keeps the check of any typed message.
            let checked = if matches!(isolation.trim(), "" | "worktree") { self.isolated_first_task(TOOL, &raw_first) } else { self.first_task(TOOL, &raw_first) };
            match checked {
                Ok((task, danger, _)) => (task, danger),
                Err(refused) => return Err(refused),
            }
        };
        let repo_arg = call.args.get("repo").and_then(|v| v.as_str()).unwrap_or_default();
        // Refuse before canonicalizing: it can otherwise turn `repo/../repo` into a valid root.
        if !crate::assistant::actions::is_literal_absolute_path(repo_arg) {
            return Err(self.refuse(TOOL, "Indica el repositorio por su ruta completa, sin «..», para despachar la misión ahí"));
        }
        let repo = Path::new(repo_arg.trim());
        if let Err(why) = self.mission_repo_allowed(repo) { return Err(self.refuse(TOOL, &format!("{why}; elige un repositorio dentro de una raíz o añade la carpeta con add_root"))); }
        let folder = match isolation.trim() {
            "" | "worktree" => {
                if !self.thread.portable.has_selection() && self.guarded_root_folder(repo_arg) {
                    workspace::real_path(repo).ok().and_then(|real| {
                        worktree::folder_reason(self.runner.as_ref(), &real).map(|reason| (real, reason))
                    })
                } else {
                    None
                }
            }
            "folder" => match self.folder_mission_folder(repo_arg) {
                Ok(found) => Some(found),
                Err(why) => return Err(self.refuse(TOOL, &why)),
            },
            other => return Err(self.refuse(TOOL, &format!("isolation «{}» no existe: usa \"folder\" (carpeta sin Git o sin commits, sin worktree) o déjalo vacío para el worktree aislado", clean(other, 20)))),
        };
        // Security invariant: any mission that resolved to in-folder execution (even when `isolation` was omitted or
        // `"worktree"`) must pass `first_task` (`policy::danger`), never the relaxed isolated-branch check.
        let (task, danger) = if !explicit && folder.is_some() && matches!(isolation.trim(), "" | "worktree") {
            match self.first_task(TOOL, &raw_first) {
                Ok((task, danger, _)) => (task, danger),
                Err(refused) => return Err(refused),
            }
        } else {
            (task, danger)
        };
        let Some(term) = self.assistant.terminals() else { return Err(self.refuse(TOOL, NO_HOST)) };
        if let Some(why) = term.spawn_refusal() { return Err(self.refuse(TOOL, &format!("{why}: reinicia aether-tui e inténtalo de nuevo"))); }
        let Ok(programs) = term.programs() else { return Err(self.refuse(TOOL, NO_PROGRAMS)) };
        let (mut model, effort, profile) = (call.text("model"), call.text("effort"), call.text("profile"));
        // Where the user chooses the model before confirming (the TUI), a model, effort or profile that cannot be used
        // as asked is not a failed launch: the choice opens with nothing preselected and says why.
        let choosing = authorization == crate::aether::LaunchAuthorization::Proposal
            && self.select_launch_model.load(Ordering::SeqCst) && !crate::aether::batch::collecting();
        let mut note: Option<String> = None;
        // A model with no program says which program serves it ("opus" is Claude Code, "6.2-astra" is Codex, a
        // `provider/model` of Gentle Shell's catalog is Gentle Shell).
        let named = match (call.text("program"), model.trim()) {
            (p, m) if p.trim().is_empty() && !m.is_empty() => match launch::program_for_model(m).map(|(program, _)| program.to_owned()).or_else(|why| gentle_shell_serves(m, &programs).ok_or(why)) {
                Ok(program) => program,
                Err(why) if choosing => { note = Some(why); model.clear(); String::new() }
                Err(why) => return Err(self.refuse(TOOL, &why)),
            },
            (p, _) => p,
        };
        let means = self.means(programs);
        let pick = match router::choose(&named, &task, &means) { Ok(p) => p, Err(why) => return Err(self.refuse(TOOL, &why)) };
        let validated = launch::validate(&pick.program, &model, &effort, &profile)
            .and_then(|launch| self.check_profile_in(&means.profiles, launch.profile.as_deref()).map(|()| launch));
        let launch = match validated {
            Ok(launch) => launch,
            Err(why) if choosing => { note.get_or_insert(why); LaunchOptions::default() }
            Err(why) => return Err(self.refuse(TOOL, &why)),
        };
        if !choosing {
            // Same options the approved launch will carry (including `missionWeb` and the worktree's shared Cargo flag),
            // so preflight and spawn never disagree about which host features are required.
            let mut check = launch.clone();
            check.mission_web = mission_web_preview(&pick.program);
            if let Err(err) = term.preflight_launch(&pick.program, &check) {
                return Err(self.refuse(TOOL, &launch::spawn_error(&pick.program, &err)));
            }
        }
        let requested_slug = call.text("slug");
        let named_slug = !requested_slug.is_empty();
        let id = new_shortid();
        let slug = if named_slug {
            if let Err(why) = worktree::valid_slug(&requested_slug) {
                return Err(self.refuse(TOOL, &plan_refusal(&why, true)));
            }
            if folder.is_none() {
                worktree::fit_named_slug_for_repo(repo, &requested_slug, &id)
            } else {
                requested_slug
            }
        } else if folder.is_none() {
            worktree::slug_for_repo(repo, &task, &id)
        } else {
            worktree::slugify(&task)
        };
        let planned = match &folder {
            Some((path, reason)) => worktree::valid_slug(&slug).map(|()| worktree::Plan::folder_with_reason(path.clone(), &slug, *reason)),
            None => worktree::plan(&*self.runner, repo, &slug, &id),
        };
        let plan = match planned { Ok(p) => p, Err(why) => return Err(self.refuse(TOOL, &plan_refusal(&why, named_slug))) };
        let is_folder = plan.is_folder();
        let recommended = self.recommended_launch_with(&pick.program, &task, pick.kind, &means.profiles, &means.quota);
        // A mission typed straight into the agent ends with how to leave its branch ready to integrate (a handoff carries
        // the same in its own section). It is part of the task the card shows, so what is approved is what is typed.
        let task = match (brief.is_some(), is_folder) {
            (true, _) => task,
            (false, false) if !task.is_empty() && self.cloud_git_only(&plan.repo) => {
                // On the same line: the agent's terminal reads a line feed as the end of the message.
                let task = format!("{task} {}", crate::aether::cloud_policy::MISSION_INSTRUCTION);
                if task.chars().count() > crate::aether::FIRST_TASK_CHARS {
                    return Err(self.refuse(TOOL, "Use a handoff to include the Git-only project policy."));
                }
                with_finish(task)
            }
            (false, false) => with_finish(task),
            (false, true) if !task.is_empty() && self.cloud_git_only(&plan.repo) => {
                // On the same line: the agent's terminal reads a line feed as the end of the message.
                let task = format!("{task} {}", crate::aether::edit::handoff::FOLDER_GIT_ONLY_INSTRUCTION);
                if task.chars().count() > crate::aether::FIRST_TASK_CHARS {
                    return Err(self.refuse(TOOL, "Use a handoff to include the Git-only project policy."));
                }
                crate::aether::edit::handoff::with_task_done_instruction(task)
            }
            (false, true) => crate::aether::edit::handoff::with_task_done_instruction(task),
        };
        let request = MissionRequest { id, plan, program: pick.program, label: pick.label, reason: pick.reason, task, launch, note, recommended, in_words: !choosing, motive: None, shared_images: Vec::new(), web_policy: crate::aether::mission_web::Policy::No };
        Ok(PlannedMission { request, brief, danger, explicit, means })
    }

    fn dispatch_mission_impl(&self, call: &Call, authorization: crate::aether::LaunchAuthorization, user_request: Option<&str>, original: Option<&str>) -> ToolOutcome {
        const TOOL: &str = "dispatch_mission";
        let epoch = self.launch_epoch();

        let PlannedMission { mut request, brief, danger, explicit, means } = match self.prepare_mission(call, authorization, user_request) {
            Ok(plan) => plan, Err(outcome) => return outcome,
        };
        let typed_task = call.text("task");
        let trusted = original.or(user_request).or_else(||
            (authorization == crate::aether::LaunchAuthorization::Typed).then_some(typed_task.as_str()));
        request.web_policy = crate::aether::mission_web::current(
            &crate::aether::questionnaire::chosen(trusted.unwrap_or_default()), brief.as_ref().map_or("", |b| b.constraints.as_str()),
        ).effective(self.read_only_host());
        let images = if explicit {
            Vec::new()
        } else {
            self.images_for_agent(call, &Self::call_image_context(call, original.or(user_request)))
        };
        if let Some(brief) = brief {
            // What only AETHER may say goes in here, from its own records: where the mission works and which of the
            // agents the model related to it exist.
            let brief = self.ground_brief(brief, &request.plan);
            return self.ask_delegation_with_means(request, brief, danger, user_request, images, Some(means));
        }
        if !images.is_empty() && !request.task.is_empty() {
            let shared = match self.share_mission_images(&request.id, &images) {
                Ok(s) => s,
                Err(why) => return self.refuse(TOOL, &why),
            };
            let base_task = task_without_closing_instruction(&request.task);
            let forwarded = crate::aether::shared_images::forwarded_text(base_task, &shared);
            if forwarded.chars().count() > crate::aether::FIRST_TASK_CHARS {
                crate::aether::shared_images::release(&crate::aether::shared_images::base(), &crate::aether::shared_images::mission_key(&request.id));
                return self.refuse(TOOL, &format!("la tarea con las rutas de las imágenes supera {} caracteres; acórtala", crate::aether::FIRST_TASK_CHARS));
            }
            request.task = if request.plan.is_folder() {
                crate::aether::edit::handoff::with_task_done_instruction(forwarded)
            } else {
                with_finish(forwarded)
            };
            request.shared_images = shared;
        }
        if self.cloud_git_only(&request.plan.repo) {
            request.web_policy = crate::aether::mission_web::Policy::No;
        }
        let Some(task) = request.web_policy.instruction(&request.task, &request.program) else {
            if !request.shared_images.is_empty() {
                crate::aether::shared_images::release(&crate::aether::shared_images::base(), &crate::aether::shared_images::mission_key(&request.id));
            }
            return self.refuse(TOOL, "La tarea con la política web supera el límite. Acórtala o usa un handoff.");
        };
        request.task = task;
        // The mission's own repo decides: a project may be stricter than the global autonomy, never looser than its master switch.
        // Where nobody asked for it (`waits.rs`) no switch decides for the user.
        let settings_allow = !self.waits.unasked() && self.assistant.memory().is_some_and(|m| {
            let s = m.effective_autonomy_for(Some(&request.plan.repo.to_string_lossy())); s.auto_spawn && s.auto_message
        });
        // A folder mission has no isolated branch to fall back on: it is never routine, whatever the switches say.
        // Missions carrying shared chat images also always require confirmation so the user sees the shared paths.
        let routine = request.shared_images.is_empty() && !request.plan.is_folder() && call.args.get("live_run_id").is_none() && !explicit && danger.is_empty() && crate::assistant::policy::is_task_text(&call.text("task"))
            && self.saved_local_folder(&call.text("repo"))
            && self.mission_repo_allowed(&request.plan.path).is_ok();
        if authorization == crate::aether::LaunchAuthorization::Proposal && self.select_launch_model.load(Ordering::SeqCst) && !crate::aether::batch::collecting() {
            return self.stage_launch_with_means(crate::aether::launch_selection::Request::Mission(Box::new(request)), danger, epoch, Some(means));
        }
        // C3: a cap reached stops the launches AETHER would make alone; the user's typed launch only carries the note.
        let typed = authorization == crate::aether::LaunchAuthorization::Typed;
        let budget = self.budget_gate(&request.plan.repo, !typed);
        let notes = [budget.exceeded.clone(), budget.notes.clone()].into_iter().flatten().collect::<Vec<_>>().join("\n");
        let notes = (!notes.is_empty()).then_some(notes);
        let op = Op::Dispatch(Box::new(request));
        if routine && !crate::aether::batch::collecting() && (typed || (settings_allow && budget.exceeded.is_none())) {
            self.drop_own_question();
            return match self.run_op(&op, typed) {
                Ok(text) => ToolOutcome::Result(match notes { Some(notes) => format!("{text}\n{notes}"), None => text }),
                Err(why) => self.refuse(TOOL, &why),
            };
        }
        self.ask_op_noted(op, danger, notes)
    }

    /// After the user's yes (inside `run_op`, so the audit row already exists): worktree, agent, first instruction.
    pub(in crate::aether) fn run_dispatch(&self, m: &MissionRequest) -> Result<String, String> {
        m.check_cloud_draft(&m.plan.repo)?;
        // Check terminal host parity before creating any git worktree so a stale host fails immediately with no rollback.
        if let Some(term) = self.assistant.terminals() {
            term.preflight_launch(&m.program, &m.host_check_options()).map_err(|e| launch::spawn_error(&m.program, &e))?;
        }
        if m.plan.is_folder() {
            // Nothing to create: the agent starts in the folder itself, checked again now (it may have gained commits
            // or changed Git state since proposal).
            let (_, current_reason) = self.folder_mission_folder(&m.plan.path.to_string_lossy())?;
            if let Some(expected) = m.plan.folder_reason {
                if current_reason != expected {
                    return Err("el estado Git de la carpeta cambió desde la propuesta; vuelve a pedir el lanzamiento".into());
                }
            }
            return self.launch_mission_in_worktree(m, false);
        }
        self.stage(Stage::Worktree(clean(&m.plan.slug, 60)));
        worktree::create(&*self.runner, &m.plan)?;
        self.launch_mission_in_worktree(m, true)
    }

    /// Launches the approved mission's agent inside an already-created registered worktree.
    /// When `cleanup_on_error` is true, removes the untouched worktree if launching fails.
    pub(in crate::aether) fn spawn_mission_terminal(&self, m: &MissionRequest) -> Result<String, String> {
        self.spawn_mission_terminal_noted(m).map(|(hosted, _, _)| hosted)
    }

    /// `spawn_mission_terminal`, also saying whether the agent runs without the shared Cargo directory (the host of the
    /// terminals refused it and the start was retried without it) and which optional launch parts the used host could
    /// not apply (for example the CLI web policy on a busy host of another build).
    fn spawn_mission_terminal_noted(&self, m: &MissionRequest) -> Result<(String, bool, Vec<crate::terminal::protocol::LaunchAdaptation>), String> {
        m.check_cloud_draft(&m.plan.repo)?;
        m.check_cloud_draft(&m.plan.path)?;
        use crate::aether::mission_web::{Broker, LaunchConfig, Policy};
        use crate::terminal::protocol::{LaunchAdaptation, PROGRAM_CLAUDE, PROGRAM_CODEX, PROGRAM_OPENCODE};
        let policy = m.web_policy.effective(self.read_only_host());
        if policy != m.web_policy && m.web_policy == Policy::Yes {
            return Err("La política web cambió. Vuelve a preparar la misión antes de iniciarla.".into());
        }
        let mut launch = m.launch.clone();
        let mut broker = None;
        launch.mission_web = match (policy, m.program.as_str()) {
            (Policy::Yes, PROGRAM_CLAUDE | PROGRAM_OPENCODE) => {
                let endpoint = Broker::start(self.me.get().cloned().unwrap_or_default())?;
                let config = endpoint.launch_config();
                broker = Some(endpoint);
                Some(config)
            }
            (Policy::Yes, PROGRAM_CODEX) => Some(LaunchConfig::Native),
            (_, PROGRAM_CLAUDE | PROGRAM_CODEX | PROGRAM_OPENCODE) => Some(LaunchConfig::Blocked),
            _ => None,
        }.map(crate::terminal::protocol::MissionWeb);
        let sent = LaunchOptions { shared_cargo_target: !m.plan.is_folder(), ..launch };
        let raw = RawProposal {
            title: "Iniciar un agente en una misión".into(), target_session: m.plan.path.to_string_lossy().into_owned(),
            action: "term_spawn".into(), payload: m.program.clone(), explanation: format!("Misión {} aprobada por el usuario", m.id),
            launch: sent.clone(),
        };
        // Always through the gate's own question, answered by the yes the user already gave to the whole mission:
        // the spawn is validated, audited as approved and run exactly like any other `term_spawn`.
        let spawn = || if m.plan.is_folder() { self.spawn_folder_mission(&raw) } else { self.assistant.spawn_approved_mission(&raw, &m.plan) }
            .map_err(|e| e.message)
            .and_then(|out| {
                let degraded = out.message.contains(launch::WITHOUT_SHARED_CARGO);
                out.spawned.map(|hosted| (hosted, degraded)).ok_or_else(|| "el host no devolvió la terminal nueva".to_owned())
            });
        #[cfg(not(test))]
        let spawned = spawn();
        #[cfg(test)]
        let spawned = if self.mock_mission_spawn.load(Ordering::SeqCst) {
            // Synthetic Git cannot satisfy the independent real-Git approval gate. Mock only this boundary.
            self.assistant.terminals().expect("fake host").spawn(&m.program, &raw.target_session, &m.label)
                .map_err(|e| e.message).map(|hosted| (hosted, false))
        } else { spawn() };
        let (hosted, degraded) = match spawned {
            Ok(started) => started,
            Err(why) => return Err(why),
        };
        // Which host actually served the launch: if the busy host of another build was replaced, the cached connection is
        // the fresh host and it reads no adaptation; if the busy host was kept, its limits show up here.
        let adapted = self.assistant.terminals()
            .map(|term| term.launch_adaptations(&m.program, &sent))
            .unwrap_or_default();
        if !adapted.contains(&LaunchAdaptation::MissionWeb) {
            if let Some(broker) = broker {
                self.mission_web_brokers.lock().unwrap().insert(m.id.clone(), broker);
            }
        }
        Ok((hosted, degraded, adapted))
    }

    /// The same single-use `term_spawn` gate and audit as any agent start, inside the saved roots, answered by the yes the
    /// user already gave to the whole mission. No worktree is involved, so there is no worktree scope to validate.
    fn spawn_folder_mission(&self, raw: &RawProposal) -> Result<crate::assistant::actions::ActionOutcome, crate::assistant::AssistantError> {
        let (pending, rejected, _) = self.assistant.propose_with(raw, None, true);
        let Some(p) = pending else {
            return Err(crate::assistant::AssistantError::new("action_invalid", &rejected.unwrap_or_else(|| "no se pudo validar el inicio".into())));
        };
        self.assistant.execute_action(&p.token, &p.proposal, None)
    }

    pub(in crate::aether) fn launch_mission_in_worktree(&self, m: &MissionRequest, cleanup_on_error: bool) -> Result<String, String> {
        let program = clean(&m.label, 40);
        self.stage(Stage::Terminal(program.clone()));
        // Persist the approved intent before the terminal can receive anything.
        let brief = brief_of(m, now_ms());
        let memory = self.assistant.memory();
        let reservation = match &memory {
            Some(memory) => memory.mission_reserve(&brief),
            None => Err(crate::persistence::missions::MissionReserveError::Store("registro no disponible".into())),
        };
        if let Err(why) = reservation {
            let why = match why {
                crate::persistence::missions::MissionReserveError::DuplicateId =>
                    return Err("ya existe una misión con ese id; no lancé nada".to_owned()),
                crate::persistence::missions::MissionReserveError::Store(why) => why,
            };
            let undo = if cleanup_on_error {
                match worktree::remove(&*self.runner, &m.plan) {
                    Ok(()) => "; deshice el worktree".to_owned(),
                    Err(e) => format!("; el worktree se conservó: {e}"),
                }
            } else { String::new() };
            return Err(format!("no pude guardar la misión antes de lanzarla ({}); no lancé nada{undo}", clean(&why, 400)));
        }
        let (hosted, degraded, adapted) = match self.spawn_mission_terminal_noted(m) {
            Ok(started) => started,
            Err(why) => {
                if !cleanup_on_error {
                    return Err(format!("no pude lanzar el agente ({})", clean(&why, 400)));
                }
                let undo = match worktree::remove(&*self.runner, &m.plan) { Ok(()) => "deshice el worktree".to_owned(), Err(e) => format!("el worktree se conservó: {e}") };
                return Err(format!("no pude lanzar el agente ({}); {undo}", clean(&why, 400)));
            }
        };
        self.emit_console(AetherEvent::Tool { tool: "term_spawn".into(), ok: true, summary: clean(&format!("{}{} · {}", m.label, launch::describe(&m.launch), m.plan.path.to_string_lossy()), 160) }, Some(program), None);
        // The roster, delivery and resume all use one creation identity. The
        // watch timer and observed PTY start remain independent of that identity.
        let started_ms = brief.created_ms;
        let watch_started_ms = now_ms();
        let mission = Mission { request: m.clone(), hosted: hosted.clone(), started_ms, settled: None, failed: None, merged: None, discarded: false, settled_ms: None, ready: None };
        let launch = Arc::new(DeliveryTrack::new(&mission));
        let delivery = (!m.task.is_empty()).then(|| launch.clone());
        {
            let mut missions = self.missions.lock().unwrap();
            let mut deliveries = self.mission_deliveries.lock().unwrap();
            if let Some(track) = &delivery { deliveries.insert(m.id.clone(), track.clone()); }
            missions.push(mission);
            while missions.len() > MAX_KEPT {
                let Some(i) = missions.iter().position(|x| x.settled.is_some()) else { break };
                deliveries.remove(&missions.remove(i).request.id);
            }
        }
        // The intent is already durable. Report a checkpoint failure without
        // claiming that the terminal did not start or rolling back a live agent.
        let persistence_warning = memory.as_ref()
            .and_then(|memory| memory.mission_launch_save(&brief, &hosted, &m.program).err())
            .map(|why| format!("\n- **Aviso:** el agente sí inició ({}), pero no pude guardar su inicio en la bitácora: {}.", clean(&hosted, 80), clean(&why, 300)))
            .unwrap_or_default();
        // The watch starts now, so an observed exit or the cap is always reported, even when the task is
        // held back (a trust prompt in the new folder); silence only counts once the task was actually typed.
        self.spawn_mission_watch(m.clone(), launch, started_ms, watch_started_ms);
        let cargo = if degraded { format!("\n- **Aviso:** {}", launch::WITHOUT_SHARED_CARGO) } else { String::new() };
        let web_adapted = if adapted.contains(&crate::terminal::protocol::LaunchAdaptation::MissionWeb) {
            format!("\n- **Aviso:** {}", launch::WITHOUT_WEB_POLICY)
        } else { String::new() };
        let web_notice = format!("\n- {}", m.web_policy.effective(self.read_only_host()).notice(&m.program));
        // No task: the agent stays idle for the user to write to; there is nothing to deliver and no delivery row.
        // One sentence for what was done and a line for each fact: a paragraph with paths in it is not read.
        let path = m.plan.path.to_string_lossy();
        let placed = if let Some(notice) = m.plan.folder_notice() {
            format!("Lancé {}{} directamente en la carpeta `{path}`.\n\n- {notice}.", m.label, launch::describe(&m.launch))
        } else {
            format!("Creé el worktree «{}» y lancé {}{}.\n\n- **Carpeta:** `{path}`\n- **Rama:** `{}`; tu árbol y tus terminales no se tocan.", m.plan.slug, m.label, launch::describe(&m.launch), m.plan.branch)
        };
        let Some(delivery) = delivery else {
            return Ok(format!("{placed}\n- **Tarea:** {}. No le escribí nada.{cargo}{web_adapted}{web_notice}{persistence_warning}", crate::aether::NO_TASK));
        };
        self.deliver_first(hosted, m.task.clone(), false, None, Some(delivery));
        // What was asked for is not what runs: the session's own word comes later, from the watch.
        let check = if m.launch.is_empty() { "que la sesión responda" } else { "que la sesión responda y en qué modelo corre de verdad" };
        Ok(format!("{placed}\n- **Por comprobar:** {check}. La tarea queda pendiente hasta entonces; te aviso.{cargo}{web_adapted}{web_notice}{persistence_warning}"))
    }

    /// Polls the mission's terminal on its own thread until the mission settles, then says the diff. Only "parar
    /// todo" (`mission_epoch`, bumped by `stop_all` alone) ends it early: cancelling an unrelated turn does not.
    pub(in crate::aether) fn spawn_mission_watch(&self, m: MissionRequest, launch: Arc<DeliveryTrack>, started_ms: u64, watch_started_ms: u64) {
        use crate::aether::mission_card::{Doing, Phase};
        let hosted = launch.hosted.clone();
        let has_task = !m.task.is_empty();
        let assistant = self.assistant.clone();
        let sink = self.sink.clone();
        let console = self.console_events.lock().unwrap().clone();
        let epoch = self.mission_epoch.clone();
        let born = epoch.load(Ordering::SeqCst);
        // Every mission keeps its card, delivery checks and result. Only a requested follow-up
        // counts as a reason for the model to come back (`waits::State::following`).
        let origin = self.origin();
        if !m.plan.is_folder() { self.waits.launched(&origin, &m.plan.branch); }
        let ongoing = origin.follows_updates();
        let rest = origin.resting();
        let awake = origin.follows_agent().then_some(origin);
        let missions = self.missions.clone();
        let user_stops = self.mission_stops.clone();
        let settle = *self.settle.lock().unwrap();
        let ack = self.launch_ack.lock().unwrap().clone();
        let approved = effective::Approved::of(&m.launch, &self.profiles());
        let mut card = crate::aether::mission_card::MissionCard {
            id: m.id.clone(), name: m.plan.slug.clone(), program: m.label.clone(),
            hosted: hosted.clone(), branch: (!m.plan.is_folder()).then(|| clean(&m.plan.branch, 120)), clean: None,
            chosen_model: approved.model.clone(), chosen_effort: approved.effort.clone(), chosen_mode: m.launch.mode,
            observed_model: None, observed_effort: None, phase: crate::aether::mission_card::Phase::Launched,
            started_ms, age_at_ms: started_ms, subagents: None, commits: None, files: None, waiting: false, warning: None,
            doing: has_task.then_some(Doing::Opening),
        };
        if self.is_open(&rest) { self.emit_console_block(|| ConsoleMessage::MissionCard { card: card.clone(), launch: true }); }
        let engine = self.me.get().cloned().unwrap_or_default();
        std::thread::spawn(move || {
            let delivery = has_task.then_some(&launch);
            let host_start = std::cell::Cell::new(None);
            let publish_card = |card: &crate::aether::mission_card::MissionCard, last: &mut crate::aether::mission_card::MissionCard| {
                if last != card {
                    // Only transitions, not every poll. Changing conversations
                    // hides a chat card but does not stop its roster checkpoint.
                    if last.phase != card.phase {
                        if let (Some(memory), Some(start)) = (assistant.memory(), host_start.get()) {
                            let _ = memory.mission_stage_save(&crate::persistence::missions::MissionStage {
                                id: card.id.clone(), created_ms: started_ms, hosted: card.hosted.clone(),
                                program: m.program.clone(), host_started_ms: Some(start),
                                phase: card.phase, observed_ms: now_ms(),
                            });
                        }
                    }
                    let same_chat = engine.upgrade().is_none_or(|a| a.is_open(&rest));
                    if same_chat {
                        if let Some(console) = &console { let _ = console.send(ConsoleMessage::MissionCard { card: card.clone(), launch: false }); }
                    }
                    *last = card.clone();
                }
            };
            let mut last_card = card.clone();
            let mut running: Option<effective::Observed> = None;
            let awake = std::cell::RefCell::new(awake);
            // Only “keep me posted” follows later turns in the same terminal.
            let follow = || ongoing || awake.borrow().is_some();
            // `output` is what the model reads with the line, to go on from there; with `None` the line is all.
            let tell = |text: String, output: Option<&str>| {
                // No mission starts without a store (`launch_mission_in_worktree`).
                let Some(memory) = assistant.memory() else { return };
                Aether::arrive(&engine, &sink, &memory, awake.borrow().as_ref().unwrap_or(&rest), text, output);
            };
            let say = |text: String| tell(text, None);
            // What it belongs to decides what comes after it, and brings the model back with an end of its own.
            let is_led = || engine.upgrade().is_some_and(|aether| aether.comparison_leads(&m.id) || aether.pipeline_leads(&m.id) || aether.workbench_leads(&m.id));
            // Nor is there anything to go on with once the user stopped, discarded or integrated it.
            let goes_on = |led: bool| follow() && !led && missions.lock().unwrap().iter().any(|x| x.request.id == m.id && x.hosted == hosted
                && x.merged.is_none() && !x.discarded && !x.stopped_by_user());
            let settle_as = |why: String, failed: bool, verdict: Option<&watch::Settled>| {
                if let Some(aether) = engine.upgrade() {
                    aether.mission_web_brokers.lock().unwrap().remove(&m.id);
                }
                // Keep the stop lock through the status update so a concurrent approved kill either owns
                // this report or sees the already-settled mission. Always take it before the missions lock.
                let mut stops = user_stops.lock().unwrap();
                let stopped = stops.remove(&hosted);
                let mut missions = missions.lock().unwrap();
                let mut why = if stopped { watch::describe_user_stop(verdict) } else { why };
                if !stopped && matches!(verdict, Some(watch::Settled::Interrupted(_))) {
                    why.push_str(&format!(". Si la sesión admite reanudación, usa /restart t-{hosted} y confirma. No volveré a enviar la tarea"));
                }
                if let Some(x) = missions.iter_mut().find(|x| x.request.id == m.id && x.hosted == hosted) {
                    // A stop recorded after the first notice keeps its author.
                    if x.stopped_by_user() { return why; }
                    x.settled = Some(why.clone());
                    x.settled_ms = Some(now_ms());
                    if failed { x.failed = Some(why.clone()); }
                }
                why
            };
            let tick = || {
                if let Some(aether) = engine.upgrade() {
                    let still_hosted = missions.lock().unwrap().iter().any(|x| x.request.id == m.id && x.hosted == hosted);
                    if epoch.load(Ordering::SeqCst) == born && still_hosted {
                        aether.comparison_settled(&m.id);
                    }
                    aether.scheduled_tick();
                }
            };
            let poll = Duration::from_millis((settle.active_ms / 2).clamp(10, 2_000));
            let mut watch = watch::Watch::new(watch_started_ms, settle);
            let mut told_waiting: Option<String> = None;
            let mut screen_wait = None;
            // Last tree probe, provisional notice and actual result are distinct.
            let mut calm_read_ms = 0;
            let mut paused = None;
            let mut last_linked = None;
            let mut told: Option<(_, crate::aether::mission_card::MissionCard)> = None;
            // When its last result was read (0: never). What the agent did until then is part of that result.
            let mut settled_ms = 0;
            // The call that needed the user's permission, and until when it was seen to.
            let mut held: Option<(u64, u64)> = None;
            loop {
            let mut asks_at_close = false;
            let (verdict, declined) = loop {
                // The user knows how it ended: from here on this only looks for an agent that is given more work. Nobody
                // follows it after that, so its card stops saying what it does.
                if told.is_some() && (epoch.load(Ordering::SeqCst) != born || engine.upgrade().is_none() || assistant.terminals().is_none()) {
                    card.doing = None;
                    publish_card(&card, &mut last_card);
                    return;
                }
                // "parar todo" ends the watch; the mission stays on disk and mission_status still reads it.
                if epoch.load(Ordering::SeqCst) != born {
                    let why = watch::HALTED;
                    card.warning = Some(why.into());
                    card.doing = None;
                    publish_card(&card, &mut last_card);
                    settle_as(why.into(), true, None);
                    tick();
                    return;
                }
                // Often enough to see any output: a terminal counts as at work only `active_ms` after it.
                std::thread::sleep(if told.is_some() { Duration::from_millis(settle.active_ms / 2) } else { poll });
                let Some(term) = assistant.terminals() else {
                    let why = watch::LOST;
                    card.warning = Some(why.into());
                    card.doing = None;
                    publish_card(&card, &mut last_card);
                    settle_as(why.into(), true, None);
                    tick();
                    return;
                };
                // A failed probe, a missed entry and a reused/ambiguous ID are all gaps. Only
                // mission_status's unique launch can supply an exit, a model or a quiet clock.
                let list = term.list().unwrap_or_default();
                let mut seen = launch.terminal(&list)
                    .filter(|s| host_start.get().is_none_or(|start| start == s.started_ms)).cloned();
                if let Some(session) = &seen { host_start.set(Some(session.started_ms)); }
                // One consistent snapshot for model, activity, questions and the
                // verdict. No history read at all when the poll doesn't need one.
                let progress = assistant.mirror_progress();
                let snapshot = std::cell::OnceCell::new();
                let events = || snapshot.get_or_init(|| assistant.events()).as_slice();
                let rows = std::cell::OnceCell::new();
                let sessions = || rows.get_or_init(|| crate::assistant::session_rows(events()));
                let linked = seen.as_ref().and_then(|s| s.linked_session_id.clone());
                if linked.is_some() && linked.as_deref() != last_linked.as_deref() { last_linked = linked.clone(); }
                let declined = || last_linked.as_deref().is_some_and(|id| watch::declined(events(), id, watch_started_ms));
                if let Some(id) = linked.as_deref().filter(|_| told.is_some()) {
                    let changed = console.is_some() || assistant.identities(&[id].into()).get(id).is_some_and(|e| e.last_ts > settled_ms);
                    if changed && (watch::resumed(events(), id, settled_ms) || card.phase == Phase::Ready && declined()) {
                        // A redraw is not new work. An actual new turn withdraws
                        // the old invitation, even before the first file changes.
                        let mut all = missions.lock().unwrap();
                        if let Some(x) = all.iter_mut().find(|x| x.request.id == m.id && x.hosted == hosted
                            && x.merged.is_none() && !x.discarded && x.failed.is_none() && !x.stopped_by_user()) {
                            x.ready = None;
                            x.settled = None;
                            x.settled_ms = None;
                            told = None;
                            card.phase = Phase::Working;
                            card.warning = None;
                            card.files = None;
                            card.commits = None;
                            card.clean = None;
                            watch.saw_work();
                        }
                        drop(all);
                        // There is a result to wait for again.
                        if ongoing && told.is_none() { *awake.borrow_mut() = Some(rest.awake(&engine)); }
                    }
                }
                if seen.as_ref().is_some_and(|s| s.alive && s.idle_ms.is_some_and(|ms| ms < settle.active_ms))
                    && paused.take().is_some() && card.warning.as_ref() == Some(&watch::Settled::Idle.describe()) {
                    card.warning = None;
                }
                // The effective model is said as soon as the session shows it, and again only if that answer changes
                // (the extension applied the approved model and another one then answered). Once the session's own
                // events name a model there is nothing better to wait for.
                if !running.as_ref().is_some_and(|seen| seen.answered) {
                    let observe = |session: &SessionInfo| {
                        let row = linked.as_deref().and_then(|id| sessions().iter().find(|r| r.id == id));
                        effective::Observed::from(row.and_then(|r| r.model.clone()), row.and_then(|r| r.effort.clone()), ack(session))
                    };
                    if let Some(now) = seen.as_ref().and_then(observe).filter(|now| running.as_ref() != Some(now)) {
                        let changed = running.as_ref().map(|seen| effective::differs(&approved, seen)) != Some(effective::differs(&approved, &now));
                        let line = effective::sentence(&approved, Some(&now));
                        // The card shows the model; the chat is for one that was not approved.
                        let wrong = effective::differs(&approved, &now) == Some(true);
                        if changed && !line.is_empty() && (wrong || console.is_none()) { say(format!("Misión «{}» con {}: {line}", m.plan.slug, clean(&m.label, 40))); }
                        card.observed_model = now.model.clone();
                        card.observed_effort = now.effort.clone();
                        card.warning = (effective::differs(&approved, &now) == Some(true)).then_some(line);
                        card.phase = if now.answered { Phase::Working } else { Phase::Started };
                        running = Some(now);
                    }
                }
                if seen.as_ref().is_some_and(|s| !s.alive) { asks_at_close = card.waiting || screen_wait.is_some(); }
                if seen.as_ref().is_some_and(|s| !s.alive || s.idle_ms.is_some_and(|ms| ms < 1_000)) {
                    card.waiting = false;
                    screen_wait = None;
                    told_waiting = None;
                }
                let mut hook = false;
                if console.is_some() {
                    if settled_ms == 0 { card.delivered(delivery.as_ref().map(|d| d.phase())); }
                    if let Some(session) = seen.as_ref().filter(|s| s.alive) {
                        card.phase = card.phase.max(Phase::Started);
                        if let Some(linked) = session.linked_session_id.as_deref() {
                            if let Some(activity) = agents::observed(events(), sessions(), linked, now_ms()) {
                                card.observe(&activity, settled_ms);
                                // A call that needs the user's permission did not begin, long before the silence that makes a
                                // question of it. Not every program says when it was given, but its screen moves again.
                                let still = session.idle_ms.is_none_or(|ms| ms >= 1_000);
                                hook = asked_ms(events(), linked).is_some_and(|at| still || now_ms().saturating_sub(at) < 2_000);
                            }
                        }
                    }
                    if delivery.as_ref().is_some_and(|d| d.phase() == crate::aether::direct::deliver::Phase::Retryable) {
                        card.warning = Some("No se pudo confirmar el envío de la tarea.".into());
                    }
                }
                // A startup dialog, or a question between tools, need not have
                // a linked transcript, an open call or a preceding busy poll.
                // Only an actual new drawing can replace a known prompt.
                let previous = screen_wait;
                let still_ms = if card.mid_call() { 1_000 } else { 1_500 };
                if let Some(s) = seen.as_ref().filter(|s| s.alive && crate::pty_wait::agent_of(&s.program).is_some()
                    && s.idle_ms.is_none_or(|ms| ms >= still_ms)) {
                    if let Ok(rows) = term.screen(&s.id) {
                        screen_wait = crate::aether::live_wait::detect(&s.program, &rows);
                        if screen_wait.is_some() || previous.is_some() { card.waiting = screen_wait.is_some(); }
                    }
                }
                if hook || screen_wait.is_some() {
                    if let Some(call) = card.asks() { held = Some((call, now_ms())); }
                } else if card.doing == Some(Doing::Asks) && seen.is_some() {
                    card.doing = None;
                } else if let Some((call, until)) = held {
                    card.allowed(call, until);
                }
                publish_card(&card, &mut last_card);
                // A quiet startup can be a permission prompt. It must never count
                // as work or completion, but don't wait for the delivery timeout to say so.
                let sent = delivery.as_ref().is_some_and(|d| d.sent());
                let check_start = !sent && !card.waiting
                    && seen.as_ref().and_then(|s| s.idle_ms).is_some_and(|ms| ms >= 1_500)
                    && delivery.as_ref().is_some_and(|d| d.phase() == DeliveryPhase::Waiting);
                if !sent { if let Some(s) = seen.as_mut() { s.idle_ms = None; } }
                // The report takes minutes of silence, and the model need not wait for it: it goes on as soon as the agent
                // closes its turn. Until the agent works again nothing else brings it back, and the report is only a line.
                if let Some((aether, id)) = engine.upgrade().zip(linked.as_deref()).filter(|_| follow() && told.is_none()) {
                    let over = || {
                        let (now, still) = (now_ms(), |ms: Option<u64>| ms.is_some_and(|ms| ms >= settle.active_ms));
                        let row = sessions().iter().find(|r| r.id == id);
                        !card.waiting && screen_wait.is_none() && seen.as_ref().is_some_and(|s| s.alive && still(s.idle_ms))
                            && still(row.map(|r| now.saturating_sub(r.last_ts)))
                            && watch::Quiet::of(row, events(), watch_started_ms, now) == watch::Quiet::TurnOver && watch::current(progress, now)
                    };
                    if !aether.heard_of(&rest, id) && over() && goes_on(is_led()) && aether.goes_on_from(&rest, id) {
                        let text = format!("Misión «{}» con {}: el agente cerró su turno. Qué cambió y si se puede integrar lo dice mission_status.",
                            m.plan.slug, clean(&m.label, 40));
                        Aether::follow(&engine, &rest, &text, &aether.last_words(id));
                    }
                    let heard = aether.heard_of(&rest, id);
                    if heard == awake.borrow().is_some() { awake.replace((!heard).then(|| rest.awake(&engine))); }
                }
                if sent
                    && !card.waiting
                    && screen_wait.is_none()
                    && seen.as_ref().is_some_and(|s| {
                        s.alive
                            && s.idle_ms.is_some_and(|ms| ms >= settle.idle_ms)
                            && crate::aether::screen_prompt::declares_done_now(term.as_ref(), s)
                    })
                {
                    watch.saw_work();
                }
                match watch.observe(seen.as_ref(), now_ms()) {
                    Some(watch::Settled::Idle) | None if screen_wait.is_some() => {
                        watch.rearm();
                        if let Some(prompt) = screen_wait.filter(|_| screen_wait != previous) {
                            say(format!("La misión «{}» con {} parece esperar una respuesta tuya en su terminal (posible {} · heurística PTY).",
                                m.plan.slug, clean(&m.label, 40), prompt.need.label()));
                        }
                        continue;
                    }
                    Some(watch::Settled::Idle) => {
                        if paused.is_some_and(|at| now_ms().saturating_sub(at) < settle.idle_ms.min(15_000)) { continue; }
                    }
                    Some(watch::Settled::Exited(code)) => break (watch::exit_verdict(events(), linked.as_deref(), watch_started_ms, code), declined()),
                    Some(v) => break (v, declined()),
                    None if check_start => {}
                    None => continue,
                }
                // Quiet at a question (a permission prompt) is not finished: say so once and keep watching.
                let waiting = seen.as_ref()
                    .is_some_and(|session| host_waiting(term.as_ref(), session, &crate::assistant::waiting_sessions(events())));
                if !waiting {
                    if check_start { continue; }
                    // The first silence is a pause unless the session itself closed its turn (or its visible terminal
                    // screen already shows an explicit closing declaration above an idle composer).
                    let row = seen.as_ref().and_then(|s| s.linked_session_id.as_deref())
                        .and_then(|id| sessions().iter().find(|r| r.id == id));
                    let now = now_ms();
                    let screen_done = seen.as_ref()
                        .is_some_and(|s| s.alive && crate::aether::screen_prompt::declares_done_now(term.as_ref(), s));
                    let quiet = watch::Quiet::of_with_screen(row, events(), watch_started_ms, now, screen_done);
                    if quiet == watch::Quiet::TurnOver && !watch::current(progress, now) { continue; }
                    if paused.is_some() && quiet != watch::Quiet::TurnOver {
                        paused = Some(now);
                        continue;
                    }
                    let calm = || {
                        if now.saturating_sub(calm_read_ms) < settle.idle_ms / 2 { return false; }
                        calm_read_ms = now;
                        read_changes(&m.plan).is_ok_and(|d| !d.truncated && d.uncommitted.is_empty() && !d.committed.is_empty())
                    };
                    let idle = seen.as_ref().and_then(|s| s.idle_ms).unwrap_or_default();
                    match quiet.settles(idle, settle, calm) {
                        Some(watch::Settled::Idle) => {
                            // A pause must neither release a deferred integration nor
                            // disarm the watch: TurnEnd can arrive without more PTY output.
                            paused = Some(now);
                            let why = watch::Settled::Idle.describe();
                            card.warning = Some(why.clone());
                            publish_card(&card, &mut last_card);
                            if ongoing {
                                say(format!("Misión «{}» con {}: {why}. Sigo pendiente de su resultado.", m.plan.slug, clean(&m.label, 40)));
                            }
                            continue;
                        }
                        Some(verdict) => {
                            paused = None;
                            asks_at_close = row.is_some_and(|r| r.state == "waiting-answer");
                            break (verdict, declined());
                        }
                        None => continue,
                    }
                }
                card.waiting = true;
                publish_card(&card, &mut last_card);
                watch.rearm();
                // Each question is said once, with its words when the screen shows them.
                let asked = seen.as_ref().and_then(|s| crate::aether::screen_prompt::question(&crate::aether::screen_prompt::lines_now(term.as_ref(), s)))
                    .map(|q| crate::assistant::redact(&q)).unwrap_or_default();
                if told_waiting.as_ref() != Some(&asked) {
                    let words = if asked.is_empty() { String::new() } else { format!(": «{asked}»") };
                    // Without its words the model has nothing to go on with. Whatever leads the mission waits for the user too.
                    let brings = !asked.is_empty() && goes_on(false)
                        && engine.upgrade().is_some_and(|aether| aether.first_to_tell(&rest, last_linked.as_deref().unwrap_or(&hosted), 0));
                    tell(format!("La misión «{}» con {} parece esperar una respuesta tuya en su terminal{words}.", m.plan.slug, clean(&m.label, 40)), brings.then_some(""));
                    told_waiting = Some(asked);
                }
            };
            settled_ms = now_ms();
            card.doing = None;
            // Asked before it settles: from then on its coordinator may have moved on already, and lead it no more.
            let led = is_led();
            // What the agent itself said last is the answer the user was waiting for; nothing when the model already went on from it.
            let closing = || engine.upgrade().filter(|aether| goes_on(led) && aether.goes_on_from(&rest, last_linked.as_deref().unwrap_or(&hosted)))
                .map(|aether| last_linked.as_deref().map(|id| aether.last_words(id)).unwrap_or_default());
            // The clock bounds the observer, not the work. Do not turn a clean, partial commit
            // into a merge invitation or a ready inbox entry when no result was observed.
            if verdict == watch::Settled::TimedOut {
                if told.is_none() {
                    let why = settle_as(verdict.describe(), true, Some(&verdict));
                    card.warning = Some(why.clone());
                    tell(format!("Misión «{}» con {}: {why}.", m.plan.slug, clean(&m.label, 40)), closing().as_deref());
                    tick();
                }
                publish_card(&card, &mut last_card);
                return;
            }
            // Told once already: only a result that is not the one the user knows is worth saying.
            let quiet = verdict == watch::Settled::TurnOver;
            let failed = crate::aether::deferred_integrate::failure_of(&verdict).is_some();
            if let Some((mark, shown)) = &told {
                let withdrawn = matches!(verdict, watch::Settled::Interrupted(_))
                    || shown.phase == Phase::Ready && (failed || declined || asks_at_close);
                if !withdrawn && nothing_new(&m.plan, mark, &result_mark(&read_changes(&m.plan))) {
                    card = shown.clone();
                    publish_card(&card, &mut last_card);
                    if !quiet { return; }
                    watch.rearm();
                    continue;
                }
                if missions.lock().unwrap().iter().find(|x| x.request.id == m.id && x.hosted == hosted).is_none_or(|x| x.merged.is_some() || x.discarded) {
                    publish_card(&card, &mut last_card);
                    return;
                }
            }
            let mut why = verdict.describe();
            if declined { why.push_str(". El agente indicó que la rama no está lista para integrar"); }
            let why = settle_as(why, failed, Some(&verdict));
            card.waiting = false;
            if card.phase == Phase::Verifying { card.phase = Phase::Working; }
            if let Some(reason) = m.plan.resolved_folder_reason() {
                card.warning = Some(why.clone());
                publish_card(&card, &mut last_card);
                let detail = match reason {
                    worktree::FolderReason::NoGit => "sin worktree Git ni rama",
                    worktree::FolderReason::NoCommits => "repositorio Git sin commits todavía, sin worktree ni rama",
                };
                tell(format!(
                    "Misión «{}» con {}: {why}. Trabajó directamente sobre la carpeta {} ({detail}): sus cambios están ahí, no hay nada que integrar ni descartar.",
                    m.plan.slug, clean(&m.label, 40), m.plan.path.to_string_lossy(),
                ), closing().as_deref());
                tick();
                return;
            }
            // What the user's typed /merge or /discard already did to it, so the announcement stays true.
            let (merged, discarded) = missions.lock().unwrap().iter().find(|x| x.request.id == m.id && x.hosted == hosted).map(|x| (x.merged.clone(), x.discarded)).unwrap_or_default();
            if discarded {
                card.warning = Some("Descartada con /discard.".into());
                publish_card(&card, &mut last_card);
                say(format!("Misión «{}» con {}: {why}. La descartaste con /discard: su worktree y su rama ya no existen.", m.plan.slug, clean(&m.label, 40)));
                tick();
                return;
            }
            let merged_already = merged.is_some();
            let read = read_changes(&m.plan);
            card.files = read.as_ref().ok().filter(|diff| !diff.truncated).map(|diff| diff.file_count());
            card.clean = read.as_ref().ok().filter(|diff| !m.plan.is_folder() && !diff.truncated && diff.head.is_some())
                .map(|diff| diff.uncommitted.is_empty());
            let unchanged = read.as_ref().is_ok_and(diff::MissionDiff::is_empty);
            // A mission with no change has nothing to integrate and already said so; one the user merged is past this.
            let ended = !failed && !declined && !asks_at_close && !why.starts_with(watch::STOPPED_BY_USER);
            let facts = (ended && !unchanged && !merged_already).then(|| readiness_of(&m.plan, &mut card.commits));
            let ready = facts.as_ref().map_or_else(String::new, |facts| format!(" {}", facts.sentence(None)));
            let verified = matches!(facts, Some(Readiness::Ready { .. }))
                && completion_evidence(&m.plan, read.as_ref().ok(), false)["verification"] == "full_passed";
            let mut notice = settle_notice(&m.plan.slug, &why, &read, facts.as_ref(), merged.as_deref(), verified);
            // Which model it ran on is said only when it is not the approved one, or when it left nothing behind and it
            // may never have answered.
            let wrong_model = running.as_ref().is_some_and(|now| effective::differs(&approved, now) == Some(true));
            let ran = if wrong_model || unchanged && running.is_none() { effective::sentence(&approved, running.as_ref()) } else { String::new() };
            if !ran.is_empty() { notice.push_str(&format!("\n{ran}")); }
            if asks_at_close { notice.push_str("\nTe dejó una pregunta en su terminal."); }
            // The Bandeja lists a branch that is ready (bandeja S2): the facts this sentence was said from are kept.
            if !matches!(facts, Some(Readiness::Ready { .. })) {
                if let Some(x) = missions.lock().unwrap().iter_mut().find(|x| x.request.id == m.id && x.hosted == hosted) { x.ready = None; }
            }
            // What an earlier result warned of no longer holds; a model nobody approved still does.
            card.warning = wrong_model.then(|| ran.clone());
            if let Some(Readiness::Ready { base, ahead, behind }) = facts {
                let files = read.as_ref().map(|d| d.committed.iter().map(|c| c.path.clone()).chain(d.uncommitted.iter().map(|(p, _)| p.clone())).take(SUMMARY_FILES).collect()).unwrap_or_default();
                if let Some(x) = missions.lock().unwrap().iter_mut().find(|x| x.request.id == m.id && x.hosted == hosted) {
                    x.ready = Some(Ready { base, ahead, behind, files });
                }
                card.phase = Phase::Ready;
            } else {
                if card.phase == Phase::Ready { card.phase = Phase::Working; }
                if card.commits.is_none() && read.as_ref().is_ok_and(|diff| diff.head.as_deref() == Some(m.plan.commit_base.as_str())) {
                    card.commits = Some(0);
                }
                card.warning = Some(format!("{why}{ready}"));
            }
            publish_card(&card, &mut last_card);
            tell(format!("Misión «{}» con {}: {notice}", m.plan.slug, clean(&m.label, 40)), closing().as_deref());
            tick();
            // Its agent can still be given more work in the same terminal: what comes of it is said too.
            if !quiet || merged_already { return; }
            told = Some((result_mark(&read), card.clone()));
            *awake.borrow_mut() = None;
            watch.rearm();
            }
        });
    }

    /// `mission_status`: missions of this run, newest first, each with a dated history and its diff read now. Read-only.
    pub(in crate::aether) fn mission_status(&self, call: &Call, budget: usize) -> ToolOutcome {
        const TOOL: &str = "mission_status";
        self.state("investigando");
        let comparisons = self.comparisons();
        let wanted = call.text("mission");
        let missions: Vec<Mission> = self.missions.lock().unwrap().iter().rev()
            .filter(|m| wanted.is_empty() || m.request.id == wanted || m.request.plan.slug == wanted).take(5).cloned().collect();
        if missions.is_empty() && !wanted.is_empty() {
            // A retained brief is enough for a historical query, never to address a terminal or
            // to read the current contents of a path which may since have been reused.
            let saved = self.assistant.memory().map(|m| m.mission_briefs()).unwrap_or_default();
            let mut matches = saved.iter().filter(|b| b.id == wanted || b.slug == wanted);
            if let Some(brief) = matches.next() {
                if matches.next().is_some() { return self.refuse(TOOL, "hay varias misiones con ese nombre; usa su id exacto"); }
                let events = self.assistant.events();
                let now = now_ms();
                let session = agents::mission_session(&events, brief, "", None, now);
                let mut history = history::present(self, brief, session.as_ref(), None, now);
                loop {
                    let mut answer = serde_json::json!({"state": "missions", "rows": [{"mission": brief.id, "slug": brief.slug,
                        "objective": brief.objective, "startedMs": brief.created_ms, "history": history,
                        "completion": {"deliverables": "unobserved", "verification": "unobserved", "acceptance": "not_assessed",
                            "next": "Consulta el entregable y la verificación desde una fuente autorizada; el registro histórico no comprueba el worktree actual."},
                        "state": "registro histórico; terminal y diff actuales no verificados"}]});
                    if let Some(label) = crate::aether::comparison::label(&comparisons, &brief.id) {
                        answer["rows"][0]["comparison"] = label;
                    }
                    let text = answer.to_string();
                    if text.chars().count() <= budget || !history::trim(&mut history) {
                        let text = if text.chars().count() <= budget { text } else { history::compact(&answer["rows"][0], budget) };
                        self.emit(AetherEvent::Tool { tool: TOOL.into(), ok: true, summary: "historia conservada".into() });
                        return ToolOutcome::Result(text);
                    }
                }
            }
        }
        if missions.is_empty() {
            self.emit(AetherEvent::Tool { tool: TOOL.into(), ok: true, summary: "sin misiones".into() });
            return ToolOutcome::Result(serde_json::json!({ "state": "missions", "rows": [], "note": "no hay misiones despachadas en esta sesión" }).to_string());
        }
        let events = self.assistant.events();
        let host = self.assistant.terminals();
        let terminals = host.as_ref().and_then(|host| host.list().ok()).unwrap_or_default();
        // Clone delivery tracks before reading their short-lived phase locks; never hold the map lock
        // while consulting a terminal host or serializing a row.
        let deliveries = self.mission_deliveries.lock().unwrap().clone();
        let now = now_ms();
        let waiting = crate::assistant::waiting_sessions(&events);
        // Run git diff and live screen checks for all listed missions in parallel instead of sequentially.
        let mission_probes: Vec<(Result<diff::MissionDiff, String>, bool)> = std::thread::scope(|scope| {
            let handles: Vec<_> = missions.iter().map(|m| {
                let deliveries = &deliveries;
                let terminals = &terminals;
                let host = &host;
                let waiting = &waiting;
                scope.spawn(move || {
                    let folder = m.request.plan.is_folder();
                    let delivery = deliveries.get(&m.request.id);
                    let terminal = match delivery {
                        Some(track) => track.terminal(terminals),
                        None => DeliveryTrack::new(m).terminal(terminals),
                    };
                    std::thread::scope(|inner| {
                        let h_git = inner.spawn(|| {
                            if m.discarded || folder { Err("sin worktree de misión".to_owned()) } else {
                                self.mission_repo_allowed(&m.request.plan.repo).and_then(|()| read_changes(&m.request.plan))
                            }
                        });
                        let h_wait = inner.spawn(|| {
                            !m.discarded && host.as_ref().zip(terminal)
                                .is_some_and(|(host, terminal)| host_waiting(host.as_ref(), terminal, waiting))
                        });
                        (
                            h_git.join().unwrap_or_else(|_| Err("no se pudo leer el worktree".to_owned())),
                            h_wait.join().unwrap_or(false),
                        )
                    })
                })
            }).collect();
            handles.into_iter().map(|h| h.join().unwrap_or_else(|_| (Err("no se pudo leer el worktree".to_owned()), false))).collect()
        });
        let mut rows: Vec<serde_json::Value> = missions.iter().zip(mission_probes).map(|(m, (git, screen_waiting))| {
            let brief = brief_of(&m.request, m.started_ms);
            let delivery = deliveries.get(&m.request.id);
            let terminal = match delivery {
                Some(track) => track.terminal(&terminals),
                None => DeliveryTrack::new(m).terminal(&terminals),
            };
            let delivery_phase = delivery.map(|track| match track.phase() {
                DeliveryPhase::Waiting => "waiting",
                DeliveryPhase::Retryable if terminal.is_some_and(|s| s.alive) => "retryable",
                DeliveryPhase::Retryable => "not_delivered",
                DeliveryPhase::PossiblyWritten => "possibly_written", DeliveryPhase::Sent => "sent",
            }).unwrap_or(if m.request.task.is_empty() { "no_task" } else { "unknown" });
            let linked = terminal.and_then(|_| history::linked_session(&terminals, m));
            let terminal_state = terminal
                .map(|s| if s.alive { "alive".to_owned() } else {
                    s.exit_code.map_or_else(|| "exited_unknown".to_owned(), |code| format!("exited_{code}"))
                }).unwrap_or_else(|| "unknown".to_owned());
            let session = agents::mission_session(&events, &brief, &m.request.task, linked, now);
            // A discarded mission has no worktree left to read.
            let folder = m.request.plan.is_folder();
            let folder_notice = m.request.plan.folder_notice();
            let (state, diff) = if let Some(notice) = folder_notice {
                (m.settled.clone().unwrap_or_else(|| "terminal iniciada; este estado no confirma entrega ni ejecución".into()),
                    format!("{notice}: AETHER no lee un diff porque no hay rama ni worktree; los cambios caen directo en la carpeta."))
            } else if m.discarded {
                ("descartada con /discard: su worktree y su rama se borraron".to_owned(), "La misión se descartó: ya no hay worktree que leer.".to_owned())
            } else {
                (m.settled.clone().unwrap_or_else(|| "terminal iniciada; este estado no confirma entrega ni ejecución".into()), changes_said(&m.request.plan, &git).0)
            };
            let history = history::present(self, &brief, session.as_ref(), git.as_ref().ok(), now);
            let waiting_for_user = session.as_ref().and_then(|s| s.events.last()).is_some_and(|e| {
                e.kind == crate::model::Kind::PermissionRequest && waiting.contains(&e.session_id)
            });
            let waiting_for_user = !m.discarded && (waiting_for_user || screen_waiting);
            let completion = completion_evidence(&m.request.plan, git.as_ref().ok(), waiting_for_user);
            let (resolves, resolution) = self.integrators.links(&m.request.id);
            let usage = mission_usage(self.assistant.memory().as_deref(), &m.request.id);
            let path = m.request.plan.path.to_string_lossy().into_owned();
            let (branch, worktree, base) = if folder { (None, None, None) } else {
                (Some(m.request.plan.branch.clone()), Some(path.clone()), Some(short(&m.request.plan.commit_base).to_owned()))
            };
            let mut row = serde_json::json!({
                "isolation": if folder { "folder" } else { "worktree" },
                "isolationNote": folder_notice, "folder": folder.then_some(path),
                "mission": m.request.id, "slug": m.request.plan.slug, "agent": m.request.label,
                "terminal": (!m.hosted.is_empty()).then(|| format!("t-{}", m.hosted)),
                "resolves": resolves, "resolution": resolution,
                "branch": branch, "worktree": worktree, "base": base,
                "objective": Some(brief.objective).filter(|o| !o.is_empty()), "why": brief.why,
                "session": session.as_ref().map(|s| &s.id), "now": session.as_ref().map_or(NO_SESSION, |s| s.now.as_str()),
                "deliveryPhase": delivery_phase, "terminalState": terminal_state,
                "phase": phase(m, session.as_ref().map(|s| s.state), &git), "history": history, "completion": completion,
                "state": state, "diff": diff, "usage": usage, "startedMs": m.started_ms,
                "merged": m.merged.as_deref().map(short), "into": m.request.plan.source_branch, "discarded": m.discarded,
            });
            if let Some(label) = crate::aether::comparison::label(&comparisons, &m.request.id) {
                row["comparison"] = label;
            }
            row
        }).collect();
        // For a list, try summaries of the newest prefix before dropping its oldest mission.
        let note = "usage resume lo que la misión gastó según el registro de uso (costo: «sin tarifa» o «al menos» cuando falta precio, nunca 0 inventado; «sin datos de uso» sin filas); diff leído ahora dentro de cada worktree; objective y why son lo que AETHER registró al lanzarla (null: sin datos; el handoff no se vuelve a leer); now y phase salen de la sesión observada de su agente y de su Git leído ahora, nunca de una suposición; AETHER no integra ni borra misiones por su cuenta: solo el /merge o el /discard que el usuario escribe y confirma (merged dice el commit de merge en la rama into; discarded, que se borró); arranque, texto enviado, salida e inactividad no prueban trabajo ni tarea completada";
        let history_note = "history: fechas en milisegundos UTC; said es lo que el agente declaró, command_result solo el resultado observado del comando indicado, worktree_diff una lectura actual (no fecha ni autoría del cambio); gaps indica evidencia que falta, no que no ocurrió; la última actividad no acredita finalización. Una explicación posterior no prueba el motivo original. completion separa el diff del resultado de verificación de ese commit; acceptance no se deduce de ninguno. next orienta sin autorizar acciones.";
        let mut truncated = false;
        let answer = loop {
            let answer = serde_json::json!({ "state": "missions", "rows": rows, "truncated": truncated, "note": note, "historyNote": history_note }).to_string();
            if answer.chars().count() <= budget { break answer; }
            if rows.len() > 1 {
                if wanted.is_empty() {
                    if let Some(text) = history::compact_group(&rows, budget) { break text; }
                }
                rows.pop();
            } else if !history::trim(&mut rows[0]["history"]) {
                break history::compact(&rows[0], budget);
            }
            truncated = true;
        };
        self.emit(AetherEvent::Tool { tool: TOOL.into(), ok: true, summary: format!("{} misiones consultadas", rows.len()) });
        ToolOutcome::Result(answer)
    }
}
