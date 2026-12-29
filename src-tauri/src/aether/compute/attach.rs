//! `--aether-cloud-terminal <run>` visits an existing agent. No folder, SSH options,
//! command, credentials or remote address come from argv. The launcher checks capability;
//! authorization here and at the node is required even when invoked without the launcher.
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

const DENIED: &str = "No se pudo abrir la terminal de ese agente.";

pub(super) fn valid_run(run: &str) -> bool {
    run.len() == 32 && run.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(crate) fn main(args: &[OsString]) -> i32 {
    let [id] = args else { return 2 };
    let Some(run) = id.to_str().filter(|s| valid_run(s)) else { return 2 };
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() { return 2; }
    if visit(run).is_ok() { return 0; }
    // Never echo registry data, SSH diagnostics (including file paths), or a remote error.
    println!("{DENIED}");
    1
}

fn in_progress(receipt: &serde_json::Value, spec: &str) -> bool {
    ["accepted", "running"].iter().any(|state| receipt == &serde_json::json!({
        "state":state, "reason":null, "exit_code":null, "attempt":1, "spec_sha":spec
    }))
}

/// Both the picker and the SSH helper require an acknowledged, resumable run.
pub(super) fn terminal_target(record: &super::store::Record) -> Result<super::remote::Target, String> {
    if record.stop_requested || record.handle.as_deref() != Some(record.id()) { return Err(DENIED.into()); }
    let target = match record.phase {
        Phase::Active if record.outcome.is_none() => {
            let target = continuity::bound_target(record)?;
            if !record.receipt.as_ref().is_some_and(|r| in_progress(r, &target.wire_sha)) {
                return Err(DENIED.into());
            }
            target
        }
        Phase::Ended => continuity::result_target(record)?,
        _ => return Err(DENIED.into()),
    };
    Ok(target)
}

/// One database snapshot per connection. `current` binds the observed host key, grant
/// revision, project, role, agent account/model, trust and remote state to the approval.
fn authorize(db: &Store, run: &str, approved: &mut Option<String>) -> Result<(Command, String), String> {
    db.writable()?;
    let tx = db.conn.unchecked_transaction().map_err(|_| DENIED)?;
    let project: String = tx.query_row("SELECT project_id FROM runs WHERE run_id=?1", [run], |r| r.get(0))
        .map_err(|_| DENIED)?;
    let record = Store::lookup_in(&tx, &project, run)?;
    if record.id() != run || record.stop_requested || record.handle.as_deref() != Some(run)
        || approved.as_ref().is_some_and(|digest| digest != &record.digest)
    {
        return Err(DENIED.into());
    }
    let target = terminal_target(&record)?;
    let machine = target.current(&tx, &record.plan.run)?;
    let client = controller::for_machine(&db.dir, &machine)?;
    if machine.state != "active" || target.registry.as_ref() != Some(&client) {
        return Err(DENIED.into());
    }
    let cmd = ssh::terminal(&db.dir, &machine, &client, run, &target.wire_sha)?;
    *approved = Some(record.digest);
    Ok((cmd, machine.id))
}

fn visit(run: &str) -> Result<(), String> {
    let data = crate::platform_paths::data_root().ok_or(DENIED)?;
    let mut since = None;
    let mut approved = None;
    loop {
        if !data.join("compute/runs.db").is_file() { return Err(DENIED.into()); }
        let db = Store::open(&data)?;
        let (mut cmd, machine) = authorize(&db, run, &mut approved)?;
        cmd.stderr(Stdio::piped());
        // Never replay input queued during loss or backoff. The node also flushes at
        // entry to watch/connect, covering input during SSH negotiation.
        discard_input()?;
        let mut child = cmd.spawn().map_err(|_| DENIED)?;
        let diagnostics = ssh::read_capped(child.stderr.take().ok_or(DENIED)?, 16 * 1024);
        let status = child.wait().map_err(|_| DENIED)?;
        if status.success() { return Ok(()); }
        discard_input()?;
        let bytes = diagnostics.map_err(|_| DENIED)?;
        let error = String::from_utf8_lossy(&bytes);
        let time = db.clock(crate::collector::now_ms());
        let message = notice(&mut since, &machine, &time, status.code(), &error).ok_or(DENIED)?;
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
    let denied = ["denied", "host key", "identification has changed", "authentication", "load key"];
    if denied.iter().any(|msg| error.contains(*msg)) || !error.lines().all(|line| {
        line.trim().is_empty() || network.iter().any(|msg| line.contains(*msg))
            || (line.starts_with("connection to ") && line.ends_with(" closed."))
    }) {
        return None;
    }
    let start = since.get_or_insert_with(|| time.to_owned());
    Some(format!("Sin contacto con «{machine}» desde las {start}"))
}

#[cfg(unix)]
fn discard_input() -> Result<(), String> {
    // SAFETY: tcflush borrows stdin and takes no pointers.
    if unsafe { libc::tcflush(libc::STDIN_FILENO, libc::TCIFLUSH) } != 0 { return Err(DENIED.into()); }
    Ok(())
}

#[cfg(windows)]
fn discard_input() -> Result<(), String> {
    use std::os::windows::io::{AsRawHandle, RawHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FlushConsoleInputBuffer(input: RawHandle) -> i32;
    }
    let input = io::stdin();
    // SAFETY: the console handle remains owned by stdin for the entire call.
    if unsafe { FlushConsoleInputBuffer(input.as_raw_handle()) } == 0 { return Err(DENIED.into()); }
    Ok(())
}
