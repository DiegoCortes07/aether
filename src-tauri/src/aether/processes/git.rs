//! Closed, confirmed Git recipes. No shell text or model-selected remote is executed.
use crate::aether::{git_tools::publish::{oid, valid_branch}, workspace::{self, Runner}};
use std::{path::{Path, PathBuf}, process::{Command, Stdio}};

mod files;
mod filters;
mod merge;
pub(super) use files::Selection;

const INVALID: &str = "Indica una rama local válida sin opciones adicionales.";
const DIRTY: &str = "La carpeta de trabajo no está limpia. Guarda los cambios antes de cambiar de rama, actualizarla o fusionar.";
const DETACHED: &str = "Necesito una rama local activa. No pude verificarla (posible HEAD separado).";
const OFFLINE: &str = "Modo sin conexión: no se pueden traer cambios de origin.";
const FILTERS: &str = "No puedo hacer esta operación con filtros ejecutables de Git activos en el repositorio, tu usuario o el sistema.";
const GITHUB: &str = "Para traer cambios necesito un único `origin` HTTPS de github.com, igual en lectura y subida.";
const REWRITE: &str = "Git tiene reglas de reescritura de URL; no puedo asegurar el destino de origin.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Action { Switch(String), Pull, Files(Selection), Merge(String) }

impl Action {
    pub(super) fn display(&self) -> String {
        match self {
            Self::Switch(branch) => format!("git switch {branch}"),
            Self::Pull => "git pull --ff-only".into(),
            Self::Files(selection) => selection.display(),
            Self::Merge(source) => format!("git merge {source}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Snapshot {
    pub(super) action: Action,
    pub(super) branch: String,
    pub(super) head: String,
    pub(super) target_oid: Option<String>,
    pub(super) origin: Option<String>,
    files: Option<files::Fingerprint>,
    // Bind the exact filter-free checkout strategy to this approval.
    filters: Filters,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Filters {
    None,
    DisabledLfs,
    Merge(merge::LfsMerge),
}

impl Filters {
    fn merge(self) -> Option<merge::LfsMerge> {
        match self { Self::Merge(mode) => Some(mode), _ => None }
    }
}

fn git(runner: &dyn Runner, root: &Path, args: &[&str]) -> Result<String, String> {
    match runner.run_readonly_git(&args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>(), root) {
        Ok((0, out)) => Ok(out.trim_end_matches(['\r', '\n']).to_owned()),
        _ => Err("No pude verificar el estado local de Git.".into()),
    }
}

pub(super) fn branch_shape(branch: &str) -> bool {
    !branch.is_empty() && branch.len() <= 200 && !branch.starts_with('-') && !branch.contains("..")
        && branch.split('/').all(|part| !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock")
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)))
}

fn branch_name(runner: &dyn Runner, root: &Path, branch: &str) -> Result<(), String> {
    if !branch_shape(branch) || valid_branch(runner, root, branch).is_err() {
        return Err(INVALID.into());
    }
    Ok(())
}

fn github_https(url: &str) -> bool {
    let Some(path) = url.strip_prefix("https://github.com/") else { return false; };
    if path.contains(['@', ':', '?', '#', '\\', '%']) || path.ends_with('/')
        || path.chars().any(|c| c.is_control() || c.is_whitespace()) { return false; }
    let parts: Vec<_> = path.split('/').collect();
    if parts.len() != 2 { return false; }
    let (owner, repo) = (parts[0], parts[1].strip_suffix(".git").unwrap_or(parts[1]));
    [owner, repo].iter().all(|part| !part.is_empty() && *part != "." && *part != ".."
        && !part.starts_with('.') && !part.ends_with('.')
        && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)))
}

fn check_config(result: Result<(i32, String), String>, reason: &str) -> Result<(), String> {
    match result {
        Ok((1, out)) if out.is_empty() => Ok(()),
        Ok((0, _)) => Err(reason.to_owned()),
        _ => Err("No pude verificar la configuración local de Git.".into()),
    }
}

/// Approval for a Git operation is not approval to run filter programs. The read-only runner
/// hides global/system settings, whereas checkout uses them. Inspect both views before even
/// asking Git for status, on initial preparation and again when the user approves.
fn guard_filters(runner: &dyn Runner, root: &Path, action: &Action) -> Result<bool, String> {
    // GIT_CONFIG can replace the config command's source without changing switch/pull.
    if std::env::var_os("GIT_CONFIG").is_some() || std::env::var_os("GIT_CONFIG_PARAMETERS").is_some() {
        return Err("No puedo verificar la configuración de Git con parámetros externos activos.".into());
    }
    // For a pull we cannot know all incoming paths before network access.
    // Retain the stricter rule for it. For local actions check the exact
    // paths below, and disable the installed driver in the final command.
    if !matches!(action, Action::Pull) {
        // Never allow a repository-defined filter. Subsection names are case sensitive;
        // only the exact external keys pinned off by the command are eligible.
        let args = ["config", "--null", "--name-only", "--get-regexp", r"^filter\..*\.(clean|process|smudge|required)$"]
            .map(str::to_owned);
        check_config(runner.run_readonly_git(&args, root), FILTERS)?;
        return match runner.run("git", &args, root) {
            Ok((1, out)) if out.is_empty() => Ok(false),
            Ok((0, out)) if out.ends_with('\0') && out.split_terminator('\0').all(|key| matches!(key,
                "filter.lfs.clean" | "filter.lfs.smudge" | "filter.lfs.process" | "filter.lfs.required"
            )) => Ok(true),
            _ => Err(FILTERS.into()),
        };
    }
    let args = ["config", "--name-only", "--get-regexp", r"^filter\..*\.(clean|process|smudge)$"].map(str::to_owned);
    check_config(runner.run_readonly_git(&args, root), FILTERS)?;
    check_config(runner.run("git", &args, root), FILTERS)?;
    Ok(false)
}

/// Local-only preflight. `origin_url` reads configuration; it never contacts GitHub.
pub(super) fn inspect(runner: &dyn Runner, root: &Path, action: &Action) -> Result<Snapshot, String> {
    workspace::is_repo_root(runner, root)?;
    if matches!(action, Action::Pull) && crate::offline::enabled() { return Err(OFFLINE.into()); }
    let branch = if matches!(action, Action::Files(_) | Action::Merge(_)) {
        let reference = git(runner, root, &["symbolic-ref", "--quiet", "HEAD"]).map_err(|_| DETACHED)?;
        reference.strip_prefix("refs/heads/").ok_or(DETACHED)?.to_owned()
    } else {
        git(runner, root, &["symbolic-ref", "--quiet", "--short", "HEAD"]).map_err(|_| DETACHED)?
    };
    if branch.is_empty() { return Err(DETACHED.into()); }
    branch_name(runner, root, &branch)?;
    let head = git(runner, root, &["rev-parse", "--verify", "HEAD"])?;
    if !oid(&head) { return Err("No pude confirmar el commit actual.".into()); }
    let external_lfs = guard_filters(runner, root, action)?;
    let mut filters = if external_lfs { Filters::DisabledLfs } else { Filters::None };
    if matches!(action, Action::Files(_) | Action::Merge(_)) {
        if let Some(operation) = crate::aether::dispatch::integrate::in_progress(runner, root)? {
            return Err(format!("Hay {operation} en curso. Resuelve esa operación antes de continuar."));
        }
        // Never invoke a configured signing program, or silently override requested signing.
        if matches!(action, Action::Merge(_)) || matches!(action, Action::Files(files) if files.is_commit()) {
            let args = ["config", "--bool", "--get", "commit.gpgsign"].map(str::to_owned);
            match runner.run("git", &args, root) {
                Ok((1, output)) if output.is_empty() => {}
                Ok((0, output)) if output.trim() == "false" => {}
                _ => return Err("No puedo confirmar que se permita crear commits sin firma en este repositorio.".into()),
            }
        }
    }
    let status = git(runner, root, &["status", "--porcelain=v2", "-z", "--untracked-files=all", "--no-renames", "--ignore-submodules=all"])?;
    let (target_oid, origin, files) = match action {
        Action::Files(selection) => {
            let fingerprint = selection.inspect(root, &status)?;
            if external_lfs { filters::check_selection(runner, root, &head, selection.paths())?; }
            (None, None, Some(fingerprint))
        }
        _ if !status.is_empty() => return Err(DIRTY.into()),
        Action::Merge(source) => {
            let tip = merge::inspect(runner, root, &branch, source)?;
            if external_lfs { filters = Filters::Merge(merge::lfs_merge(runner, root, &head, &tip)?); }
            (Some(tip), None, None)
        }
        Action::Switch(target) => {
            branch_name(runner, root, target)?;
            let local = format!("refs/heads/{target}^{{commit}}");
            let tip = git(runner, root, &["rev-parse", "--verify", &local])?;
            if !oid(&tip) { return Err(INVALID.into()); }
            if external_lfs { filters::check_trees(runner, root, &head, &tip, false)?; }
            (Some(tip), None, None)
        }
        Action::Pull => {
            // A remote credential may come from the user's configured Git session, not
            // a helper command chosen by a repository. Never request the configured values.
            let helpers = ["config", "--name-only", "--get-regexp", r"^credential(\..*)?\.helper$"].map(str::to_owned);
            check_config(runner.run_readonly_git(&helpers, root), "No puedo usar un asistente de credenciales definido por el repositorio.")?;
            // Inspect the effective config too: URL rewrites can be outside the repository.
            let rules = ["config", "--name-only", "--get-regexp", r"^url\..*\.(insteadof|pushinsteadof)$"].map(str::to_owned);
            check_config(runner.run("git", &rules, root), REWRITE)?;
            let push = workspace::origin_url(runner, root).map_err(|_| GITHUB.to_owned())?;
            let push_all = git(runner, root, &["remote", "get-url", "--push", "--all", "origin"])?;
            let fetch = git(runner, root, &["remote", "get-url", "--all", "origin"])?;
            let pushes: Vec<_> = push_all.lines().filter(|line| !line.trim().is_empty()).collect();
            let fetches: Vec<_> = fetch.lines().filter(|line| !line.trim().is_empty()).collect();
            if !github_https(&push) || pushes != [push.as_str()] || fetches != [push.as_str()] {
                return Err(GITHUB.into());
            }
            (None, Some(push), None)
        }
    };
    Ok(Snapshot { action: action.clone(), branch, head, target_oid, origin, files, filters })
}

impl Snapshot {
    /// After approval, use one pinned merge preview. Only a well-formed text
    /// conflict is recoverable; operational errors never trigger a second try.
    pub(super) fn prepare_merge(
        &self, runner: &dyn Runner, executable: &Path, root: &Path,
        stop: &std::sync::atomic::AtomicBool,
        resolver: &mut aether_worktrees::integrate::ConflictResolver<'_>,
    ) -> Result<Option<String>, String> {
        let Action::Merge(source) = &self.action else { return Err(INVALID.into()); };
        let tip = self.target_oid.as_deref().ok_or(INVALID)?;
        let Some(preview) = merge::preflight(runner, root, &self.head, tip, self.filters.merge())? else { return Ok(None); };
        let commit = merge::resolve_commit(&preview, executable, root, &self.head, tip, source, stop, resolver)
            .map_err(|why| format!("{} {}", preview.summary(), why))?;
        if self.filters.merge().is_some() {
            filters::check_trees(runner, root, &self.head, &commit, true)?;
        }
        Ok(Some(commit))
    }

    pub(super) fn details(&self, root: &Path) -> Vec<(String, String)> {
        let mut rows = vec![
            ("Repositorio".into(), root.display().to_string()),
            ("Rama y HEAD".into(), format!("{} · {:.12}", self.branch, self.head)),
            ("Operación".into(), self.action.display()),
        ];
        if let (Action::Switch(target), Some(tip)) = (&self.action, &self.target_oid) {
            rows.push(("Destino local".into(), format!("{target} · {tip:.12}")));
        }
        if let (Action::Merge(source), Some(tip)) = (&self.action, &self.target_oid) {
            rows.push(("Fusionar desde".into(), format!("{source} · {tip:.12}")));
            rows.push(("En la rama local".into(), self.branch.clone()));
            if let Some(mode) = self.filters.merge() {
                let text = match mode {
                    merge::LfsMerge::FastForward => "Solo avance rápido, sin ejecutar filtros de Git LFS",
                    merge::LfsMerge::PrepareCommit => "Preparar y revisar el commit de fusión antes de avanzar, sin ejecutar filtros de Git LFS",
                };
                rows.push(("Modo".into(), text.into()));
            }
        }
        if self.filters == Filters::DisabledLfs {
            rows.push(("Modo".into(), "Solo rutas que no requieren filtros de Git LFS".into()));
        }
        if let Some(origin) = &self.origin {
            rows.push(("Origen aprobado".into(), origin.clone()));
            rows.push(("Autenticación".into(), "configuración Git HTTPS local; sin prompts interactivos".into()));
        }
        rows
    }

    /// Only pull can contact a remote, using the approved GitHub URL directly.
    pub(super) fn command(&self, executable: &Path, root: &Path) -> Result<Command, String> {
        self.command_with_resolution(executable, root, None)
    }

    pub(super) fn command_with_resolution(&self, executable: &Path, root: &Path, resolution: Option<&str>) -> Result<Command, String> {
        if resolution.is_some_and(|commit| !matches!(self.action, Action::Merge(_)) || !oid(commit))
            || self.filters.merge().is_some_and(|mode| (mode == merge::LfsMerge::PrepareCommit) != resolution.is_some()) {
            return Err(INVALID.into());
        }
        let mut command = Command::new(executable);
        command.current_dir(root).stdin(Stdio::null());
        if self.filters == Filters::DisabledLfs { command.args(filters::NO_LFS); }
        if matches!(&self.action, Action::Files(_) | Action::Merge(_)) {
            command.args(["-c", "maintenance.auto=false", "-c", "gc.auto=0", "-c", "submodule.recurse=false"]);
        }
        match &self.action {
            Action::Files(selection) => selection.configure(&mut command),
            Action::Merge(_) if resolution.is_some() => merge::configure_resolved(&mut command, resolution.ok_or(INVALID)?, self.filters.merge().is_some()),
            Action::Merge(source) => {
                merge::configure(&mut command, &self.branch, source, self.target_oid.as_deref().ok_or(INVALID)?, self.filters.merge().is_some());
            }
            Action::Switch(branch) => {
                command.env("GIT_ALLOW_PROTOCOL", "");
                command.args(["switch", "--no-guess", "--no-overwrite-ignore", "--no-recurse-submodules", "--no-progress", branch]);
            }
            Action::Pull => {
                if crate::offline::enabled() { return Err(OFFLINE.into()); }
                let origin = self.origin.as_deref().ok_or(INVALID)?;
                if !github_https(origin) { return Err(GITHUB.into()); }
                command.args(["-c", "http.followRedirects=false", "-c", "core.askPass="])
                    .arg("-c").arg(format!("branch.{}.mergeOptions=--no-overwrite-ignore", self.branch))
                    .args(["pull", "--ff-only", "--no-rebase", "--no-autostash", "--no-recurse-submodules",
                        "--no-edit", "--no-progress", "--no-tags", origin])
                    .arg(format!("refs/heads/{}", self.branch));
                command.env("GIT_ALLOW_PROTOCOL", "https").env_remove("GIT_ASKPASS").env_remove("SSH_ASKPASS");
            }
        }
        workspace::pin_git_env(&mut command);
        command.env_remove("GIT_CONFIG").env_remove("GIT_CONFIG_PARAMETERS")
            .env("GIT_CONFIG_COUNT", "4").env("GIT_CONFIG_KEY_3", "credential.interactive").env("GIT_CONFIG_VALUE_3", "false")
            .env("GIT_TERMINAL_PROMPT", "0").env("GCM_INTERACTIVE", "never").env("GH_PROMPT_DISABLED", "1");
        Ok(command)
    }
}

pub(super) fn executable(path: &str, root: &Path) -> Result<PathBuf, String> {
    #[cfg(windows)]
    let names = &["git.exe"];
    #[cfg(not(windows))]
    let names = &["git"];
    let found = crate::verify::exec::resolve_in_path(names, path, &[root])
        .filter(|candidate| crate::verify::exec::safe_executable(candidate, root));
    found.ok_or_else(|| "No encontré Git en el PATH fuera del repositorio.".into())
}
