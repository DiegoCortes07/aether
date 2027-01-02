//! The SSH process is only a viewer. Only the fixed user unit may stop the autonomous
//! worker and resume its conversation. Closing SSH never closes that unit.
use super::*;
use crate::UnitState;
use std::io::{self, IsTerminal};

mod pty;
#[cfg(test)]
mod tests;

pub(super) fn unit(run: &str) -> String { format!("aether-agent-{run}-1-terminal.service") }

fn socket(run: &str, visit: u64) -> PathBuf {
    PathBuf::from(format!("/run/user/{}/aether-{run}-{visit}.sock", unsafe { libc::geteuid() }))
}

pub(super) fn unit_state(record: &StatusRecord) -> Result<UnitState, String> {
    if record.visit > 0 {
        let state = crate::systemd_state(&unit(&record.run))?;
        if record.state != "stopping" || matches!(state, UnitState::Active) { return Ok(state); }
    }
    crate::systemd_state(&unit_name(&record.run, 1))
}

fn current() -> Result<AgentNode, String> {
    let (policy, root) = load()?;
    if !policy.terminal { return Err("terminal not enabled".into()); }
    AgentNode::new(policy, root)
}

fn entry(state: &str, run: &str, digest: &str) -> Result<(), String> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() || !valid_identity(run, 1, 1, digest) {
        return Err("invalid terminal".into());
    }
    let node = current()?;
    let now = crate::clock_ms().ok_or("clock unavailable")?;
    crate::gate::authorize_state(&node.root, "attach", now, Some(state), Some(now))?;
    let (status, spec) = node.checked_terminal(run, digest)?;
    unsafe { libc::tcflush(0, libc::TCIFLUSH); }
    let visit = if status.state == "attended" { status.visit } else {
        let Some(visit) = watch(&node, run, digest, &spec.profile)? else { return Ok(()) };
        start(&node, run, digest, visit)?;
        visit
    };
    let path = socket(run, visit);
    // Startup includes the previous unit's grace period. Never connect to a later visit.
    for _ in 0..100 {
        match pty::connect(&path) {
            Err(why) if why == "terminal_unavailable" => {}
            result => return result,
        }
        let (latest, _) = node.checked(run, Some(digest), false)?;
        if latest.visit > visit || (latest.visit == visit && latest.state != "attended") { break; }
        thread::sleep(Duration::from_millis(100));
    }
    Err("terminal unavailable".into())
}

pub(crate) fn attach(state: &str, run: &str, digest: &str) -> i32 {
    match entry(state, run, digest) {
        Ok(()) => 0,
        Err(_) => { eprintln!("No se pudo abrir esta terminal. Comprueba el permiso, el plazo y el estado del encargo."); 2 }
    }
}

fn eligible(status: &StatusRecord) -> bool {
    status.visit < 10_000 && (status.state == "running" ||
        (status.state == "ended" && status.reason.as_deref() == Some("completed")))
}

#[derive(Default)]
struct Viewer { cursor: u64, observed: Option<u64> }

enum Frame { More, Listen { changed: bool }, Close }

const PAGE_RETRIES: usize = 2;

/// A running observer has another poll. A failed one is about to close, so give the
/// final page two more chances. Authorization failures are never display misses.
fn read_failed_page(
    cursor: u64,
    mut revalidate: impl FnMut() -> Result<(), String>,
    mut read: impl FnMut(u64) -> Result<view::Page, String>,
) -> Result<Option<view::Page>, String>
{
    let mut page = read(cursor);
    for retry in 1..=PAGE_RETRIES {
        if page.is_ok() { break; }
        thread::sleep(Duration::from_millis(25 * retry as u64));
        revalidate()?;
        page = read(cursor);
    }
    Ok(page.ok())
}

impl Viewer {
    fn open(dir: &std::path::Path, profile: &str) -> Self {
        // A single Claude tool result can exceed the entire near-live lookback.
        // Read retained events through the same bounded, sanitized pages as live output.
        let cursor = if profile == aether_run::agent::PROFILE_CLAUDE { 0 } else { view::tail_cursor(dir) };
        Self { cursor, ..Self::default() }
    }

    fn observed_failure(&self, status: &StatusRecord) -> bool {
        self.observed == Some(status.visit) && status.state == "ended" && status.reason.as_deref() == Some("agent_failed")
    }

    fn refresh(&mut self, node: &AgentNode, run: &str, digest: &str, out: impl Write)
        -> Result<(StatusRecord, AgentSpec, Frame), String>
    {
        let (status, spec) = node.checked_watch(run, digest, self.observed)?;
        let read = |after| view::read(node, run, 1, 1, digest, after);
        let frame = if self.observed_failure(&status) {
            let page = read_failed_page(self.cursor, || {
                let (latest, _) = node.checked_watch(run, digest, self.observed)?;
                if !self.observed_failure(&latest) { return Err("visit changed".into()); }
                Ok(())
            }, read)?;
            let file_limit = observed_file_limit(&node.run_dir(run, 1), &status);
            self.show(&status, file_limit, out, |_| page)
        } else {
            self.show(&status, false, out, |after| read(after).ok())
        }.map_err(|_| "viewer closed")?;
        Ok((status, spec, frame))
    }

    /// Called only after the terminal authorization check. An existing observer can see
    /// the last failed page, but a failed attempt never opens a view or accepts input.
    fn show(&mut self, status: &StatusRecord, file_limit: bool, mut out: impl Write, read: impl FnOnce(u64) -> Option<view::Page>)
        -> io::Result<Frame>
    {
        let failed = self.observed_failure(status);
        if status.state != "accepted" && !eligible(status) && !failed { return Ok(Frame::Close); }
        self.observed = Some(status.visit);
        let mut changed = false;
        if let Some(page) = read(self.cursor) {
            self.cursor = page.next;
            for step in page.steps {
                let tag = match step.kind {
                    "says" => "dice", "thinks" => "piensa", "runs" => "ejecuta", "edits" => "edita",
                    "fails" => "error", _ => "salida",
                };
                for line in step.text.lines() { writeln!(out, "  {tag} │ {line}")?; }
                changed = true;
            }
            if page.more { return Ok(Frame::More); }
        } else if failed {
            writeln!(out, "\nAether · No se pudo leer la última actividad del agente.")?;
        }
        if failed {
            self.observed = None;
            if file_limit { writeln!(out, "{SIGXFSZ_NOTE}")?; }
            let code = status.exit_code.map(|n| format!(" · código de salida: {n}")).unwrap_or_default();
            writeln!(out, "\nAether · el agente terminó con error{code}")?;
            out.flush()?;
            return Ok(Frame::Close);
        }
        Ok(Frame::Listen { changed })
    }
}

/// Canonical input and ISIG still belong to the SSH terminal. Ctrl+C stops only this view.
fn watch(node: &AgentNode, run: &str, digest: &str, profile: &str) -> Result<Option<u64>, String> {
    let dir = node.run_dir(run, 1);
    let log = dir.join("agent.log");
    let mut viewer = Viewer::open(&dir, profile);
    let mut last = String::new();
    let mut out = io::stdout();
    let closed = |_| "viewer closed";
    loop {
        let (status, spec, frame) = viewer.refresh(node, run, digest, &mut out)?;
        let changed = match frame {
            Frame::More => { last.clear(); continue; }
            Frame::Close => return Ok(None),
            Frame::Listen { changed } => changed,
        };
        if changed || last != status.state {
            let state = match status.state.as_str() { "accepted" => "arrancando", "running" => "trabajando", _ => "terminado" };
            writeln!(out, "\nAether · {} @{} · {state} · Intro: tomar el control · Ctrl+C: salir de la vista", spec.profile, node.policy.machine).map_err(closed)?;
            out.flush().map_err(closed)?;
            last.clone_from(&status.state);
        }
        let mut fd = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
        match unsafe { libc::poll(&mut fd, 1, 1000) } {
            0 => continue,
            1 if fd.revents == libc::POLLIN => {}
            _ => return Ok(None),
        }
        if !read_line_matching(|line| line == b"\n")? { continue; }
        if !eligible(&status) || programs::session(&spec.profile, &log).is_err() {
            writeln!(out, "La conversación aún no está disponible.").map_err(closed)?;
            continue;
        }
        // Do not accept queued lines as consent to interrupt an autonomous job.
        unsafe { libc::tcflush(0, libc::TCIFLUSH); }
        writeln!(out, "¿Interrumpir el modo automático y continuar aquí? Escribe sí o si y pulsa Intro.").map_err(closed)?;
        out.flush().map_err(closed)?;
        if read_line_matching(confirms_takeover)? { return Ok(Some(status.visit + 1)); }
        last.clear();
    }
}

fn confirms_takeover(line: &[u8]) -> bool {
    line == b"si\n" || line == "sí\n".as_bytes()
}

fn read_line_matching(accept: impl FnOnce(&[u8]) -> bool) -> Result<bool, String> {
    let mut buf = [0u8; 4096];
    let n = unsafe { libc::read(0, buf.as_mut_ptr().cast(), buf.len()) };
    if n <= 0 { return Err("viewer closed".into()); }
    Ok(accept(&buf[..n as usize]))
}

fn start(node: &AgentNode, run: &str, digest: &str, visit: u64) -> Result<(), String> {
    let (status, spec) = node.checked_terminal(run, digest)?;
    if !eligible(&status) || status.visit + 1 != visit { return Err("visit changed".into()); }
    let budget = Budget::load(&node.run_dir(run, 1), &spec.run, 1, digest, &(node.read_boot)()?)?;
    let exe = std::env::current_exe().map_err(|_| "worker unavailable")?;
    let args = unit_args(&unit(run), budget.remaining_secs()?, &exe, "agent-terminal",
        &[run, digest, &visit.to_string()])?;
    run_unit(args)
}

fn reserve(node: &AgentNode, run: &str, digest: &str, visit: u64, home: &Path) -> Result<(), String> {
    // Reserve before stopping. The old worker can no longer publish an exit, and a
    // concurrent seal cannot snapshot a workspace being modified by the new CLI.
    let _seal = crate::worker_lock(&node.root.join("agent-seal.lock"))?;
    let _guard = node.guard()?;
    let (mut status, spec) = node.checked_terminal(run, digest)?;
    if !eligible(&status) || status.visit + 1 != visit { return Err("visit changed".into()); }
    // Reject unsafe existing parents before interrupting autonomous work.
    // Creation must wait for the fresh policy and permit check after stop.
    let program = node.policy.program(&spec.profile).ok_or("agent unavailable")?;
    programs::inspect_home(home, &spec.profile, &program, true)?;
    status.state = "attended".into();
    status.visit = visit;
    status.reason = None;
    status.exit_code = None;
    write_status(&node.run_dir(run, 1), &status)
}

pub(super) fn worker(run: &str, digest: &str, number: &str) -> Result<i32, String> {
    let visit = number.parse::<u64>().map_err(|_| "invalid visit")?;
    if !valid_identity(run, 1, 1, digest) || !(1..=10_000).contains(&visit) { return Err("invalid terminal".into()); }
    let node = current()?;
    let dir = node.run_dir(run, 1);
    let (status, spec) = node.checked_terminal(run, digest)?;
    if !eligible(&status) || status.visit + 1 != visit { return Err("visit changed".into()); }
    let budget = Budget::load(&dir, &spec.run, 1, digest, &(node.read_boot)()?)?;
    if !budget.live()? { return Err("attempt permit expired".into()); }
    let program = node.policy.program(&spec.profile).ok_or("agent unavailable")?;
    let id = programs::session(&spec.profile, &dir.join("agent.log"))?;
    if installed_version(&spec.profile, &program).is_none() { return Err("agent version changed".into()); }
    // Validate the mounts before interrupting the worker. Rebuild them at the launch fence.
    programs::interactive(&spec, &program, &node.root, &dir.join("checkout"), &id)?;
    reserve(&node, run, digest, visit, Path::new(&home()))?;
    let previous = unit_name(run, 1);
    let _ = manager_command("/usr/bin/systemctl", &["--user", "stop", &previous], 10);
    // In doubt, never start a second process or report success.
    if !matches!(crate::systemd_state(&previous), Ok(UnitState::Inactive)) { return Err("worker still active".into()); }
    let result = (|| {
        let fence = node.guard()?;
        let fresh = current()?;
        if fresh.root != node.root || fresh.policy != node.policy { return Err("agent policy changed".into()); }
        let (latest, _) = fresh.checked_terminal(run, digest)?;
        if latest.state != "attended" || latest.visit != visit { return Err("visit stopped".into()); }
        programs::prepare_home(Path::new(&home()), &spec.profile, &program, true)?;
        let command = programs::interactive(&spec, &program, &node.root, &dir.join("checkout"), &id)?;
        // Leave a 1-second margin before systemd RuntimeMaxSec so the worker records `permit_elapsed` cleanly.
        pty::serve_guarded_until(command, &socket(run, visit), fence, || budget.remaining_secs().is_ok())
    })();
    match result {
        Ok(pty::TerminalExit::Exited(code)) => {
            finish(&node, run, digest, visit, Some(code))?;
            Ok(code)
        }
        Ok(pty::TerminalExit::Expired) => {
            if matches!(budget.remaining_secs(), Err(ref reason) if crate::budget::denial(reason) == "permit_expired") {
                finish_expired(&node, run, digest, visit)?;
            } else {
                finish(&node, run, digest, visit, None)?;
            }
            Err("attempt permit expired".into())
        }
        Err(why) => {
            finish(&node, run, digest, visit, None)?;
            Err(why)
        }
    }
}

pub(super) fn finish(node: &AgentNode, run: &str, digest: &str, visit: u64, code: Option<i32>) -> Result<(), String> {
    let _guard = node.guard()?;
    let (mut status, _) = node.checked(run, Some(digest), false)?;
    if status.state == "attended" && status.visit == visit {
        status.state = "ended".into();
        status.reason = Some(if code == Some(0) { "completed" } else { "agent_failed" }.into());
        status.exit_code = code.filter(|c| (0..=255).contains(c));
        write_status(&node.run_dir(run, 1), &status)?;
    }
    Ok(())
}

pub(super) fn finish_expired(node: &AgentNode, run: &str, digest: &str, visit: u64) -> Result<(), String> {
    let _guard = node.guard()?;
    let (mut status, _) = node.checked(run, Some(digest), false)?;
    if status.state == "attended" && status.visit == visit {
        status.state = "ended".into();
        status.reason = Some("permit_elapsed".into());
        status.exit_code = None;
        status.quota_until_ms = None;
        write_status(&node.run_dir(run, 1), &status)?;
    }
    Ok(())
}
