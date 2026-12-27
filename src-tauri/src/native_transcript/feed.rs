//! What the agent feed's own store keeps between reads (odd/tasks/observer-idle-load.md S3). The feed pages a
//! transcript a few thousand characters at a time and comes back to the same unchanged files on every pass; without
//! this, every page filtered the whole file again and every read walked the whole tree to find it.
//!
//! Only a store built with `NativeTranscriptStore::feed_scoped` has one. Aether's chat tools and the history CLI build
//! their own stores and keep reading the file on every call.
use super::{NativeSource, Streamed, Walked, FNV_START};
use std::{collections::{HashMap, HashSet}, fs, io::{Read, Seek, SeekFrom}, path::PathBuf, sync::{Arc, Mutex, MutexGuard, PoisonError}, time::{Duration, Instant, SystemTime}};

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
/// How recent a modification time may be before its metadata alone can be trusted. Filesystems update timestamps on
/// a clock tick (about 16 ms on Windows, up to two seconds on FAT), so two writes in one tick can share a timestamp.
const SETTLE: Duration = Duration::from_secs(2);

fn settled(modified: SystemTime) -> bool {
    SystemTime::now().duration_since(modified).is_ok_and(|age| age >= SETTLE)
}

/// One version of a file: its canonical path, length and modification time, as its open handle reports them.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Key { pub path: PathBuf, pub len: u64, pub modified: SystemTime }

/// A fast streaming hash of a file's leading bytes, eight at a time (not cryptographic: it tells a local file that
/// was edited from one that only grew). Its state after any byte count is a value, so a pass that stopped at the end of
/// a line hands it to the pass that continues from there.
#[derive(Clone, Copy)]
pub(super) struct PrefixHash { h: u64, carry: [u8; 8], n: usize }
/// Equal when the same bytes were hashed: the carry counts only up to `n` (the rest is stale).
impl PartialEq for PrefixHash { fn eq(&self, o: &Self) -> bool { self.h == o.h && self.n == o.n && self.carry[..self.n] == o.carry[..o.n] } }
impl PrefixHash {
    pub(super) fn new() -> Self { Self { h: FNV_START, carry: [0; 8], n: 0 } }
    pub(super) fn update(&mut self, mut bytes: &[u8]) {
        let word = |h: u64, w: [u8; 8]| (h.rotate_left(5) ^ u64::from_le_bytes(w)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        if self.n > 0 {
            let take = (8 - self.n).min(bytes.len());
            self.carry[self.n..self.n + take].copy_from_slice(&bytes[..take]);
            self.n += take;
            bytes = &bytes[take..];
            if self.n < 8 { return; }
            self.h = word(self.h, self.carry);
            self.n = 0;
        }
        let words = bytes.chunks_exact(8);
        let rest = words.remainder();
        for w in words { self.h = word(self.h, w.try_into().unwrap_or([0; 8])); }
        self.carry[..rest.len()].copy_from_slice(rest);
        self.n = rest.len();
    }
}

/// What continuing a kept text over a longer version of its file needs: where the last whole line ended, the filter's
/// cross-line state at that point, and the hash of every byte before it.
#[derive(Clone)]
pub(super) struct Resume { pub consumed: u64, pub calls: HashSet<String>, pub hash: PrefixHash }
impl Resume {
    /// Whether the first `consumed` bytes of `file` are exactly the bytes this was taken from. Reads them all, in
    /// large chunks; a short or failed read is a mismatch. Leaves the handle's position unspecified.
    pub(super) fn matches(&self, mut file: &fs::File) -> bool {
        if file.seek(SeekFrom::Start(0)).is_err() { return false; }
        let (mut hash, mut left) = (PrefixHash::new(), self.consumed);
        let chunk = (self.consumed as usize).clamp(1, 256 * 1024);
        let mut buf = vec![0u8; chunk];
        while left > 0 {
            let want = left.min(buf.len() as u64) as usize;
            if file.read_exact(&mut buf[..want]).is_err() { return false; }
            hash.update(&buf[..want]);
            left -= want as u64;
        }
        hash == self.hash
    }
}

struct Kept { len: u64, modified: SystemTime, settled: bool, body: Arc<Streamed>, size: usize, used: u64, hashes: Vec<(usize, u64)>, resume: Option<Resume> }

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

    /// What filtering this exact version gave, if it is still kept and its modification time is settled: a same-length
    /// rewrite in the same timestamp tick keeps the key but changes the bytes, so it must be filtered again.
    pub(super) fn text(&mut self, key: &Key) -> Option<Arc<Streamed>> {
        if !self.kept(key).is_some_and(|k| k.settled) { return None; }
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
        self.texts.insert(key.path.clone(), Kept { len: key.len, modified: key.modified, settled: settled(key.modified), body, size, used: self.clock, hashes: Vec::new(), resume: None });
    }
    /// Remembers where the text just kept can be continued from.
    pub(super) fn keep_resume(&mut self, key: &Key, resume: Resume) {
        if let Some(kept) = self.kept_mut(key) { kept.resume = Some(resume); }
    }
    /// The text kept for an older, shorter version of this path and where to continue it.
    pub(super) fn resumable(&self, key: &Key) -> Option<(Arc<Streamed>, Resume)> {
        let kept = self.texts.get(&key.path).filter(|k| k.len < key.len)?;
        Some((kept.body.clone(), kept.resume.clone()?))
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

    #[test]
    fn a_recent_version_is_re_filtered_until_its_modification_time_is_settled() {
        let mut cache = FeedCache::default();
        let recent = Key { modified: SystemTime::now() + Duration::from_secs(60), ..key(0) };
        cache.keep_text(&recent, text(8));
        assert!(cache.text(&recent).is_none(), "a same-tick rewrite can keep the timestamp");
        cache.keep_text(&key(1), text(8));
        assert!(cache.text(&key(1)).is_some(), "a settled timestamp is trusted");
    }
}
