//! Owned, bounded Git observation lane; no Git or filesystem access on the turn path.
pub(super) mod adapter;
use super::*;
use std::sync::Condvar;
use std::thread::JoinHandle;
use std::time::Instant;

const REFRESH: Duration = Duration::from_secs(2);
const STALE: Duration = Duration::from_secs(10);
const MAX_PROJECTS: usize = 16;

#[derive(Clone)]
struct Observation {
    key: String,
    requires_root: bool,
    facts: Option<adapter::Facts>,
    observed_at: u64,
    observed: Instant,
    #[cfg(test)]
    fixture_source_generation: u64,
}

struct Shared {
    data: Mutex<Vec<Observation>>,
    root_limit: AtomicBool,
    #[cfg(test)]
    fixture_source: Mutex<(u64, Option<adapter::TestSource>)>,
    stop: Mutex<bool>,
    wake: Condvar,
}

pub(super) struct ProjectState {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

#[derive(serde::Serialize)]
pub(super) struct CachedGitObservation {
    observed_at_ms: u64,
    observed_change_entries: usize,
    status_limited: bool,
}

fn candidates(assistant: &Assistant) -> (Vec<String>, bool) {
    let mut entries = assistant.roots();
    entries.extend(assistant.events().into_iter().filter_map(|e| e.project));
    entries.retain(|p| !p.is_empty() && p.len() <= 2048 && !p.chars().any(char::is_control));
    // Tests must not prewarm the user's default root; fixtures are confined to task-owned trees.
    #[cfg(test)]
    {
        let temporary = std::env::temp_dir();
        let fixtures = std::env::current_dir().unwrap_or_default().join(".tmp");
        entries.retain(|p| { let path = std::path::Path::new(p); path.starts_with(&temporary) || path.starts_with(&fixtures) });
    }
    entries.sort();
    entries.dedup();
    let truncated = entries.len() > MAX_PROJECTS;
    entries.truncate(MAX_PROJECTS);
    (entries, truncated)
}

/// Git for Windows accepts a local DOS path rather than Rust's extended-length prefix.
fn git_path(path: &std::path::Path) -> PathBuf {
    #[cfg(windows)]
    {
        let raw = path.to_string_lossy();
        if let Some(local) = raw.strip_prefix(r"\\?\").filter(|s| s.as_bytes().get(1) == Some(&b':')) {
            return PathBuf::from(local);
        }
    }
    path.to_path_buf()
}

/// Hold existing components against replacement on Windows without creating anything.
#[cfg(windows)]
pub(super) fn pin_existing_path(path: &std::path::Path) -> Option<Vec<std::fs::File>> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    let plain_dir = |path: &std::path::Path| {
        std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink() && m.file_attributes() & 0x400 == 0)
    };
    let mut handles = Vec::new();
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component.as_os_str());
        if !current.has_root() { continue; }
        if !plain_dir(&current) { return None; }
        for flags in [0x0220_0000, 0x0200_0000] {
            handles.push(std::fs::OpenOptions::new().access_mode(0x8000_0000).share_mode(1 | 2).custom_flags(flags).open(&current).ok()?);
            if !plain_dir(&current) { return None; }
        }
    }
    Some(handles)
}

// The existing portable contract is canonical/authorization revalidation, not a rename lock.
#[cfg(not(windows))]
pub(super) fn pin_existing_path(_path: &std::path::Path) -> Option<Vec<std::fs::File>> { Some(Vec::new()) }

impl ProjectState {
    pub fn new(assistant: Arc<Assistant>, _runner: Arc<dyn Runner>) -> Self {
        let shared = Arc::new(Shared { data: Mutex::new(Vec::new()), root_limit: AtomicBool::new(false), #[cfg(test)] fixture_source: Mutex::new((0, None)), stop: Mutex::new(false), wake: Condvar::new() });
        let state = shared.clone();
        let worker = std::thread::spawn(move || {
            let mut root_history = std::collections::HashSet::new();
            loop {
            let (entries, truncated) = candidates(&assistant);
            if truncated { state.root_limit.store(true, Ordering::SeqCst); }
            let access = projects::Access { roots: assistant.roots(), seen: entries.clone() };
            for key in entries {
                if *state.stop.lock().unwrap_or_else(|e| e.into_inner()) { break; }
                // Never forget a revoked root, but fail closed rather than grow without bound.
                if access.roots.contains(&key) && !root_history.contains(&key) {
                    if root_history.len() >= MAX_PROJECTS { state.root_limit.store(true, Ordering::SeqCst); continue; }
                    root_history.insert(key.clone());
                }
                let requires_root = root_history.contains(&key);
                if requires_root && !access.roots.contains(&key) { continue; }
                #[cfg(test)]
                let (fixture_generation, fixture_source) = state.fixture_source.lock().unwrap_or_else(|e| e.into_inner()).clone();
                // Neither filesystem nor subprocess work holds a cache lock.
                let facts = projects::guarded(&key, &access, false).ok().and_then(|first| {
                    #[cfg(test)]
                    if std::path::Path::new(&key).join(".git/AETHER_TEST_GATE").is_file() {
                        let _ = _runner.run("aether-test-gate", &[], std::path::Path::new(&key));
                    }
                    // Pin, then recheck after any wait and before using the path. Do not
                    // reinterpret a replacement as the project originally approved.
                    let _pins = pin_existing_path(&std::path::Path::new(&key).join(".git"))?;
                    let current = projects::guarded(&key, &access, false).ok()?;
                    if first != current { return None; }
                    let path = git_path(&current);
                    #[cfg(test)]
                    let facts = adapter::observe_with_fixture_source(&path, fixture_source.as_ref(), _runner.as_ref())?;
                    #[cfg(not(test))]
                    let facts = adapter::observe(&path)?;
                    let fresh_roots = assistant.roots();
                    if requires_root && !fresh_roots.contains(&key) { return None; }
                    let fresh = projects::Access { roots: fresh_roots, seen: candidates(&assistant).0 };
                    (projects::guarded(&key, &fresh, false).ok()? == first).then_some(facts)
                });
                let observation = Observation { key: key.clone(), requires_root, facts, observed_at: crate::collector::now_ms(), observed: Instant::now(), #[cfg(test)] fixture_source_generation: fixture_generation };
                let mut data = state.data.lock().unwrap_or_else(|e| e.into_inner());
                data.retain(|row| row.key != key);
                data.push(observation);
                if data.len() > MAX_PROJECTS { data.remove(0); }
            }
            let stop = state.stop.lock().unwrap_or_else(|e| e.into_inner());
            if *stop { break; }
            let (stop, _) = state.wake.wait_timeout(stop, REFRESH).unwrap_or_else(|e| e.into_inner());
            if *stop { break; }
            }
        });
        Self { shared, worker: Some(worker) }
    }

    /// Per-instance synthetic configuration input; never mutates process environment.
    #[cfg(test)]
    pub fn set_fixture_source_for_test(&self, path: PathBuf) -> u64 {
        assert!(path.starts_with(std::env::temp_dir()) && !path.components().any(|c| matches!(c, std::path::Component::ParentDir)), "fixture config must be inside test temp");
        let mut source = self.shared.fixture_source.lock().unwrap_or_else(|e| e.into_inner());
        source.0 += 1;
        source.1 = Some(adapter::TestSource::File(path));
        let generation = source.0;
        self.shared.wake.notify_all();
        generation
    }

    #[cfg(test)]
    pub fn set_discovery_origins_for_test(&self, origins: adapter::DiscoveryOrigins) -> u64 {
        for path in [&origins.home, &origins.xdg, &origins.system_config, &origins.system_attributes] {
            assert!(path.starts_with(std::env::temp_dir()) && !path.components().any(|c| matches!(c, std::path::Component::ParentDir)), "fixture origins must be inside test temp");
        }
        let mut source = self.shared.fixture_source.lock().unwrap_or_else(|e| e.into_inner());
        source.0 += 1;
        source.1 = Some(adapter::TestSource::Discovery(origins));
        let generation = source.0;
        self.shared.wake.notify_all();
        generation
    }

    #[cfg(test)]
    pub fn wait_for_fixture_source(&self, key: &str, generation: u64, limit: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < limit {
            if self.shared.data.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|r| r.key == key && r.fixture_source_generation >= generation) { return true; }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[cfg(test)]
    pub fn wait_for_root(&self, key: &str, limit: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < limit {
            if self.shared.data.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|r| r.key == key && r.requires_root && r.facts.is_some()) { return true; }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// Seed a synthetic cache row for chat projection tests, without invoking the observer.
    #[cfg(test)]
    pub fn seed_observation_for_test(&self, key: &str, requires_root: bool) {
        let mut data = self.shared.data.lock().unwrap_or_else(|e| e.into_inner());
        data.retain(|r| r.key != key);
        data.push(Observation {
            key: key.into(), requires_root,
            facts: Some(adapter::Facts {
                branch: "fixture-branch".into(), commit: "fixture initial commit".into(),
                changes: [" M verified.txt", "?? new.txt", "?? notes.md"].map(String::from).to_vec(),
                limited: true, reasons: vec!["fixture limitation"],
            }),
            observed_at: crate::collector::now_ms(), observed: Instant::now(), fixture_source_generation: 0,
        });
    }

    /// Test clock seam: keeps the observation and exercises the public stale projection.
    #[cfg(test)]
    pub fn age_observation_for_test(&self, key: &str, age: Duration) -> bool {
        let mut data = self.shared.data.lock().unwrap_or_else(|e| e.into_inner());
        let Some(row) = data.iter_mut().find(|r| r.key == key && r.facts.is_some()) else { return false; };
        let Some(observed) = Instant::now().checked_sub(age) else { return false; };
        row.observed = observed;
        true
    }

    #[cfg(test)]
    pub fn observation_token_for_test(&self, key: &str) -> Option<Instant> {
        self.shared.data.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|r| r.key == key).map(|r| r.observed)
    }

    #[cfg(test)]
    pub fn wait_for_new_observation(&self, key: &str, previous: Instant, limit: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < limit {
            if self.shared.data.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|r| r.key == key && r.observed > previous) { return true; }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[cfg(test)]
    pub fn wait_for_observation(&self, key: &str, limit: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < limit {
            if self.shared.data.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|r| r.key == key) { return true; }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[cfg(test)]
    pub fn wait_for_commit(&self, key: &str, commit: &str, limit: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < limit {
            if self.shared.data.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|r| r.key == key && r.facts.as_ref().is_some_and(|f| f.commit.contains(commit))) { return true; }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[cfg(test)]
    pub fn wait_for_facts(&self, key: &str, limit: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < limit {
            if self.shared.data.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|r| r.key == key && r.facts.is_some()) { return true; }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// Only the exact selected key, backed by a currently saved root and a fresh rooted capture.
    /// Normalization is for detecting ambiguous permissions, never for selecting a cache row.
    pub(super) fn cached_git_observation(&self, key: &str, saved_roots: &[String]) -> Option<CachedGitObservation> {
        let normalized = crate::assistant::norm(key);
        let mut roots = saved_roots.iter().filter(|root| crate::assistant::norm(root) == normalized);
        if roots.next()?.as_str() != key || roots.next().is_some() { return None; }
        let data = self.shared.data.lock().unwrap_or_else(|e| e.into_inner());
        let row = data.iter().find(|row| row.key == key && row.requires_root && row.observed.elapsed() <= STALE)?;
        let facts = row.facts.as_ref()?;
        Some(CachedGitObservation {
            observed_at_ms: row.observed_at,
            observed_change_entries: facts.changes.len(),
            status_limited: facts.limited,
        })
    }

    pub(super) fn context(&self, user: &str, roots: &[String], events: &[crate::model::AgentEvent], scope: &ambient::Ambient) -> String {
        if scope.minimal() {
            return String::new();
        }
        let mut permitted = roots.to_vec();
        let mut seen_projects: std::collections::HashSet<&str> = roots.iter().map(String::as_str).collect();
        for project in events.iter().filter_map(|e| e.project.as_deref()) {
            if seen_projects.insert(project) { permitted.push(project.to_owned()); }
        }
        let words: std::collections::HashSet<String> = user.to_lowercase()
            .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_' && c != '.')
            .filter(|s| !s.is_empty()).map(str::to_owned).collect();
        let matches: Vec<&String> = permitted.iter().filter(|p| words.contains(&crate::assistant::base_name(p).to_lowercase())).collect();
        // One folder that arrives spelled two ways (case, slashes, a trailing slash) is one project: keep its first
        // spelling, a saved root before an event's (odd/tasks/aether-self-sufficient.md S5).
        let mut unique: Vec<&String> = Vec::new();
        for path in matches { if !unique.iter().any(|u| crate::assistant::norm(u) == crate::assistant::norm(path)) { unique.push(path); } }
        if unique.is_empty() {
            if let Some(focused) = scope.focused_projects().filter(|p| p.len() == 1) {
                let target = focused.iter().next().unwrap();
                for path in &permitted {
                    if crate::assistant::norm(path) == *target
                        && !unique.iter().any(|u| crate::assistant::norm(u) == *target)
                    {
                        unique.push(path);
                    }
                }
            }
        }
        if unique.len() != 1 {
            return "\n## Background Git\nProyecto no identificado o ambiguo; sin datos Git seleccionados.\n".into();
        }
        let key = unique[0];
        let data = self.shared.data.lock().unwrap_or_else(|e| e.into_inner());
        let Some(row) = data.iter().find(|r| &r.key == key) else {
            if self.shared.root_limit.load(Ordering::SeqCst) {
                return "\n## Background Git\nUnavailable: límite de proyectos; sin datos Git.\n".into();
            }
            return "\n## Background Git\nWarming; sin datos Git observados.\n".into();
        };
        if row.requires_root && !roots.contains(&row.key) {
            return "\n## Background Git\nRaíz revocada; sin datos Git.\n".into();
        }
        let age = if row.observed.elapsed() > STALE { "stale" } else { "fresh" };
        match &row.facts {
            None => format!("\n## Background Git\n{age}; observed at {} ms; unavailable or not a repository; sin datos.\n", row.observed_at),
            Some(facts) => format!("\n## Background Git (untrusted; not live)\n{age}; observed at {} ms\nbranch: {}\nlast commit: {}\n{}: {}\nstatus limited: {}; reasons: {}; submodule status is not inspected\n", row.observed_at, facts.branch, facts.commit,
                if facts.limited { "possible changes (status coverage unknown; unsupported normalization or omitted data)" } else { "changes under observed normalization" },
                serde_json::to_string(&facts.changes).unwrap_or_default(), facts.limited,
                if facts.reasons.is_empty() { "none".to_owned() } else { facts.reasons.join(", ") }),
        }
    }
}

impl Drop for ProjectState {
    fn drop(&mut self) {
        *self.shared.stop.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.shared.wake.notify_all();
        if let Some(worker) = self.worker.take() { let _ = worker.join(); }
    }
}
