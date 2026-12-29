//! The model catalogs the providers keep themselves, read so that a model they add appears in AETHER without editing code
//! (odd/tasks/modelos-auto-y-panel-agentes.md, S1, S3). The static tables (`models.rs`, `terminal/launch_models.rs`) stay as
//! the seed and the fallback; this module only says what each source lists today.
//!
//! Sources, none of them an authentication file:
//! - Codex: `$CODEX_HOME/models_cache.json` (`~/.codex`), the cache Codex refreshes itself, with each model's declared
//!   `supported_reasoning_levels` and default.
//! - Claude Code: the newest `$CLAUDE_CONFIG_DIR/cache/model-catalog/*-cc.json` (`~/.claude`), its model selector catalog
//!   with each model's `runtime.effort_levels`/`thinking.effort_options` and default.
//! - Antigravity: `agy models`; Gentle Shell: `gentle-shell -- --list-models`; OpenCode: `opencode models`.
//! - A direct API engine: its own model endpoint (https, or loopback for `local`), including any declared effort levels or
//!   `capabilities.effort` flags. The key is read like a turn and sent in the provider's authentication header, never in
//!   the URL or the stored report.
//! Declared effort names are kept as tokens validated for argv safety (`protocol::validate_effort`), never filtered by a
//! fixed level list.
//!
//! Nothing runs at rest. Refresh on demand after `FILE_TTL`, `COMMAND_TTL` or `API_TTL`. Opening an engine picker
//! also rechecks the CLI files, which can change outside AETHER. Picker queries, commands and API requests run in the background,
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

    /// Only these sources can be rechecked without a process or network request.
    fn is_file(self) -> bool {
        matches!(self, Source::Codex | Source::Claude)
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
    /// `None` when the source does not say; a new name alone supplies no reasoning levels. Every declared level is kept:
    /// the validator checks the token is safe on an argv, never that it belongs to a fixed vocabulary.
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

fn clean_effort(text: &str) -> Option<String> {
    let lowered = text.trim().to_ascii_lowercase();
    crate::terminal::protocol::validate_effort(&lowered).ok().map(str::to_owned)
}

fn safe_efforts<'a>(levels: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for level in levels {
        let Some(level) = clean_effort(level) else { continue };
        if !out.contains(&level) {
            out.push(level);
        }
    }
    out
}

fn matching_default(raw: Option<&str>, efforts: &[String]) -> Option<String> {
    let raw = raw?.trim().to_ascii_lowercase();
    efforts.iter().find(|effort| **effort == raw).cloned()
}

/// Presentation order for levels that arrive without one (an object keyed by level, or AGY ids): known names keep the
/// shared low-to-high order; an unknown declared name is still kept, after the known ones and in source order.
fn effort_rank(effort: &str) -> u8 {
    match effort {
        "off" => 0,
        "none" => 1,
        "minimal" => 2,
        "low" => 3,
        "medium" => 4,
        "high" => 5,
        "xhigh" => 6,
        "max" => 7,
        "ultra" => 8,
        "persistent" => 9,
        _ => u8::MAX,
    }
}

fn order_efforts(mut efforts: Vec<String>) -> Vec<String> {
    efforts.sort_by_key(|effort| effort_rank(effort));
    efforts
}

fn json_effort_item(value: &serde_json::Value) -> Option<&str> {
    match value {
        serde_json::Value::String(text) => Some(text.as_str()),
        serde_json::Value::Object(_) => ["effort", "id", "value", "name"].iter().find_map(|key| value.get(*key).and_then(|v| v.as_str())),
        _ => None,
    }
}

fn json_effort_list(value: &serde_json::Value) -> Option<Vec<String>> {
    let array = value.as_array()?;
    Some(safe_efforts(array.iter().filter_map(json_effort_item)))
}

/// A declared set of efforts written as an object: either a list under `levels`/`effort_levels`, or one flag per level
/// (`{"supported":true,"low":{"supported":true},"persistent":true}`). The keys are read as declared, not filtered by a
/// fixed list; only the shared token validation applies.
fn effort_object(map: &serde_json::Map<String, serde_json::Value>) -> Option<Vec<String>> {
    let listed = ["levels", "supported_levels", "effort_levels", "supported_efforts"].iter()
        .find_map(|key| map.get(*key).and_then(json_effort_list));
    if let Some(levels) = listed {
        return Some(order_efforts(levels));
    }
    if map.get("supported").and_then(|v| v.as_bool()) == Some(false) {
        return Some(Vec::new());
    }
    let mut levels: Vec<String> = Vec::new();
    for (key, value) in map {
        if matches!(key.as_str(), "supported" | "default" | "default_effort" | "levels" | "supported_levels" | "effort_levels" | "supported_efforts") {
            continue;
        }
        let enabled = match value {
            serde_json::Value::Bool(on) => *on,
            serde_json::Value::Object(_) => value.get("supported").and_then(|v| v.as_bool()).unwrap_or(true),
            _ => false,
        };
        if !enabled {
            continue;
        }
        if let Some(level) = clean_effort(key) {
            if !levels.contains(&level) {
                levels.push(level);
            }
        }
    }
    if levels.is_empty() && map.get("supported").and_then(|v| v.as_bool()) != Some(true) {
        return None;
    }
    Some(order_efforts(levels))
}

/// The effort levels a provider's model entry declares, in any of the shapes the supported catalogs use: Codex's
/// `supported_reasoning_levels`, a generic list field, Anthropic's `capabilities.effort`, or Claude Code's
/// `runtime.effort_levels` / `thinking.effort_options` / `thinking.type = "none"`.
fn declared_efforts(model: &serde_json::Value) -> Option<Vec<String>> {
    for key in ["supported_reasoning_levels", "supported_effort_levels", "reasoning_effort_levels", "reasoning_levels", "effort_levels", "efforts"] {
        let Some(value) = model.get(key) else { continue };
        if let Some(levels) = json_effort_list(value) {
            return Some(levels);
        }
        if let Some(map) = value.as_object() {
            if let Some(levels) = effort_object(map) {
                return Some(levels);
            }
        }
    }
    if let Some(capabilities) = model.get("capabilities") {
        if let Some(value) = capabilities.get("effort").or_else(|| capabilities.get("efforts")).or_else(|| capabilities.get("reasoning")) {
            let parsed = match value {
                serde_json::Value::Array(_) => json_effort_list(value),
                serde_json::Value::Object(map) => effort_object(map),
                _ => None,
            };
            if let Some(levels) = parsed {
                return Some(levels);
            }
        }
    }
    if let Some(reasoning) = model.get("reasoning") {
        let listed = ["efforts", "levels", "effort_levels", "supported_efforts"].iter()
            .find_map(|key| reasoning.get(*key).and_then(json_effort_list));
        if let Some(levels) = listed {
            return Some(levels);
        }
        if reasoning.get("supported").and_then(|v| v.as_bool()) == Some(false) {
            return Some(Vec::new());
        }
    }
    let runtime_levels = model.get("runtime").and_then(|r| r.get("effort_levels")).and_then(json_effort_list);
    if let Some(levels) = runtime_levels.as_ref().filter(|levels| !levels.is_empty()) {
        return Some(levels.clone());
    }
    if let Some(thinking) = model.get("thinking") {
        let listed = thinking.get("effort_levels").and_then(json_effort_list)
            .or_else(|| thinking.get("effort_options").and_then(json_effort_list));
        if let Some(levels) = listed {
            return Some(levels);
        }
        if thinking.get("type").and_then(|v| v.as_str()) == Some("none") {
            return Some(Vec::new());
        }
    }
    runtime_levels
}

fn json_text(value: &serde_json::Value) -> Option<&str> {
    value.as_str()
        .or_else(|| value.get("effort").and_then(|v| v.as_str()))
        .or_else(|| value.get("id").and_then(|v| v.as_str()))
}

fn declared_default(model: &serde_json::Value, efforts: &[String]) -> Option<String> {
    let candidates = [
        model.get("default_reasoning_level"),
        model.get("default_effort"),
        model.get("default_reasoning_effort"),
        model.get("default_effort_level"),
        model.get("runtime").and_then(|r| r.get("default_effort")),
        model.get("runtime").and_then(|r| r.get("default_reasoning_level")),
        model.get("capabilities").and_then(|c| c.get("effort")).and_then(|e| e.get("default").or_else(|| e.get("default_effort"))),
        model.get("reasoning").and_then(|r| r.get("default_effort").or_else(|| r.get("default"))),
        model.get("thinking").and_then(|t| t.get("default_effort").or_else(|| t.get("default"))),
    ];
    candidates.into_iter().flatten().find_map(|value| matching_default(json_text(value), efforts))
}

fn found(id: &str, display: Option<&str>) -> Found {
    let display = display.map(str::trim).filter(|d| !d.is_empty() && d.len() <= 100 && !d.chars().any(char::is_control)).map(str::to_owned);
    Found { id: id.to_owned(), display, efforts: None, default_effort: None }
}

fn unique(list: Vec<Found>) -> Vec<Found> {
    let mut seen = HashSet::new();
    list.into_iter().filter(|f| seen.insert(f.id.clone())).take(MAX_MODELS).collect()
}

fn command_rows(text: &str, rows: Vec<Found>) -> Option<Vec<Found>> {
    (text.trim().is_empty() || !rows.is_empty()).then(|| unique(rows))
}

/// `models_cache.json`: `models[]` with `slug`, `display_name`, `visibility` (only `"list"` is offered, as Codex's own picker
/// does), `supported_reasoning_levels[]` (`{"effort": …}` or a bare string) and `default_reasoning_level`.
pub(crate) fn parse_codex(text: &str) -> Option<Vec<Found>> {
    let doc: serde_json::Value = serde_json::from_str(text).ok()?;
    let mut out = Vec::new();
    let rows = doc.get("models")?.as_array()?;
    if !rows.is_empty() && !rows.iter().any(|m| m["slug"].is_string()) { return None; }
    for m in rows {
        let Some(id) = m.get("slug").and_then(|v| v.as_str()).filter(|id| safe_id(id)) else { continue };
        if m.get("visibility").and_then(|v| v.as_str()).is_some_and(|v| v != "list") {
            continue;
        }
        let mut f = found(id, m.get("display_name").and_then(|v| v.as_str()));
        if let Some(efforts) = declared_efforts(m) {
            f.default_effort = declared_default(m, &efforts);
            f.efforts = Some(efforts);
        }
        out.push(f);
    }
    Some(unique(out))
}

/// Claude Code's model selector catalog: `catalog.config.models[].id`, in the selector's order. Each model's declared
/// efforts come from its `runtime.effort_levels` (or `thinking.effort_options`), its default from
/// `runtime.default_effort`, and `thinking.type = "none"` means it takes none.
pub(crate) fn parse_claude(text: &str) -> Option<Vec<Found>> {
    let doc: serde_json::Value = serde_json::from_str(text).ok()?;
    let models = doc.get("catalog")?.get("config")?.get("models")?.as_array()?;
    if !models.is_empty() && !models.iter().any(|m| m["id"].is_string()) { return None; }
    Some(unique(models.iter().filter_map(|m| {
        let id = m["id"].as_str().filter(|id| safe_id(id))?;
        let mut f = found(id, m["display_name"].as_str().or_else(|| m["displayName"].as_str()).or_else(|| m["name"].as_str()));
        if let Some(efforts) = declared_efforts(m) {
            f.default_effort = declared_default(m, &efforts);
            f.efforts = Some(efforts);
        }
        Some(f)
    }).collect()))
}

/// `agy models`: one `id<TAB>Display` per line, after a progress line.
pub(crate) fn parse_agy(text: &str) -> Option<Vec<Found>> {
    let rows = text.lines().filter_map(|line| {
        let (id, display) = line.split_once('\t')?;
        let id = id.trim();
        safe_id(id).then(|| found(id, Some(display)))
    });
    command_rows(text, rows.collect())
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
    if text.lines().any(|line| line.split_whitespace().take(3).eq(["provider", "model", "context"])) {
        return Some(unique(rows.collect()));
    }
    command_rows(text, rows.collect())
}

/// `opencode models`: one `provider/model` per line.
pub(crate) fn parse_opencode(text: &str) -> Option<Vec<Found>> {
    let rows = text.lines().map(str::trim).filter(|id| id.contains('/') && safe_id(id)).map(|id| found(id, None));
    command_rows(text, rows.collect())
}

mod cache;
mod sight;
pub(crate) use cache::{Issue, Snapshot, Watch};
pub(crate) use sight::Sights;
use cache::{Catalogs, Outcome, Report, Request};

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
fn fetch_real(req: Request) -> Outcome {
    use crate::terminal::protocol;
    let lookup = |name: &str| std::env::var(name).ok();
    let command = |program, args: &[&str]| {
        let argv = protocol::query_argv(program, args, &lookup).ok_or(Issue::Failed)?;
        run_quietly(&argv).ok_or(Issue::Failed)
    };
    let mut vision = Sights::new();
    let (models, source_updated_at) = match req.source {
        Source::Codex | Source::Claude => {
            let mut path = req.path.ok_or(Issue::Failed)?;
            if req.source == Source::Claude {
                path = newest_claude_catalog(&path).ok_or(Issue::Failed)?;
            }
            let text = read_capped(&path).ok_or(Issue::Failed)?;
            let models = if req.source == Source::Codex { parse_codex(&text) } else { parse_claude(&text) };
            let doc = serde_json::from_str::<serde_json::Value>(&text).map_err(|_| Issue::Unrecognized)?;
            vision = sight::of_document(&doc);
            (models, source_date(&doc))
        }
        Source::Agy => (parse_agy(&command(protocol::PROGRAM_AGY, &["models"])?), None),
        Source::GentleShell => {
            let text = command(protocol::PROGRAM_GENTLE_SHELL, &["--list-models"])?;
            vision = sight::of_gentle_shell(&text);
            (parse_gentle_shell(&text), None)
        }
        Source::OpenCode => {
            let models = parse_opencode(&command(protocol::PROGRAM_OPENCODE, &["models"])?);
            // What each model takes is on its server's list, not on the command's. The list is empty for a moment after the
            // server starts, so an empty answer is asked once more; an older OpenCode without it leaves the vision unsaid.
            for wait in [Duration::ZERO, Duration::from_secs(3)] {
                std::thread::sleep(wait);
                let Ok(text) = command(protocol::PROGRAM_OPENCODE, &["api", "model.list"]) else { break };
                let Ok(doc) = serde_json::from_str(&text) else { break };
                vision = sight::of_document(&doc);
                if !vision.is_empty() { break; }
            }
            (models, None)
        }
        Source::Api(id) => return api::fetch_report(id, req.url.as_deref(), req.key.as_deref()),
    };
    Ok(Report { models: models.ok_or(Issue::Unrecognized)?, source_updated_at, vision })
}

/// A catalog-level timestamp, never the model's creation date or the local read time.
fn source_date(doc: &serde_json::Value) -> Option<String> {
    ["updated_at", "updatedAt", "last_updated", "fetched_at", "fetchedAt"].iter()
        .filter_map(|field| doc.get(field).or_else(|| doc.get("catalog")?.get(field)))
        .find_map(|value| match value {
            serde_json::Value::Number(n) => Some(n.to_string()),
            serde_json::Value::String(s) if !s.is_empty() && s.len() <= 64 && !s.chars().any(char::is_control) => Some(s.clone()),
            _ => None,
        })
}

/// `model-catalog` under AETHER's state folder (`%LOCALAPPDATA%\agent-radar`, the XDG cache folder elsewhere).
// Only the real machine path uses it; tests read no real catalog.
#[cfg_attr(test, allow(dead_code))]
pub(super) fn copy_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    let root = crate::platform_paths::windows_state_dir(std::env::var_os("LOCALAPPDATA"));
    #[cfg(not(windows))]
    let root = crate::platform_paths::unix_cache_dir_for(std::env::consts::OS, &|name| std::env::var_os(name));
    root.map(|r| r.join("model-catalog"))
}

#[cfg(test)]
thread_local! {
    static INJECTED: std::cell::RefCell<HashMap<Source, Snapshot>> = std::cell::RefCell::new(HashMap::new());
    static SNAPSHOT_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Test spy: in production even an empty snapshot may request credentials and a refresh.
#[cfg(test)]
pub(crate) fn snapshot_calls() -> usize {
    SNAPSHOT_CALLS.get()
}

/// Makes `source` list `models` on the calling thread until the returned guard is dropped (tests only: no test reads the
/// machine's real catalogs, so without this every catalog is the static seed).
#[cfg(test)]
pub(crate) fn inject(source: Source, models: Vec<Found>) -> impl Drop {
    inject_snapshot(source, Snapshot { list: Some(models.into()), ..Snapshot::default() })
}

#[cfg(test)]
pub(crate) fn inject_snapshot(source: Source, snapshot: Snapshot) -> impl Drop {
    struct Guard(Source);
    impl Drop for Guard {
        fn drop(&mut self) {
            INJECTED.with(|m| m.borrow_mut().remove(&self.0));
        }
    }
    INJECTED.with(|m| m.borrow_mut().insert(source, snapshot));
    Guard(source)
}

/// What this computer's own catalogue says of who sees images, read now (the tests marked as live).
#[cfg(test)]
pub(crate) fn live(source: Source) -> Snapshot {
    try_live(source).unwrap_or_else(|_| panic!("{source:?} did not answer"))
}

/// A comparison must distinguish failed discovery from a valid empty catalog
/// and continue to report the other engines. Never substitute a seed.
#[cfg(test)]
pub(crate) fn try_live(source: Source) -> Result<Snapshot, Issue> {
    let report = fetch_real(Request::new(source))?;
    let mut snapshot = Snapshot { list: Some(report.models.into()), vision: report.vision.into(), ..Snapshot::default() };
    snapshot.dates.source_updated_at = report.source_updated_at;
    Ok(snapshot)
}

/// What `source` lists now, or `None` when it has never been read (the caller keeps its static seed).
#[cfg(test)]
pub(crate) fn current(source: Source) -> Option<Arc<[Found]>> {
    snapshot(source).list
}

#[cfg(not(test))]
fn catalogs() -> &'static Arc<Catalogs> {
    static CATALOGS: OnceLock<Arc<Catalogs>> = OnceLock::new();
    CATALOGS.get_or_init(|| Catalogs::new(Box::new(fetch_real), copy_dir()))
}

impl Watch {
    pub(crate) fn snapshot(&mut self, source: Source) -> Snapshot {
        #[cfg(test)]
        { snapshot(source) }
        #[cfg(not(test))]
        { catalogs().observe(self, source, Instant::now(), || Request::new(source)) }
    }
}

pub(crate) fn snapshot(source: Source) -> Snapshot {
    #[cfg(test)]
    {
        SNAPSHOT_CALLS.set(snapshot_calls() + 1);
        INJECTED.with(|m| m.borrow().get(&source).cloned().unwrap_or_default())
    }
    #[cfg(not(test))]
    {
        catalogs().snapshot(Request::new(source), Instant::now())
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
