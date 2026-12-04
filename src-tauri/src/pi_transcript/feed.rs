//! What the agent feed's own Pi store keeps between calls (odd/tasks/observer-idle-load.md S2-S3). The feed lists
//! Pi sessions a page at a time and reads every partial session a page or two per pass; without this, each of those
//! calls walked the whole session tree (canonicalizing every entry) and read the header of every session file.
//!
//! Only a store built with `TranscriptStore::feed_scoped` has one. Aether's chat tools, its snapshot and the history
//! CLI build their own stores and keep walking the tree and reading every header on each call.
use super::{header_line, parse_header, regular, network, Value};
use std::{collections::HashMap, path::{Path, PathBuf}, sync::{Arc, Mutex, MutexGuard, PoisonError}, time::{Duration, Instant, SystemTime}};

/// How long one walk of the session tree answers listings and session lookups. Well below the feed's 60 s pass
/// interval, so a session created after a walk is listed by the next pass.
pub(super) const WALK_TTL: Duration = Duration::from_secs(10);
/// Header text kept across every file, in bytes (one header line is at most 64 KiB). A header that does not fit is
/// read from its file every time instead.
const HEADER_BYTES: usize = 16 * 1024 * 1024;
/// Charged per kept header on top of its line, so many small or invalid headers stay bounded as well.
const ENTRY_BYTES: usize = 256;

/// One version of a file: its canonical path, length and modification time.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Stamp { pub canonical: PathBuf, pub len: u64, pub modified: SystemTime }
impl Stamp {
    /// The version `path` (whose canonical form is `canonical`) has right now; `None` when it cannot be read.
    pub(super) fn now(path: &Path, canonical: PathBuf) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        Some(Self { canonical, len: meta.len(), modified: meta.modified().ok()? })
    }
}

/// One session file of a walk: the path the walk found, its version then and its parsed header (`None`: the header
/// is invalid, so listings and lookups skip the file, as they skip it when reading it fresh).
pub(super) struct Seen { pub path: PathBuf, pub stamp: Stamp, pub head: Option<Arc<Value>> }

/// One walk of the session tree, or the error the walk gave.
pub(super) type Walked = Arc<Result<Vec<Seen>, String>>;

struct Head { len: u64, modified: SystemTime, value: Option<Arc<Value>>, size: usize }

#[derive(Default)]
pub(super) struct FeedCache {
    /// The last walk and when it was made.
    walk: Option<(Instant, Walked)>,
    /// Parsed headers by canonical path, with the version they were read from.
    heads: HashMap<PathBuf, Head>,
    bytes: usize,
}

/// A poisoned lock still holds consistent data (every update below finishes before it returns), so it is reused.
pub(super) fn lock(cache: &Mutex<FeedCache>) -> MutexGuard<'_, FeedCache> { cache.lock().unwrap_or_else(PoisonError::into_inner) }

impl FeedCache {
    /// The last walk while it is recent.
    pub(super) fn recent_walk(&self) -> Option<Walked> {
        self.walk.as_ref().filter(|(at, _)| at.elapsed() < WALK_TTL).map(|(_, walk)| walk.clone())
    }
    /// Keeps `walk` and forgets the headers of files it no longer found.
    pub(super) fn keep_walk(&mut self, walk: Walked) {
        if let Ok(seen) = &*walk {
            let found: std::collections::HashSet<&PathBuf> = seen.iter().map(|s| &s.stamp.canonical).collect();
            let gone: Vec<PathBuf> = self.heads.keys().filter(|p| !found.contains(p)).cloned().collect();
            for path in gone { if let Some(old) = self.heads.remove(&path) { self.bytes -= old.size; } }
        }
        self.walk = Some((Instant::now(), walk));
    }
    /// The header kept for this exact version of a file.
    pub(super) fn head(&self, stamp: &Stamp) -> Option<Option<Arc<Value>>> {
        self.heads.get(&stamp.canonical).filter(|h| h.len == stamp.len && h.modified == stamp.modified).map(|h| h.value.clone())
    }
    /// Replaces whatever this path held. A header that does not fit the byte cap is not kept.
    pub(super) fn keep_head(&mut self, stamp: &Stamp, value: Option<Arc<Value>>, line: usize) {
        if let Some(old) = self.heads.remove(&stamp.canonical) { self.bytes -= old.size; }
        let size = ENTRY_BYTES + line;
        if self.bytes + size > HEADER_BYTES { return; }
        self.bytes += size;
        self.heads.insert(stamp.canonical.clone(), Head { len: stamp.len, modified: stamp.modified, value, size });
    }

    /// Test hook: makes the kept walk look older than its time to live.
    #[cfg(test)]
    pub(super) fn age_walk(&mut self) {
        if let Some((at, _)) = &mut self.walk { *at = Instant::now().checked_sub(WALK_TTL).unwrap_or(*at); }
    }
}

/// The header of one version of a file: the kept one, or read now and kept when the file did not change meanwhile.
/// A read that failed (I/O) is not kept, so the next call tries again; a header that was read and is invalid is kept.
pub(super) fn head_of(cache: &Mutex<FeedCache>, path: &Path, stamp: &Stamp) -> Option<Arc<Value>> {
    if let Some(kept) = lock(cache).head(stamp) { return kept; }
    let Ok(line) = header_line(path) else { return None };
    let read = parse_header(&line).ok();
    let line = read.as_ref().map_or(0, |v| v.to_string().len());
    let value = read.map(Arc::new);
    if Stamp::now(path, stamp.canonical.clone()).as_ref() == Some(stamp) { lock(cache).keep_head(stamp, value.clone(), line); }
    value
}

/// The walk's own checks, repeated for one path it found: a local root, every component below the root a plain
/// local entry (no link or reparse point) canonically inside the root, and a file. Its canonical path.
pub(super) fn still_confined(roots: &[PathBuf], path: &Path) -> Option<PathBuf> {
    if network(path) { return None; }
    roots.iter().find_map(|root| {
        let depth = path.strip_prefix(root).ok()?.components().count();
        if depth == 0 || network(root) || !regular(root) { return None; }
        let base = root.canonicalize().ok().filter(|base| !network(base))?;
        let inside = |p: &Path| regular(p) && p.canonicalize().is_ok_and(|c| c.starts_with(&base));
        if !path.ancestors().take(depth).all(inside) || !path.is_file() { return None; }
        path.canonicalize().ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(n: u64) -> Stamp { Stamp { canonical: PathBuf::from(format!("f{n}")), len: n, modified: SystemTime::UNIX_EPOCH } }

    #[test]
    fn kept_headers_stay_under_their_byte_cap_and_a_new_version_replaces_the_old_one() {
        let mut cache = FeedCache::default();
        let line = 60 * 1024;
        let fits = HEADER_BYTES / (ENTRY_BYTES + line);
        for n in 0..fits as u64 + 10 { cache.keep_head(&stamp(n), Some(Arc::new(Value::Null)), line); }
        assert!(cache.bytes <= HEADER_BYTES && cache.heads.len() == fits, "{} bytes in {} heads", cache.bytes, cache.heads.len());
        assert!(cache.head(&stamp(0)).is_some() && cache.head(&stamp(fits as u64)).is_none());
        cache.keep_head(&Stamp { len: 99, ..stamp(0) }, None, 10);
        assert!(cache.head(&stamp(0)).is_none(), "another version of a kept path replaces it");
        assert_eq!(cache.head(&Stamp { len: 99, ..stamp(0) }), Some(None));
        assert_eq!(cache.heads.len(), fits);
    }

    /// A header that could not be read (another process holds the file, an I/O error) is not kept as invalid: the
    /// next call reads it again, as the plain store does. A header that was read and is invalid is kept.
    #[cfg(windows)]
    #[test]
    fn a_header_that_could_not_be_read_is_read_again_and_an_invalid_one_is_kept() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("pi-feed-head-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.jsonl");
        std::fs::write(&path, "{\"type\":\"session\",\"id\":\"abc\"}\n").unwrap();
        let stamp = Stamp::now(&path, path.canonicalize().unwrap()).unwrap();
        let cache = Mutex::new(FeedCache::default());
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
        assert_eq!(head_of(&cache, &path, &stamp), None, "a held file cannot be read");
        drop(held);
        assert_eq!(head_of(&cache, &path, &stamp).map(|v| v["id"].clone()), Some(Value::from("abc")), "read again once free");

        let bad = dir.join("bad.jsonl");
        std::fs::write(&bad, "not json\n").unwrap();
        let bad_stamp = Stamp::now(&bad, bad.canonicalize().unwrap()).unwrap();
        assert_eq!(head_of(&cache, &bad, &bad_stamp), None);
        assert_eq!(lock(&cache).head(&bad_stamp), Some(None), "an invalid header that was read is kept");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
