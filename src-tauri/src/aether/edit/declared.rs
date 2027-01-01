//! The verification a project declares in `.aether/project.json` and its separately gated local build.
//! Programs, arguments, folders, variables and the time limit come from the repository's
//! file, which `edit_file` may not touch (`paths::is_escalated_category`). The user
//! reads every step before confirming, and only those exact steps run (`unchanged`).
use super::run::{self, CommandRun, RunOutcome};
use crate::assistant::policy::{self, Danger};
use crate::verify::exec;
use aether_worktrees::config::{self, Step, CONFIG_FILE};
use aether_worktrees::verify::{self, Level, Plan, PlanSource};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// The two names `run_command` takes as a command.
pub(crate) const NAMES: [&str; 2] = ["verify.quick", "verify.full"];
pub(crate) const BUILD: &str = "build";

/// A card shows the steps whole or they are not offered: nobody approves what was cut.
const MAX_SHOWN_CHARS: usize = 2_000;

/// What a declared step may also read of the app's environment, next to `exec::ENV_ALLOW`: where its builds go and the
/// queue they wait in. No secret lives in them, and without them a check would build the project again from nothing.
const BUILD_ENV: [&str; 7] = [
    "CARGO_TARGET_DIR", "CARGO_BUILD_JOBS", "RUSTC_WRAPPER", "SCCACHE_DIR",
    "AETHER_BUILD_SEMAPHORE_DIR", "AETHER_BUILD_SLOTS", "AETHER_WORKTREES_BIN",
];

/// Output kept of all the steps together: past it, the steps that passed give way to the one being read.
const MAX_OUTPUT_BYTES: usize = 128 * 1024;

/// A declared verification ready to be shown and confirmed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Declared {
    plan: Plan,
}

impl Declared {
    /// The fixed plan name, never a program or a model-generated shell string.
    pub(crate) fn name(&self) -> &'static str { name_of(self.plan.level) }

    /// Every step as it will run, one per line, with its folder when it is not the root, then the variables.
    pub(crate) fn steps(&self) -> String {
        let mut lines: Vec<String> = self.plan.steps.iter().enumerate().map(|(i, step)| format!("{}. {}", i + 1, shown(step))).collect();
        if !self.plan.env.is_empty() {
            lines.push(format!("Variables: {}", self.plan.env.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join(" ")));
        }
        lines.join("\n")
    }

    /// The same steps on one line, for the sentence of the card and the audit row.
    pub(crate) fn line(&self) -> String { self.plan.steps.iter().map(shown).collect::<Vec<_>>().join("; ") }

    /// The declared limit of each step, in words.
    pub(crate) fn limit(&self) -> String {
        let secs = self.plan.timeout.as_secs();
        let time = if secs % 60 == 0 { format!("{} min", secs / 60) } else { format!("{secs} s") };
        if self.plan.steps.len() > 1 { format!("{time} por paso") } else { time }
    }

    /// Why the steps ask for more than a yes, or cannot run at all (the rule typed commands and instructions follow).
    pub(crate) fn danger(&self) -> Result<Vec<String>, String> {
        match policy::danger(&self.steps()) {
            Danger::None => Ok(Vec::new()),
            Danger::Max(reasons) => Ok(reasons),
            Danger::Deny(why) => Err(format!("Bloqueado por seguridad: {why}")),
        }
    }

    /// The file still declares exactly what the user confirmed.
    pub(crate) fn unchanged(&self, project: &Path) -> bool { load(project, self.plan.level).as_ref() == Ok(self) }
}

fn shown(step: &Step) -> String {
    if step.cwd.is_empty() { step.command_line() } else { format!("{} (en {})", step.command_line(), step.cwd) }
}

fn name_of(level: Level) -> &'static str {
    match level { Level::Quick => NAMES[0], Level::Full => NAMES[1], Level::Build => BUILD }
}

/// This is deliberately NOT a third option in asked() or available(): automatic
/// post-edit verification cannot discover or request the one-off PC build.
pub(crate) fn local_build(project: &Path, command: &str) -> Result<Declared, String> {
    let recipe = load(project, Level::Build)?;
    let exact = config::split_command(command).is_ok_and(|argv| {
        matches!(recipe.plan.steps.as_slice(), [only] if only.argv == argv)
    });
    if matches!(command.trim(), BUILD | "build.steps") || exact { Ok(recipe) } else {
        Err(format!("Solo puedes pedir «build» para los pasos de compilación declarados en {CONFIG_FILE}."))
    }
}

fn level_of(command: &str) -> Option<Level> {
    match command.trim() {
        name if name == NAMES[0] => Some(Level::Quick),
        name if name == NAMES[1] => Some(Level::Full),
        _ => None,
    }
}

/// What `command` asks for when it is not a command of the allowlist: a declared verification by its name, or written
/// exactly as the project declares it. `None`: it is neither.
pub(crate) fn asked(project: &Path, command: &str) -> Option<Result<Declared, String>> {
    if let Some(level) = level_of(command) { return Some(load(project, level)); }
    let words = config::split_command(command).ok()?;
    [Level::Quick, Level::Full].into_iter().filter_map(|level| load(project, level).ok())
        .find(|found| matches!(found.plan.steps.as_slice(), [only] if only.argv == words)).map(Ok)
}

/// The names the project declares now, for the prompt and for a refusal: fixed words, never text of the file.
pub(crate) fn available(project: &Path) -> Vec<&'static str> {
    [Level::Quick, Level::Full].into_iter().filter(|level| load(project, *level).is_ok()).map(name_of).collect()
}

fn load(project: &Path, level: Level) -> Result<Declared, String> {
    let name = name_of(level);
    let missing = || format!("el proyecto no declara {name} en {CONFIG_FILE}");
    let file = project.join(CONFIG_FILE);
    if !file.exists() { return Err(missing()); }
    // A link would let a file outside the repository say what runs.
    if !inside(&file, project) { return Err(format!("{CONFIG_FILE} apunta fuera del repositorio; no se usa")); }
    let config = config::load(project)?;
    let plan = verify::plan(project, &config, level);
    if plan.source != PlanSource::Config { return Err(missing()); }
    let unshowable = plan.steps.iter().flat_map(|s| s.argv.iter().chain([&s.cwd])).chain(plan.env.iter().flat_map(|(n, v)| [n, v]))
        .any(|text| text.chars().any(hides));
    if unshowable {
        return Err(format!("{name} tiene caracteres que no se pueden mostrar; corrige {CONFIG_FILE}"));
    }
    let found = Declared { plan };
    if found.steps().chars().count() > MAX_SHOWN_CHARS {
        return Err(format!("{name} es demasiado largo para mostrarlo entero antes de confirmarlo; ejecútalo tú con aether-worktrees verify"));
    }
    Ok(found)
}

/// A control character, or one that reorders or hides the text around it on the card.
fn hides(c: char) -> bool {
    c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

fn inside(path: &Path, project: &Path) -> bool {
    matches!((path.canonicalize(), project.canonicalize()), (Ok(path), Ok(project)) if path.starts_with(&project))
}

/// Runs the declared steps in order and stops at the first one that does not pass. Each step is contained and bounded like
/// any other check (`exec`), with the project's own time limit instead of the default one.
pub(crate) fn run(project: &Path, declared: &Declared, timeout: Option<Duration>, scratch: PathBuf, stop: &AtomicBool) -> Result<CommandRun, String> {
    let plan = &declared.plan;
    let shown_command = format!("{} ({})", declared.name(), crate::assistant::clean(&declared.line(), 200));
    let Some(_guard) = run::turn(project, stop)? else { return Ok(CommandRun::empty(shown_command, project, RunOutcome::Stopped)) };
    let mut done = CommandRun::empty(shown_command, project, RunOutcome::Passed);
    let mut summaries: Vec<String> = Vec::new();
    for step in &plan.steps {
        exec::tell_follower(&format!("$ {}", shown(step)));
        let ran = run_step(project, step, plan, timeout.unwrap_or(plan.timeout), scratch.clone(), stop);
        done.duration_ms += ran.duration_ms;
        done.total_bytes += ran.total_bytes;
        done.truncated |= ran.truncated;
        done.summary_truncated |= ran.summary_truncated;
        if done.output.len() + ran.output.len() > MAX_OUTPUT_BYTES {
            done.output.clear();
            done.truncated = true;
        }
        done.output.push_str(&format!("$ {}\n{}\n", crate::assistant::redact(&shown(step)), ran.output.trim_end()));
        if !ran.summary.is_empty() { summaries.push(ran.summary); }
        done.outcome = run::outcome_of(ran.outcome);
        if done.outcome != RunOutcome::Passed { break; }
    }
    done.summary = summaries.join("\n");
    Ok(done)
}

fn run_step(project: &Path, step: &Step, plan: &Plan, timeout: Duration, scratch: PathBuf, stop: &AtomicBool) -> exec::Run {
    let cwd = if step.cwd.is_empty() { project.to_path_buf() } else { project.join(&step.cwd) };
    // The file already refuses `..`; this also catches a link that leads outside.
    if !cwd.is_dir() || !inside(&cwd, project) {
        return exec::not_run(format!("el directorio {} del paso no existe dentro del proyecto", step.cwd_label()));
    }
    let mut spec = exec::Spec {
        program: PathBuf::new(),
        args: step.argv[1..].to_vec(),
        cwd,
        scratch,
        target_dir: None,
        host_env: crate::verify::runtime::host_env_now(),
        timeout: crate::tool_time::remaining(timeout),
        forbidden: vec![project.to_path_buf()],
    };
    let env = environment(&spec, plan);
    let Some(program) = resolve(&step.argv[0], &spec.cwd, project, &env) else {
        return exec::not_run(format!("no se encontró `{}`", crate::assistant::clean(&step.argv[0], 80)));
    };
    spec.program = program;
    exec::run_in(&spec, env, spec.timeout, &exec::job_containment, stop)
}

/// The bounded environment of every check, where its builds go and, last, the variables the project declares.
fn environment(spec: &exec::Spec, plan: &Plan) -> Vec<(String, String)> {
    let mut env = exec::build_env(spec);
    let builds = spec.host_env.iter().filter(|(name, _)| BUILD_ENV.iter().any(|allowed| exec::same_name(allowed, name)));
    for (name, value) in builds.map(|(name, value)| (name, value)).chain(&plan.env) {
        env.retain(|(known, _)| !exec::same_name(known, name));
        env.push((name.clone(), value.clone()));
    }
    env
}

/// A bare name is looked up in the step's own `PATH`; one with a folder is a file of the project, or an absolute local path.
fn resolve(program: &str, cwd: &Path, project: &Path, env: &[(String, String)]) -> Option<PathBuf> {
    let value = |wanted: &str| env.iter().find(|(name, _)| exec::same_name(name, wanted)).map(|(_, value)| std::ffi::OsStr::new(value));
    if !program.contains(['/', '\\']) { return verify::find_on_path(program, value("PATH"), value("PATHEXT")); }
    let asked = Path::new(program);
    let file = cwd.join(asked);
    let folder = std::ffi::OsString::from(file.parent()?);
    let found = verify::find_on_path(file.file_name()?.to_str()?, Some(&folder), value("PATHEXT"))?;
    let trusted = if asked.is_absolute() { exec::canonical_location_problem(&found, &exec::drive_is_remote).is_none() } else { inside(&found, project) };
    trusted.then_some(found)
}
