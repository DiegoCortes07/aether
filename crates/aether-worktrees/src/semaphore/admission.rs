//! Shared local-filesystem Lamport bakery doorway. Pre-v2 users must be drained
//! before upgrading: they can still unlink a replacement slot without admission.
//! On Windows a delete-pending registration may be temporarily inaccessible.
//! A persistent failure is reported rather than bypassed; if retirement was
//! denied and the registration remains, it may block peers until the owner exits.
use super::{is_pid_alive, unique_id};
use std::{cmp::Ordering, fs, io, path::{Path, PathBuf}, thread, time::Duration};

pub(super) struct Admission(Option<PathBuf>);

impl Admission {
    pub(super) fn enter(dir: &Path, poll: Duration) -> io::Result<Self> {
        let gate = dir.join(".admission-v2");
        fs::create_dir_all(&gate)?;
        let id = unique_id();
        let registration = gate.join(&id);
        fs::create_dir(&registration)?;
        let guard = Self(Some(registration.clone()));
        match wait_for_turn(&gate, &id, &registration, poll) {
            Ok(()) => Ok(guard),
            Err(err) => guard.finish(Err(err)),
        }
    }

    /// Retire before delivering a result or running callbacks. If retirement fails,
    /// dropping `result` also drops any slot guard acquired in this turn.
    pub(super) fn finish<T>(mut self, result: io::Result<T>) -> io::Result<T> {
        let registration = self.0.take().expect("active admission registration");
        retire(&registration).map_err(|err| {
            io::Error::new(err.kind(), format!("retiring build admission registration {}: {err}", registration.display()))
        })?;
        result
    }
}

impl Drop for Admission {
    fn drop(&mut self) {
        // Last resort during unwinding. Normal paths report retirement failures.
        if let Some(registration) = &self.0 {
            let _ = retire(registration);
        }
    }
}

fn wait_for_turn(gate: &Path, id: &str, registration: &Path, poll: Duration) -> io::Result<()> {
    let mut max = Ticket::zero();
    for peer in snapshot(gate, id)? {
        if let PeerState::Ready(ticket) = peer.state(gate)? {
            if ticket > max {
                max = ticket;
            }
        }
    }
    let own = max.next();
    fs::create_dir(registration.join(format!("t-{}", own.0)))?;

    // Peers registering after this snapshot will see our published ticket
    // before choosing theirs. Read each snapshotted peer's state separately.
    for peer in snapshot(gate, id)? {
        loop {
            match peer.state(gate)? {
                PeerState::Gone => break,
                PeerState::Ready(ticket) if (&ticket, peer.id.as_str()) > (&own, id) => break,
                _ => thread::sleep(poll.min(Duration::from_millis(10))),
            }
        }
    }
    Ok(())
}

fn retire(registration: &Path) -> io::Result<()> {
    // Never remove the shared gate, only this unique registration.
    match retry_directory(true, || fs::remove_dir_all(registration)) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(windows)]
fn retry_directory<T>(retiring: bool, mut operation: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    const RETRIES: u8 = 15;
    const DELAY: Duration = Duration::from_millis(20);
    for _ in 0..RETRIES {
        match operation() {
            Err(err) if is_retryable_directory_error(&err, retiring) => thread::sleep(DELAY),
            result => return result,
        }
    }
    operation()
}

#[cfg(windows)]
fn is_retryable_directory_error(err: &io::Error, retiring: bool) -> bool {
    // Access denied, sharing/lock violation, and delete pending can occur
    // while another handle is closing. Directory not empty applies to removal only.
    matches!(err.raw_os_error(), Some(5 | 32 | 33 | 303))
        || (retiring && err.raw_os_error() == Some(145))
}

#[cfg(not(windows))]
fn retry_directory<T>(_: bool, mut operation: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    operation()
}

struct Peer {
    id: String,
    pid: u32,
}

enum PeerState {
    Gone,
    Choosing,
    Ready(Ticket),
}

impl Peer {
    fn state(&self, gate: &Path) -> io::Result<PeerState> {
        let registration = gate.join(&self.id);
        if !is_pid_alive(self.pid) {
            // Reaping is best-effort and never required for progress.
            let _ = fs::remove_dir_all(&registration);
            return Ok(PeerState::Gone);
        }
        let read = || -> io::Result<PeerState> {
            for entry in fs::read_dir(&registration)? {
                if let Some(ticket) = entry?.file_name().to_str().and_then(Ticket::parse) {
                    return Ok(PeerState::Ready(ticket));
                }
            }
            Ok(PeerState::Choosing)
        };
        // Inaccessible is not gone: if retrying cannot obtain a definitive
        // result, abort the claim rather than passing a possibly live peer.
        match retry_directory(false, read) {
            Err(err) if matches!(err.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => Ok(PeerState::Gone),
            result => result,
        }
    }
}

fn snapshot(gate: &Path, own: &str) -> io::Result<Vec<Peer>> {
    // Retry the entire scan, never a partial snapshot.
    retry_directory(false, || scan_peers(gate, own))
}

#[cfg(all(test, windows))]
mod tests {
    use super::retry_directory;
    use std::io::{self, ErrorKind};

    #[test]
    fn read_retries_delete_pending_errors_but_never_converts_denial_to_disappearance() {
        // Inject Windows errors; delete-pending timing varies across filesystems.
        let mut errors = [5, 32, 303, 3].into_iter();
        let gone = retry_directory(false, || Err::<(), _>(io::Error::from_raw_os_error(errors.next().unwrap())));
        assert_eq!(gone.unwrap_err().kind(), ErrorKind::NotFound);
        assert_eq!(errors.next(), None);

        let mut calls = 0;
        let denied = retry_directory(false, || {
            calls += 1;
            Err::<(), _>(io::Error::from_raw_os_error(5))
        });
        assert!(calls > 1);
        assert_eq!(denied.unwrap_err().kind(), ErrorKind::PermissionDenied);
    }
}

fn scan_peers(gate: &Path, own: &str) -> io::Result<Vec<Peer>> {
    let mut peers = Vec::new();
    for entry in fs::read_dir(gate)? {
        let Ok(id) = entry?.file_name().into_string() else { continue };
        let Some((pid, unique)) = id.split_once('-') else { continue };
        if id == own || unique.is_empty() || pid.starts_with('0') || !pid.bytes().all(|b| b.is_ascii_digit())
            || !unique.bytes().all(|b| b.is_ascii_graphic() && !b.is_ascii_uppercase())
        {
            continue;
        }
        if let Ok(pid) = pid.parse() {
            peers.push(Peer { id, pid });
        }
    }
    Ok(peers)
}

// Unbounded decimal tickets, matching Node's BigInt without another dependency.
#[derive(PartialEq, Eq)]
struct Ticket(String);

impl Ord for Ticket {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.len().cmp(&other.0.len()).then_with(|| self.0.cmp(&other.0))
    }
}

impl PartialOrd for Ticket {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ticket {
    fn zero() -> Self {
        Self("0".into())
    }

    fn parse(name: &str) -> Option<Self> {
        let decimal = name.strip_prefix("t-")?;
        if decimal.is_empty() || !decimal.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let digits = decimal.trim_start_matches('0');
        Some(if digits.is_empty() { Self::zero() } else { Self(digits.into()) })
    }

    fn next(self) -> Self {
        let mut digits = self.0.into_bytes();
        for digit in digits.iter_mut().rev() {
            if *digit != b'9' {
                *digit += 1;
                return Self(String::from_utf8(digits).expect("decimal digits are ASCII"));
            }
            *digit = b'0';
        }
        digits.insert(0, b'1');
        Self(String::from_utf8(digits).expect("decimal digits are ASCII"))
    }
}
