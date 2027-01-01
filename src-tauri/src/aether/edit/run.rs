//! Bounded verification command runner for AETHER (§4.5).

use crate::verify::allowlist::{self, Checked, Program};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

static PROJECT_LOCKS: OnceLock<Mutex<std::collections::HashMap<PathBuf, Weak<AtomicBool>>>> = OnceLock::new();

/// Own the slot until the entire check (including all declared steps) ends.
pub(crate) struct ProjectGuard(Arc<AtomicBool>);

impl Drop for ProjectGuard {
    fn drop(&mut self) { self.0.store(false, Ordering::Release); }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RunOutcome {
    Passed,
    Failed {
        exit_code: Option<i32>,
        detail: String,
    },
    TimedOut,
    Stopped,
    NotRun(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommandRun {
    pub command: String,
    pub cwd: PathBuf,
    pub outcome: RunOutcome,
    pub duration_ms: u64,
    pub output: String,
    pub total_bytes: u64,
    pub truncated: bool,
    pub summary: String,
    pub summary_truncated: bool,
}

impl CommandRun {
    /// A run with no output yet.
    pub(crate) fn empty(command: String, cwd: &Path, outcome: RunOutcome) -> Self {
        CommandRun {
            command,
            cwd: cwd.to_path_buf(),
            outcome,
            duration_ms: 0,
            output: String::new(),
            total_bytes: 0,
            truncated: false,
            summary: String::new(),
            summary_truncated: false,
        }
    }
}

fn project_lock(project: &Path) -> Result<Arc<AtomicBool>, String> {
    let canonical = std::fs::canonicalize(project)
        .map_err(|_| "no se pudo resolver la carpeta del proyecto para comprobar".to_owned())?;
    let locks = PROJECT_LOCKS.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    let mut locks = locks.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    locks.retain(|_, lock| lock.strong_count() > 0);
    if let Some(lock) = locks.get(&canonical).and_then(Weak::upgrade) {
        return Ok(lock);
    }
    let lock = Arc::new(AtomicBool::new(false));
    locks.insert(canonical, Arc::downgrade(&lock));
    Ok(lock)
}

/// The turn of a check for one canonical project. Jobs wait for their own project; ordinary callers get a busy result.
/// `None` means it was stopped while waiting.
pub(crate) fn turn(project: &Path, stop: &AtomicBool) -> Result<Option<ProjectGuard>, String> {
    use crate::verify::exec::{follower, tell_follower};
    let lock = project_lock(project)?;
    let mut told = false;
    loop {
        if stop.load(Ordering::SeqCst) { return Ok(None); }
        if !lock.swap(true, Ordering::Acquire) { return Ok(Some(ProjectGuard(lock))); }
        if follower().is_none() { return Err("ya hay una comprobación en curso; espera a que termine".to_owned()); }
        if !std::mem::replace(&mut told, true) { tell_follower("Espera su turno: hay otra comprobación en marcha."); }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub(crate) fn outcome_of(outcome: crate::verify::exec::Outcome) -> RunOutcome {
    use crate::verify::exec::Outcome;
    match outcome {
        Outcome::Exited(0) => RunOutcome::Passed,
        Outcome::Exited(code) => RunOutcome::Failed { exit_code: Some(code), detail: format!("salió con código {code}") },
        Outcome::TimedOut => RunOutcome::TimedOut,
        Outcome::Stopped => RunOutcome::Stopped,
        Outcome::NotRun(why) => RunOutcome::NotRun(why),
        Outcome::Failed(why) => RunOutcome::Failed { exit_code: None, detail: why },
    }
}

fn extract_manifest_path(checked: &Checked) -> Option<&str> {
    if checked.program != Program::Cargo {
        return None;
    }
    let mut manifest_path: Option<&str> = None;
    let mut iter = checked.args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--manifest-path" {
            manifest_path = iter.next().map(String::as_str);
        } else if let Some(val) = arg.strip_prefix("--manifest-path=") {
            manifest_path = Some(val);
        }
    }
    manifest_path
}

/// Reuses the project's existing `target` directory for Cargo checks to avoid cold compiles (§4.5).
/// Always stays strictly inside `project`, even for `.`, `./`, empty, or malformed manifest paths.
pub(crate) fn resolve_target_dir(project: &Path, checked: &Checked) -> Option<PathBuf> {
    if checked.program != Program::Cargo {
        return None;
    }
    let base = match extract_manifest_path(checked) {
        Some(mp) => {
            let mut normal_parts: Vec<&std::ffi::OsStr> = Vec::new();
            let mut safe = true;
            for comp in Path::new(mp).components() {
                match comp {
                    std::path::Component::Normal(p) => normal_parts.push(p),
                    std::path::Component::CurDir => {}
                    std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_) => {
                        safe = false;
                        break;
                    }
                }
            }
            if !safe || normal_parts.is_empty() {
                project.to_path_buf()
            } else {
                // Drop the manifest file name (`Cargo.toml`) so only parent subdirectories inside `project` remain.
                normal_parts.pop();
                let mut dir = project.to_path_buf();
                for seg in normal_parts {
                    dir.push(seg);
                }
                dir
            }
        }
        None => project.to_path_buf(),
    };
    Some(base.join("target"))
}

pub(crate) fn default_scratch_dir() -> PathBuf {
    crate::verify::runtime::default_base()
        .map(|base| base.join("verify").join("aether-run-scratch"))
        .unwrap_or_else(|| {
            std::env::temp_dir()
                .join("agent-radar")
                .join("verify")
                .join("aether-run-scratch")
        })
}

pub(crate) fn run_allowed(
    project: &Path,
    command: &str,
    timeout: Option<Duration>,
    stop: &AtomicBool,
) -> Result<CommandRun, String> {
    run_allowed_with_scratch(project, command, timeout, default_scratch_dir(), stop)
}

pub(crate) fn run_allowed_with_scratch(
    project: &Path,
    command: &str,
    timeout: Option<Duration>,
    scratch: PathBuf,
    stop: &AtomicBool,
) -> Result<CommandRun, String> {
    let checked = allowlist::check_aether(command)?;

    // Fail closed if `--manifest-path` traverses a symlink escaping `project`.
    if let Some(mp) = extract_manifest_path(&checked) {
        let candidate = project.join(mp);
        if candidate.exists() || std::fs::symlink_metadata(&candidate).is_ok() {
            let canon_proj = std::fs::canonicalize(project)
                .map_err(|_| "no se pudo resolver la ruta del proyecto".to_owned())?;
            let canon_mp = std::fs::canonicalize(&candidate)
                .map_err(|_| "la ruta de `--manifest-path` no se pudo resolver dentro del proyecto".to_owned())?;
            if !canon_mp.starts_with(&canon_proj) {
                return Err("la ruta de `--manifest-path` sale del proyecto".to_owned());
            }
        }
    }

    if stop.load(Ordering::SeqCst) {
        return Ok(CommandRun::empty(checked.display(), project, RunOutcome::Stopped));
    }

    let Some(_guard) = turn(project, stop)? else { return Ok(CommandRun::empty(checked.display(), project, RunOutcome::Stopped)) };

    {
        use crate::verify::exec::{
            job_containment, resolve_program, run as exec_run, spec_from, Context, DEFAULT_TIMEOUT,
        };

        let host_env = crate::verify::runtime::host_env_now();
        let path_var = host_env
            .iter()
            .find(|(name, _)| crate::verify::exec::same_name(name, "PATH"))
            .map_or("", |(_, value)| value.as_str());
        let forbidden_owned = vec![project.to_path_buf()];
        let forbidden: Vec<&Path> = forbidden_owned.iter().map(PathBuf::as_path).collect();

        let Some(program) = resolve_program(checked.program, path_var, &forbidden) else {
            let why = format!("no se encontró `{}` en el PATH", checked.program.name());
            return Ok(CommandRun::empty(checked.display(), project, RunOutcome::NotRun(why)));
        };

        let ctx = Context {
            cwd: project.to_path_buf(),
            scratch,
            target_dir: resolve_target_dir(project, &checked),
            host_env,
            timeout: crate::tool_time::remaining(timeout.unwrap_or(DEFAULT_TIMEOUT)),
            forbidden: forbidden_owned,
        };

        let run = exec_run(
            &spec_from(program, checked.args.clone(), &ctx),
            &job_containment,
            stop,
        );

        Ok(CommandRun {
            command: checked.display(),
            cwd: project.to_path_buf(),
            outcome: outcome_of(run.outcome),
            duration_ms: run.duration_ms,
            output: run.output,
            total_bytes: run.total_bytes,
            truncated: run.truncated,
            summary: run.summary,
            summary_truncated: run.summary_truncated,
        })
    }
}

/// What a check says of its tests, for a person. node writes one line for each count: together they are a sentence, with
/// the names of the tests that failed. Any other runner's own summary already is one.
pub(crate) fn told(output: &str, summary: &str) -> String {
    let count = |name: &str| output.lines().rev().find_map(|line| {
        let line = line.trim();
        line.strip_prefix("ℹ ").or_else(|| line.strip_prefix("# "))?.strip_prefix(name)?.trim().parse::<u64>().ok()
    });
    let (Some(total), Some(pass), Some(fail)) = (count("tests "), count("pass "), count("fail ")) else { return summary.to_owned() };
    if fail == 0 { return format!("{pass} de {total} pruebas pasan"); }
    let mut names: Vec<&str> = Vec::new();
    for line in output.lines() {
        let Some(name) = line.trim().strip_prefix("✖ ").and_then(|rest| rest.rsplit_once(" (")).map(|(name, _)| name.trim()) else { continue };
        if !names.contains(&name) { names.push(name); }
    }
    let shown = names.iter().take(3).map(|name| format!("«{name}»")).collect::<Vec<_>>().join(", ");
    let rest = if names.len() > 3 { format!(" y {} más", names.len() - 3) } else { String::new() };
    let failing = if shown.is_empty() { format!("; fallan {fail}") } else { format!("; {} {shown}{rest}", if names.len() == 1 { "falla" } else { "fallan" }) };
    format!("{pass} de {total} pruebas pasan{failing}")
}
