//! Bounded verification command runner for AETHER (§4.5).

use crate::verify::allowlist::{self, Checked, Program};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, TryLockError};
use std::time::Duration;

static RUN_LOCK: Mutex<()> = Mutex::new(());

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
    UnsupportedPlatform(String),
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
        return Ok(CommandRun {
            command: checked.display(),
            cwd: project.to_path_buf(),
            outcome: RunOutcome::Stopped,
            duration_ms: 0,
            output: String::new(),
            total_bytes: 0,
            truncated: false,
            summary: String::new(),
            summary_truncated: false,
        });
    }

    let _guard = match RUN_LOCK.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => {
            return Err("ya hay una comprobación en curso; espera a que termine".to_owned());
        }
    };

    #[cfg(not(windows))]
    {
        let _ = (timeout, scratch);
        Ok(CommandRun {
            command: checked.display(),
            cwd: project.to_path_buf(),
            outcome: RunOutcome::UnsupportedPlatform(
                "sin verificar: run_command solo está disponible en Windows".to_owned(),
            ),
            duration_ms: 0,
            output: String::new(),
            total_bytes: 0,
            truncated: false,
            summary: String::new(),
            summary_truncated: false,
        })
    }

    #[cfg(windows)]
    {
        use crate::verify::exec::{
            job_containment, resolve_program, run as exec_run, spec_from, Context, Outcome,
            DEFAULT_TIMEOUT,
        };

        let host_env = crate::verify::runtime::host_env_now();
        let path_var = host_env
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("PATH"))
            .map_or("", |(_, value)| value.as_str());
        let forbidden_owned = vec![project.to_path_buf()];
        let forbidden: Vec<&Path> = forbidden_owned.iter().map(PathBuf::as_path).collect();

        let Some(program) = resolve_program(checked.program, path_var, &forbidden) else {
            return Ok(CommandRun {
                command: checked.display(),
                cwd: project.to_path_buf(),
                outcome: RunOutcome::NotRun(format!(
                    "no se encontró `{}` en el PATH",
                    checked.program.name()
                )),
                duration_ms: 0,
                output: String::new(),
                total_bytes: 0,
                truncated: false,
                summary: String::new(),
                summary_truncated: false,
            });
        };

        let ctx = Context {
            cwd: project.to_path_buf(),
            scratch,
            target_dir: resolve_target_dir(project, &checked),
            host_env,
            timeout: timeout.unwrap_or(DEFAULT_TIMEOUT),
            forbidden: forbidden_owned,
        };

        let run = exec_run(
            &spec_from(program, checked.args.clone(), &ctx),
            &job_containment,
            stop,
        );

        let outcome = match run.outcome {
            Outcome::Exited(0) => RunOutcome::Passed,
            Outcome::Exited(code) => RunOutcome::Failed {
                exit_code: Some(code),
                detail: format!("salió con código {code}"),
            },
            Outcome::TimedOut => RunOutcome::TimedOut,
            Outcome::Stopped => RunOutcome::Stopped,
            Outcome::NotRun(msg) => RunOutcome::NotRun(msg),
            Outcome::Failed(msg) => RunOutcome::Failed {
                exit_code: None,
                detail: msg,
            },
        };

        Ok(CommandRun {
            command: checked.display(),
            cwd: project.to_path_buf(),
            outcome,
            duration_ms: run.duration_ms,
            output: run.output,
            total_bytes: run.total_bytes,
            truncated: run.truncated,
            summary: run.summary,
            summary_truncated: run.summary_truncated,
        })
    }
}
