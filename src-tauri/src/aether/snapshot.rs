//! Owned background discovery. The turn only clones the last bounded publication.
use super::*;
use crate::persistence::missions::StageUpdates;
use crate::terminal::protocol::{ProgramInfo, SessionInfo};
use std::sync::Condvar;
use std::thread::JoinHandle;
use std::time::Instant;

const REFRESH: Duration = Duration::from_secs(2);
const STALE: Duration = Duration::from_secs(6);
const MAX_HOST: usize = 64;
const MAX_LINKS: usize = 512;

#[derive(Clone, Default)]
pub(super) struct Data {
    pub terminals: Vec<SessionInfo>,
    pub waits: Vec<live_wait::Signal>,
    pub programs: Vec<ProgramInfo>,
    pub links: Vec<(String, String)>,
    pub digests: Vec<AgentDigestRow>,
    pub digests_observed: Option<(u64, Instant)>,
    pub digests_failed: bool,
    pub host_observed: Option<(u64, Instant)>,
    pub links_observed: Option<(u64, Instant)>,
    pub host_failed: bool,
    pub links_failed: bool,
}

impl Data {
    pub(super) fn current_waits(&self) -> &[live_wait::Signal] {
        if self.fresh_host_age().is_some() { &self.waits } else { &[] }
    }

    pub(super) fn fresh_host_age(&self) -> Option<Duration> {
        let age = self.host_observed?.1.elapsed();
        (!self.host_failed && age <= STALE).then_some(age)
    }

    fn describe(name: &str, observed: Option<(u64, Instant)>, failed: bool) -> String {
        match observed {
            None if failed => format!("{name}: unavailable; sin datos"),
            None => format!("{name}: warming; sin datos"),
            // Fresh labels stay timestamp-free so 2s background polls never bust prompt KV caches.
            Some((_, age)) if !failed && age.elapsed() <= STALE => format!("{name}: fresh"),
            Some((at, _)) => format!(
                "{name}: stale (observed at {at} ms{})",
                if failed { "; refresh unavailable" } else { "" }
            ),
        }
    }
    pub fn label(&self) -> String {
        format!("## Background discovery (not live; missing is not absence)\n{}\n{}\n{}\n\n",
            Self::describe("Host", self.host_observed, self.host_failed),
            Self::describe("Session links", self.links_observed, self.links_failed),
            Self::describe("Derived evidence", self.digests_observed, self.digests_failed))
    }
}

fn bound_host(terminals: &mut Vec<SessionInfo>, programs: &mut Vec<ProgramInfo>) {
    terminals.truncate(MAX_HOST);
    programs.truncate(MAX_HOST);
    // Reject oversized fields instead of truncating target IDs or paths into different targets.
    terminals.retain(|t| t.id.len() <= 200 && t.program.len() <= 200 && t.title.len() <= 1024 && t.cwd.len() <= 2048 && t.linked_session_id.as_ref().map_or(true, |s| s.len() <= 200));
    for t in terminals {
        t.agents.truncate(24);
        t.agents.retain(|a| a.agent.len() <= 200 && a.cwd.len() <= 2048 && a.run_id.as_ref().map_or(true, |s| s.len() <= 200) && a.session_id.as_ref().map_or(true, |s| s.len() <= 200));
    }
    programs.retain(|p| p.id.len() <= 200 && p.label.len() <= 1024);
}

struct Shared {
    data: Mutex<Data>, control: Mutex<(bool, u64)>, wake: Condvar,
    screens: std::sync::atomic::AtomicBool,
    /// Newest refresh generation whose pass, started after that request, has published everything.
    #[cfg(test)]
    completed: std::sync::atomic::AtomicU64,
}
pub(super) struct Snapshot { shared: Arc<Shared>, thread: Option<JoinHandle<()>>, pub(super) stages: StageUpdates }

impl Snapshot {
    pub fn new(assistant: Arc<Assistant>, roots: Arc<Mutex<Option<Vec<PathBuf>>>>) -> Self {
        let shared = Arc::new(Shared { data: Mutex::new(Data::default()), control: Mutex::new((false, 0)), wake: Condvar::new(), screens: Default::default(),
            #[cfg(test)] completed: Default::default() });
        let state = shared.clone();
        let stages = StageUpdates::default();
        let updates = stages.clone();
        let thread = std::thread::spawn(move || {
            let mut reader = live_wait::Reader::default();
            loop {
                let generation = state.control.lock().unwrap_or_else(|e| e.into_inner()).1;
                // Host calls and disk traversal never hold either shared lock.
                let host = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let term = assistant.terminals().ok_or(())?;
                    let (mut terminals, connected) = term.list_observed().map_err(|_| ())?;
                    let mut programs = term.programs().map_err(|_| ())?;
                    bound_host(&mut terminals, &mut programs);
                    Ok::<_, ()>((term, terminals, programs, connected))
                })).unwrap_or(Err(()));
                let sample = {
                    let mut data = state.data.lock().unwrap_or_else(|e| e.into_inner());
                    match host {
                        Ok((_, _, programs, Some(false))) => {
                            // The launch catalog is local. Only a responding host can
                            // replace the last roster, including with a real empty one.
                            data.programs = programs;
                            data.host_failed = true;
                            None
                        }
                        Ok((term, terminals, programs, _)) => {
                            data.waits.retain(|w| terminals.iter().any(|s| w.matches(s)));
                            data.terminals = terminals;
                            data.programs = programs;
                            data.host_observed = Some((crate::collector::now_ms(), Instant::now()));
                            data.host_failed = false;
                            state.screens.load(std::sync::atomic::Ordering::Relaxed).then(|| (term, data.terminals.clone()))
                        }
                        Err(()) => { data.host_failed = true; None }
                    }
                };
                // Publish host health first. Screen calls never hold the lock
                // and a failed probe cannot mark discovery itself unavailable.
                if let Some((term, terminals)) = sample {
                    let waits = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        reader.read(&assistant, term.as_ref(), &terminals)
                    })).unwrap_or_default();
                    state.data.lock().unwrap_or_else(|e| e.into_inner()).waits = waits;
                } else {
                    reader = live_wait::Reader::default();
                    state.data.lock().unwrap_or_else(|e| e.into_inner()).waits.clear();
                }
                let links = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let roots = roots.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    let store = match roots { Some(r) => crate::pi_transcript::TranscriptStore::new(r), None => crate::pi_transcript::TranscriptStore::default_roots() };
                    store.list().map(|sessions| sessions.into_iter().filter_map(|s| s.parent_session_id.map(|p| (s.id, p)))
                        .filter(|(id, parent)| id.len() <= 160 && parent.len() <= 160 && !id.chars().any(char::is_control) && !parent.chars().any(char::is_control))
                        .take(MAX_LINKS).collect::<Vec<_>>())
                })).unwrap_or_else(|_| Err("discovery failed".into()));
                {
                    let mut data = state.data.lock().unwrap_or_else(|e| e.into_inner());
                    match links {
                        Ok(links) => { data.links = links; data.links_observed = Some((crate::collector::now_ms(), Instant::now())); data.links_failed = false; }
                        Err(_) => data.links_failed = true,
                    }
                }
                let digests = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    assistant.memory().ok_or_else(|| "unavailable".to_owned())?.agent_digest_status(DigestFilter::all(), 100)
                })).unwrap_or_else(|_| Err("unavailable".into()));
                {
                    let mut data = state.data.lock().unwrap_or_else(|e| e.into_inner());
                    match digests {
                        Ok(rows) => { data.digests = rows; data.digests_observed = Some((crate::collector::now_ms(), Instant::now())); data.digests_failed = false; }
                        Err(_) => data.digests_failed = true,
                    }
                }
                if let Some(memory) = assistant.memory() { updates.flush(&memory); }
                // Non-blocking prewarm of disk/store session-id cache so cold 40-char git SHA walks drop to 0 ms.
                #[cfg(not(test))]
                super::known_sessions::prewarm_store_session_ids();
                #[cfg(test)]
                state.completed.fetch_max(generation, std::sync::atomic::Ordering::SeqCst);
                let control = state.control.lock().unwrap_or_else(|e| e.into_inner());
                if control.0 { break; }
                if control.1 == generation {
                    let (control, _) = state.wake.wait_timeout_while(control, REFRESH, |c| !c.0 && c.1 == generation).unwrap_or_else(|e| e.into_inner());
                    if control.0 { break; }
                }
            }
            // Drop joins this worker. Don't lose a change made during its last sleep.
            if let Some(memory) = assistant.memory() { updates.flush(&memory); }
        });
        Self { shared, thread: Some(thread), stages }
    }
    #[cfg(test)]
    pub fn fixed_for_test(data: Data) -> Self {
        Self { shared: Arc::new(Shared { data: Mutex::new(data), control: Mutex::new((true, 0)), wake: Condvar::new(), screens: Default::default(), completed: Default::default() }), thread: None, stages: StageUpdates::default() }
    }
    pub(super) fn observe_screens(&self) { self.shared.screens.store(true, std::sync::atomic::Ordering::Relaxed); }
    pub(super) fn waits(&self) -> Vec<live_wait::Signal> {
        self.shared.data.lock().unwrap_or_else(|e| e.into_inner()).current_waits().to_vec()
    }
    pub fn get(&self) -> Data { self.shared.data.lock().unwrap_or_else(|e| e.into_inner()).clone() }
    #[cfg(test)]
    pub fn set_for_test(&self, data: Data) { *self.shared.data.lock().unwrap_or_else(|e| e.into_inner()) = data; }
    /// Waits for a full pass (host, links and digests) that started after this call, and stops the refresher, so that what the
    /// snapshot holds stays as it is: a fixture written before the call is in it, one written afterwards is read by the tools and
    /// never by the world of the first turn, and no timed pass can overwrite what a test sets. `false` when no pass came in time.
    #[cfg(test)]
    pub fn settle_and_freeze_for_test(&self, timeout: Duration) -> bool {
        let wanted = {
            let mut control = self.shared.control.lock().unwrap_or_else(|e| e.into_inner());
            control.1 += 1;
            self.shared.wake.notify_all();
            control.1
        };
        let start = Instant::now();
        while if self.thread.is_some() { self.shared.completed.load(std::sync::atomic::Ordering::SeqCst) < wanted } else { self.get().digests_observed.is_none() } {
            if start.elapsed() >= timeout { return false; }
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut control = self.shared.control.lock().unwrap_or_else(|e| e.into_inner());
        control.0 = true;
        self.shared.wake.notify_all();
        true
    }
    #[cfg(test)]
    pub fn refresh(&self) {
        let mut control = self.shared.control.lock().unwrap_or_else(|e| e.into_inner());
        control.1 += 1;
        self.shared.wake.notify_all();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_data_has_count_and_field_bounds_without_rewriting_targets() {
        let terminal = SessionInfo { id: "valid".into(), program: "shell".into(), title: String::new(), cwd: "C:/work".into(), linked_session_id: None, started_ms: 1, alive: true, exit_code: None, idle_ms: None, agents: vec![] };
        let program = ProgramInfo { id: "ok".into(), label: "ok".into(), available: true, can_resume: true };
        let mut terminals = vec![terminal; MAX_HOST + 20];
        terminals[0].id = "x".repeat(201);
        let mut programs = vec![program; MAX_HOST + 20];
        programs[0].label = "x".repeat(1025);
        bound_host(&mut terminals, &mut programs);
        assert_eq!(terminals.len(), MAX_HOST - 1);
        assert!(terminals.iter().all(|t| t.id == "valid"));
        assert_eq!(programs.len(), MAX_HOST - 1);
        assert!(programs.iter().all(|p| p.label == "ok"));
    }

    #[test]
    fn fresh_snapshot_labels_are_timestamp_free_while_stale_keeps_observed_ms() {
        let now = Instant::now();
        let a = Data {
            host_observed: Some((1_000, now)),
            links_observed: Some((2_000, now)),
            digests_observed: Some((3_000, now)),
            ..Default::default()
        };
        let b = Data {
            host_observed: Some((99_000, now)),
            links_observed: Some((99_500, now)),
            digests_observed: Some((99_900, now)),
            ..Default::default()
        };
        assert_eq!(a.label(), b.label(), "fresh labels must stay byte-identical across polls");
        assert!(a.label().contains("Host: fresh\n") && !a.label().contains("observed at"), "{}", a.label());

        let old = now.checked_sub(STALE + Duration::from_secs(2)).unwrap_or(now);
        let stale = Data {
            host_observed: Some((123, now)),
            host_failed: true,
            digests_observed: Some((456, old)),
            ..Default::default()
        };
        let rendered = stale.label();
        assert!(rendered.contains("Host: stale (observed at 123 ms; refresh unavailable)"), "{rendered}");
        assert!(rendered.contains("Session links: warming; sin datos"), "{rendered}");
        if old < now {
            assert!(rendered.contains("Derived evidence: stale (observed at 456 ms)"), "{rendered}");
        }
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        let mut control = self.shared.control.lock().unwrap_or_else(|e| e.into_inner());
        control.0 = true;
        self.shared.wake.notify_all();
        drop(control);
        if let Some(thread) = self.thread.take() { let _ = thread.join(); }
    }
}
