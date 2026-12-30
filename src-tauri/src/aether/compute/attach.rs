//! `--aether-cloud-terminal <run>` visits an existing agent. No folder, SSH options,
//! command, credentials or remote address come from argv. The launcher checks capability;
//! authorization here and at the node is required even when invoked without the launcher.
//! A view that cannot open says why and ends with the exit code of that reason.
use super::{continuity, controller, ssh, store::{Phase, Store}};
use std::{
    ffi::OsString,
    io::{self, IsTerminal},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

#[cfg(test)]
mod tests;

/// How a view starts the line that says it cannot open. The node starts its own the same way.
const REFUSED: &str = "No se pudo abrir";
const OFFLINE: &str = "Sin contacto con";
/// What SSH says when it is refused, not disconnected.
const DENIED: [&str; 5] = ["denied", "host key", "identification has changed", "authentication", "load key"];

/// Why a view cannot open. The texts are fixed: registry data, SSH diagnostics (including file paths) and remote errors
/// are never echoed. The exit code says the same to whoever opened the view, who only sees that it ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// The run is not in the registry of this PC, or the registry cannot be read.
    Registry = 10,
    /// An Aether this executable does not understand saved the run.
    Version = 11,
    /// Stopped, ended without success or not confirmed by the machine yet.
    Run = 12,
    /// The machine, its account or its permission are not the approved ones.
    Machine = 13,
    /// This PC cannot prepare or start SSH.
    Local = 14,
    /// The node refused: permission, deadline or state of the run.
    Node = 15,
    /// SSH refused: the key, or the identity of the machine.
    Access = 16,
    /// The link ended for a reason nobody gave.
    Link = 17,
}

impl Refusal {
    const ALL: [Self; 8] = [Self::Registry, Self::Version, Self::Run, Self::Machine, Self::Local, Self::Node, Self::Access, Self::Link];

    fn text(self) -> &'static str {
        match self {
            Self::Registry => "no encuentro ese encargo en el registro de este PC, o no se pudo leer",
            Self::Version => "el encargo se guardó con una versión de Aether que esta no entiende. Cierra Aether y abre la más reciente",
            Self::Run => "el encargo se detuvo, terminó sin éxito o la máquina aún no confirma que está en marcha",
            Self::Machine => "la máquina, su cuenta o su permiso ya no son los que aprobaste. Revísalos con /equipos",
            Self::Local => "este PC no pudo preparar la conexión SSH",
            Self::Node => "la máquina no lo permitió. Comprueba el permiso, el plazo y el estado del encargo",
            Self::Access => "la máquina rechazó la clave, o su identidad no es la guardada. Revísala con /equipos",
            Self::Link => "la conexión con la máquina terminó sin explicar el motivo",
        }
    }
}

impl From<Refusal> for String {
    fn from(why: Refusal) -> Self { why.text().into() }
}

/// Why the view that ended with `code` could not open; `None` when it ended for anything else.
pub(super) fn reason(code: i64) -> Option<&'static str> {
    Refusal::ALL.into_iter().find(|why| *why as i64 == code).map(Refusal::text)
}

/// Whether `rows`, the screen of a view, already show the agent: neither blank, nor a refusal, nor waiting for the
/// connection. The node writes who works there as soon as it accepts the visit.
pub(super) fn shows_agent(rows: &[String]) -> bool {
    let lines = || rows.iter().map(|row| row.trim()).filter(|row| !row.is_empty());
    lines().last().is_some_and(|last| !last.starts_with(OFFLINE)) && !lines().any(|row| row.starts_with(REFUSED))
}

pub(super) fn valid_run(run: &str) -> bool {
    run.len() == 32 && run.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(crate) fn main(args: &[OsString]) -> i32 {
    let [id] = args else { return 2 };
    let Some(run) = id.to_str().filter(|s| valid_run(s)) else { return 2 };
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() { return 2; }
    let Err(why) = visit(run) else { return 0 };
    println!("{REFUSED} la terminal: {}.", why.text());
    why as i32
}

fn in_progress(receipt: &serde_json::Value, spec: &str) -> bool {
    ["accepted", "running"].iter().any(|state| receipt == &serde_json::json!({
        "state":state, "reason":null, "exit_code":null, "attempt":1, "spec_sha":spec
    }))
}

/// Both the picker and the SSH helper require an acknowledged, resumable run.
pub(super) fn terminal_target(record: &super::store::Record) -> Result<super::remote::Target, Refusal> {
    if record.stop_requested || record.handle.as_deref() != Some(record.id()) { return Err(Refusal::Run); }
    // The route is saved whole: one this executable cannot rebuild comes from another version.
    let target = continuity::bound_target(record).map_err(|_| Refusal::Version)?;
    let open = match record.phase {
        Phase::Active => record.outcome.is_none()
            && record.receipt.as_ref().is_some_and(|r| in_progress(r, &target.wire_sha)),
        Phase::Ended => continuity::result_target(record).is_ok(),
        _ => false,
    };
    if open { Ok(target) } else { Err(Refusal::Run) }
}

/// One database snapshot per connection. `current` binds the observed host key, grant
/// revision, project, role, agent account/model, trust and remote state to the approval.
fn authorize(db: &Store, run: &str, approved: &mut Option<String>) -> Result<(Command, String), Refusal> {
    db.writable().map_err(|_| Refusal::Version)?;
    let tx = db.conn.unchecked_transaction().map_err(|_| Refusal::Registry)?;
    let project: String = tx.query_row("SELECT project_id FROM runs WHERE run_id=?1", [run], |r| r.get(0))
        .map_err(|_| Refusal::Registry)?;
    let record = Store::lookup_in(&tx, &project, run).map_err(|_| Refusal::Version)?;
    if record.id() != run || record.stop_requested || record.handle.as_deref() != Some(run)
        || approved.as_ref().is_some_and(|digest| digest != &record.digest)
    {
        return Err(Refusal::Run);
    }
    let target = terminal_target(&record)?;
    let machine = target.current(&tx, &record.plan.run).map_err(|_| Refusal::Machine)?;
    let client = controller::for_machine(&db.dir, &machine).map_err(|_| Refusal::Local)?;
    if machine.state != "active" || target.registry.as_ref() != Some(&client) {
        return Err(Refusal::Machine);
    }
    let cmd = ssh::terminal(&db.dir, &machine, &client, run, &target.wire_sha).map_err(|_| Refusal::Local)?;
    *approved = Some(record.digest);
    Ok((cmd, machine.id))
}

fn visit(run: &str) -> Result<(), Refusal> {
    let data = crate::platform_paths::data_root().ok_or(Refusal::Registry)?;
    let mut since = None;
    let mut approved = None;
    loop {
        if !data.join("compute/runs.db").is_file() { return Err(Refusal::Registry); }
        let db = Store::open(&data).map_err(|_| Refusal::Registry)?;
        let (mut cmd, machine) = authorize(&db, run, &mut approved)?;
        cmd.stderr(Stdio::piped());
        // Never replay input queued during loss or backoff. The node also flushes at
        // entry to watch/connect, covering input during SSH negotiation.
        discard_input()?;
        let mut child = cmd.spawn().map_err(|_| Refusal::Local)?;
        let diagnostics = ssh::read_capped(child.stderr.take().ok_or(Refusal::Local)?, 16 * 1024);
        let status = child.wait().map_err(|_| Refusal::Local)?;
        if status.success() { return Ok(()); }
        discard_input()?;
        let bytes = diagnostics.map_err(|_| Refusal::Link)?;
        let error = String::from_utf8_lossy(&bytes);
        let time = db.clock(crate::collector::now_ms());
        let message = notice(&mut since, &machine, &time, status.code(), &error)
            .ok_or_else(|| refused(status.code(), &error))?;
        println!("{message}");
        thread::sleep(Duration::from_secs(5));
    }
}

/// Retry only the visit, never the agent. SSH also returns 255 on authentication
/// and pin failures: unknown diagnostics or a remote denial close the helper.
fn notice(since: &mut Option<String>, machine: &str, time: &str, code: Option<i32>, error: &str) -> Option<String> {
    if code != Some(255) || error.len() > 16 * 1024 { return None; }
    let error = error.to_ascii_lowercase();
    let network = ["connection timed out", "connection closed", "connection reset", "connection refused",
        "broken pipe", "not responding", "no route to host", "network is unreachable", "connection aborted",
        "could not resolve hostname", "timeout, server", "closed by remote host"];
    if DENIED.iter().any(|msg| error.contains(*msg)) || !error.lines().all(|line| {
        line.trim().is_empty() || network.iter().any(|msg| line.contains(*msg))
            || (line.starts_with("connection to ") && line.ends_with(" closed."))
    }) {
        return None;
    }
    let start = since.get_or_insert_with(|| time.to_owned());
    Some(format!("{OFFLINE} «{machine}» desde las {start}"))
}

/// Why SSH ended when there is nothing to retry. The node answers 2 to every visit it refuses.
fn refused(code: Option<i32>, error: &str) -> Refusal {
    let error = error.to_ascii_lowercase();
    match code {
        Some(2) => Refusal::Node,
        Some(255) if DENIED.iter().any(|msg| error.contains(*msg)) => Refusal::Access,
        _ => Refusal::Link,
    }
}

#[cfg(unix)]
fn discard_input() -> Result<(), Refusal> {
    // SAFETY: tcflush borrows stdin and takes no pointers.
    if unsafe { libc::tcflush(libc::STDIN_FILENO, libc::TCIFLUSH) } != 0 { return Err(Refusal::Local); }
    Ok(())
}

#[cfg(windows)]
fn discard_input() -> Result<(), Refusal> {
    use std::os::windows::io::{AsRawHandle, RawHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FlushConsoleInputBuffer(input: RawHandle) -> i32;
    }
    let input = io::stdin();
    // SAFETY: the console handle remains owned by stdin for the entire call.
    if unsafe { FlushConsoleInputBuffer(input.as_raw_handle()) } == 0 { return Err(Refusal::Local); }
    Ok(())
}
