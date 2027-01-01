//! The checks of what an order joined. On this PC they are the project's own, in a child process that waits its turn among
//! the builds of the machine and dies with whoever started it. In the cloud, a delivery of the order's branch alone.
//! Either way what runs is decided by the branch where the work ends, never by what its agents wrote about it.
use super::driver::{Checking, Snag, NOTE_CHARS};
use super::model::{cut, Checked, File, Job, Land, Order, Place, Problem, Report, Tree};
use super::trees;
use crate::aether::agent_integration::worker::trusted_parent;
use crate::aether::compute::auto::delivery::for_order::{Ask as Delivery, Ended, Hooks};
use crate::aether::compute::auto::delivery::git;
use crate::aether::Aether;
use aether_worktrees::config::{self, ProjectConfig, Step, CONFIG_FILE};
use aether_worktrees::verify::{self, Event, Level, Plan, StepResult, StepStatus};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io::{self, BufRead, BufReader, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub(crate) const FLAG: &str = "--order-check";
const PREFIX: &str = "@aether:";
const FRAME_BYTES: u64 = 4 * 1024 * 1024;
/// With less than this free, what a build writes would fill the disk.
const DISK_MB: u64 = 4 * 1024;
/// How long the cloud is left alone after it could not go on, and how many of those pass before the user hears of it.
const REST_MS: [u64; 4] = [30_000, 60_000, 120_000, 300_000];
const QUIET_RESTS: usize = 3;
const MOST_TESTS: usize = 40;

/// The checks that this process follows, by their id.
pub(super) struct Bench { engine: Arc<Aether>, repo: PathBuf, going: HashMap<String, Going> }

#[derive(Default)]
struct Seen { note: String, did: VecDeque<String>, ended: Option<Answer> }

enum Answer { Here(Verdict), Cloud(Ended) }

/// `_line` is never looked at: what runs ends when it is dropped.
struct Going { seen: Arc<Mutex<Seen>>, _line: Line, rests: usize, until_ms: u64, last: Option<Snag> }

enum Line { Here(#[allow(dead_code)] Inside), Cloud(Arc<AtomicBool>) }

impl Drop for Line {
    fn drop(&mut self) { if let Self::Cloud(stop) = self { stop.store(true, Ordering::SeqCst); } }
}

fn locked<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(PoisonError::into_inner) }

fn local(said: impl Into<String>) -> Snag { Snag::new(Problem::Local, "", said) }

/// The id of the delivery of a check. The same one always: that is how it is found again.
fn remote(job: &Job) -> String { aether_run::sha256(format!("aether-order:{}", job.id).as_bytes())[..32].to_owned() }

impl Bench {
    pub(super) fn new(engine: Arc<Aether>, repo: &Path) -> Self { Self { engine, repo: repo.to_owned(), going: HashMap::new() } }

    /// Starts a check, or looks at it.
    pub(super) fn check(&mut self, order: &Order, job: &mut Job, now: u64) -> Result<Checking, Snag> {
        if job.place == Place::Cloud && job.remote.is_none() { job.remote = Some(remote(job)); }
        if !self.going.contains_key(&job.id) {
            if job.place == Place::Here && self.engine.cloud_git_only(&self.repo) {
                return Ok(Checking::Elsewhere { why: "este proyecto no se compila ni se prueba en este PC".into(), other: true });
            }
            let tree = order.tree.as_ref().ok_or_else(|| local("el encargo no tiene carpeta"))?;
            let line = self.line(order, tree, job)?;
            self.going.insert(job.id.clone(), line);
        }
        let found = self.look(job, order, now);
        if !matches!(found, Ok(Checking::Going(_) | Checking::Did(_)) | Err(Snag::Busy(_) | Snag::Yours(_))) { self.going.remove(&job.id); }
        found
    }

    fn line(&self, order: &Order, tree: &Tree, job: &Job) -> Result<Going, Snag> {
        // Exactly the commit, without anything that an earlier check or an agent left around.
        trees::grow(self.engine.runner.as_ref(), &self.repo, tree)?;
        let seen = Arc::new(Mutex::new(Seen::default()));
        let line = match job.place {
            Place::Here => Line::Here(self.here(order, tree, job, &seen)?),
            Place::Cloud => Line::Cloud(self.cloud(tree, job, &seen)?),
        };
        Ok(Going { seen, _line: line, rests: 0, until_ms: 0, last: None })
    }

    fn look(&mut self, job: &Job, order: &Order, now: u64) -> Result<Checking, Snag> {
        let Some(going) = self.going.get_mut(&job.id) else { return Ok(Checking::Lost { fault: false }) };
        if let Some(snag) = going.last.clone() {
            if now < going.until_ms { return Err(snag); }
            going.last = None;
            let tree = order.tree.as_ref().ok_or_else(|| local("el encargo no tiene carpeta"))?;
            let (rests, seen) = (going.rests, going.seen.clone());
            let line = Line::Cloud(self.cloud(tree, job, &seen)?);
            self.going.insert(job.id.clone(), Going { seen, _line: line, rests, until_ms: 0, last: None });
            return Ok(Checking::Going("lo retomo en la nube".into()));
        }
        let (did, ended, note) = { let mut seen = locked(&going.seen); let did = seen.did.pop_front(); (did.clone(), if did.is_none() { seen.ended.take() } else { None }, seen.note.clone()) };
        if let Some(did) = did { return Ok(Checking::Did(did)); }
        let Some(ended) = ended else { return Ok(Checking::Going(note)) };
        match ended {
            Answer::Here(verdict) => verdict.seen(job),
            Answer::Cloud(ended) => going.cloud(ended, now, self.engine.cloud_git_only(&self.repo)),
        }
    }

    /// What is checked, by what the branch where it ends says. When it ends nowhere, by the commit it started from.
    fn recipe(&self, order: &Order, tree: &Tree) -> Result<String, Snag> {
        let runner = self.engine.runner.as_ref();
        let from = match &order.grant.land { Land::Into(branch) => trees::end_of(runner, &self.repo, branch)?, _ => tree.base.clone() };
        let listed = git(runner, &self.repo, &["ls-tree", "--name-only", &from, "--", CONFIG_FILE]).map_err(local)?;
        if listed.trim().is_empty() { return Ok(String::new()); }
        git(runner, &self.repo, &["show", &format!("{from}:{CONFIG_FILE}")]).map_err(local)
    }

    fn here(&self, order: &Order, tree: &Tree, job: &Job, seen: &Arc<Mutex<Seen>>) -> Result<Inside, Snag> {
        if let Some(free) = aether_worktrees::resources::sample(Path::new(&tree.path)).disk_free_mb.filter(|free| *free < DISK_MB) {
            return Err(Snag::Yours(format!("quedan {:.1} GB libres en el disco y una compilación lo llenaría", free as f64 / 1024.0)));
        }
        let ask = Ask { owner: std::process::id(), tree: PathBuf::from(&tree.path), commit: job.commit.clone(), recipe: self.recipe(order, tree)?, build: job.build };
        locked(seen).note = "preparo la comprobación".into();
        Inside::start(&ask, seen.clone())
    }

    fn cloud(&self, tree: &Tree, job: &Job, seen: &Arc<Mutex<Seen>>) -> Result<Arc<AtomicBool>, Snag> {
        let cloud = self.engine.cloud_for_orders(&self.repo).map_err(|why| Snag::new(Problem::Cloud, "", why))?;
        let ask = Delivery { id: job.remote.clone().unwrap_or_else(|| remote(job)), branch: tree.branch.clone(), commit: job.commit.clone(), build: job.build };
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, seen) = (stop.clone(), seen.clone());
        locked(&seen).note = "busco la máquina de la nube".into();
        std::thread::Builder::new().name("aether-order-cloud".into()).spawn(move || {
            let hooks = Hooks {
                say: &|note| locked(&seen).note = cut(note, NOTE_CHARS),
                did: &|what| locked(&seen).did.push_back(what),
                go_on: &|| !stopped.load(Ordering::SeqCst),
            };
            if let Some(ended) = cloud.check(&ask, &hooks) { locked(&seen).ended = Some(Answer::Cloud(ended)); }
        }).map_err(|_| local("no pude abrir el hilo que sigue la nube"))?;
        Ok(stop)
    }

    /// Stops a check that nobody waits for. `false`: not yet.
    pub(super) fn stop(&mut self, job: &Job) -> bool {
        self.going.remove(&job.id);
        if job.place == Place::Here { return true; }
        let id = job.remote.clone().unwrap_or_else(|| remote(job));
        self.engine.cloud_for_orders(&self.repo).and_then(|cloud| cloud.cancel(&id)).unwrap_or(false)
    }

    /// What a check built, as it is on this PC now.
    pub(super) fn fetch(&self, job: &Job) -> Result<Vec<File>, Snag> {
        let broken = |why: String| Snag::new(Problem::Cloud, "", why);
        let id = job.remote.clone().unwrap_or_else(|| remote(job));
        let found = self.engine.cloud_for_orders(&self.repo).and_then(|cloud| cloud.built(&id)).map_err(broken)?;
        Ok(found.into_iter().map(|(path, sha256)| File { path: path.to_string_lossy().into_owned(), sha256 }).collect())
    }
}

impl Going {
    fn cloud(&mut self, ended: Ended, now: u64, only_cloud: bool) -> Result<Checking, Snag> {
        let snag = match ended {
            Ended::Passed { commit, checks, files } => return Ok(Checking::Passed(Report {
                commit, checks: checks.into_iter().map(|name| Checked { name: name.into(), ok: true, detail: String::new() }).collect(),
                files: files.into_iter().map(|(path, sha256)| File { path: path.to_string_lossy().into_owned(), sha256 }).collect(),
            })),
            Ended::Failed { check, output } => return Ok(Checking::Failed { check, output }),
            Ended::Cancelled => return Ok(Checking::Stopped),
            Ended::Moved => return Ok(Checking::Lost { fault: false }),
            Ended::Nowhere(why) => return Ok(Checking::Elsewhere { why, other: !only_cloud }),
            Ended::Broken(why) => return Err(Snag::new(Problem::Cloud, "", why)),
            Ended::Busy(why) => Snag::Busy(why),
            // One that comes back soon is no news.
            Ended::Silent(why) if self.rests < QUIET_RESTS => Snag::Busy(why),
            Ended::Silent(why) | Ended::Yours(why) => Snag::Yours(why),
        };
        self.until_ms = now + REST_MS[self.rests.min(REST_MS.len() - 1)];
        self.rests += 1;
        self.last = Some(snag.clone());
        Err(snag)
    }
}

// ---- on this PC ------------------------------------------------------------------------------------------------------

/// What the child is asked. It goes through its input, never through its arguments.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask { owner: u32, tree: PathBuf, commit: String, recipe: String, build: bool }

#[derive(Serialize, Deserialize)]
enum Reply { Note(String), Ended(Verdict) }

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Verdict {
    Passed(Vec<Checked>),
    Failed { check: String, output: String },
    /// It was cut by its time limit.
    Slow { check: String, said: String },
    Nothing,
    /// The folder is not at that commit any more.
    Moved,
    /// Nothing says whether the code is right: what had to run could not.
    Broken(String),
    /// The child went away without a word.
    Gone,
}

impl Verdict {
    fn seen(self, job: &Job) -> Result<Checking, Snag> {
        match self {
            Self::Passed(checks) => Ok(Checking::Passed(Report { commit: job.commit.clone(), checks, files: Vec::new() })),
            Self::Failed { check, output } => Ok(Checking::Failed { check, output }),
            Self::Slow { check, said } => Ok(Checking::Slow { check, said }),
            Self::Nothing => Ok(Checking::Nothing),
            Self::Moved => Ok(Checking::Lost { fault: false }),
            Self::Broken(why) => Err(local(why)),
            Self::Gone => Ok(Checking::Lost { fault: true }),
        }
    }
}

/// The child with everything it starts: all of it ends when this does.
struct Inside {
    child: Child,
    /// It ends itself once nobody holds this.
    input: Option<ChildStdin>,
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
}

impl Drop for Inside {
    fn drop(&mut self) {
        self.input.take();
        #[cfg(windows)]
        self.job.take();
        #[cfg(unix)]
        // SAFETY: the child leads a group of its own, and it was not waited for yet, so its id is still its own.
        unsafe { libc::kill(-(self.child.id() as i32), libc::SIGKILL); }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Inside {
    fn start(ask: &Ask, seen: Arc<Mutex<Seen>>) -> Result<Self, Snag> {
        let mut command = Command::new(std::env::current_exe().map_err(|e| local(e.to_string()))?);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        #[cfg(not(test))]
        command.arg(FLAG);
        #[cfg(test)]
        command.args(["--exact", "aether::orders::checks::tests::the_child_that_checks", "--nocapture"]).env("AETHER_TEST_ORDER_CHECK", "1")
            // One line for each thing it says, and never a turn among the real builds of this PC.
            .env("RUST_TEST_THREADS", "2").env(aether_worktrees::semaphore::DIR_ENV, std::env::temp_dir().join("aether-order-check-turns"));
        let child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| local(format!("no pude empezar la comprobación: {e}")))?;
        #[cfg(windows)]
        let job = crate::aether::child_process::contain(&child);
        let mut inside = Self { child, input: None, #[cfg(windows)] job };
        #[cfg(windows)]
        if inside.job.is_none() { return Err(local("no pude aislar la comprobación")); }
        let (Some(mut input), Some(output)) = (inside.child.stdin.take(), inside.child.stdout.take()) else { return Err(local("la comprobación no abrió sus canales")) };
        let asked = serde_json::to_string(ask).map_err(|e| local(e.to_string()))?;
        writeln!(input, "{asked}").and_then(|_| input.flush()).map_err(|e| local(e.to_string()))?;
        inside.input = Some(input);
        std::thread::Builder::new().name("aether-order-check".into()).spawn(move || listen(output, &seen)).map_err(|e| local(e.to_string()))?;
        Ok(inside)
    }
}

fn listen(output: impl Read, seen: &Mutex<Seen>) {
    let mut output = BufReader::new(output);
    let mut line = Vec::new();
    loop {
        line.clear();
        if !matches!(output.by_ref().take(FRAME_BYTES).read_until(b'\n', &mut line), Ok(read) if read > 0) { break; }
        let text = String::from_utf8_lossy(&line);
        match text.strip_prefix(PREFIX).and_then(|said| serde_json::from_str(said).ok()) {
            Some(Reply::Note(note)) => locked(seen).note = note,
            Some(Reply::Ended(verdict)) => { locked(seen).ended = Some(Answer::Here(verdict)); return; }
            None => {}
        }
    }
    locked(seen).ended = Some(Answer::Here(Verdict::Gone));
}

fn send(reply: &Reply) -> io::Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{PREFIX}{}", serde_json::to_string(reply)?)?;
    out.flush()
}

pub(crate) fn dispatch(args: &[std::ffi::OsString]) -> Option<i32> {
    if args.first()? != FLAG { return None; }
    Some(if args.len() == 1 { entry() } else { 2 })
}

fn entry() -> i32 {
    if io::stdin().is_terminal() { return 2; }
    let mut asked = Vec::new();
    let read = io::stdin().lock().take(FRAME_BYTES).read_until(b'\n', &mut asked);
    let Some(ask) = read.ok().and_then(|_| serde_json::from_slice::<Ask>(&asked).ok()) else { return 2 };
    if !trusted_parent(ask.owner) { return 2; }
    // Nothing else is ever written there: when it closes, whoever wanted this is gone.
    std::thread::spawn(|| {
        while matches!(io::stdin().lock().read(&mut [0u8; 64]), Ok(read) if read > 0) {}
        #[cfg(unix)]
        // SAFETY: only the processes of its own group, which it leads.
        unsafe { libc::kill(0, libc::SIGKILL); }
        std::process::exit(1);
    });
    let verdict = run(&ask, &mut |note| { let _ = send(&Reply::Note(cut(&note, NOTE_CHARS))); });
    i32::from(send(&Reply::Ended(verdict)).is_err())
}

fn ends_at(tree: &Path, commit: &str) -> bool {
    aether_worktrees::git::run(tree, ["rev-parse", "--verify", "HEAD"]).is_ok_and(|head| head.success() && head.stdout.trim() == commit)
}

/// Runs what the project says that has to pass, and its build when it was asked for.
fn run(ask: &Ask, note: &mut dyn FnMut(String)) -> Verdict {
    if !ends_at(&ask.tree, &ask.commit) { return Verdict::Moved; }
    let config = match ask.recipe.trim() { "" => ProjectConfig::default(), text => match config::parse(text) { Ok(config) => config, Err(why) => return Verdict::Broken(format!("{CONFIG_FILE}: {why}")) } };
    let plans = plans(&ask.tree, &config, ask.build);
    let total: usize = plans.iter().map(|plan| plan.steps.len()).sum();
    if total == 0 { return Verdict::Nothing; }
    let (mut at, mut passed) = (0, Vec::new());
    for plan in &plans {
        let report = verify::run(&ask.tree, plan, &mut |event| match event {
            Event::Waiting { holder_label, .. } => note(holder_label.map_or_else(|| "espera su turno para compilar".to_owned(), |who| format!("espera su turno: compila {who}"))),
            Event::StepStarted { step, .. } => { at += 1; note(if total > 1 { format!("{at} de {total}: {}", step.command_line()) } else { step.command_line() }); }
            _ => {}
        });
        for result in &report.steps {
            if result.status != StepStatus::Passed { return failed(result, plan); }
            // Bringing what the project needs is not one of its checks.
            if !brings(&result.step) { passed.push(Checked { name: format!("`{}`", result.step.command_line()), ok: true, detail: String::new() }); }
        }
    }
    if ends_at(&ask.tree, &ask.commit) { Verdict::Passed(passed) } else { Verdict::Moved }
}

fn plans(tree: &Path, config: &ProjectConfig, build: bool) -> Vec<Plan> {
    let mut checks = verify::plan(tree, config, Level::Full);
    if checks.steps.is_empty() { checks = verify::plan(tree, config, Level::Quick); }
    let mut plans = vec![checks];
    if build { plans.push(verify::plan(tree, config, Level::Build)); }
    plans.retain(|plan| !plan.steps.is_empty());
    let needed = needed(tree, &plans);
    if let Some(first) = plans.first_mut() { first.steps.splice(0..0, needed); }
    plans
}

/// The package managers of Node, by their lock file, and how each one brings exactly what it says.
const MANAGERS: [(&str, &[&str]); 5] = [
    ("pnpm-lock.yaml", &["pnpm", "install", "--frozen-lockfile"]), ("yarn.lock", &["yarn", "install", "--frozen-lockfile"]),
    ("bun.lockb", &["bun", "install", "--frozen-lockfile"]), ("bun.lock", &["bun", "install", "--frozen-lockfile"]), ("package-lock.json", &["npm", "ci"]),
];

fn brings(step: &Step) -> bool { MANAGERS.iter().any(|(_, argv)| step.argv == *argv) }

/// A folder that was just made has none of the packages its checks use.
fn needed(tree: &Path, plans: &[Plan]) -> Vec<Step> {
    let mut steps: Vec<Step> = Vec::new();
    for step in plans.iter().flat_map(|plan| &plan.steps) {
        if !["npm", "npx", "pnpm", "yarn", "bun", "bunx"].contains(&step.argv[0].as_str()) { continue; }
        // A workspace keeps its lock file, and what it brings, at its root.
        for cwd in [step.cwd.as_str(), ""] {
            let folder = tree.join(cwd);
            let Some((_, argv)) = MANAGERS.iter().find(|(lock, _)| folder.join(lock).is_file()) else { continue };
            let one = Step::new(argv, cwd);
            if !folder.join("node_modules").exists() && !steps.contains(&one) { steps.push(one); }
            break;
        }
    }
    steps
}

fn failed(result: &StepResult, plan: &Plan) -> Verdict {
    let check = result.step.command_line();
    // It was not the code: the program is not there, or its folder.
    if result.status == StepStatus::Failed && result.exit_code.is_none() { return Verdict::Broken(result.output_tail.clone()); }
    if result.status == StepStatus::TimedOut {
        let said = match plan.timeout.as_secs() { secs if secs % 60 == 0 => format!("{} min", secs / 60), secs => format!("{secs} s") };
        return Verdict::Slow { check, said: format!("pasó de {said} y se cortó") };
    }
    let mut lines: Vec<String> = result.exit_code.map(|code| format!("Salió con el código {code}.")).into_iter().collect();
    if !result.failed_tests.is_empty() {
        let more = result.failed_tests.len().saturating_sub(MOST_TESTS);
        let more = if more > 0 { format!(" y {more} más") } else { String::new() };
        lines.push(format!("Pruebas que fallan: {}{more}.", result.failed_tests.iter().take(MOST_TESTS).cloned().collect::<Vec<_>>().join(", ")));
    }
    lines.push(result.output_tail.clone());
    Verdict::Failed { check, output: lines.join("\n") }
}

#[cfg(test)]
#[path = "checks_tests.rs"]
mod tests;
