//! One cache per connection. Only the opaque scope, never the request or its key, survives a refresh.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Issue {
    Failed,
    Unrecognized,
    NotEnumerable,
}

pub(super) struct Report {
    pub models: Vec<Found>,
    pub source_updated_at: Option<String>,
    /// Which of them take images, as far as the source says.
    pub vision: Sights,
}

pub(super) type Outcome = Result<Report, Issue>;

/// A successful empty list is Some([]); None means no successful observation for this connection.
#[derive(Clone, Default)]
pub(crate) struct Snapshot {
    pub list: Option<Arc<[Found]>>,
    pub issue: Option<Issue>,
    pub refreshing: bool,
    pub dates: Dates,
    /// Which models take images, as far as the source says (`sight`).
    pub vision: Arc<Sights>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Dates {
    pub last_attempt: Option<u64>,
    pub last_success: Option<u64>,
    pub last_change: Option<u64>,
    pub source_updated_at: Option<String>,
}

fn timestamp() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Freeze connection inputs before dispatch: changing endpoints or keys while a request is
/// in flight cannot redirect its response to another cache. Do not derive Debug or Serialize.
pub(super) struct Request {
    pub source: Source,
    pub url: Option<String>,
    pub key: Option<String>,
    pub path: Option<PathBuf>,
}

impl Request {
    pub fn new(source: Source) -> Self {
        let mut req = Self { source, url: None, key: None, path: None };
        match source {
            Source::Api(id) => {
                req.url = api::models_url(id);
                if req.url.is_some() && api::needs_key(id) {
                    req.key = api::key_of(id).filter(|k| !k.is_empty());
                }
            }
            Source::Codex => req.path = config_dir("CODEX_HOME", ".codex").map(|p| p.join("models_cache.json")),
            Source::Claude => req.path = config_dir("CLAUDE_CONFIG_DIR", ".claude")
                .map(|p| p.join("cache").join("model-catalog")),
            _ => {}
        }
        req
    }

    pub(super) fn scope(&self) -> String {
        let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
        digest.update(self.source.key().as_bytes());
        if let Some(path) = &self.path {
            digest.update(path.as_os_str().as_encoded_bytes());
        }
        if let Some(url) = &self.url {
            digest.update(url.as_bytes());
        }
        digest.update(&[0]);
        if let Some(key) = &self.key {
            digest.update(key.as_bytes());
        }
        let hash: String = digest.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect();
        format!("{}-{hash}", self.source.key())
    }
}

pub(super) type Fetch = dyn Fn(Request) -> Outcome + Send + Sync;

#[derive(Default)]
struct Entry {
    snapshot: Snapshot,
    asked: Option<Instant>,
}

impl Entry {
    fn reuse(&self, source: Source, now: Instant, recheck: bool) -> bool {
        let wait = if self.snapshot.issue.is_some() { RETRY_AFTER } else { source.ttl() };
        self.snapshot.refreshing || (!recheck && self.asked.is_some_and(|at| now.saturating_duration_since(at) < wait))
    }
}

/// One open picker follows its connection by opaque scope, never by retaining a request or key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Watch(Option<(Source, String)>);

pub(super) struct Catalogs {
    fetch: Box<Fetch>,
    dir: Option<PathBuf>,
    entries: Mutex<HashMap<String, Entry>>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    #[serde(flatten)]
    dates: Dates,
    issue: Option<Issue>,
    models: Option<Vec<Found>>,
    /// Absent in a copy saved before AETHER read it.
    #[serde(default)]
    vision: Sights,
}

impl Catalogs {
    pub fn new(fetch: Box<Fetch>, dir: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Catalogs { fetch, dir, entries: Mutex::new(HashMap::new()) })
    }

    fn read_copy(&self, scope: &str) -> Option<Snapshot> {
        let text = read_capped(&self.dir.as_ref()?.join(format!("{scope}.json")))?;
        let saved: Saved = serde_json::from_str(&text).ok()?;
        // A saved copy is untrusted input. Apply the same limits as on first discovery.
        let list = saved.models.map(|models| {
            let models = models.into_iter().filter(|f| safe_id(&f.id)).map(|f| {
                let efforts = f.efforts.map(|e| safe_efforts(e.iter().map(String::as_str)));
                let default_effort = efforts.as_deref().and_then(|e| matching_default(f.default_effort.as_deref(), e));
                Found { efforts, default_effort, ..found(&f.id, f.display.as_deref()) }
            }).collect();
            Arc::from(unique(models))
        });
        Some(Snapshot { list, dates: saved.dates, issue: saved.issue, refreshing: false, vision: Arc::new(sight::checked(saved.vision)) })
    }

    fn write_copy(&self, scope: &str, snapshot: &Snapshot) {
        let Some(dir) = self.dir.as_ref() else { return };
        let path = dir.join(format!("{scope}.json"));
        let saved = Saved { dates: snapshot.dates.clone(), issue: snapshot.issue, models: snapshot.list.as_deref().map(<[_]>::to_vec), vision: (*snapshot.vision).clone() };
        let Ok(json) = serde_json::to_vec(&saved) else { return };
        let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
        let _ = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&tmp, json)).and_then(|_| std::fs::rename(&tmp, &path));
        let _ = std::fs::remove_file(&tmp);
    }

    /// Polling an open view is a cache read, not a credential lookup. Resolve the connection
    /// again only when opening the view or when the normal refresh/retry interval expires.
    pub fn observe(self: &Arc<Self>, watch: &mut Watch, source: Source, now: Instant, request: impl FnOnce() -> Request) -> Snapshot {
        if let Some((_, scope)) = watch.0.as_ref().filter(|(s, _)| *s == source) {
            let entries = self.entries.lock().unwrap();
            if let Some(entry) = entries.get(scope).filter(|e| e.reuse(source, now, false)) {
                return entry.snapshot.clone();
            }
        }
        self.read(request(), now, Some(watch))
    }

    pub fn snapshot(self: &Arc<Self>, req: Request, now: Instant) -> Snapshot {
        self.read(req, now, None)
    }

    fn read(self: &Arc<Self>, req: Request, now: Instant, watch: Option<&mut Watch>) -> Snapshot {
        let source = req.source;
        let scope = req.scope();
        let background = watch.is_some() || !source.is_file();
        // A native CLI may have replaced its file since the last lookup. Recheck once on
        // opening, never on every poll, and never supersede a refresh already in flight.
        let recheck = source.is_file() && watch.as_ref().is_some_and(|w| w.0.is_none());
        if let Some(watch) = watch {
            watch.0 = Some((source, scope.clone()));
        }
        let pending = {
            let mut entries = self.entries.lock().unwrap();
            let entry = entries.entry(scope.clone()).or_insert_with(|| Entry {
                snapshot: self.read_copy(&scope).unwrap_or_default(),
                asked: None,
            });
            if entry.reuse(source, now, recheck) {
                return entry.snapshot.clone();
            }
            entry.asked = Some(now);
            entry.snapshot.refreshing = true;
            entry.snapshot.dates.last_attempt = Some(timestamp());
            entry.snapshot.clone()
        };
        if background {
            let me = Arc::clone(self);
            let target = scope.clone();
            let spawned = std::thread::Builder::new().name(format!("model-catalog-{}", source.key()))
                .spawn(move || me.refresh(&target, req));
            if spawned.is_ok() {
                return pending;
            }
            return self.complete(&scope, Err(Issue::Failed));
        }
        self.refresh(&scope, req)
    }

    fn refresh(&self, scope: &str, req: Request) -> Snapshot {
        let fresh = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (self.fetch)(req)))
            .unwrap_or(Err(Issue::Failed));
        self.complete(scope, fresh)
    }

    fn complete(&self, scope: &str, fresh: Outcome) -> Snapshot {
        let mut snapshot = self.entries.lock().unwrap()[scope].snapshot.clone();
        snapshot.refreshing = false;
        match fresh {
            Ok(report) => {
                let now = timestamp();
                snapshot.issue = None;
                snapshot.dates.last_success = Some(now);
                snapshot.dates.source_updated_at = report.source_updated_at;
                // Said apart from the list by some sources: a list without it does not unsay what was known.
                if !report.vision.is_empty() { snapshot.vision = Arc::new(report.vision); }
                if snapshot.list.as_deref() != Some(&report.models) {
                    snapshot.list = Some(report.models.into());
                    snapshot.dates.last_change = Some(now);
                }
            }
            Err(issue) => snapshot.issue = Some(issue),
        }
        // Publish only when the copy is complete: no later refresh can race this write.
        self.write_copy(scope, &snapshot);
        self.entries.lock().unwrap().get_mut(scope).unwrap().snapshot = snapshot.clone();
        snapshot
    }
}
