//! One OS file lock per database, held through reconciliation and the whole
//! sequential queue. Exiting a TUI never drops this process's handle.
use crate::{
    aether::{workbench::Status, Aether},
    collector::now_ms,
    persistence::Memory,
};
use std::{fs::File, path::Path};

pub(crate) const FLAG: &str = "--workbench-night";

const READY: &[u8] = b"night-ready-v1\n";
const EXPECTED: &str = "AETHER_NIGHT_DB_TAG";

// Same executable on both sides. This is a mismatch check, not a capability:
// the helper always resolves the platform database independently.
fn tag(path: &Path) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    path.hash(&mut h);
    h.finish().to_string()
}

pub(crate) fn expected_database(path: &Path) -> bool {
    std::env::var(EXPECTED).is_ok_and(|expected| expected == tag(path))
}

fn acknowledged(mut reader: impl std::io::Read) -> Result<(), String> {
    let mut frame = [0; READY.len()];
    if reader.read_exact(&mut frame).is_ok() && frame == READY {
        Ok(())
    } else {
        Err("el proceso nocturno no confirmó el inicio".into())
    }
}

// The headless queue owner is independent from the client terminal.
pub(in crate::aether) fn detach(child: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS};
        child.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: setsid is async-signal-safe, after fork but before exec.
        unsafe {
            child.pre_exec(|| {
                if libc::setsid() < 0 {
                    Err(std::io::Error::last_os_error())
                } else {
                    Ok(())
                }
            });
        }
    }
}

#[cfg(not(test))]
pub(crate) fn launch(m: &Memory) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let mut child = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    child
        .arg(FLAG)
        .env(EXPECTED, tag(&m.night_database()?))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    detach(&mut child);
    let (tx, rx) = std::sync::mpsc::channel();
    // Bound the caller's wait, not the lifetime of a shared queue owner.
    std::thread::Builder::new()
        .spawn(move || {
            let mut child = match child.spawn() {
                Ok(c) => c,
                Err(e) => {
                    let _ = tx.send(Err(e.to_string()));
                    return;
                }
            };
            let result = child
                .stdout
                .take()
                .ok_or_else(|| "sin canal de inicio".to_string())
                .and_then(acknowledged);
            let _ = tx.send(result);
            let _ = child.wait();
        })
        .map_err(|e| e.to_string())?;
    rx.recv_timeout(std::time::Duration::from_secs(15))
        .map_err(|_| "no llegó la confirmación del proceso nocturno a tiempo".to_string())?
}

// Only pause the exact queued revision we tried to launch. A live owner may
// already have advanced it, even if this helper never replied. night_save
// also checks the revision inside its transaction; never retry a lost CAS.
pub(crate) fn pause_unconfirmed(
    engine: &Aether,
    m: &Memory,
    w: &mut super::super::Workbench,
) -> Result<(), String> {
    let current = m.workbench_load(&w.id)?.ok_or("encargo desconocido")?;
    let n = current.night.as_ref().ok_or("sin contrato nocturno")?;
    if current.status != Status::Running
        || Some(n.revision) != w.night.as_ref().map(|n| n.revision)
        || n.attempts
            .iter()
            .any(|a| matches!(a.state.as_str(), "launching" | "running"))
    {
        return Err("el encargo cambió o ya tiene un intento en curso; consulta su estado".into());
    }
    w.pause("no se pudo confirmar el inicio del proceso nocturno")?;
    m.night_save(w, now_ms())?;
    engine.write_report(m, w);
    Ok(())
}

fn lock_file(path: &Path) -> Result<File, String> {
    File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|e| e.to_string())
}

fn exclusive(path: &Path) -> Result<Option<File>, String> {
    let lock = lock_file(path)?;
    match lock.try_lock() {
        Ok(()) => Ok(Some(lock)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn queued(m: &Memory) -> Result<Option<super::super::Workbench>, String> {
    Ok(m.workbenches_active()?
        .into_iter()
        .find(|w| w.night.is_some() && w.status == Status::Running))
}

/// Consume the persistent FIFO once per grant. Only drain's lock owner calls
/// this in production; tests provide a turn which cannot run a real provider.
pub(in crate::aether) fn run_queue(
    engine: &Aether,
    m: &Memory,
    turn: super::engine::Turn,
    mut starting: impl FnMut(&str),
) -> Result<(), String> {
    while let Some(w) = queued(m)? {
        let id = w.id.clone();
        starting(&id);
        if let Err(why) = engine.night_run(m, w, turn) {
            let Some(mut current) = m.workbench_load(&id)? else {
                continue;
            };
            if current.status == Status::Running {
                current.pause(&format!("Interrumpido: {why}. No relanzaré el intento."))?;
                m.night_save(&mut current, now_ms())?;
            }
            engine.write_report(m, &current);
        }
    }

    Ok(())
}

pub(crate) fn drain(root: &Path, engine: &Aether, m: &Memory) -> Result<(), String> {
    use std::io::Write;
    if !expected_database(&m.night_database()?) {
        return Err("la base de datos nocturna cambió".into());
    }
    let path = root.join("workbench-night.lock");
    let mut announced = false;
    loop {
        // A contender must not mistake an owner still in recovery for a
        // ready owner. Serialize only startup, never the actual queue.
        let startup = lock_file(&root.join("workbench-night-start.lock"))?;
        startup.lock().map_err(|e| e.to_string())?;
        let guard = exclusive(&path)?;
        if guard.is_some() {
            m.night_recover(now_ms())?;
        }
        if !announced {
            let mut out = std::io::stdout().lock();
            out.write_all(READY)
                .and_then(|_| out.flush())
                .map_err(|e| e.to_string())?;
            announced = true;
        }
        drop(startup);
        let Some(guard) = guard else { break };
        run_queue(engine, m, super::drivers::run, |_| {})?;
        // A second launch may have lost the lock just as this loop observed
        // an empty queue. Drop before the final read so a handoff cannot be lost.
        drop(guard);
        if queued(m)?.is_none() {
            break;
        }
    }
    Ok(())
}

#[test]
fn another_controller_cannot_reconcile_while_someone_owns_the_queue() {
    let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let first = exclusive(&path).unwrap().unwrap();
    assert!(exclusive(&path).unwrap().is_none());
    drop(first);
    assert!(exclusive(&path).unwrap().is_some());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn ephemeral_memory_cannot_launch_the_platform_queue() {
    let memory = Memory::open_in_memory().unwrap();
    assert!(memory.night_database().is_err());
}

#[test]
fn launch_requires_a_positive_backend_acknowledgement() {
    assert!(acknowledged(&b""[..]).is_err());
    assert!(acknowledged(&b"startup error\n"[..]).is_err());
    assert!(acknowledged(&b"night-ready-v1"[..]).is_err());
    assert!(acknowledged(&b"night-ready-v2\n"[..]).is_err());
    assert!(acknowledged(&b"night-ready-v1\n"[..]).is_ok());
}
