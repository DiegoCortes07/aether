//! Execute exactly one already-approved project in a private copy of this
//! executable. The chat host owns the reservations, consent, audit and UI.
//! Never put commands, environment variables or project names in argv.
use super::{resolver::Conflict, visible};
use crate::aether::worktree_tools::{self, projects::agent_request, IntegrateOp};
use aether_worktrees::integrate;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{self, BufRead, BufReader, IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

const FLAG: &str = "--integration-worker";
const PREFIX: &str = "@aether:";
const LIMIT: usize = 2 * 1024 * 1024;
const UNAVAILABLE: &str = "no pude confirmar el resultado del subproceso; revisa el repositorio antes de reintentar";
const CHANGED: &str = "el lote cambió desde la confirmación; vuelve a pedir la integración para revisar el nuevo plan";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    owner: u32,
    repo: PathBuf,
    only: Vec<String>,
    approved: Value,
    reviewed_tips: Vec<(String, String)>,
}

#[derive(Serialize, Deserialize)]
enum Reply {
    Step(String),
    Resolve(Conflict),
    Finished(Result<String, String>),
}

// Keep the original private pipe open for lockstep conflict requests. The child
// can request text only, and cannot choose a provider or a new project.
fn write_frame(pipe: &mut impl Write, value: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec(value).map_err(|_| UNAVAILABLE)?;
    if bytes.len() > LIMIT { return Err("los datos exceden el límite del subproceso".into()); }
    pipe.write_all(&bytes).and_then(|_| pipe.write_all(b"\n")).and_then(|_| pipe.flush()).map_err(|_| UNAVAILABLE.into())
}

fn read_frame<T: serde::de::DeserializeOwned>(pipe: &mut impl BufRead) -> Result<T, String> {
    let mut bytes = Vec::new();
    pipe.take((LIMIT + 1) as u64).read_until(b'\n', &mut bytes).map_err(|_| UNAVAILABLE)?;
    if !bytes.ends_with(b"\n") { return Err(UNAVAILABLE.into()); }
    serde_json::from_slice(&bytes).map_err(|_| UNAVAILABLE.into())
}

// Reconstruct the fixed main/merge/full/keep policy on the other side of the
// pipe, then compare *inputs*, not just the displayed command lines. In
// particular a step may have the same label but different argv, cwd or env.
fn identity((base, plan): &(String, Box<integrate::Plan>)) -> Result<Value, String> {
    let verify = plan.verification.as_ref().filter(|v| !v.steps.is_empty()).ok_or(CHANGED)?;
    if !plan.blockers.is_empty() || plan.entries.is_empty() || plan.base.branch != "main"
        || plan.strategy != aether_worktrees::config::Strategy::Merge || !plan.keep || plan.discard_ignored
        || plan.verify != integrate::VerifyChoice::Full || plan.entries.iter().any(|e|
            e.action != integrate::Action::Integrate || e.head.is_none() || e.branch.is_none()) {
        return Err(CHANGED.into());
    }
    let entries: Vec<_> = plan.entries.iter().map(|e| (&e.branch, &e.head, &e.worktree)).collect();
    let steps: Vec<_> = verify.steps.iter().map(|s| (&s.argv, &s.cwd)).collect();
    Ok(json!({
        "base":base, "repo":plan.checkout, "main":plan.base_worktree, "entries":entries,
        "regenerable":plan.regenerable, "verification": {
            "level":verify.level.token(), "source":verify.source.token(), "steps":steps,
            "env":verify.env, "timeout":verify.timeout, "cache":verify.cache
        }
    }))
}

impl Request {
    fn execute(self, input: &mut impl BufRead) -> Result<String, String> {
        if self.only.is_empty() || !self.repo.is_absolute() { return Err(CHANGED.into()); }
        let request = agent_request(self.only);
        let plan = integrate::plan(&self.repo, &request)?;
        let snapshot = worktree_tools::exact_inputs(&plan)?;
        if identity(&snapshot)? != self.approved { return Err(CHANGED.into()); }
        let (mut op, danger) = worktree_tools::prepare_integrate_op(&plan, request, false)?;
        if !danger.is_empty() || op.to_integrate != op.request.only || !op.to_cleanup.is_empty() { return Err(CHANGED.into()); }
        op.approved_batch = Some(snapshot);
        op.reviewed_tips = self.reviewed_tips;
        let mut resolve = |branch: &str, file: &str, hunk: &str, before: &str, after: &str| {
            if branch.len() + file.len() + hunk.len() + before.len() + after.len() > 64 * 1024 {
                return Err("el bloque es demasiado grande para el subagente".into());
            }
            send(Reply::Resolve(Conflict {
                branch: branch.into(), file: file.into(), hunk: hunk.into(), before: before.into(), after: after.into(),
            })).map_err(|_| UNAVAILABLE)?;
            read_frame::<Result<String, String>>(input)?
        };
        worktree_tools::run_agent_merge(&op, &mut |s| { let _ = send(Reply::Step(visible(s))); }, &mut resolve)
    }
}

#[cfg(windows)]
pub(in crate::aether) use crate::aether::child_process::trusted_parent;

#[cfg(target_os = "linux")]
pub(in crate::aether) fn trusted_parent(owner: u32) -> bool {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let parent = std::fs::read_to_string("/proc/self/status").ok().and_then(|s|
        s.lines().find_map(|l| l.strip_prefix("PPid:")?.trim().parse::<u32>().ok()));
    owner != 0 && parent == Some(owner)
        && std::fs::metadata("/proc/self/fd/0").is_ok_and(|fd| fd.file_type().is_fifo())
        && std::fs::metadata("/proc/self/exe").is_ok_and(|me|
            std::fs::metadata(format!("/proc/{owner}/exe")).is_ok_and(|p|
                p.dev() == me.dev() && p.ino() == me.ino()))
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(in crate::aether) fn trusted_parent(_: u32) -> bool { false }

fn send(reply: Reply) -> io::Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{PREFIX}{}", serde_json::to_string(&reply)?)?;
    out.flush()
}

fn entry() -> i32 {
    let input = io::stdin();
    if input.is_terminal() { return 2; }
    let mut input = input.lock();
    let Ok(request) = read_frame::<Request>(&mut input) else { return 2 };
    if !trusted_parent(request.owner) { return 2; }
    let result = request.execute(&mut input).map(|s| visible(&s)).map_err(|s| visible(&s));
    let ok = result.is_ok();
    if send(Reply::Finished(result)).is_err() || !ok { 1 } else { 0 }
}

pub(crate) fn dispatch(args: &[std::ffi::OsString]) -> Option<i32> {
    if args.first()? != FLAG { return None; }
    Some(if args.len() == 1 { entry() } else { 2 })
}

fn receive(pipe: impl Read, input: &mut impl Write, mut resolve: impl FnMut(Conflict) -> Result<String, String>,
    mut step: impl FnMut(&str)) -> Result<Result<String, String>, String> {
    let mut pipe = BufReader::new(pipe);
    let mut line = String::new();
    loop {
        line.clear();
        let n = pipe.by_ref().take(LIMIT as u64).read_line(&mut line).map_err(|_| UNAVAILABLE)?;
        if n == 0 || !line.ends_with('\n') { return Err(UNAVAILABLE.into()); }
        // The test runner prints its own banner before entering the helper.
        #[cfg(test)]
        if !line.starts_with(PREFIX) { continue; }
        let data = line.strip_prefix(PREFIX).ok_or(UNAVAILABLE)?;
        match serde_json::from_str(data).map_err(|_| UNAVAILABLE)? {
            Reply::Step(detail) => step(&detail),
            Reply::Resolve(conflict) => {
                step(&format!("Subagente resolviendo un conflicto en {}", visible(&conflict.branch)));
                write_frame(input, &resolve(conflict))?;
            }
            Reply::Finished(result) => return Ok(result),
        }
    }
}

pub(super) fn run(work: &IntegrateOp, resolve: impl FnMut(Conflict) -> Result<String, String>,
    step: impl FnMut(&str)) -> Result<String, String> {
    let request = Request {
        owner: std::process::id(),
        repo: work.repo.clone(),
        only: work.to_integrate.clone(),
        approved: identity(work.approved_batch.as_ref().ok_or(CHANGED)?)?,
        reviewed_tips: work.reviewed_tips.clone(),
    };
    let mut command = Command::new(std::env::current_exe().map_err(|_| UNAVAILABLE)?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    #[cfg(not(test))]
    command.arg(FLAG);
    #[cfg(test)]
    command.args(["--exact", "aether::agent_integration::worker::private_worker", "--nocapture"])
        .env("AETHER_TEST_INTEGRATION_CHILD", "1");

    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|_| "no pude iniciar el subproceso de integración")?;
    #[cfg(windows)]
    let job = crate::aether::child_process::contain(&child);
    let exchange = (|| {
        #[cfg(windows)]
        if job.is_none() { return Err("no pude aislar el subproceso de integración".into()); }
        let mut input = child.stdin.take().ok_or(UNAVAILABLE)?;
        write_frame(&mut input, &request)?;
        receive(child.stdout.take().ok_or(UNAVAILABLE)?, &mut input, resolve, step)
    })();
    if exchange.is_err() { let _ = child.kill(); }
    let status = child.wait().map_err(|_| UNAVAILABLE)?;
    match (exchange?, status.code()) {
        (Ok(message), Some(0)) => Ok(message),
        (Err(reason), Some(1)) => Err(reason),
        _ => Err(UNAVAILABLE.into()),
    }
}

#[test]
fn private_worker() {
    if std::env::var_os("AETHER_TEST_INTEGRATION_CHILD").is_some() {
        std::process::exit(entry());
    }
    assert!(!trusted_parent(std::process::id()));
    assert_eq!(dispatch(&[FLAG.into(), "unexpected".into()]), Some(2));
    assert!(receive(&b"@aether:{\"Step\":\"working\"}\n"[..], &mut io::sink(), |_| unreachable!(), |_| {}).is_err());
}
