//! Cloud views run in hosts of their own, one per Aether executable.
//!
//! A view is this program started again as the viewer (`aether::compute::attach`). It reads the run registry this window
//! wrote and checks the approval once more, so it has to be the same executable. The shared host cannot promise that: it
//! starts the one it was launched from, for as long as any terminal stays open and across rebuilds, and its
//! `HOST_BUILD_ID` covers only `src/terminal`. So a view asks nothing of it. Open terminals never block a view, and a view
//! never needs them closed.
//!
//! Each host lives in `<base>/views/<name of its executable copy>`, with the lock, `host.json` and idle exit of any other.
//! One left by another build keeps its views: they are listed, reused and closed from here too.

use super::*;
use crate::terminal::host::{lock_name, DISABLE_SHIM_ENV};
use crate::terminal::host_file;
use crate::terminal::sys::InstanceLock;
use std::sync::MutexGuard;

#[cfg(test)]
mod tests;

const FOLDER: &str = "views";
/// The longest a listing waits for one view host: the terminals of every other host are in it too.
const LIST_TIMEOUT: Duration = Duration::from_secs(1);

pub(super) struct Views {
    cfg: ClientConfig,
    sink: EventSink,
    existing_only: bool,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    closed: bool,
    hosts: HashMap<PathBuf, Arc<Inner>>,
    /// Which host runs a terminal: a view host, or `None` for the shared one. Ids are never reused.
    homes: HashMap<String, Option<Arc<Inner>>>,
    /// What each host listed last, for when it is up and does not answer.
    last: HashMap<PathBuf, Vec<SessionInfo>>,
    /// The `host.json` of a host that died without removing it.
    dead: HashMap<PathBuf, HostInfo>,
}

impl Views {
    pub(super) fn new(cfg: ClientConfig, sink: EventSink, existing_only: bool) -> Self {
        Views { cfg, sink, existing_only, state: Mutex::default() }
    }

    /// Opens a view in the host of this executable, started if it is not up.
    pub(super) fn spawn(&self, fields: Value) -> Result<Spawned, TermError> {
        let copy = PathBuf::from(host_copy(&self.cfg.exe).map_err(|_| TermError::unavailable())?);
        let folder = self.root().join(copy.file_stem().ok_or_else(TermError::unavailable)?);
        let host = self.host(&folder).ok_or_else(TermError::disconnected)?;
        for _ in 0..2 {
            match host.connect(self.existing_only)?.call("spawn", fields.clone(), SPAWN_TIMEOUT) {
                Ok(value) => {
                    let view: Spawned = parse(value)?;
                    self.state().homes.insert(view.id.clone(), Some(host.clone()));
                    self.sweep(&folder);
                    return Ok(view);
                }
                Err(CallError::Failed(err)) => return Err(err),
                // The host left between the connection and the request: nothing started.
                Err(CallError::NotSent) => {}
            }
        }
        Err(TermError::disconnected())
    }

    /// The terminals of every view host that is up; `None` when none is. A host that does not answer keeps those it had:
    /// leaving them out would read as views that ended, and an error would hide the terminals of every other host.
    pub(super) fn list(&self) -> Option<Vec<SessionInfo>> {
        let mut views = None;
        for folder in self.folders() {
            let Some(listed) = self.ask(&folder) else { continue };
            let listed = listed.unwrap_or_else(|_| self.state().last.get(&folder).cloned().unwrap_or_default());
            views.get_or_insert_with(Vec::new).extend(listed);
        }
        views
    }

    /// Whether a view host is up, even one that does not answer now.
    pub(super) fn running(&self) -> bool {
        self.folders().iter().any(|folder| self.host(folder).is_some_and(|host| self.up(&host, folder)))
    }

    /// Notes which host runs the terminals of a listing; `None` is the shared one.
    pub(super) fn remember(&self, sessions: &[SessionInfo], host: Option<&Arc<Inner>>) {
        let mut state = self.state();
        for session in sessions {
            state.homes.insert(session.id.clone(), host.cloned());
        }
    }

    /// The view host that runs terminal `id`; `None` when it is the shared host's. The error is of a view host that may
    /// run it and does not answer.
    pub(super) fn home(&self, id: &str) -> Result<Option<Arc<Inner>>, TermError> {
        if let Some(home) = self.known(id) {
            return Ok(home);
        }
        // The first this client hears of it.
        let mut silent = None;
        for folder in self.folders() {
            if let Some(Err(err)) = self.ask(&folder) {
                silent = Some(err);
            }
        }
        match (self.known(id), silent) {
            (Some(home), _) => Ok(home),
            (None, Some(err)) => Err(err),
            // Every view host answered and none runs it. An entry made meanwhile by an opening stays.
            (None, None) => Ok(self.state().homes.entry(id.to_owned()).or_insert(None).clone()),
        }
    }

    pub(super) fn close(&self) {
        let hosts = {
            let mut state = self.state();
            state.closed = true;
            state.homes.clear();
            std::mem::take(&mut state.hosts)
        };
        for host in hosts.values() {
            host.close();
        }
    }

    /// Never held during a request to a host.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn known(&self, id: &str) -> Option<Option<Arc<Inner>>> {
        self.state().homes.get(id).cloned()
    }

    fn root(&self) -> PathBuf {
        self.cfg.base_dir.join(FOLDER)
    }

    fn folders(&self) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(self.root()) else { return Vec::new() };
        entries.flatten().filter(|e| e.file_name().to_string_lossy().starts_with(HOST_COPY)).map(|e| e.path()).collect()
    }

    /// The link to the host of `folder`; `None` once this client closed. Only `spawn` starts that host.
    fn host(&self, folder: &Path) -> Option<Arc<Inner>> {
        let mut state = self.state();
        if state.closed {
            return None;
        }
        let host = state.hosts.entry(folder.to_owned()).or_insert_with(|| {
            let mut cfg = ClientConfig { base_dir: folder.to_owned(), ..self.cfg.clone() };
            // It only runs the viewer: there is no agent's shell to give the build shims to.
            cfg.host_env.push((DISABLE_SHIM_ENV.into(), "1".into()));
            Inner::new(cfg, self.sink.clone(), true)
        });
        Some(host.clone())
    }

    /// What the host of `folder` runs. `None`: no host is there. The error: one is, and it does not answer.
    fn ask(&self, folder: &Path) -> Option<Result<Vec<SessionInfo>, TermError>> {
        let host = self.host(folder)?;
        let reply = self.up(&host, folder)
            .then(|| host.request("list", json!({}), LIST_TIMEOUT).and_then(parse::<Vec<SessionInfo>>));
        match reply {
            Some(Ok(sessions)) => {
                self.remember(&sessions, Some(&host));
                self.state().last.insert(folder.to_owned(), sessions.clone());
                Some(Ok(sessions))
            }
            Some(Err(err)) if err.link_interrupted() && self.up(&host, folder) => Some(Err(err)),
            // Nobody there, it ended meanwhile, or it speaks a protocol only the Aether that started it understands.
            _ => {
                self.state().last.remove(folder);
                None
            }
        }
    }

    fn up(&self, host: &Inner, folder: &Path) -> bool {
        host.live_conn().is_some() || self.alive(folder)
    }

    /// Whether a host runs in `folder`. It holds the instance lock for as long as it lives, so the `host.json` of one that
    /// crashed is told apart at once instead of costing every listing a connection attempt.
    fn alive(&self, folder: &Path) -> bool {
        let Some(info) = protocol::read_host_info(&host_file(folder)) else { return false };
        if self.state().dead.get(folder) == Some(&info) {
            return false;
        }
        // A statement of its own: a free lock taken by this look is released before anything else happens.
        let held = matches!(InstanceLock::acquire(&lock_name(folder)), Ok(None));
        // The lock belongs to a login session: a host started from another one still answers.
        if held || probe_host(&info) {
            return true;
        }
        self.state().dead.insert(folder.to_owned(), info);
        false
    }

    /// Removes the folders of other executables whose host is gone: each one keeps a whole copy of its executable. The
    /// lock is held meanwhile, so no host starts in a folder that is being removed.
    fn sweep(&self, keep: &Path) {
        for folder in self.folders() {
            if folder == keep || self.alive(&folder) {
                continue;
            }
            if let Ok(Some(_held)) = InstanceLock::acquire(&lock_name(&folder)) {
                let _ = std::fs::remove_dir_all(&folder);
            }
        }
    }
}
