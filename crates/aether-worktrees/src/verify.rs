//! Runs the quick or full verification steps of a checkout: in order, without a shell, each
//! under a timeout, stopping at the first failure.
use crate::{
    config::{ProjectConfig, Step},
    detect::{self, ProjectKind},
    semaphore::{self, WaitEvent},
};
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub mod peak;
pub use peak::MemoryPeak;

/// Per-step limit when the config sets none.
pub const DEFAULT_TIMEOUT_SECS: u64 = 1800;
/// How much of a step's output its result keeps.
const TAIL_LINES: usize = 30;
const TAIL_CHARS: usize = 4000;
/// How long to keep reading after a step ends: a background process it left behind may hold
/// the output pipes open forever.
const DRAIN_GRACE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Quick,
    Full,
    Build,
}

impl Level {
    pub fn token(self) -> &'static str {
        match self {
            Level::Quick => "quick",
            Level::Full => "full",
            Level::Build => "build",
        }
    }
}

/// Where the steps of a plan came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanSource {
    /// The repository's config file.
    Config,
    /// Marker files of a known project type.
    Detected,
    /// Neither gave any step.
    None,
}

impl PlanSource {
    pub fn token(self) -> &'static str {
        match self {
            PlanSource::Config => "config",
            PlanSource::Detected => "detected",
            PlanSource::None => "none",
        }
    }
}

/// What a verification run will do, before anything is started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub level: Level,
    pub source: PlanSource,
    pub steps: Vec<Step>,
    /// Variables added to the inherited environment of every step.
    pub env: BTreeMap<String, String>,
    pub timeout: Duration,
    /// Whether cache accelerators may be applied.
    pub cache: bool,
}

/// Builds the plan for `level`: the config's steps for that level when it lists them, otherwise
/// the steps detected from the checkout's marker files. Each level is decided on its own.
pub fn plan(checkout: &Path, config: &ProjectConfig, level: Level) -> Plan {
    let configured = match level {
        Level::Quick => config.verify.quick.clone(),
        Level::Full => config.verify.full.clone(),
        Level::Build => config.build.steps.clone(),
    };
    let (steps, source) = match configured {
        Some(steps) => (steps, PlanSource::Config),
        None => {
            let detection = detect::detect(checkout);
            let detected = match level {
                Level::Quick => detection.quick,
                Level::Full => detection.full,
                Level::Build => detection.build,
            };
            (detected, PlanSource::Detected)
        }
    };
    let (env, timeout_secs, cache) = match level {
        Level::Quick | Level::Full => (&config.verify.env, config.verify.timeout_secs, config.verify.cache),
        Level::Build => (&config.build.env, config.build.timeout_secs, config.build.cache),
    };
    Plan {
        level,
        source: if steps.is_empty() { PlanSource::None } else { source },
        steps,
        env: env.clone(),
        timeout: Duration::from_secs(timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS)),
        cache: cache.unwrap_or(true),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepStatus {
    Passed,
    Failed,
    TimedOut,
}

impl StepStatus {
    pub fn token(self) -> &'static str {
        match self {
            StepStatus::Passed => "passed",
            StepStatus::Failed => "failed",
            StepStatus::TimedOut => "timed-out",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepResult {
    pub step: Step,
    pub status: StepStatus,
    /// Absent when the step timed out, was ended by a signal or could not be started.
    pub exit_code: Option<i32>,
    pub duration: Duration,
    /// `NAME=value` of the cache accelerator applied to this step, if any.
    pub accelerator: Option<String>,
    /// The last lines the step printed (stdout and stderr together).
    pub output_tail: String,
    /// Names of failing tests extracted from the step's output (empty when passed or none detected).
    pub failed_tests: Vec<String>,
}

/// Lightweight per-worktree receipt written under `<git-dir>/aether-last-verify.json` after `quick` or `full`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyReceipt {
    pub commit: String,
    pub dirty: bool,
    pub level: String,
    pub passed: bool,
    pub failed_tests: Vec<String>,
    pub finished_at: u64,
    /// Unfiltered configured run observed on the same clean revision at start and finish.
    pub complete_run: bool,
}

const RECEIPT_FILE: &str = "aether-last-verify.json";

fn git_output(checkout: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(checkout)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn receipt_path(checkout: &Path) -> Option<PathBuf> {
    let git_dir = git_output(checkout, &["rev-parse", "--git-dir"])?;
    let path = PathBuf::from(&git_dir);
    let resolved = if path.is_absolute() { path } else { checkout.join(path) };
    Some(resolved.join(RECEIPT_FILE))
}

/// Reads the last verification receipt for `checkout`, if one exists and parses cleanly.
pub fn read_receipt(checkout: &Path) -> Option<VerifyReceipt> {
    let path = receipt_path(checkout)?;
    let raw = fs::read_to_string(path).ok()?;
    let doc: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let commit = doc.get("commit")?.as_str()?.to_owned();
    let dirty = doc.get("dirty")?.as_bool()?;
    let level = doc.get("level")?.as_str()?.to_owned();
    let passed = doc.get("passed")?.as_bool()?;
    let failed_tests = doc
        .get("failedTests")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    let finished_at = doc.get("finishedAt").and_then(|v| v.as_u64()).unwrap_or(0);
    let complete_run = doc.get("completeRun").and_then(|v| v.as_bool()).unwrap_or(false);
    Some(VerifyReceipt { commit, dirty, level, passed, failed_tests, finished_at, complete_run })
}

fn write_receipt(checkout: &Path, report: &Report, start_head: Option<&str>) {
    if !matches!(report.level, Level::Quick | Level::Full) || report.steps.is_empty() {
        return;
    }
    let Some(path) = receipt_path(checkout) else { return };
    let Some(commit) = git_output(checkout, &["rev-parse", "HEAD"]) else { return };
    let Some(status) = git_output(checkout, &["status", "--porcelain"]) else { return };
    let mut failed_tests = Vec::new();
    let mut seen = HashSet::new();
    for step in &report.steps {
        for name in &step.failed_tests {
            if seen.insert(name.clone()) {
                failed_tests.push(name.clone());
            }
        }
    }
    let finished_at = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let payload = serde_json::json!({
        "completeRun": start_head == Some(commit.as_str()) && status.is_empty(),
        "commit": commit,
        "dirty": !status.is_empty(),
        "level": report.level.token(),
        "passed": report.outcome() == Outcome::Passed,
        "failedTests": failed_tests,
        "finishedAt": finished_at,
    });
    if let Ok(text) = serde_json::to_string_pretty(&payload) {
        let _ = fs::write(path, format!("{text}\n"));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed,
    /// There was nothing to run. Never treated as a pass.
    NotConfigured,
}

impl Outcome {
    pub fn token(self) -> &'static str {
        match self {
            Outcome::Passed => "passed",
            Outcome::Failed => "failed",
            Outcome::NotConfigured => "not-configured",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub level: Level,
    pub source: PlanSource,
    /// Steps that ran, in order; the last one is the failure when the run failed.
    pub steps: Vec<StepResult>,
    /// Steps skipped because an earlier one failed.
    pub not_run: Vec<Step>,
}

impl Report {
    pub fn outcome(&self) -> Outcome {
        if self.steps.is_empty() && self.not_run.is_empty() {
            Outcome::NotConfigured
        } else if self.not_run.is_empty() && self.steps.iter().all(|step| step.status == StepStatus::Passed) {
            Outcome::Passed
        } else {
            Outcome::Failed
        }
    }
}

/// Progress of a run, delivered on the calling thread as it happens.
pub enum Event<'a> {
    /// Waiting for another process holding the machine-wide build/verify semaphore.
    Waiting { holder_pid: Option<u32>, holder_label: Option<&'a str>, waited: Duration },
    /// Acquired a build/verify semaphore slot after waiting.
    Acquired { slot: usize, waited: Duration },
    StepStarted { index: usize, total: usize, step: &'a Step, accelerator: Option<&'a str> },
    /// One line of the step's output, without its line break.
    Output { line: &'a str, from_stderr: bool },
    StepFinished { result: &'a StepResult },
}

/// Runs the plan in the checkout whose top level is `checkout`.
pub fn run(checkout: &Path, plan: &Plan, observer: &mut dyn FnMut(Event)) -> Report {
    run_inner(checkout, plan, observer, false).0
}

/// Runs the same plan and event flow as [`run`], collecting per-step memory
/// peaks separately so the public `StepResult` literal contract stays intact.
pub fn run_with_memory_peaks(
    checkout: &Path,
    plan: &Plan,
    observer: &mut dyn FnMut(Event),
) -> (Report, Vec<MemoryPeak>) {
    run_inner(checkout, plan, observer, true)
}

fn run_inner(
    checkout: &Path,
    plan: &Plan,
    observer: &mut dyn FnMut(Event),
    collect_memory: bool,
) -> (Report, Vec<MemoryPeak>) {
    let mut report = Report { level: plan.level, source: plan.source, steps: Vec::new(), not_run: Vec::new() };
    let mut peaks = Vec::new();
    if plan.steps.is_empty() {
        return (report, peaks);
    }
    let checkout_name = checkout.file_name().and_then(OsStr::to_str).unwrap_or("checkout");
    let label = if plan.level == Level::Build {
        format!("aether-worktrees build ({checkout_name})")
    } else {
        format!("aether-worktrees verify {} ({checkout_name})", plan.level.token())
    };
    let guard = match semaphore::coordinator::heavy(&semaphore::Options::from_env(label), checkout, &mut |event| match event {
        WaitEvent::Waiting { holder_pid, holder_label, waited } => {
            observer(Event::Waiting { holder_pid, holder_label, waited });
        }
        WaitEvent::Acquired { slot, waited } => {
            observer(Event::Acquired { slot, waited });
        }
    }) {
        Ok(guard) => Some(guard),
        Err(error) => {
            let line = format!("no se pudo adquirir el semáforo de compilación: {error}");
            observer(Event::Output { line: &line, from_stderr: true });
            report.steps.push(StepResult {
                step: plan.steps[0].clone(), status: StepStatus::Failed, exit_code: None,
                duration: Duration::ZERO, accelerator: None, output_tail: line, failed_tests: Vec::new(),
            });
            peaks.push(MemoryPeak::Unknown("process_not_started"));
            report.not_run = plan.steps[1..].to_vec();
            return (report, peaks);
        }
    };
    let held_slot = guard.as_ref().map(semaphore::Guard::held_env_value);

    let start_head = (plan.level != Level::Build && git_output(checkout, &["status", "--porcelain"]).as_deref() == Some(""))
        .then(|| git_output(checkout, &["rev-parse", "HEAD"])).flatten();
    for (index, step) in plan.steps.iter().enumerate() {
        let accelerator = accelerator_for_step(step, plan);
        let applied = accelerator.map(|accelerator| format!("{}={}", accelerator.variable, accelerator.value));
        observer(Event::StepStarted { index, total: plan.steps.len(), step, accelerator: applied.as_deref() });
        let (result, peak) = run_step(checkout, step, plan, accelerator, applied, held_slot, collect_memory, observer);
        observer(Event::StepFinished { result: &result });
        let passed = result.status == StepStatus::Passed;
        report.steps.push(result);
        peaks.push(peak);
        if !passed {
            report.not_run = plan.steps[index + 1..].to_vec();
            break;
        }
    }
    write_receipt(checkout, &report, start_head.as_deref());
    drop(guard);
    (report, peaks)
}

/// A way to make one project type's steps faster by pointing an environment variable at a tool
/// that is installed. Supporting another type means adding a row to [`ACCELERATORS`].
#[derive(Debug, PartialEq, Eq)]
pub struct Accelerator {
    pub kind: ProjectKind,
    /// Program names (without extension) whose steps this applies to.
    pub programs: &'static [&'static str],
    /// Executable that must be on `PATH`.
    pub tool: &'static str,
    /// Variable set for the step; never overridden when it is already set.
    pub variable: &'static str,
    pub value: &'static str,
}

pub const ACCELERATORS: &[Accelerator] =
    &[Accelerator { kind: ProjectKind::Cargo, programs: &["cargo"], tool: "sccache", variable: "RUSTC_WRAPPER", value: "sccache" }];

/// Decides whether a step that runs `program` gets a cache accelerator: only when caching is
/// enabled, the accelerator's variable is not already set (even to an empty value, which is how
/// a user turns a wrapper off) and its tool is installed.
pub fn accelerator_for(
    program: &str,
    cache_enabled: bool,
    variable_is_set: &dyn Fn(&str) -> bool,
    tool_is_installed: &dyn Fn(&str) -> bool,
) -> Option<&'static Accelerator> {
    if !cache_enabled {
        return None;
    }
    let name = Path::new(program).file_stem().and_then(OsStr::to_str).unwrap_or(program).to_ascii_lowercase();
    ACCELERATORS
        .iter()
        .find(|accelerator| accelerator.programs.contains(&name.as_str()) && !variable_is_set(accelerator.variable) && tool_is_installed(accelerator.tool))
}

fn accelerator_for_step(step: &Step, plan: &Plan) -> Option<&'static Accelerator> {
    accelerator_for(
        &step.argv[0],
        plan.cache,
        &|variable| effective_env(&plan.env, variable).is_some(),
        &|tool| find_on_path(tool, effective_env(&plan.env, "PATH").as_deref(), effective_env(&plan.env, "PATHEXT").as_deref()).is_some(),
    )
}

/// The value a step will see for `name`: the plan's own variable, else the inherited one.
/// Names are case-insensitive on Windows, as they are for the process itself.
fn effective_env(overrides: &BTreeMap<String, String>, name: &str) -> Option<OsString> {
    let same = |candidate: &str| if cfg!(windows) { candidate.eq_ignore_ascii_case(name) } else { candidate == name };
    overrides.iter().find(|(candidate, _)| same(candidate)).map(|(_, value)| OsString::from(value)).or_else(|| env::var_os(name))
}

/// Finds `program` in the directories of `path`. On Windows a name without an extension is
/// tried with each extension of `pathext`, which is how `npm` and `pnpm` (`.cmd` shims) are
/// found without a shell.
pub fn find_on_path(program: &str, path: Option<&OsStr>, pathext: Option<&OsStr>) -> Option<PathBuf> {
    let names = candidate_names(program, pathext);
    env::split_paths(path?).filter(|dir| !dir.as_os_str().is_empty()).find_map(|dir| names.iter().map(|name| dir.join(name)).find(|candidate| candidate.is_file()))
}

fn candidate_names(program: &str, pathext: Option<&OsStr>) -> Vec<String> {
    if !cfg!(windows) {
        return vec![program.to_owned()];
    }
    let extensions = pathext.and_then(OsStr::to_str).filter(|list| !list.trim().is_empty()).unwrap_or(".COM;.EXE;.BAT;.CMD");
    // A bare `npm` must never match npm's extensionless shell script, only `npm.cmd`.
    let mut names = if Path::new(program).extension().is_some() { vec![program.to_owned()] } else { Vec::new() };
    names.extend(extensions.split(';').map(str::trim).filter(|extension| !extension.is_empty()).map(|extension| format!("{program}{extension}")));
    names
}

/// The executable to start for a step. A bare name is searched on the step's `PATH`; a name
/// with a directory part is taken relative to the step's directory. `None` leaves the lookup
/// to the operating system.
fn resolve_program(program: &str, cwd: &Path, plan: &Plan) -> Option<PathBuf> {
    let pathext = effective_env(&plan.env, "PATHEXT");
    if program.contains(['/', '\\']) {
        let direct = if Path::new(program).is_absolute() { PathBuf::from(program) } else { cwd.join(program) };
        let (dir, name) = (direct.parent()?, direct.file_name()?.to_str()?);
        return candidate_names(name, pathext.as_deref()).into_iter().map(|name| dir.join(name)).find(|candidate| candidate.is_file()).or(Some(direct));
    }
    if cfg!(windows) {
        return find_on_path(program, effective_env(&plan.env, "PATH").as_deref(), pathext.as_deref());
    }
    None
}

fn run_step(
    checkout: &Path,
    step: &Step,
    plan: &Plan,
    accelerator: Option<&Accelerator>,
    applied: Option<String>,
    held_slot: Option<&str>,
    collect_memory: bool,
    observer: &mut dyn FnMut(Event),
) -> (StepResult, MemoryPeak) {
    let started = Instant::now();
    let mut tail = Tail::default();
    let mut failed_tests = FailedTestCollector::default();
    let mut deliver = |from_stderr: bool, line: String, tail: &mut Tail, failed_tests: &mut FailedTestCollector| {
        observer(Event::Output { line: &line, from_stderr });
        failed_tests.push(&line);
        tail.push(line);
    };

    let (status, exit_code, peak) = match start_step(checkout, step, plan, accelerator, held_slot, collect_memory) {
        // A step that cannot even start explains why where its output would have been.
        Err(problem) => {
            deliver(true, problem, &mut tail, &mut failed_tests);
            (StepStatus::Failed, None, MemoryPeak::Unknown("process_not_started"))
        }
        Ok((mut child, monitor)) => {
            let (sender, lines) = mpsc::channel::<(bool, String)>();
            forward_lines(child.stdout.take(), false, sender.clone());
            forward_lines(child.stderr.take(), true, sender);

            let deadline = started + plan.timeout;
            let mut timed_out = false;
            let exit = loop {
                match lines.recv_timeout(Duration::from_millis(50)) {
                    Ok((from_stderr, line)) => deliver(from_stderr, line, &mut tail, &mut failed_tests),
                    Err(RecvTimeoutError::Timeout) => {}
                    // Both pipes are closed but the process has not exited yet: wait without spinning.
                    Err(RecvTimeoutError::Disconnected) => thread::sleep(Duration::from_millis(20)),
                }
                if let Ok(Some(status)) = child.try_wait() {
                    break Some(status);
                }
                if Instant::now() >= deadline {
                    timed_out = true;
                    kill_tree(&mut child);
                    break child.wait().ok();
                }
            };
            let drain_until = Instant::now() + DRAIN_GRACE;
            while let Ok((from_stderr, line)) = lines.recv_timeout(drain_until.saturating_duration_since(Instant::now())) {
                deliver(from_stderr, line, &mut tail, &mut failed_tests);
            }

            let (status, exit_code) = match (timed_out, exit.and_then(|status| status.code())) {
                (true, _) => (StepStatus::TimedOut, None),
                (false, Some(0)) => (StepStatus::Passed, Some(0)),
                (false, code) => (StepStatus::Failed, code),
            };
            let peak = monitor.map_or(MemoryPeak::Unknown("measurement_not_requested"), |monitor| monitor.sample());
            (status, exit_code, peak)
        }
    };
    let failed_tests = if status == StepStatus::Passed { Vec::new() } else { failed_tests.into_vec() };
    (StepResult {
        step: step.clone(),
        status,
        exit_code,
        duration: started.elapsed(),
        accelerator: applied,
        output_tail: tail.text(),
        failed_tests,
    }, peak)
}

/// Starts the step's process with piped output, or says why it cannot be started.
fn start_step(
    checkout: &Path,
    step: &Step,
    plan: &Plan,
    accelerator: Option<&Accelerator>,
    held_slot: Option<&str>,
    collect_memory: bool,
) -> Result<(Child, Option<peak::Monitor>), String> {
    let cwd = if step.cwd.is_empty() { checkout.to_path_buf() } else { checkout.join(&step.cwd) };
    if !cwd.is_dir() {
        return Err(format!("no existe el directorio {} del paso (cwd) dentro del checkout", step.cwd_label()));
    }
    // The config already refuses `..`; this also catches a link that leads outside.
    let inside = match (cwd.canonicalize(), checkout.canonicalize()) {
        (Ok(cwd), Ok(checkout)) => cwd.starts_with(&checkout),
        _ => false,
    };
    if !inside {
        return Err(format!("el directorio {} del paso (cwd) queda fuera del checkout", step.cwd_label()));
    }

    let program = resolve_program(&step.argv[0], &cwd, plan).unwrap_or_else(|| PathBuf::from(&step.argv[0]));
    let mut command = Command::new(&program);
    command.args(&step.argv[1..]).current_dir(&cwd).envs(&plan.env).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(accelerator) = accelerator {
        command.env(accelerator.variable, accelerator.value);
    }
    if let Some(held) = held_slot {
        command.env(semaphore::HELD_ENV, held);
    }
    if collect_memory {
        peak::spawn(&mut command)
            .map(|(child, monitor)| (child, Some(monitor)))
            .map_err(|error| format!("no se pudo ejecutar {}: {error}", step.argv[0]))
    } else {
        command.spawn()
            .map(|child| (child, None))
            .map_err(|error| format!("no se pudo ejecutar {}: {error}", step.argv[0]))
    }
}

/// Sends every line of `stream` to `sender` from its own thread. Output that is not UTF-8
/// (tools that print in the console's legacy code page) is converted lossily, never dropped.
fn forward_lines(stream: Option<impl Read + Send + 'static>, from_stderr: bool, sender: Sender<(bool, String)>) {
    let Some(stream) = stream else { return };
    thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut bytes = Vec::new();
        loop {
            bytes.clear();
            match reader.read_until(b'\n', &mut bytes) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let line = String::from_utf8_lossy(&bytes);
            if sender.send((from_stderr, line.trim_end_matches(['\r', '\n']).to_owned())).is_err() {
                break;
            }
        }
    });
}

/// Ends the step and the processes it started. On Windows `taskkill /T` walks the process
/// tree (a `.cmd` shim always has children); elsewhere only the direct child is signalled.
fn kill_tree(child: &mut Child) {
    if cfg!(windows) {
        let _ = Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
}

/// The last lines of a step's output.
#[derive(Default)]
struct Tail {
    lines: VecDeque<String>,
}

impl Tail {
    fn push(&mut self, line: String) {
        if self.lines.len() == TAIL_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }

    fn text(&self) -> String {
        let text = self.lines.iter().map(String::as_str).collect::<Vec<_>>().join("\n");
        // Blank lines at either end say nothing; indentation of the first line is kept.
        let text = text.trim_end().trim_start_matches('\n');
        let excess = text.chars().count().saturating_sub(TAIL_CHARS);
        text.chars().skip(excess).collect()
    }
}

/// Collects failing test names from Cargo and Node test runners while output streams.
#[derive(Default)]
struct FailedTestCollector {
    in_rust_failures: bool,
    seen: HashSet<String>,
    names: Vec<String>,
}

impl FailedTestCollector {
    fn add(&mut self, raw: &str) {
        let name = raw.trim();
        if name.is_empty() || !self.seen.insert(name.to_owned()) {
            return;
        }
        self.names.push(name.to_owned());
    }

    fn push(&mut self, raw_line: &str) {
        let line = raw_line.trim_end();
        if self.in_rust_failures {
            if line.is_empty() || line.starts_with("test result:") {
                self.in_rust_failures = false;
            } else {
                if let Some(rest) = line.strip_prefix("    ") {
                    if !rest.is_empty() && !rest.chars().any(char::is_whitespace) {
                        self.add(rest);
                    }
                }
                return;
            }
        }
        if line == "failures:" {
            self.in_rust_failures = true;
            return;
        }
        if let Some(rest) = line.strip_prefix("test ") {
            if let Some((name, after)) = rest.split_once(" ... FAILED") {
                if !name.is_empty() && !name.chars().any(char::is_whitespace) && (after.is_empty() || after.starts_with(' ')) {
                    self.add(name);
                    return;
                }
            }
        }
        if let Some(rest) = line.strip_prefix("not ok ") {
            if let Some((num, name)) = rest.split_once(" - ") {
                if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
                    self.add(name);
                    return;
                }
            }
        }
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("✖ ").or_else(|| trimmed.strip_prefix("× ")) {
            let without_timing = strip_trailing_timing(rest);
            if !without_timing.ends_with(':') {
                self.add(without_timing);
            }
        }
    }

    fn into_vec(self) -> Vec<String> {
        self.names
    }
}

fn strip_trailing_timing(text: &str) -> &str {
    let Some(stripped) = text.strip_suffix(')') else { return text };
    let Some((head, timing)) = stripped.rsplit_once(" (") else { return text };
    let num = timing.strip_suffix("ms").or_else(|| timing.strip_suffix('s'));
    if num.is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit() || c == '.')) {
        head
    } else {
        text
    }
}
