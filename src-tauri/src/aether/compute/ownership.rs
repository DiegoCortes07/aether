//! Local, non-mutating proof that a Compute checkout belongs to one live mission.
use crate::{
    aether::Aether,
    persistence::missions::MissionStage,
    terminal::protocol::{self, ExpectedOwner, SessionInfo},
};
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;
mod absence;

const UNKNOWN: &str = "no puedo demostrar quién es dueño de este checkout; no se hará nada";
const BUSY: &str = "hay un agente activo o un lanzamiento sin resolver en este checkout";

/// Local-only absence summary. It never connects to or mutates the terminal host.
pub(super) fn local_absence(app: &Aether, path: Option<&Path>) -> String {
    absence::report(app, path)
}

/// Immutable identity to compare again after user confirmation.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Owner {
    pub mission_id: String,
    pub created_ms: u64,
    pub worktree: PathBuf,
    pub branch: String,
    pub commit: String,
    pub terminal_id: String,
    pub program: String,
    pub started_ms: u64,
    pub live: ExpectedOwner,
}

/// Find one mission owner only when its persisted launch checkpoint and current live host identity agree.
pub(super) fn owner(app: &Aether, path: &Path, commit: &str) -> Result<Owner, String> {
    let target = real_directory(path)?;
    if !sha(commit) { return Err(UNKNOWN.into()); }
    let (head, branch) = current_git(app, &target)?;
    if head != commit { return Err("el commit actual del checkout cambió".into()); }

    let sessions = fresh_host(app)?;
    let memory = app.assistant.memory().ok_or_else(|| UNKNOWN.to_owned())?;
    let (briefs, stages) = memory.mission_owners().map_err(|_| UNKNOWN.to_owned())?;
    let matching: Vec<_> = briefs.iter().filter(|brief| same_path(&brief.worktree, &target)).collect();
    if matching.len() != 1 { return Err(UNKNOWN.into()); }
    let brief = matching[0];
    if brief.branch.is_empty() || brief.branch != branch { return Err(UNKNOWN.into()); }
    let matching_stages: Vec<_> = stages.iter().filter(|stage|
        stage.id == brief.id && stage.created_ms == brief.created_ms).collect();
    if matching_stages.len() != 1 { return Err(UNKNOWN.into()); }
    let stage = matching_stages[0];
    let started_ms = stage.host_started_ms.filter(|start| *start > 0).ok_or_else(|| UNKNOWN.to_owned())?;
    let found: Vec<_> = sessions.iter().filter(|session| session.id == stage.hosted).collect();
    if found.len() != 1 { return Err(UNKNOWN.into()); }
    let session = found[0];
    if sessions.iter().any(|other| other.alive && other.id != session.id && same_path(&other.cwd, &target)) {
        return Err(UNKNOWN.into());
    }
    let live = validate_live(stage, session, &target)?;
    if crate::assistant::actions::targets(&sessions).iter()
        .filter_map(|target| target.owner.as_ref()).filter(|other| other.session_id == live.session_id).count() != 1 {
        return Err(UNKNOWN.into());
    }
    if session.program != stage.program || session.started_ms != started_ms { return Err(UNKNOWN.into()); }

    // The current engine has richer state than the durable roster. If it still
    // knows this mission, a settled, rebound, discarded or merged row cannot own it.
    let missions = app.missions.lock().map_err(|_| UNKNOWN.to_owned())?;
    let active: Vec<_> = missions.iter().filter(|mission|
        mission.request.id == brief.id && mission.started_ms == brief.created_ms).collect();
    if active.len() > 1 || active.first().is_some_and(|mission|
        mission.hosted != stage.hosted || mission.request.plan.branch != branch
            || real_directory(&mission.request.plan.path).ok().as_ref() != Some(&target)
            || mission.settled.is_some() || mission.failed.is_some() || mission.discarded || mission.merged.is_some())
    { return Err(UNKNOWN.into()); }

    Ok(Owner {
        mission_id: brief.id.clone(), created_ms: brief.created_ms, worktree: target,
        branch, commit: head, terminal_id: session.id.clone(), program: session.program.clone(),
        started_ms, live,
    })
}

/// Refuse a copy destination while any in-scope launch or agent is live or unresolved.
pub(super) fn idle(app: &Aether, path: &Path) -> Result<(), String> {
    let target = real_directory(path)?;
    let sessions = fresh_host(app)?;
    if app.pending.lock().map_err(|_| BUSY.to_owned())?.is_some() { return Err(BUSY.into()); }
    if app.missions.lock().map_err(|_| BUSY.to_owned())?.iter().any(|mission| {
        !mission.discarded && mission.merged.is_none() && mission.settled.is_none()
            && real_directory(&mission.request.plan.path).ok().as_ref() == Some(&target)
    }) { return Err(BUSY.into()); }

    for session in &sessions {
        if session.alive && real_directory(Path::new(&session.cwd))?.starts_with(&target) {
            return Err(BUSY.into());
        }
    }
    let Some(memory) = app.assistant.memory() else { return Err(BUSY.into()) };
    let (briefs, stages) = memory.mission_owners().map_err(|_| UNKNOWN.to_owned())?;
    for brief in briefs.iter().filter(|brief| same_path(&brief.worktree, &target)) {
        let matching: Vec<_> = stages.iter().filter(|stage|
            stage.id == brief.id && stage.created_ms == brief.created_ms).collect();
        if matching.len() != 1 { return Err(BUSY.into()); }
        let stage = matching[0];
        // A reservation without a proven PTY start can be a concurrently launching
        // mission. Storage does not distinguish that from a failed spawn; fail closed.
        let Some(started_ms) = stage.host_started_ms.filter(|start| *start > 0) else { return Err(BUSY.into()) };
        let hosts: Vec<_> = sessions.iter().filter(|session| session.id == stage.hosted).collect();
        if hosts.len() > 1 { return Err(BUSY.into()); }
        if let Some(session) = hosts.first() {
            if session.started_ms != started_ms || session.program != stage.program
                || !same_path(&session.cwd, &target)
            { return Err(BUSY.into()); }
            if session.alive { return Err(BUSY.into()); }
        }
    }
    Ok(())
}

fn fresh_host(app: &Aether) -> Result<Vec<SessionInfo>, String> {
    // The UI snapshot may be truncated or stale; query launch metadata, not the PTY.
    let sessions = app.assistant.terminals().and_then(|host| host.list().ok())
        .ok_or_else(|| UNKNOWN.to_owned())?;
    if sessions.len() > 256 || sessions.iter().any(|s| s.alive && (s.cwd.is_empty() || s.cwd.len() > 32_768)) {
        return Err(UNKNOWN.into());
    }
    Ok(sessions)
}

fn validate_live(stage: &MissionStage, session: &SessionInfo, target: &Path) -> Result<ExpectedOwner, String> {
    if stage.hosted.is_empty() || session.id != stage.hosted || stage.program.is_empty() || !session.alive
        || session.program != stage.program || session.started_ms != stage.host_started_ms.unwrap_or(0)
        || !same_path(&session.cwd, target)
    { return Err(UNKNOWN.into()); }
    // The host replaces its native launch marker with a feed link. Bind either
    // form to the persisted launch, never a shell run or a guessed feed owner.
    protocol::native_launch_run(&session.id, &session.program, &session.cwd, session.started_ms)
        .ok_or_else(|| UNKNOWN.to_owned())?;
    let owner = crate::assistant::actions::targets(std::slice::from_ref(session))
        .pop().and_then(|target| target.owner).ok_or_else(|| UNKNOWN.to_owned())?;
    if owner.run_id.as_ref().is_some_and(|id| id != &stage.hosted) || !protocol::accepts_owner(session, &owner) {
        return Err(UNKNOWN.into());
    }
    Ok(owner)
}

fn current_git(app: &Aether, path: &Path) -> Result<(String, String), String> {
    let head = super::source::Checkout::new(app.runner.as_ref(), path).select(None)?;
    let branch = git(app, path, &["symbolic-ref", "--quiet", "--short", "HEAD"])?;
    if !sha(&head) || branch.is_empty() || branch.chars().any(char::is_control) { return Err(UNKNOWN.into()); }
    let root = git(app, path, &["rev-parse", "--show-toplevel"])?;
    if real_directory(Path::new(&root))? != path { return Err(UNKNOWN.into()); }
    let listing = git(app, path, &["worktree", "list", "--porcelain"])?;
    if !registered_worktree(&listing, path, &branch) { return Err(UNKNOWN.into()); }
    Ok((head, branch))
}

fn git(app: &Aether, path: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = vec!["--no-replace-objects".to_owned(), "-c".into(), "core.fsmonitor=false".into()];
    command.extend(args.iter().map(|arg| (*arg).to_owned()));
    match app.runner.run_readonly_git(&command, path) {
        Ok((0, output)) => Ok(output.trim_end_matches(['\r', '\n']).to_owned()),
        _ => Err(UNKNOWN.into()),
    }
}

fn registered_worktree(listing: &str, path: &Path, branch: &str) -> bool {
    let normalized = listing.replace("\r\n", "\n");
    let mut matches = normalized.split("\n\n").filter(|entry| {
        let has_path = entry.lines().any(|line| line.strip_prefix("worktree ").is_some_and(|found|
            crate::aether::workspace::real_path(Path::new(found)).is_ok_and(|real| real == path)));
        let has_branch = entry.lines().any(|line| line == format!("branch refs/heads/{branch}"));
        has_path && has_branch
    });
    matches.next().is_some() && matches.next().is_none()
}

fn real_directory(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() { return Err(UNKNOWN.into()); }
    let real = crate::aether::workspace::real_path(path).map_err(|_| UNKNOWN.to_owned())?;
    if !real.is_dir() { return Err(UNKNOWN.into()); }
    Ok(real)
}

fn same_path(raw: &str, target: &Path) -> bool {
    crate::aether::workspace::real_path(Path::new(raw)).is_ok_and(|path| path == target)
}

fn sha(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}
