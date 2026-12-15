//! A one-request process: a hung COM provider cannot retain a worker, the
//! controller's mutex or the emergency hotkey. The child blocks on stdin until
//! job assignment succeeds. It accepts only a pipe created by this executable.
use super::*;
use std::io::{Read, Write};
use std::os::windows::{
    io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process::CommandExt,
};
use std::process::{Child, Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::{mpsc, Arc};
use std::thread;
use windows_sys::Win32::{
    System::{JobObjects::*, Pipes::GetNamedPipeServerProcessId, Threading::*},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

const FAILURE: &str = "Window worker unavailable. No automatic retry.";
const HEADER: usize = 96 * 1024;
const IMAGE: usize = 384 * 1024;
const REQUEST: usize = 64 * 1024;

pub(super) fn trusted_parent(owner: u32) -> bool {
    if owner == 0 || owner == std::process::id() {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    // SAFETY: the borrowed input handle lives for this call. Handles returned
    // from OpenProcess are uniquely owned; buffers cover the supplied lengths.
    unsafe {
        let mut pid = 0;
        let mut assigned = 0;
        if GetNamedPipeServerProcessId(std::io::stdin().as_raw_handle(), &mut pid) == 0
            || pid != owner
            || IsProcessInJob(GetCurrentProcess(), null_mut(), &mut assigned) == 0
            || assigned == 0
        {
            return false;
        }
        let raw = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, owner);
        if raw.is_null() {
            return false;
        }
        let process = OwnedHandle::from_raw_handle(raw);
        let mut path = vec![0u16; 32768];
        let mut len = path.len() as u32;
        if QueryFullProcessImageNameW(process.as_raw_handle(), 0, path.as_mut_ptr(), &mut len) == 0
        {
            return false;
        }
        use std::os::windows::ffi::OsStringExt;
        exe.as_os_str() == std::ffi::OsString::from_wide(&path[..len as usize])
    }
}

fn perform(owner: u32, request: Request) -> Response {
    match request {
        Request::Identify(hwnd) => Ok((Reply::Window(window::identify(hwnd, owner)?), vec![])),
        Request::Observe(target, pixels) if target.owner == owner => {
            window::validate(&target)?;
            let tree = uia::observe(&target)?;
            let image = if pixels && !tree.sensitive {
                window::capture(&target).unwrap_or_default()
            } else {
                vec![]
            };
            window::validate(&target)?;
            Ok((Reply::Observed(tree), image))
        }
        Request::Act(target, action) if target.owner == owner => {
            window::validate(&target)?;
            match action {
                Action::Click { x, y } => window::click(&target, x, y)?,
                _ => uia::act(&target, &action)?,
            }
            Ok((Reply::Applied, vec![]))
        }
        _ => Err(FAILURE.into()),
    }
}

pub(crate) fn entry() -> i32 {
    fn serve() -> Option<()> {
        let mut input = vec![];
        std::io::stdin()
            .take(REQUEST as u64 + 1)
            .read_to_end(&mut input)
            .ok()?;
        if input.len() > REQUEST {
            return None;
        }
        let (owner, request) = serde_json::from_slice::<(u32, Request)>(&input).ok()?;
        if !trusted_parent(owner) {
            return None;
        }
        let (result, bytes) = match perform(owner, request) {
            Ok((reply, data)) => (Ok(reply), data),
            // Never reflect provider text, COM diagnostics or input arguments.
            Err(_) => (
                Err("Window unavailable, elevated, protected, changed or action unsupported."),
                vec![],
            ),
        };
        let header = serde_json::to_vec(&result).ok()?;
        if header.len() > HEADER || bytes.len() > IMAGE {
            return None;
        }
        let mut out = std::io::stdout().lock();
        out.write_all(&(header.len() as u32).to_le_bytes()).ok()?;
        out.write_all(&header).ok()?;
        out.write_all(&bytes).ok()?;
        out.flush().ok()
    }
    if serve().is_some() {
        0
    } else {
        2
    }
}

fn contain(child: &Child) -> Option<OwnedHandle> {
    // SAFETY: the unnamed job is non-inheritable. Limits and the process
    // handle stay live for both calls. Dropping the last handle ends the job.
    unsafe {
        let raw = CreateJobObjectW(null(), null());
        if raw.is_null() {
            return None;
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&limits) as u32,
        ) == 0
            || AssignProcessToJobObject(raw, child.as_raw_handle()) == 0
        {
            return None;
        }
        Some(job)
    }
}

fn decode(mut pipe: impl Read) -> Response {
    let mut n = [0; 4];
    pipe.read_exact(&mut n).map_err(|_| FAILURE)?;
    let len = u32::from_le_bytes(n) as usize;
    if len > HEADER {
        return Err(FAILURE.into());
    }
    let mut header = vec![0; len];
    pipe.read_exact(&mut header).map_err(|_| FAILURE)?;
    let reply = serde_json::from_slice::<Result<Reply, String>>(&header).map_err(|_| FAILURE)??;
    let mut image = vec![];
    pipe.take(IMAGE as u64 + 1)
        .read_to_end(&mut image)
        .map_err(|_| FAILURE)?;
    if image.len() > IMAGE
        || (!image.is_empty() && !matches!(&reply, Reply::Observed(s) if !s.sensitive))
    {
        return Err(FAILURE.into());
    }
    Ok((reply, image))
}

pub(super) fn exchange(request: Request, stop: &AtomicBool, until: Instant) -> Response {
    let data = serde_json::to_vec(&(std::process::id(), request)).map_err(|_| FAILURE)?;
    if data.len() > REQUEST {
        return Err(FAILURE.into());
    }
    let mut child = Command::new(std::env::current_exe().map_err(|_| FAILURE)?)
        .arg("--computer-worker")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| FAILURE)?;
    let result = (|| {
        let _job = contain(&child).ok_or(FAILURE)?;
        let mut stdin = child.stdin.take().ok_or(FAILURE)?;
        let stdout = child.stdout.take().ok_or(FAILURE)?;
        let (tx, rx) = mpsc::sync_channel(1);
        if stop.load(Ordering::SeqCst) || Instant::now() >= until {
            return Err(STOPPED.into());
        }
        thread::Builder::new()
            .name("window-pipe".into())
            .spawn(move || {
                if stdin.write_all(&data).is_err() {
                    return;
                }
                drop(stdin);
                let _ = tx.send(decode(stdout));
            })
            .map_err(|_| FAILURE)?;
        loop {
            let answer = rx.recv_timeout(Duration::from_millis(8));
            if stop.load(Ordering::SeqCst) {
                return Err(STOPPED.into());
            }
            if Instant::now() >= until {
                return Err("Window worker timed out. Check the app before retrying.".into());
            }
            match answer {
                Ok(result) => return result,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(FAILURE.into()),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    })();
    // Also covers failed assignment: that child never received a request.
    let _ = child.kill();
    let _ = child.wait();
    result
}

/// Registration is owned by the listener, not by an Arc kept in a
/// pending question. Expiry and revocation release the chord even when no
/// new message arrives and even if a window provider is blocked.
pub(super) struct Hotkey {
    stop: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
}

impl Hotkey {
    pub(super) fn arm(stop: Arc<AtomicBool>, until: Instant) -> Result<Self, String> {
        let (tx, rx) = mpsc::sync_channel(0);
        let revoked = stop.clone();
        let join = thread::Builder::new()
            .name("window-stop".into())
            .spawn(move || unsafe {
                let modifiers = MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT;
                if RegisterHotKey(null_mut(), 1, modifiers, VK_BACK as u32) == 0 {
                    return;
                }
                let mut message = MSG::default();
                if tx.send(()).is_ok() {
                    while !revoked.load(Ordering::SeqCst) && Instant::now() < until {
                        if PeekMessageW(&mut message, null_mut(), WM_HOTKEY, WM_HOTKEY, PM_REMOVE)
                            != 0
                        {
                            break;
                        }
                        thread::sleep(Duration::from_millis(8));
                    }
                }
                revoked.store(true, Ordering::SeqCst);
                UnregisterHotKey(null_mut(), 1);
            })
            .map_err(|_| FAILURE)?;
        rx.recv_timeout(Duration::from_secs(1))
            .map_err(|_| "Could not register Ctrl+Alt+Shift+Backspace. Access denied.")?;
        Ok(Self {
            stop,
            join: Some(join),
        })
    }
}

impl Drop for Hotkey {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

// Exercise the same private pipe and job check without talking to any window.
// The child does not accept commands, inspect a desktop, or run providers.
#[test]
fn computer_worker_only_trusts_the_owning_process_in_a_job() {
    const PROBE: &str = "AETHER_TEST_COMPUTER_PIPE_PARENT";
    if let Ok(owner) = std::env::var(PROBE) {
        let mut marker = [0u8; 1];
        std::io::stdin().read_exact(&mut marker).unwrap();
        assert_eq!(marker, [42]);
        assert!(trusted_parent(owner.parse().unwrap()));
        assert!(!trusted_parent(std::process::id()));
        return;
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "aether::computer::worker::computer_worker_only_trusts_the_owning_process_in_a_job",
            "--nocapture",
        ])
        .env(PROBE, std::process::id().to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .unwrap();
    let _job = contain(&child).expect("private job");
    child.stdin.take().unwrap().write_all(&[42]).unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
}

#[test]
fn computer_worker_rejects_oversize_headers_and_unsolicited_pixels() {
    assert!(decode(&u32::MAX.to_le_bytes()[..]).is_err());
    let header = serde_json::to_vec(&Ok::<_, String>(Reply::Applied)).unwrap();
    let mut reply = (header.len() as u32).to_le_bytes().to_vec();
    reply.extend(header);
    reply.push(1);
    assert!(decode(&reply[..]).is_err());
}
