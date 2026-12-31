//! The guest list of the user's own words (odd/tasks/aether-mcp-native.md, S12). `assistant::redact` masks any long
//! hash-like token, so a session id the user typed reached the model as `[redacted]`. The user's question and the user
//! turns of the history let through a token that is EXACTLY the id of a session a local store knows (or `source:id`).
//! Never by prefix or suffix, never by shape alone, never a hidden agent, never a known credential format (that check
//! stays in `assistant`). Ids compare ASCII case-insensitively (hex UUIDs are written either way).
use super::*;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The sources a `source:id` token may name (the labels World and the tools print).
const SOURCES: [&str; 6] = ["pi", "claude", "codex", "agy", "opencode", "gentle-shell"];
/// Pages of 50 a native listing is read for, per source. Its store is feed-scoped, so the pages share ONE walk of the tree.
const NATIVE_PAGES: usize = 40;
/// The whole lookup's wall-clock cap: a source that has not answered by then adds nothing (its ids stay masked).
const BUILD_CAP: Duration = Duration::from_secs(2);
/// Short TTL for the disk/store session-id index so repeated turns (or git SHAs in history) skip the 5-thread walk.
const STORE_CACHE_TTL: Duration = Duration::from_secs(30);
/// Refresh threshold for background prewarming (slightly shorter than `STORE_CACHE_TTL`).
const PREWARM_REFRESH_AFTER: Duration = Duration::from_secs(25);
/// Shorter TTL when one or more sources timed out at `BUILD_CAP`, avoiding repeated 2s stalls while recovering sooner.
const STORE_PARTIAL_TTL: Duration = Duration::from_secs(10);
/// Bound on distinct root/config entries retained in the process-wide index cache.
const STORE_CACHE_CAP: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct StoreCacheKey {
    roots: Vec<PathBuf>,
    retained_tag: usize,
    #[cfg(test)]
    roots_stamp: Vec<(Option<std::time::SystemTime>, usize)>,
}

struct StoreCacheEntry {
    key: StoreCacheKey,
    built_at: Instant,
    ttl: Duration,
    ids: Arc<HashSet<String>>,
}

#[derive(Default)]
struct StoreIndexCache {
    entries: Vec<StoreCacheEntry>,
}

impl StoreIndexCache {
    fn get_at(&self, key: &StoreCacheKey, now: Instant) -> Option<Arc<HashSet<String>>> {
        self.entries.iter().find_map(|entry| {
            (entry.key == *key && now.saturating_duration_since(entry.built_at) < entry.ttl)
                .then(|| Arc::clone(&entry.ids))
        })
    }

    fn is_warm_within(&self, key: &StoreCacheKey, now: Instant, max_age: Duration) -> bool {
        self.entries.iter().any(|entry| {
            entry.key == *key
                && now.saturating_duration_since(entry.built_at) < max_age.min(entry.ttl)
        })
    }

    fn put_at(&mut self, key: StoreCacheKey, ids: Arc<HashSet<String>>, now: Instant, ttl: Duration) {
        self.entries.retain(|entry| {
            entry.key != key && now.saturating_duration_since(entry.built_at) < entry.ttl
        });
        if self.entries.len() >= STORE_CACHE_CAP {
            if let Some((oldest_idx, _)) = self.entries.iter().enumerate().min_by_key(|(_, e)| e.built_at) {
                self.entries.remove(oldest_idx);
            }
        }
        self.entries.push(StoreCacheEntry { key, built_at: now, ttl, ids });
    }
}

fn store_cache() -> &'static Mutex<StoreIndexCache> {
    static CACHE: OnceLock<Mutex<StoreIndexCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(StoreIndexCache::default()))
}

fn default_store_roots() -> Vec<PathBuf> {
    let mut roots = crate::pi_watcher::default_roots();
    roots.push(crate::tailer::claude_projects_dir());
    roots.extend(crate::codex_watcher::default_roots());
    roots.extend(crate::agy_watcher::default_roots());
    roots
}

#[cfg_attr(test, allow(dead_code))]
fn default_store_jobs() -> Vec<Job> {
    let mut jobs: Vec<Job> = Vec::new();
    let pi = crate::pi_transcript::TranscriptStore::default_roots();
    jobs.push(Box::new(move || pi.list().map(|s| s.into_iter().map(|s| s.id).collect()).unwrap_or_default()));
    for source in ["claude", "codex", "agy"] {
        let native = crate::native_transcript::NativeTranscriptStore::default_roots().feed_scoped();
        jobs.push(Box::new(move || listed(|cursor| native.list(source, cursor, 50), NATIVE_PAGES)));
    }
    let opencode = crate::opencode_transcript::OpenCodeTranscriptStore::default();
    jobs.push(Box::new(move || listed(|cursor| opencode.list(cursor, 50), 1)));
    jobs
}

/// Non-blocking background prewarm of the default disk/store session-id cache.
/// Called from `Snapshot`'s background worker so Turn 1 never pays a cold 2s walk on 40-char git SHAs.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn prewarm_store_session_ids() {
    static PREWARMING: AtomicBool = AtomicBool::new(false);
    let key = StoreCacheKey {
        roots: default_store_roots(),
        retained_tag: 0,
        #[cfg(test)]
        roots_stamp: Vec::new(),
    };
    {
        let guard = store_cache().lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_warm_within(&key, Instant::now(), PREWARM_REFRESH_AFTER) {
            return;
        }
    }
    if PREWARMING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("aether-known-sessions-prewarm".into())
        .spawn(move || {
            struct Reset<'a>(&'a AtomicBool);
            impl Drop for Reset<'_> {
                fn drop(&mut self) {
                    self.0.store(false, Ordering::Release);
                }
            }
            let _reset = Reset(&PREWARMING);
            let never_stop = AtomicBool::new(false);
            let (raw, complete) = gather_with_status(default_store_jobs(), BUILD_CAP, &never_stop);
            let normalized: Arc<HashSet<String>> = Arc::new(raw.into_iter().map(|id| normalize_id(&id)).collect());
            let ttl = if complete { STORE_CACHE_TTL } else { STORE_PARTIAL_TTL };
            let mut guard = store_cache().lock().unwrap_or_else(|e| e.into_inner());
            guard.put_at(key, normalized, Instant::now(), ttl);
        });
    if spawned.is_err() {
        PREWARMING.store(false, Ordering::Release);
    }
}

#[cfg(test)]
fn test_roots_stamp(roots: &[PathBuf]) -> Vec<(Option<std::time::SystemTime>, usize)> {
    let mut stamp = Vec::with_capacity(roots.len() * 4);
    for root in roots {
        for dir in [root.clone(), root.join("native-claude"), root.join("native-codex"), root.join("native-agy")] {
            let mtime = std::fs::metadata(&dir).ok().and_then(|m| m.modified().ok());
            let count = std::fs::read_dir(&dir).map(|rd| rd.count()).unwrap_or(0);
            stamp.push((mtime, count));
        }
    }
    stamp
}

fn normalize_id(id: &str) -> String {
    id.rsplit(':').next().unwrap_or(id).to_ascii_lowercase()
}

/// The ids a turn may let through, looked up once and only if some token of the text could be one.
pub(super) struct Guests<'a> {
    live: Option<Box<dyn Fn() -> HashSet<String> + 'a>>,
    live_ids: std::cell::OnceCell<HashSet<String>>,
    load: Option<Box<dyn Fn() -> HashSet<String> + 'a>>,
    ids: std::cell::OnceCell<HashSet<String>>,
}

impl<'a> Guests<'a> {
    /// No guests: every token redacts as it always did.
    pub(super) fn none() -> Self {
        Self { live: None, live_ids: Default::default(), load: None, ids: Default::default() }
    }

    /// Guests the first candidate asks for (`load` runs at most once, whatever the number of prompts of the turn).
    pub(super) fn lazy(load: impl Fn() -> HashSet<String> + 'a) -> Self {
        Self { live: None, live_ids: Default::default(), load: Some(Box::new(load)), ids: Default::default() }
    }

    /// Guests that check fast in-memory live events first before loading the cached store index.
    fn lazy_with_live(
        live: impl Fn() -> HashSet<String> + 'a,
        load: impl Fn() -> HashSet<String> + 'a,
    ) -> Self {
        Self {
            live: Some(Box::new(live)),
            live_ids: Default::default(),
            load: Some(Box::new(load)),
            ids: Default::default(),
        }
    }

    /// Whether `token` (as typed) is the exact id of a known session, or `source:id` of one. Only a token with the shape of a
    /// session id (a UUID, or 32+ hex digits) ever reaches the lookup.
    pub(super) fn keeps(&self, token: &str) -> bool {
        let Some(load) = &self.load else { return false };
        let bare = match token.split_once(':') {
            Some((source, id)) if SOURCES.contains(&source) => id,
            Some(_) => return false,
            None => token,
        };
        if !candidate(bare) { return false; }
        let needle = bare.to_ascii_lowercase();
        if let Some(live) = &self.live {
            if self.live_ids.get_or_init(|| live()).contains(&needle) {
                return true;
            }
        }
        self.ids.get_or_init(|| load()).contains(&needle)
    }
}

/// A UUID or a run of 32+ hex digits (dashes allowed): what `looks_secret` masks that a session id can look like.
fn candidate(token: &str) -> bool {
    token.len() >= 32 && token.chars().all(|c| c.is_ascii_hexdigit() || c == '-') && token.chars().any(|c| c.is_ascii_hexdigit())
}

impl Aether {
    /// The guest list of one turn.
    pub(super) fn guests(&self) -> Guests<'_> {
        Guests::lazy_with_live(|| self.live_session_ids(), || self.known_session_ids())
    }

    fn store_cache_key(&self) -> StoreCacheKey {
        #[cfg(test)]
        {
            let custom = self.transcript_roots.lock().unwrap().clone();
            let (roots, roots_stamp) = match custom {
                Some(roots) => {
                    let stamp = test_roots_stamp(&roots);
                    (roots, stamp)
                }
                None => (default_store_roots(), Vec::new()),
            };
            let retained_tag = self.retained_get.lock().unwrap().as_ref().map_or(0, |arc| Arc::as_ptr(arc) as *const () as usize);
            StoreCacheKey { roots, retained_tag, roots_stamp }
        }
        #[cfg(not(test))]
        {
            StoreCacheKey { roots: default_store_roots(), retained_tag: 0 }
        }
    }

    /// Lowercase bare ids of currently observed live sessions (cached `SessionIndex`, excluding own inference & hidden agents).
    fn live_session_ids(&self) -> HashSet<String> {
        let index = self.assistant.session_index();
        let hidden: HashSet<String> = self.hidden_session_ids().into_iter().map(|h| h.to_ascii_lowercase()).collect();
        index
            .rows
            .iter()
            .map(|r| normalize_id(&r.id))
            .filter(|id| !hidden.contains(id))
            .collect()
    }

    /// Cached store-listed session ids (normalized to lowercase bare ids). Never holds the cache lock while walking disk.
    fn cached_store_session_ids(&self) -> Arc<HashSet<String>> {
        let key = self.store_cache_key();
        {
            let now = Instant::now();
            let guard = store_cache().lock().unwrap_or_else(|e| e.into_inner());
            if let Some(hit) = guard.get_at(&key, now) {
                return hit;
            }
        }
        let mut jobs: Vec<Job> = Vec::new();
        let pi = self.transcript_store();
        jobs.push(Box::new(move || pi.list().map(|s| s.into_iter().map(|s| s.id).collect()).unwrap_or_default()));
        for source in ["claude", "codex", "agy"] {
            let native = self.native_source_store().feed_scoped();
            jobs.push(Box::new(move || listed(|cursor| native.list(source, cursor, 50), NATIVE_PAGES)));
        }
        let opencode = self.opencode_source_store();
        jobs.push(Box::new(move || listed(|cursor| opencode.list(cursor, 50), 1)));
        let (raw, complete) = gather_with_status(jobs, BUILD_CAP, &self.stop);
        let normalized: Arc<HashSet<String>> = Arc::new(raw.into_iter().map(|id| normalize_id(&id)).collect());
        // Never cache a cancelled lookup.
        if !self.stop.load(Ordering::SeqCst) {
            let ttl = if complete { STORE_CACHE_TTL } else { STORE_PARTIAL_TTL };
            let mut guard = store_cache().lock().unwrap_or_else(|e| e.into_inner());
            guard.put_at(key, Arc::clone(&normalized), Instant::now(), ttl);
        }
        normalized
    }

    /// Lowercase ids of the sessions the stores list and the live events name, hidden agents left out. A store that fails to
    /// answer adds nothing (the token then redacts as before).
    pub(super) fn known_session_ids(&self) -> HashSet<String> {
        let store_ids = self.cached_store_session_ids();
        let index = self.assistant.session_index();
        let hidden: HashSet<String> = self.hidden_session_ids().into_iter().map(|h| h.to_ascii_lowercase()).collect();
        let mut ids: HashSet<String> = store_ids.iter().filter(|id| !hidden.contains(*id)).cloned().collect();
        ids.extend(
            index
                .rows
                .iter()
                .map(|r| normalize_id(&r.id))
                .filter(|id| !hidden.contains(id)),
        );
        ids
    }
}

/// One source's listing, run on its own thread.
type Job = Box<dyn FnOnce() -> Vec<String> + Send + 'static>;

/// The ids of every job that finishes within `cap` and before `stop`, the jobs running concurrently. A job still running at
/// the deadline is left behind and adds nothing, so its ids stay masked. No lock is held while waiting.
#[cfg_attr(not(test), allow(dead_code))]
fn gather(jobs: Vec<Job>, cap: Duration, stop: &AtomicBool) -> Vec<String> {
    gather_with_status(jobs, cap, stop).0
}

fn gather_with_status(jobs: Vec<Job>, cap: Duration, stop: &AtomicBool) -> (Vec<String>, bool) {
    if stop.load(Ordering::SeqCst) {
        return (Vec::new(), false);
    }
    let (sender, receiver) = mpsc::channel();
    let pending = jobs.len();
    for job in jobs {
        let sender = sender.clone();
        std::thread::spawn(move || { let _ = sender.send(job()); });
    }
    drop(sender);
    let deadline = Instant::now() + cap;
    let (mut ids, mut done) = (Vec::new(), 0);
    while done < pending && !stop.load(Ordering::SeqCst) {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else { break };
        match receiver.recv_timeout(left.min(Duration::from_millis(20))) {
            Ok(found) => { ids.extend(found); done += 1; }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let complete = done == pending && !stop.load(Ordering::SeqCst);
    (ids, complete)
}

/// The ids of a paged listing, up to `pages` pages.
fn listed(mut page: impl FnMut(Option<serde_json::Value>) -> Result<serde_json::Value, String>, pages: usize) -> Vec<String> {
    let (mut ids, mut cursor) = (Vec::new(), None);
    for _ in 0..pages {
        let Ok(result) = page(cursor.take()) else { break };
        ids.extend(result["sessions"].as_array().into_iter().flatten().filter_map(|row| row["id"].as_str().map(str::to_owned)));
        match result.get("next").filter(|n| !n.is_null()) { Some(next) => cursor = Some(next.clone()), None => break }
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const ID: &str = "01a1b910-a52f-775d-a703-9001e112f69f";

    #[test]
    fn text_with_no_candidate_token_never_loads_the_list() {
        let loads = Cell::new(0);
        let guests = Guests::lazy(|| { loads.set(loads.get() + 1); HashSet::from([ID.to_owned()]) });
        for token in ["hola", "a3f5", "sk-abcdefghijklmnopqrstuvwxyz0123456789", "pi:hola", "zz:01a1b910-a52f-775d-a703-9001e112f69f", "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789"] {
            assert!(!guests.keeps(token), "{token}");
        }
        assert_eq!(loads.get(), 0);
    }

    #[test]
    fn the_list_loads_once_for_every_candidate_of_the_turn() {
        let loads = Cell::new(0);
        let guests = Guests::lazy(|| { loads.set(loads.get() + 1); HashSet::from([ID.to_owned()]) });
        assert!(guests.keeps(ID) && guests.keeps(&format!("pi:{ID}")) && guests.keeps(&ID.to_ascii_uppercase()));
        assert!(!guests.keeps("99f0c2d4-5b6e-4c1a-8d3f-2a7e9b1c0d55") && !guests.keeps(&format!("{ID}0")));
        assert_eq!(loads.get(), 1);
    }

    #[test]
    fn a_cut_of_the_id_loads_the_list_but_is_not_kept() {
        let guests = Guests::lazy(|| HashSet::from([ID.to_owned()]));
        assert!(!guests.keeps("01a1b910-a52f-775d-a703-9001e112f69") && !guests.keeps(&format!("a{ID}")));
    }

    #[test]
    fn no_guests_keeps_nothing() {
        assert!(!Guests::none().keeps(ID));
    }
}

#[cfg(test)]
mod cost_tests {
    use super::*;

    #[test]
    fn a_hanging_store_returns_within_the_cap_and_the_others_still_count() {
        let (release, hold) = mpsc::channel::<()>();
        let jobs: Vec<Job> = vec![
            Box::new(|| vec!["fast".into()]),
            Box::new(move || { let _ = hold.recv(); vec!["slow".into()] }),
        ];
        let started = Instant::now();
        let ids = gather(jobs, Duration::from_millis(300), &AtomicBool::new(false));
        assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
        assert_eq!(ids, ["fast"], "the source that never answered adds nothing");
        drop(release);
    }

    #[test]
    fn a_stop_ends_the_wait_at_once() {
        let (release, hold) = mpsc::channel::<()>();
        let jobs: Vec<Job> = vec![Box::new(move || { let _ = hold.recv(); vec!["slow".into()] })];
        let started = Instant::now();
        assert!(gather(jobs, Duration::from_secs(30), &AtomicBool::new(true)).is_empty());
        assert!(started.elapsed() < Duration::from_secs(2));
        drop(release);
    }

    struct DummyProvider;
    impl crate::assistant::Provider for DummyProvider {
        fn name(&self) -> &'static str { "agy" }
        fn model(&self) -> String { "dummy".into() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn run(&self, _: &str, _: &AtomicBool, _: &crate::assistant::Limits) -> Result<crate::assistant::ProviderReply, crate::assistant::AssistantError> {
            Ok(crate::assistant::ProviderReply { response: String::new(), model: "dummy".into(), usage: None })
        }
    }

    fn test_aether(root: &std::path::Path) -> (Arc<Aether>, Arc<crate::persistence::Memory>, Arc<crate::store::EventStore>) {
        let store = Arc::new(crate::store::EventStore::new(100));
        let assistant = Arc::new(crate::assistant::Assistant::new(
            store.clone(),
            Arc::new(DummyProvider),
            None,
            crate::assistant::Limits::default(),
        ));
        let memory = Arc::new(crate::persistence::Memory::open_in_memory().unwrap());
        memory.attach_hidden(&store.hidden());
        assistant.set_memory(memory.clone());
        let aether = Aether::with(
            assistant,
            Arc::new(crate::monitor::Monitor::new(Arc::new(|_| {}))),
            Arc::new(|_| {}),
            Arc::new(workspace::SystemRunner),
            Duration::from_millis(50),
        );
        aether.set_transcript_roots_for_test(Some(vec![root.to_path_buf()]));
        (aether, memory, store)
    }

    #[test]
    fn aether_known_session_ids_reuses_store_cache_and_invalidates_on_root_change_or_hidden() {
        let dir_a = std::env::temp_dir().join(format!("aether-ks-cache-a-{}", uuid::Uuid::new_v4()));
        let dir_b = std::env::temp_dir().join(format!("aether-ks-cache-b-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();
        let pi_id = "01a1b910-a52f-775d-a703-9001e112f69f";
        let oc_id = "11b2c910-b63e-485d-9703-8002e223f70a";
        let git_sha = "a3f5c9d1e7b24680a3f5c9d1e7b2468012345678";
        std::fs::write(
            dir_a.join(format!("{pi_id}.jsonl")),
            format!("{}\n{}\n", serde_json::json!({"type":"session","id":pi_id}), serde_json::json!({"type":"message","id":"m1","message":{"role":"user","content":"hi"}})),
        ).unwrap();

        let (aether, memory, _store) = test_aether(&dir_a);
        let opencode_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = opencode_calls.clone();
        *aether.retained_get.lock().unwrap() = Some(Arc::new(move |_uri| {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(serde_json::json!({ "data": [{ "id": oc_id }], "cursor": { "next": null } }))
        }));

        let first = aether.known_session_ids();
        assert!(first.contains(pi_id) && first.contains(oc_id), "{first:?}");
        assert_eq!(opencode_calls.load(Ordering::SeqCst), 1);

        // Second lookup within TTL hits the cache: zero store walk, git SHA rejected cleanly in <50ms.
        let started = Instant::now();
        let guests = aether.guests();
        assert!(!guests.keeps(git_sha));
        assert!(guests.keeps(pi_id));
        assert!(guests.keeps(oc_id));
        assert!(started.elapsed() < Duration::from_millis(50), "cache hit took {:?}", started.elapsed());
        assert_eq!(opencode_calls.load(Ordering::SeqCst), 1, "cache hit must avoid repeated store walks");

        // Hiding a session takes effect immediately even while the store cache is warm.
        memory.hide_agent(pi_id, 5).unwrap();
        let after_hide = aether.known_session_ids();
        assert!(!after_hide.contains(pi_id), "hidden session must be redacted immediately");
        assert!(after_hide.contains(oc_id));
        assert_eq!(opencode_calls.load(Ordering::SeqCst), 1);

        // Changing roots invalidates the cache key and triggers a fresh walk.
        aether.set_transcript_roots_for_test(Some(vec![dir_b.clone()]));
        let after_root_change = aether.known_session_ids();
        assert!(!after_root_change.contains(pi_id));
        assert!(after_root_change.contains(oc_id));
        assert_eq!(opencode_calls.load(Ordering::SeqCst), 2, "root change must invalidate cache");

        // Writing a new Pi session inside the active test root is picked up cleanly.
        let pi_id_2 = "22c3d910-c74f-495e-a703-7003f334081b";
        std::fs::write(
            dir_b.join(format!("{pi_id_2}.jsonl")),
            format!("{}\n{}\n", serde_json::json!({"type":"session","id":pi_id_2}), serde_json::json!({"type":"message","id":"m2","message":{"role":"user","content":"hi"}})),
        ).unwrap();
        let after_new_file = aether.known_session_ids();
        assert!(after_new_file.contains(pi_id_2), "new session file in test root must be visible");
        assert_eq!(opencode_calls.load(Ordering::SeqCst), 3);

        let _ = std::fs::remove_dir_all(dir_a);
        let _ = std::fs::remove_dir_all(dir_b);
    }

    #[test]
    fn live_session_id_resolves_without_walking_stores_and_cancelled_walk_is_not_cached() {
        let dir = std::env::temp_dir().join(format!("aether-ks-live-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let live_id = "33d4e910-d85a-4a5f-b703-60040445192c";
        let oc_id = "44e5f910-e96b-4b60-c703-500515562a3d";
        let (aether, _memory, store) = test_aether(&dir);
        let opencode_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = opencode_calls.clone();
        *aether.retained_get.lock().unwrap() = Some(Arc::new(move |_uri| {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(serde_json::json!({ "data": [{ "id": oc_id }], "cursor": { "next": null } }))
        }));

        store.push(crate::model::AgentEvent::new(
            crate::model::Agent::Claude,
            live_id,
            1_000,
            crate::model::Kind::Prompt,
        ));

        // Live session resolves from in-memory events without walking disk/stores at all.
        let guests = aether.guests();
        assert!(guests.keeps(live_id));
        assert!(guests.keeps(&format!("claude:{live_id}")));
        assert_eq!(opencode_calls.load(Ordering::SeqCst), 0, "live session must not trigger store walk");

        // A cancelled lookup (`stop == true`) must NOT poison the cache.
        aether.stop.store(true, Ordering::SeqCst);
        let cancelled = aether.known_session_ids();
        assert!(cancelled.contains(live_id));
        assert!(!cancelled.contains(oc_id));
        aether.stop.store(false, Ordering::SeqCst);

        let recovered = aether.known_session_ids();
        assert!(recovered.contains(oc_id), "uncancelled follow-up must reload instead of reading cancelled cache");

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn store_index_cache_respects_ttl_root_keys_and_capacity() {
        let mut cache = StoreIndexCache::default();
        let t0 = Instant::now();
        let key_a = StoreCacheKey {
            roots: vec![PathBuf::from("root-a")],
            retained_tag: 1,
            roots_stamp: Vec::new(),
        };
        let key_b = StoreCacheKey {
            roots: vec![PathBuf::from("root-b")],
            retained_tag: 1,
            roots_stamp: Vec::new(),
        };
        let key_a_other_tag = StoreCacheKey {
            roots: vec![PathBuf::from("root-a")],
            retained_tag: 2,
            roots_stamp: Vec::new(),
        };

        cache.put_at(key_a.clone(), Arc::new(HashSet::from(["aaa".into()])), t0, STORE_CACHE_TTL);
        assert_eq!(cache.get_at(&key_a, t0 + Duration::from_secs(29)).unwrap().contains("aaa"), true);
        assert!(cache.is_warm_within(&key_a, t0 + Duration::from_secs(24), PREWARM_REFRESH_AFTER));
        assert!(!cache.is_warm_within(&key_a, t0 + PREWARM_REFRESH_AFTER, PREWARM_REFRESH_AFTER), "prewarm threshold must trigger refresh before full TTL expires");
        assert!(cache.get_at(&key_a, t0 + STORE_CACHE_TTL).is_none(), "entry must expire at TTL");
        assert!(cache.get_at(&key_b, t0 + Duration::from_secs(1)).is_none(), "different roots must not share cache");
        assert!(cache.get_at(&key_a_other_tag, t0 + Duration::from_secs(1)).is_none(), "different retained_tag must not share cache");

        // Partial TTL expires sooner than full TTL.
        cache.put_at(key_b.clone(), Arc::new(HashSet::from(["bbb".into()])), t0, STORE_PARTIAL_TTL);
        assert!(cache.get_at(&key_b, t0 + Duration::from_secs(9)).is_some());
        assert!(cache.get_at(&key_b, t0 + STORE_PARTIAL_TTL).is_none());

        // Bounded capacity evicts oldest entries.
        for i in 0..(STORE_CACHE_CAP + 4) {
            let k = StoreCacheKey {
                roots: vec![PathBuf::from(format!("root-{i}"))],
                retained_tag: i,
                roots_stamp: Vec::new(),
            };
            cache.put_at(k, Arc::new(HashSet::new()), t0 + Duration::from_millis(i as u64), STORE_CACHE_TTL);
        }
        assert!(cache.entries.len() <= STORE_CACHE_CAP);
    }
}
