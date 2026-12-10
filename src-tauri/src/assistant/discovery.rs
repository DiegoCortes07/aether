//! The model catalogs the providers keep themselves, read so that a model they add appears in AETHER without editing code
//! (odd/tasks/modelos-auto-y-panel-agentes.md, S1, S3). The static tables (`models.rs`, `terminal/launch_models.rs`) stay as
//! the seed and the fallback; this module only says what each source lists today.
//!
//! Sources, none of them an authentication file:
//! - Codex: `$CODEX_HOME/models_cache.json` (`~/.codex`), the cache Codex refreshes itself, with each model's efforts.
//! - Claude Code: the newest `$CLAUDE_CONFIG_DIR/cache/model-catalog/*-cc.json` (`~/.claude`), its model selector catalog.
//! - Antigravity: `agy models`; Gentle Shell: `gentle-shell -- --list-models`; OpenCode: `opencode models`.
//! - A direct API engine: its `GET /models` (https, or loopback for `local`), with the key read like a turn and sent
//!   only as `Authorization: Bearer`.
//!
//! Nothing runs at rest: a source is read only when something asks for its catalog, at most once per `FILE_TTL` for the files,
//! `COMMAND_TTL` for the commands and `API_TTL` for the API engines. A command and an API request run in a background thread, without a window and under `COMMAND_TIMEOUT`,
//! one at a time per source; whoever asked meanwhile gets the last known list. A failed read keeps that list (in memory,
//! then the copy saved under AETHER's state folder) and is retried after `RETRY_AFTER`.
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Where a catalog is read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Source { Codex, Claude, Agy, GentleShell, OpenCode, Api(&'static str) }

impl Source {
    fn key(self) -> String {
        match self {
            Source::Codex => "codex".to_owned(),
            Source::Claude => "claude".to_owned(),
            Source::Agy => "agy".to_owned(),
            Source::GentleShell => "gentle-shell".to_owned(),
            Source::OpenCode => "opencode".to_owned(),
            Source::Api(id) => format!("api-{id}"),
        }
    }

    /// A file is cheap to read and is read where it is asked for; a command and an API request run in the background.
    fn is_command(self) -> bool {
        matches!(self, Source::Agy | Source::GentleShell | Source::OpenCode | Source::Api(_))
    }

    /// How often a source is asked when it has not just failed.
    fn ttl(self) -> Duration {
        match self {
            Source::Codex | Source::Claude => FILE_TTL,
            Source::Api(_) => API_TTL,
            Source::Agy | Source::GentleShell | Source::OpenCode => COMMAND_TTL,
        }
    }

    /// What `models::Model::source` says for a model only this source listed.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Source::Codex => "discovered in Codex's models_cache.json",
            Source::Claude => "discovered in Claude Code's model-catalog cache",
            Source::Agy => "discovered with `agy models`",
            Source::GentleShell => "discovered with `gentle-shell --list-models`",
            Source::OpenCode => "discovered with `opencode models`",
            Source::Api(id) => intern(&format!("discovered with GET /models of {}", crate::assistant::registry::get(id).map_or(id, |row| row.label))),
        }
    }
}

/// One model a source lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Found {
    /// The id passed to the program; always safe on a command line (`protocol::validate_model`).
    pub id: String,
    /// What the source calls it, when it says.
    pub display: Option<String>,
    /// The efforts the source says the model accepts, lowest first, each one a launchable effort (`protocol::validate_effort`).
    /// `None` when the source does not say: the caller's family rule decides.
    pub efforts: Option<Vec<String>>,
    /// The effort the source says the model uses by default, one of `efforts`.
    pub default_effort: Option<String>,
}

pub(crate) const FILE_TTL: Duration = Duration::from_secs(5 * 60);
pub(crate) const COMMAND_TTL: Duration = Duration::from_secs(12 * 60 * 60);
pub(crate) const API_TTL: Duration = Duration::from_secs(6 * 60 * 60);
pub(crate) const RETRY_AFTER: Duration = Duration::from_secs(30 * 60);
// Only the real machine path uses it; tests read no real catalog.
#[cfg_attr(test, allow(dead_code))]
const COMMAND_TIMEOUT: Duration = Duration::from_secs(120);
/// A bigger file or output is not a catalog.
const MAX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_MODELS: usize = 1000;

fn safe_id(id: &str) -> bool {
    crate::terminal::protocol::validate_model(id).is_ok()
}

fn safe_efforts<'a>(levels: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for level in levels {
        if crate::terminal::protocol::validate_effort(level).is_ok() && !out.iter().any(|e| e == level) {
            out.push(level.to_owned());
        }
    }
    out
}

fn found(id: &str, display: Option<&str>) -> Found {
    let display = display.map(str::trim).filter(|d| !d.is_empty() && d.len() <= 100).map(str::to_owned);
    Found { id: id.to_owned(), display, efforts: None, default_effort: None }
}

/// Keeps the first of each id, at most `MAX_MODELS`; `None` when nothing is left (an empty catalog is a failed read, never a
/// reason to offer nothing).
fn finish(list: Vec<Found>) -> Option<Vec<Found>> {
    let mut seen = HashSet::new();
    let out: Vec<Found> = list.into_iter().filter(|f| seen.insert(f.id.clone())).take(MAX_MODELS).collect();
    (!out.is_empty()).then_some(out)
}

/// `models_cache.json`: `models[]` with `slug`, `display_name`, `visibility` (only `"list"` is offered, as Codex's own picker
/// does), `supported_reasoning_levels[]` (`{"effort": …}` or a bare string) and `default_reasoning_level`.
pub(crate) fn parse_codex(text: &str) -> Option<Vec<Found>> {
    let doc: serde_json::Value = serde_json::from_str(text).ok()?;
    let mut out = Vec::new();
    for m in doc.get("models")?.as_array()? {
        let Some(id) = m.get("slug").and_then(|v| v.as_str()).filter(|id| safe_id(id)) else { continue };
        if m.get("visibility").and_then(|v| v.as_str()).is_some_and(|v| v != "list") {
            continue;
        }
        let mut f = found(id, m.get("display_name").and_then(|v| v.as_str()));
        if let Some(levels) = m.get("supported_reasoning_levels").and_then(|v| v.as_array()) {
            let names = levels.iter().filter_map(|l| l.as_str().or_else(|| l.get("effort").and_then(|e| e.as_str())));
            let efforts = safe_efforts(names);
            if !efforts.is_empty() {
                f.default_effort = m.get("default_reasoning_level").and_then(|v| v.as_str()).filter(|d| efforts.iter().any(|e| e == d)).map(str::to_owned);
                f.efforts = Some(efforts);
            }
        }
        out.push(f);
    }
    finish(out)
}

/// Claude Code's model selector catalog: `catalog.config.models[].id`, in the selector's order.
pub(crate) fn parse_claude(text: &str) -> Option<Vec<Found>> {
    let doc: serde_json::Value = serde_json::from_str(text).ok()?;
    let models = doc.get("catalog")?.get("config")?.get("models")?.as_array()?;
    finish(models.iter().filter_map(|m| m.get("id")?.as_str()).filter(|id| safe_id(id)).map(|id| found(id, None)).collect())
}

/// `agy models`: one `id<TAB>Display` per line, after a progress line.
pub(crate) fn parse_agy(text: &str) -> Option<Vec<Found>> {
    let rows = text.lines().filter_map(|line| {
        let (id, display) = line.split_once('\t')?;
        let id = id.trim();
        safe_id(id).then(|| found(id, Some(display)))
    });
    finish(rows.collect())
}

/// `gentle-shell -- --list-models`: a `provider model context max-out thinking images` table. The id is `provider/model`; a
/// model whose `thinking` column says `no` only takes `off`, one that says `yes` takes whatever the caller's rule allows.
pub(crate) fn parse_gentle_shell(text: &str) -> Option<Vec<Found>> {
    let rows = text.lines().filter_map(|line| {
        let cols: Vec<&str> = line.split_whitespace().collect();
        let [provider, model, _, _, thinking, ..] = cols.as_slice() else { return None };
        if !matches!(*thinking, "yes" | "no") {
            return None;
        }
        let id = format!("{provider}/{model}");
        safe_id(&id).then(|| Found { efforts: (*thinking == "no").then(|| vec!["off".to_owned()]), ..found(&id, None) })
    });
    finish(rows.collect())
}

/// `opencode models`: one `provider/model` per line.
pub(crate) fn parse_opencode(text: &str) -> Option<Vec<Found>> {
    let rows = text.lines().map(str::trim).filter(|id| id.contains('/') && safe_id(id)).map(|id| found(id, None));
    finish(rows.collect())
}

/// How a source is fetched: the real files and programs in production, a closure in tests.
pub(crate) type Fetch = dyn Fn(Source) -> Option<Vec<Found>> + Send + Sync;

#[derive(Default)]
struct Entry {
    /// The last list read, from the source or the saved copy.
    list: Option<Arc<[Found]>>,
    /// When the source was last asked, whatever the answer.
    asked: Option<Instant>,
    /// Whether the last ask failed: the next one waits `RETRY_AFTER` instead of the TTL.
    failed: bool,
    refreshing: bool,
    copy_read: bool,
}

/// Every source's last known list, refreshed when asked for and stale.
pub(crate) struct Catalogs {
    fetch: Box<Fetch>,
    /// Where the last known lists are saved; `None` keeps them in memory only.
    dir: Option<PathBuf>,
    entries: Mutex<HashMap<Source, Entry>>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    saved_at: u64,
    models: Vec<Found>,
}

impl Catalogs {
    pub(crate) fn new(fetch: Box<Fetch>, dir: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Catalogs { fetch, dir, entries: Mutex::new(HashMap::new()) })
    }

    fn copy_path(&self, source: Source) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join(format!("{}.json", source.key())))
    }

    fn read_copy(&self, source: Source) -> Option<Arc<[Found]>> {
        let text = read_capped(&self.copy_path(source)?)?;
        let saved: Saved = serde_json::from_str(&text).ok()?;
        // The copy is a file anyone could edit: it is held to the same rules as a fresh read.
        let models: Vec<Found> = saved.models.into_iter().filter(|f| safe_id(&f.id)).map(|f| {
            let efforts = f.efforts.map(|e| safe_efforts(e.iter().map(String::as_str))).filter(|e| !e.is_empty());
            let default_effort = f.default_effort.filter(|d| efforts.iter().flatten().any(|e| e == d));
            Found { efforts, default_effort, ..found(&f.id, f.display.as_deref()) }
        }).collect();
        finish(models).map(Arc::from)
    }

    fn write_copy(&self, source: Source, list: &[Found]) {
        let (Some(dir), Some(path)) = (self.dir.as_ref(), self.copy_path(source)) else { return };
        let saved_at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let Ok(json) = serde_json::to_vec(&Saved { saved_at, models: list.to_vec() }) else { return };
        let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
        let _ = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&tmp, json)).and_then(|_| std::fs::rename(&tmp, &path));
        let _ = std::fs::remove_file(&tmp);
    }

    /// The last known list of `source` at `now`, asking the source first when it is stale: in place for a file, in a
    /// background thread for a command (this call never waits for one).
    pub(crate) fn current(self: &Arc<Self>, source: Source, now: Instant) -> Option<Arc<[Found]>> {
        let due = {
            let mut entries = self.entries.lock().unwrap();
            let entry = entries.entry(source).or_default();
            if !entry.copy_read {
                entry.copy_read = true;
                entry.list = self.read_copy(source);
            }
            let wait = if entry.failed { RETRY_AFTER } else { source.ttl() };
            let due = !entry.refreshing && entry.asked.is_none_or(|at| now.saturating_duration_since(at) >= wait);
            if due {
                entry.refreshing = true;
                entry.asked = Some(now);
            }
            due
        };
        if due {
            if source.is_command() {
                let me = Arc::clone(self);
                let spawned = std::thread::Builder::new().name(format!("model-catalog-{}", source.key())).spawn(move || me.refresh(source));
                if spawned.is_err() {
                    let mut entries = self.entries.lock().unwrap();
                    let entry = entries.entry(source).or_default();
                    entry.refreshing = false;
                    entry.failed = true;
                }
            } else {
                self.refresh(source);
            }
        }
        self.entries.lock().unwrap().get(&source).and_then(|e| e.list.clone())
    }

    /// Asks `source` once and keeps the answer, or keeps the last known list when it fails. An answer equal to the list
    /// already kept leaves that same list in place, so callers that cache what they built from it need not rebuild.
    fn refresh(&self, source: Source) {
        // A source that panics is a failed read: the flag that keeps refreshes one at a time must not stay set.
        let fresh = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (self.fetch)(source))).ok().flatten();
        let changed = {
            let mut entries = self.entries.lock().unwrap();
            let entry = entries.entry(source).or_default();
            entry.refreshing = false;
            entry.failed = fresh.is_none();
            match fresh {
                Some(list) if entry.list.as_deref() != Some(list.as_slice()) => {
                    let list: Arc<[Found]> = Arc::from(list);
                    entry.list = Some(Arc::clone(&list));
                    Some(list)
                }
                _ => None,
            }
        };
        if let Some(list) = changed {
            self.write_copy(source, &list);
        }
    }
}

fn read_capped(path: &Path) -> Option<String> {
    std::fs::metadata(path).ok().filter(|m| m.is_file() && m.len() <= MAX_BYTES)?;
    std::fs::read_to_string(path).ok()
}

// Only the real machine path uses it; tests read no real catalog.
#[cfg_attr(test, allow(dead_code))]
fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

// Only the real machine path uses it; tests read no real catalog.
#[cfg_attr(test, allow(dead_code))]
fn home() -> Option<PathBuf> {
    env("USERPROFILE").or_else(|| env("HOME")).map(PathBuf::from).filter(|p| p.is_absolute())
}

// Only the real machine path uses it; tests read no real catalog.
#[cfg_attr(test, allow(dead_code))]
fn config_dir(variable: &str, folder: &str) -> Option<PathBuf> {
    env(variable).map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| Some(home()?.join(folder)))
}

/// The newest `*-cc.json` (not `*.badges.json`) in Claude Code's model-catalog folder.
// Only the real machine path uses it; tests read no real catalog.
#[cfg_attr(test, allow(dead_code))]
fn newest_claude_catalog(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir).ok()?
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.ends_with("-cc.json")))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, path)| path)
}

/// Runs `argv` with no window, no input and no error output, and returns what it printed if it exited well within
/// `COMMAND_TIMEOUT`; a program that takes longer is killed with what it started.
// Only the real machine path uses it; tests read no real catalog.
#[cfg_attr(test, allow(dead_code))]
fn run_quietly(argv: &[OsString]) -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let (program, args) = argv.split_first()?;
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let (sent, output) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = stdout.take(MAX_BYTES).read_to_end(&mut out);
        let _ = sent.send(out);
    });
    let deadline = Instant::now() + COMMAND_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(200)),
            _ => break None,
        }
    };
    if status.is_none() {
        kill_tree(&mut child);
    }
    // Something the program started may keep its output open after it exits: the reader is then left behind, never waited on.
    let out = output.recv_timeout(Duration::from_secs(5)).ok()?;
    status.filter(|s| s.success())?;
    String::from_utf8(out).ok()
}

// Only the real machine path uses it; tests read no real catalog.
#[cfg_attr(test, allow(dead_code))]
fn kill_tree(child: &mut std::process::Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill").args(["/PID", &child.id().to_string(), "/T", "/F"]).creation_flags(0x0800_0000).output();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Reads `source` on this machine.
// Only the real machine path uses it; tests read no real catalog.
#[cfg_attr(test, allow(dead_code))]
fn fetch_real(source: Source) -> Option<Vec<Found>> {
    use crate::terminal::protocol;
    let lookup = |name: &str| std::env::var(name).ok();
    match source {
        Source::Codex => parse_codex(&read_capped(&config_dir("CODEX_HOME", ".codex")?.join("models_cache.json"))?),
        Source::Claude => {
            let dir = config_dir("CLAUDE_CONFIG_DIR", ".claude")?.join("cache").join("model-catalog");
            parse_claude(&read_capped(&newest_claude_catalog(&dir)?)?)
        }
        Source::Agy => parse_agy(&run_quietly(&protocol::query_argv(protocol::PROGRAM_AGY, &["models"], &lookup)?)?),
        Source::GentleShell => parse_gentle_shell(&run_quietly(&protocol::query_argv(protocol::PROGRAM_GENTLE_SHELL, &["--list-models"], &lookup)?)?),
        Source::OpenCode => parse_opencode(&run_quietly(&protocol::query_argv(protocol::PROGRAM_OPENCODE, &["models"], &lookup)?)?),
        Source::Api(id) => api::fetch_engine(id),
    }
}

/// `model-catalog` under AETHER's state folder (`%LOCALAPPDATA%\agent-radar`, the XDG cache folder elsewhere).
// Only the real machine path uses it; tests read no real catalog.
#[cfg_attr(test, allow(dead_code))]
fn copy_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    let root = crate::platform_paths::windows_state_dir(std::env::var_os("LOCALAPPDATA"));
    #[cfg(not(windows))]
    let root = crate::platform_paths::unix_cache_dir_for(std::env::consts::OS, &|name| std::env::var_os(name));
    root.map(|r| r.join("model-catalog"))
}

#[cfg(test)]
thread_local! {
    static INJECTED: std::cell::RefCell<HashMap<Source, Arc<[Found]>>> = std::cell::RefCell::new(HashMap::new());
}

/// Makes `source` list `models` on the calling thread until the returned guard is dropped (tests only: no test reads the
/// machine's real catalogs, so without this every catalog is the static seed).
#[cfg(test)]
pub(crate) fn inject(source: Source, models: Vec<Found>) -> impl Drop {
    struct Guard(Source);
    impl Drop for Guard {
        fn drop(&mut self) {
            INJECTED.with(|m| m.borrow_mut().remove(&self.0));
        }
    }
    INJECTED.with(|m| m.borrow_mut().insert(source, Arc::from(models)));
    Guard(source)
}

/// What `source` lists now, or `None` when it has never been read (the caller keeps its static seed).
pub(crate) fn current(source: Source) -> Option<Arc<[Found]>> {
    #[cfg(test)]
    {
        INJECTED.with(|m| m.borrow().get(&source).cloned())
    }
    #[cfg(not(test))]
    {
        static CATALOGS: OnceLock<Arc<Catalogs>> = OnceLock::new();
        CATALOGS.get_or_init(|| Catalogs::new(Box::new(fetch_real), copy_dir())).current(source, Instant::now())
    }
}

/// `text` as a `&'static str`, leaked once per distinct text: discovered names live as long as the static tables they join,
/// and only a new name (a model release) grows this set.
pub(crate) fn intern(text: &str) -> &'static str {
    static NAMES: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut names = NAMES.get_or_init(Default::default).lock().unwrap();
    if let Some(known) = names.get(text) {
        return known;
    }
    let leaked: &'static str = Box::leak(text.to_owned().into_boxed_str());
    names.insert(leaked);
    leaked
}

/// `list` as a `&'static` slice of interned names, leaked once per distinct list.
pub(crate) fn intern_list(list: &[&str]) -> &'static [&'static str] {
    static LISTS: OnceLock<Mutex<HashMap<Vec<&'static str>, &'static [&'static str]>>> = OnceLock::new();
    let key: Vec<&'static str> = list.iter().map(|s| intern(s)).collect();
    let mut lists = LISTS.get_or_init(Default::default).lock().unwrap();
    if let Some(known) = lists.get(&key) {
        return known;
    }
    let leaked: &'static [&'static str] = Box::leak(key.clone().into_boxed_slice());
    lists.insert(key, leaked);
    leaked
}

/// A display name for an id that came without one: `claude-opus-5-6` is «Claude Opus 5.6», a trailing date is dropped.
pub(crate) fn display_from_id(id: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut number: Vec<&str> = Vec::new();
    let flush = |number: &mut Vec<&str>, out: &mut Vec<String>| {
        if !number.is_empty() {
            out.push(number.join("."));
            number.clear();
        }
    };
    for part in id.split('-').filter(|p| !p.is_empty()) {
        if part.chars().all(|c| c.is_ascii_digit()) {
            if part.len() < 8 {
                number.push(part);
            }
            continue;
        }
        flush(&mut number, &mut out);
        let mut chars = part.chars();
        out.push(chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default());
    }
    flush(&mut number, &mut out);
    if out.is_empty() { id.to_owned() } else { out.join(" ") }
}

mod api;

#[cfg(test)]
mod tests;
