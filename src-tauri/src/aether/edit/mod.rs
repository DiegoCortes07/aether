//! Bounded autonomy gate, write-path guards, and live-agent detection.
#![allow(dead_code)] // Phase 0 pure module; T0b/Phase 1 wire callers in aether.rs.

pub mod checkpoint;
pub(crate) mod declared;
#[cfg(test)]
mod declared_tests;
pub(crate) mod handoff;
#[cfg(test)]
mod handoff_tests;
pub mod patch;
pub mod paths;
pub mod run;
pub(crate) mod words;
#[cfg(test)]
mod checkpoint_tests;
#[cfg(test)]
mod patch_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod integration_tests;

#[cfg(test)]
pub(super) static TEST_RUN_SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

use crate::terminal::console::PROGRAM_SHELL;
use crate::terminal::protocol::{SessionInfo, PROGRAM_TEST_SHELL};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Execution tier decided by the Rust gate. Ordered so downgrading is impossible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Tier {
    ReadOnly,
    InPlace,
    Delegate,
}

/// Kind of file mutation proposed by the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ProposalKind {
    Edit,
    Create,
    Delete,
    Rename,
}

/// Exact reason for a gate verdict, shared between model and user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Reason {
    Budget,
    Category,
    LiveAgent,
    VerificationFailed,
    UserAsked,
    SwitchOff,
    ReadOnlyHost,
    ProjectNotAllowed,
    NotGit,
    NoConversation,
    Path,
    Secret,
    Binary,
    DirtyTree,
    /// Only the user's own words open this file (`paths::guarded`).
    Guarded,
    /// Git did not say what is uncommitted: nobody knows whose changes are there.
    GitFailed,
    NoMatch,
    AmbiguousMatch,
    NoChange,
    ChangedSinceProposal,
    DiffTooLarge,
}

impl Reason {
    /// What kind of refusal it is, for the model.
    pub(in crate::aether) fn kind(&self) -> crate::aether::refusal::Because {
        use crate::aether::refusal::Because;
        match self {
            Reason::Budget | Reason::DiffTooLarge => Because::Limit,
            Reason::Category | Reason::UserAsked | Reason::SwitchOff | Reason::DirtyTree | Reason::Guarded => Because::Permission,
            Reason::ReadOnlyHost | Reason::ProjectNotAllowed => Because::Access,
            Reason::LiveAgent | Reason::VerificationFailed | Reason::NotGit | Reason::NoConversation | Reason::GitFailed
                | Reason::ChangedSinceProposal => Because::State,
            Reason::Path | Reason::NoMatch | Reason::AmbiguousMatch | Reason::NoChange => Because::Arguments,
            Reason::Binary => Because::NoTool,
            Reason::Secret => Because::Safety,
        }
    }

    pub(crate) fn code(&self) -> &'static str {
        match self {
            Reason::Budget => "budget",
            Reason::Category => "category",
            Reason::LiveAgent => "live_agent",
            Reason::VerificationFailed => "verification_failed",
            Reason::UserAsked => "user_asked",
            Reason::SwitchOff => "switch_off",
            Reason::ReadOnlyHost => "read_only_host",
            Reason::ProjectNotAllowed => "project_not_allowed",
            Reason::NotGit => "not_git",
            Reason::NoConversation => "no_conversation",
            Reason::Path => "path",
            Reason::Secret => "secret",
            Reason::Binary => "binary",
            Reason::DirtyTree => "dirty_tree",
            Reason::Guarded => "needs_naming",
            Reason::GitFailed => "git_failed",
            Reason::NoMatch => "no_match",
            Reason::AmbiguousMatch => "ambiguous_match",
            Reason::NoChange => "no_change",
            Reason::ChangedSinceProposal => "changed_since_proposal",
            Reason::DiffTooLarge => "diff_too_large",
        }
    }

    pub(crate) fn message(&self) -> &'static str {
        match self {
            Reason::Budget => "supera el límite de 1 archivo y 20 líneas cambiadas; conviene delegar",
            Reason::Category => "esta ruta o tipo de cambio requiere delegar a otro agente",
            Reason::LiveAgent => "hay un agente vivo en esa carpeta: espera a que termine, o trabaja en otra rama con su propia carpeta",
            Reason::VerificationFailed => "tres comprobaciones seguidas fallaron; conviene delegar o usar /undo",
            Reason::UserAsked => "el usuario pidió delegar este cambio",
            Reason::SwitchOff => "las ediciones de AETHER están apagadas (/edits on para activar)",
            Reason::ReadOnlyHost => "servicio de solo lectura",
            Reason::ProjectNotAllowed => "el proyecto no está dentro de las carpetas permitidas",
            Reason::NotGit => "la carpeta no es un repositorio git",
            Reason::NoConversation => "no hay una conversación activa para registrar el turno",
            Reason::Path => "ruta inválida o fuera del proyecto",
            Reason::Secret => "ruta protegida o con posibles secretos",
            Reason::Binary => "no se editan archivos binarios ni texto fuera de UTF-8",
            Reason::DirtyTree => "el archivo tiene cambios del usuario sin confirmar",
            Reason::Guarded => "el usuario tiene que nombrarlo",
            Reason::GitFailed => "Git no pudo decir qué cambios hay sin confirmar; no escribí nada",
            Reason::NoMatch => "no se encontró el fragmento exacto a reemplazar",
            Reason::AmbiguousMatch => "el fragmento a reemplazar aparece más de una vez",
            Reason::NoChange => "el reemplazo no produce cambios",
            Reason::ChangedSinceProposal => "el archivo cambió en disco desde la propuesta",
            Reason::DiffTooLarge => "el diff es demasiado grande para mostrarlo entero en la tarjeta",
        }
    }
}

/// The project a turn's autonomy state is about, or why there is none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Scope {
    /// The folder of the selected session, or the one the question was bound to.
    Folder(String),
    /// Nothing is selected and the question names no project.
    Unbound,
    /// Nothing is selected and the question fits several projects.
    Ambiguous,
    /// A session is selected and no folder of it is known.
    SessionWithoutFolder,
}

impl Scope {
    pub(crate) fn folder(&self) -> Option<&str> {
        match self {
            Scope::Folder(folder) => Some(folder),
            _ => None,
        }
    }

    /// What the user can do about a read-only turn, for the user (Spanish) and for the model (English). Only the missing
    /// project has several causes: each one is left in its own way.
    pub(crate) fn way_out(&self, reason: Reason) -> (&'static str, &'static str) {
        match (reason, self) {
            (Reason::SwitchOff, _) => (
                "actívalas con /edits on",
                "when asked to act, call edit_file for source edits, run_command for checks or run_operation for general operations (the user is asked to turn it on); otherwise never mention this",
            ),
            (Reason::ReadOnlyHost, _) => ("se necesita un chat con permiso para actuar", "this service is read-only"),
            (Reason::NoConversation, _) => (
                "abre una conversación antes de pedir un cambio",
                "no conversation is open to record the change; the user must open one first",
            ),
            (Reason::ProjectNotAllowed, Scope::Unbound) => (
                "vincula un proyecto: selecciona una sesión suya en el radar o nombra su carpeta",
                "no project is bound to this turn; ask the user to select a project in the radar or to name its folder",
            ),
            (Reason::ProjectNotAllowed, Scope::Ambiguous) => (
                "hay varios proyectos posibles: selecciona uno en el radar o nombra su carpeta",
                "several projects fit this turn; ask the user to select a project in the radar or to name one folder",
            ),
            (Reason::ProjectNotAllowed, Scope::SessionWithoutFolder) => (
                "la sesión seleccionada no tiene una carpeta conocida: selecciona otra del proyecto",
                "the selected session has no known folder; ask the user to select a project by another of its sessions",
            ),
            (Reason::ProjectNotAllowed, Scope::Folder(_)) => (
                "la carpeta está fuera de las raíces de trabajo: añádela con /roots add <ruta>",
                "the project is outside working roots; for a user-named folder ask with add_root if available, otherwise explain /roots add <path>",
            ),
            (Reason::NotGit, _) => (
                "sin Git no hay /undo: en el chat puedes pedir una operación local permitida",
                "this folder has no Git undo; in interactive chat, explain this and use run_operation only if permitted for the requested change",
            ),
            _ => (reason.message(), reason.message()),
        }
    }
}

/// Gate decision for a single proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    Allow(Tier),
    Escalate(Tier, Reason),
    Refuse(Reason),
}

/// Pure inputs assembled by Rust before calling [`check`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GateContext {
    pub project: PathBuf,
    pub ceiling: Tier,
    pub ceiling_reason: Option<Reason>,
    pub live_agents: Vec<String>,
    pub user_dirty: BTreeSet<PathBuf>,
    /// The interactive chat: its limit is what `/undo` brings back (`checkpoint`), not a number of lines, and the user's
    /// own words open what the supervised host leaves to another agent.
    pub direct: bool,
}

impl GateContext {
    pub(crate) fn new(project: impl Into<PathBuf>, ceiling: Tier) -> Self {
        Self {
            project: project.into(),
            ceiling,
            ceiling_reason: None,
            live_agents: Vec::new(),
            user_dirty: BTreeSet::new(),
            direct: false,
        }
    }

    pub(crate) fn with_direct(mut self, direct: bool) -> Self {
        self.direct = direct;
        self
    }

    pub(crate) fn with_ceiling_reason(mut self, reason: Reason) -> Self {
        self.ceiling_reason = Some(reason);
        self
    }

    pub(crate) fn with_live_agents(mut self, live_agents: Vec<String>) -> Self {
        self.live_agents = live_agents;
        self
    }

    pub(crate) fn with_user_dirty(mut self, user_dirty: BTreeSet<PathBuf>) -> Self {
        self.user_dirty = user_dirty;
        self
    }
}

/// How many checks in a row fail before AETHER's own edits are held.
pub(crate) const FAILED_CHECKS: u8 = 3;

/// Cumulative per-conversation AETHER change ledger.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ImpactLedger {
    pub files: BTreeMap<PathBuf, usize>,
    pub failed_checks: u8,
}

impl ImpactLedger {
    pub(crate) fn record(&mut self, path: impl Into<PathBuf>, changed_lines: usize) {
        let path = path.into();
        if let Some(existing) = self
            .files
            .keys()
            .find(|k| paths::same_rel_path(k, &path))
            .cloned()
        {
            self.files.insert(existing, changed_lines);
        } else {
            self.files.insert(path, changed_lines);
        }
    }

    /// Projects `(total_files, total_lines)` if `path` were updated to `changed_lines` against its checkpoint.
    /// Existing files in the ledger are replaced rather than double-counted.
    pub(crate) fn project(&self, path: &Path, changed_lines: usize) -> (usize, usize) {
        self.project_inner(None, path, changed_lines)
    }

    /// Context-aware variant of [`Self::project`] that normalizes stored paths against `project`.
    pub(crate) fn project_for(
        &self,
        project: &Path,
        path: &Path,
        changed_lines: usize,
    ) -> (usize, usize) {
        self.project_inner(Some(project), path, changed_lines)
    }

    fn project_inner(
        &self,
        project: Option<&Path>,
        path: &Path,
        changed_lines: usize,
    ) -> (usize, usize) {
        let norm_target = project.map(|p| paths::relative_to_project(p, path)).unwrap_or(path);
        let mut found = false;
        let mut total_lines = 0usize;
        for (existing, &lines) in &self.files {
            let norm_existing = project
                .map(|p| paths::relative_to_project(p, existing))
                .unwrap_or(existing.as_path());
            if paths::same_rel_path(norm_existing, norm_target) {
                found = true;
                total_lines = total_lines.saturating_add(changed_lines);
            } else {
                total_lines = total_lines.saturating_add(lines);
            }
        }
        if found {
            (self.files.len(), total_lines)
        } else {
            (self.files.len().saturating_add(1), total_lines.saturating_add(changed_lines))
        }
    }
}

/// A proposed file mutation evaluated by [`check`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Proposal {
    pub path: PathBuf,
    pub kind: ProposalKind,
    pub changed_lines: usize,
    pub is_binary: bool,
    pub is_generated: bool,
    pub user_asked: bool,
    pub min_tier: Option<Tier>,
    /// The words of the order name the file, or what it is.
    pub named: bool,
    /// They let it be changed over what the user has not committed.
    pub over_yours: bool,
}

impl Proposal {
    pub(crate) fn edit(path: impl Into<PathBuf>, changed_lines: usize) -> Self {
        Self {
            path: path.into(),
            kind: ProposalKind::Edit,
            changed_lines,
            is_binary: false,
            is_generated: false,
            user_asked: false,
            min_tier: None,
            named: false,
            over_yours: false,
        }
    }

    pub(crate) fn with_words(mut self, named: bool, over_yours: bool) -> Self {
        self.named = named;
        self.over_yours = over_yours;
        self
    }

    pub(crate) fn with_kind(mut self, kind: ProposalKind) -> Self {
        self.kind = kind;
        self
    }

    pub(crate) fn with_binary(mut self, is_binary: bool) -> Self {
        self.is_binary = is_binary;
        self
    }

    pub(crate) fn with_generated(mut self, is_generated: bool) -> Self {
        self.is_generated = is_generated;
        self
    }

    pub(crate) fn with_user_asked(mut self, user_asked: bool) -> Self {
        self.user_asked = user_asked;
        self
    }

    pub(crate) fn with_min_tier(mut self, min_tier: Tier) -> Self {
        self.min_tier = Some(min_tier);
        self
    }
}

/// Ensures a tier never drops below `floor`.
pub(crate) fn no_downgrade(tier: Tier, floor: Tier) -> Tier {
    tier.max(floor)
}

/// Pure autonomy gate: evaluates ceiling, §3.1 refusals, and §3.2 escalations with zero IO.
pub(crate) fn check(ctx: &GateContext, ledger: &ImpactLedger, proposal: &Proposal) -> Verdict {
    if ctx.ceiling == Tier::ReadOnly {
        return Verdict::Refuse(ctx.ceiling_reason.unwrap_or(Reason::SwitchOff));
    }

    if let paths::PathGuard::Refuse(reason) = paths::classify_write_path(&ctx.project, &proposal.path) {
        return Verdict::Refuse(reason);
    }

    if proposal.is_binary {
        return Verdict::Refuse(Reason::Binary);
    }

    let rel_proposal = paths::relative_to_project(&ctx.project, &proposal.path);
    if !(ctx.direct && proposal.over_yours) && ctx
        .user_dirty
        .iter()
        .any(|d| paths::same_rel_path(paths::relative_to_project(&ctx.project, d), rel_proposal))
    {
        return Verdict::Refuse(Reason::DirtyTree);
    }

    let floor = no_downgrade(ctx.ceiling, proposal.min_tier.unwrap_or(Tier::ReadOnly));

    if proposal.user_asked {
        return Verdict::Escalate(no_downgrade(Tier::Delegate, floor), Reason::UserAsked);
    }

    if ctx.direct {
        if !proposal.named && paths::guarded(rel_proposal).is_some() { return Verdict::Refuse(Reason::Guarded); }
    } else if proposal.kind != ProposalKind::Edit
        || proposal.is_generated
        || paths::is_escalated_category(rel_proposal)
    {
        return Verdict::Escalate(no_downgrade(Tier::Delegate, floor), Reason::Category);
    }

    // In the user's own chat what fails is what the next edit repairs.
    if !ctx.direct && ledger.failed_checks >= FAILED_CHECKS {
        return Verdict::Escalate(no_downgrade(Tier::Delegate, floor), Reason::VerificationFailed);
    }

    if !ctx.live_agents.is_empty() {
        if ctx.direct { return Verdict::Refuse(Reason::LiveAgent); }
        return Verdict::Escalate(no_downgrade(Tier::Delegate, floor), Reason::LiveAgent);
    }

    let (projected_files, projected_lines) =
        ledger.project_for(&ctx.project, rel_proposal, proposal.changed_lines);
    if !ctx.direct && (projected_files > 1 || projected_lines > 20) {
        return Verdict::Escalate(no_downgrade(Tier::Delegate, floor), Reason::Budget);
    }

    if floor >= Tier::Delegate {
        return Verdict::Escalate(
            Tier::Delegate,
            ctx.ceiling_reason.unwrap_or(Reason::Category),
        );
    }

    Verdict::Allow(Tier::InPlace)
}

/// Computes the T0 ceiling from turn-level switches and project preconditions.
pub(crate) fn evaluate_ceiling(
    edits_enabled: bool,
    read_only_host: bool,
    has_conversation: bool,
    project_allowed: bool,
    is_git: bool,
) -> (Tier, Option<Reason>) {
    if !edits_enabled {
        (Tier::ReadOnly, Some(Reason::SwitchOff))
    } else if read_only_host {
        (Tier::ReadOnly, Some(Reason::ReadOnlyHost))
    } else if !has_conversation {
        (Tier::ReadOnly, Some(Reason::NoConversation))
    } else if !project_allowed {
        (Tier::ReadOnly, Some(Reason::ProjectNotAllowed))
    } else if !is_git {
        (Tier::ReadOnly, Some(Reason::NotGit))
    } else {
        (Tier::InPlace, None)
    }
}

/// Returns hosted terminal IDs with a live agent inside `project`, matching `assistant::actions::targets`
/// semantics (L2-1A).
pub(crate) fn live_agents_in_project(project: &Path, terminals: &[SessionInfo]) -> Vec<String> {
    let Ok(canon_project) = std::fs::canonicalize(project) else {
        return Vec::new();
    };
    let is_inside = |cwd: &str| -> bool {
        if cwd.trim().is_empty() {
            return false;
        }
        let Ok(canon_cwd) = std::fs::canonicalize(cwd) else {
            return false;
        };
        canon_cwd.starts_with(&canon_project)
    };

    terminals
        .iter()
        .filter(|s| s.alive)
        .filter(|s| {
            if s.program == PROGRAM_SHELL {
                s.agents
                    .iter()
                    .any(|r| r.running() && is_inside(&r.cwd))
            } else if s.program != PROGRAM_TEST_SHELL {
                is_inside(&s.cwd)
            } else {
                false
            }
        })
        .map(|s| s.id.clone())
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AgentActivity { Busy, Idle, Unknown }

/// Hosted agents classified only from a unique program-session link and its event state.
/// Missing, stale, ambiguous, or unlinked session state is deliberately Unknown (blocking).
pub(crate) fn agents_in_project(
    project: &Path,
    terminals: &[SessionInfo],
    events: &[crate::model::AgentEvent],
) -> Vec<(String, AgentActivity, Option<String>)> {
    let live: BTreeSet<String> = live_agents_in_project(project, terminals).into_iter().collect();
    if live.is_empty() { return Vec::new(); }
    let rows = crate::assistant::session_rows(events);
    terminals.iter()
        .filter(|terminal| live.contains(&terminal.id))
        .filter_map(|terminal| {
            let session = terminal.linked_session_id.as_deref();
            let activity = if terminal.program == PROGRAM_SHELL {
                AgentActivity::Unknown
            } else {
                session.and_then(|session| {
                    let mut matches = rows.iter().filter(|row| row.id == session);
                    let row = matches.next()?;
                    let same_project = |path: &str| {
                        std::fs::canonicalize(path).ok().zip(std::fs::canonicalize(project).ok())
                            .is_some_and(|(path, project)| path == project || path.starts_with(project.as_path()))
                    };
                    if matches.next().is_some() || !row.project.as_deref().is_some_and(same_project) { return None; }
                    let rested = (row.ended || matches!(row.state, "idle" | "interrupted" | "waiting-answer"))
                        && row.open_tools.is_empty()
                        && !crate::assistant::waits::unfinished(events, session, row.last_ts, crate::collector::now_ms()).any();
                    Some(if rested {
                        AgentActivity::Idle
                    } else if matches!(row.state, "working" | "running-tool") {
                        AgentActivity::Busy
                    } else {
                        // A permission prompt is blocking, but it is not an agent that Aether may wait past.
                        AgentActivity::Unknown
                    })
                }).unwrap_or(AgentActivity::Unknown)
            };
            Some((terminal.id.clone(), activity, session.map(str::to_owned)))
        })
        .collect()
}
