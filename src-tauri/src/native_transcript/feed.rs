//! What the agent feed's own store keeps between reads (odd/tasks/observer-idle-load.md S3). The feed pages a
//! transcript a few thousand characters at a time and comes back to the same unchanged files on every pass; without
//! this, every page filtered the whole file again and every read walked the whole tree to find it.
//!
//! Only a store built with `NativeTranscriptStore::feed_scoped` has one. Aether's chat tools and the history CLI build
//! their own stores and keep reading the file on every call.
use super::{NativeSource, Streamed, Walked};
use std::{collections::HashMap, path::PathBuf, sync::{Arc, Mutex, MutexGuard, PoisonError}, time::{Duration, Instant, SystemTime}};

/// Filtered text kept across every file, in bytes. One file never holds more than `MAX_BYTES` (16 MiB), and a file
/// over that limit keeps only its "too large" verdict.
const TEXT_BYTES: usize = 64 * 1024 * 1024;
/// Charged per kept file on top of its text, so thousands of tiny or too-large files stay bounded as well.
const ENTRY_BYTES: usize = 256;
/// How long one walk of a source's tree answers listings and path lookups. Well below the feed's 60 s pass interval,
/// so a session created after a walk is listed by the next pass.
const WALK_TTL: Duration = Duration::from_secs(10);
/// Prefix hashes remembered per kept file: the cursor offsets the feed was handed most recently.
const HASHES: usize = 8;

/// One version of a file: its canonical path, length and modification time, as its open handle reports them.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Key { pub path: PathBuf, pub len: u64, pub modified: SystemTime }

struct Kept { len: u64, modified: SystemTime, body: Arc<Streamed>, size: usize, used: u64, hashes: Vec<(usize, u64)> }

#[derive(Default)]
pub(super) struct FeedCache {
    /// One entry per canonical path: the version it was filtered from and what filtering gave.
    texts: HashMap<PathBuf, Kept>,
    bytes: usize,
    /// Use counter for least-recently-used eviction.
    clock: u64,
    /// Per source: when its tree was walked and what the walk found (`None`: no root of it exists).
    walks: Vec<(NativeSource, Instant, Option<Walked>)>,
}

/// A poisoned lock still holds consistent data (every update below finishes before it returns), so it is reused.
pub(super) fn lock(cache: &Mutex<FeedCache>) -> MutexGuard<'_, FeedCache> { cache.lock().unwrap_or_else(PoisonError::into_inner) }

impl FeedCache {
    /// The last walk of `source` while it is recent; `None` when there is none to reuse.
    pub(super) fn recent_walk(&self, source: NativeSource) -> Option<Option<Walked>> {
        self.walks.iter().find(|(s, at, _)| *s == source && at.elapsed() < WALK_TTL).map(|(_, _, walk)| walk.clone())
    }
    pub(super) fn keep_walk(&mut self, source: NativeSource, walk: Option<Walked>) {
        self.walks.retain(|(s, ..)| *s != source);
        self.walks.push((source, Instant::now(), walk));
    }

    fn kept(&self, key: &Key) -> Option<&Kept> { self.texts.get(&key.path).filter(|k| k.len == key.len && k.modified == key.modified) }
    fn kept_mut(&mut self, key: &Key) -> Option<&mut Kept> { self.texts.get_mut(&key.path).filter(|k| k.len == key.len && k.modified == key.modified) }

    /// What filtering this exact version gave, if it is still kept.
    pub(super) fn text(&mut self, key: &Key) -> Option<Arc<Streamed>> {
        self.clock += 1;
        let now = self.clock;
        let kept = self.kept_mut(key)?;
        kept.used = now;
        Some(kept.body.clone())
    }

    /// Replaces whatever this path held, evicting the least recently used files until the total fits.
    pub(super) fn keep_text(&mut self, key: &Key, body: Arc<Streamed>) {
        let size = ENTRY_BYTES + match &*body { Streamed::Ok((text, ..)) => text.len(), Streamed::TooLarge => 0 };
        if size > TEXT_BYTES { return; }
        if let Some(old) = self.texts.remove(&key.path) { self.bytes -= old.size; }
        while self.bytes + size > TEXT_BYTES {
            let Some(oldest) = self.texts.iter().min_by_key(|(_, k)| k.used).map(|(path, _)| path.clone()) else { break };
            if let Some(old) = self.texts.remove(&oldest) { self.bytes -= old.size; }
        }
        self.clock += 1;
        self.bytes += size;
        self.texts.insert(key.path.clone(), Kept { len: key.len, modified: key.modified, body, size, used: self.clock, hashes: Vec::new() });
    }

    /// The remembered hash state closest below `offset` in this version's text, as (offset, state).
    pub(super) fn nearest_hash(&self, key: &Key, offset: usize) -> Option<(usize, u64)> {
        self.kept(key)?.hashes.iter().filter(|(at, _)| *at <= offset).max_by_key(|(at, _)| *at).copied()
    }
    pub(super) fn remember_hash(&mut self, key: &Key, offset: usize, state: u64) {
        let Some(kept) = self.kept_mut(key) else { return };
        if kept.hashes.iter().any(|(at, _)| *at == offset) { return; }
        if kept.hashes.len() >= HASHES { kept.hashes.remove(0); }
        kept.hashes.push((offset, state));
    }

    /// Test hook: makes every kept walk look older than its time to live.
    #[cfg(test)]
    pub(super) fn age_walks(&mut self) {
        for (_, at, _) in &mut self.walks { *at = Instant::now().checked_sub(WALK_TTL).unwrap_or(*at); }
    }
    #[cfg(test)]
    pub(super) fn bytes(&self) -> (usize, usize) { (self.bytes, self.texts.len()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: u64) -> Key { Key { path: PathBuf::from(format!("f{n}")), len: n, modified: SystemTime::UNIX_EPOCH } }
    fn text(bytes: usize) -> Arc<Streamed> { Arc::new(Streamed::Ok(("x".repeat(bytes), 0, false))) }

    #[test]
    fn kept_text_stays_under_its_byte_cap_and_drops_the_least_recently_used_file() {
        let mut cache = FeedCache::default();
        let chunk = 15 * 1024 * 1024;
        for n in 0..4 { cache.keep_text(&key(n), text(chunk)); }
        assert!(cache.text(&key(0)).is_some(), "four 15 MiB texts fit in 64 MiB");
        cache.keep_text(&key(4), text(chunk));
        let (bytes, files) = cache.bytes();
        assert!(bytes <= TEXT_BYTES && files == 4, "{bytes} bytes in {files} files");
        assert!(cache.text(&key(1)).is_none(), "the least recently used file went first");
        assert!(cache.text(&key(0)).is_some() && cache.text(&key(4)).is_some());
        // Another version of a kept path replaces it instead of adding to it.
        cache.keep_text(&Key { len: 99, ..key(0) }, text(10));
        assert!(cache.text(&key(0)).is_none());
        assert_eq!(cache.bytes().1, 4);
    }
}
